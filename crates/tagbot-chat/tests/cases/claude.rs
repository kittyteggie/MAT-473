//! Port de tests/test_claude.py. SSE locales, caché de una hora y bloqueo de respuestas.
use super::*;
use futures::{StreamExt, stream};
use tagbot_app::ports::Sealer;
use tagbot_discord::Delivery;

fn config(c: &mut Config) {
    c.chat.provider = "anthropic".into();
    c.chat.model = "claude-opus-5-5".into()
}
fn answer(content: Value) -> Value {
    json!({"id":"msg_1","role":"assistant","type":"message","model":"claude-opus-5-5","content":content,"stop_reason":"end_turn",
        "usage":{"input_tokens":1000,"cache_read_input_tokens":4000,"output_tokens":500}})
}
fn event(value: Value) -> String {
    format!("event: {}\ndata: {value}\n\n", text(&value["type"]))
}
fn start() -> String {
    event(json!({"type":"message_start","message":answer(json!([]))}))
}
fn delta(t: &str) -> String {
    event(json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":t}}))
}
fn finish() -> String {
    event(json!({"type":"content_block_stop","index":0}))
        + &event(
            json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":500}}),
        )
        + &event(json!({"type":"message_stop"}))
}
fn blocks(t: &str) -> String {
    start()
        + &event(
            json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
        )
        + &delta(t)
}
fn sse(t: &Test, s: String) {
    t.queue(([("content-type", "text/event-stream")], s))
}
fn simple(t: &Test, s: &str) {
    sse(t, blocks(s) + &finish())
}
fn gated(t: &Test, first: &str, end: String) -> tokio::sync::oneshot::Sender<()> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let prefix = blocks(first);
    let chunks = stream::once(async move { Ok::<_, std::io::Error>(prefix) }).chain(stream::once(
        async move {
            let _ = rx.await;
            Ok(end)
        },
    ));
    t.queue((
        [("content-type", "text/event-stream")],
        Body::from_stream(chunks),
    ));
    tx
}
async fn await_message(t: &Test) -> Result<()> {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !t.r.calls().iter().any(|c| c.path == SEND) {
            sleep(Duration::from_millis(1)).await
        }
    })
    .await?;
    Ok(())
}
#[tokio::test]
async fn test_the_answer_streams_into_one_message_that_ends_complete() -> Result<()> {
    let t = Test::config(config).await?;
    let first = "Hola Ana, esto es el principio de una respuesta suficientemente larga.";
    let tx = gated(&t, first, delta(" Fin.") + &finish());
    t.bot.submit(CREATE, message(",ask hola"));
    await_message(&t).await?;
    let c = t.r.take();
    assert_eq!(last(&c)["content"], first);
    assert_eq!(last(&c)["message_reference"]["message_id"], "100");
    assert_eq!(t.last()["stream"], true);
    tx.send(()).unwrap();
    t.bot.idle().await;
    let c = t.r.take();
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].method, Method::Patch);
    assert_eq!(c[0].path, "channels/300/messages/10001");
    let full = format!("{first} Fin.");
    assert_eq!(last(&c)["content"], full);
    assert_eq!(t.app.store.chat_message(10001)?, Some(full));
    Ok(())
}
#[tokio::test]
async fn test_a_failed_answer_removes_the_half_written_message() -> Result<()> {
    let t = Test::config(config).await?;
    let tx = gated(
        &t,
        &"Estoy mirando ".repeat(10),
        event(json!({"type":"error","error":{"message":"falla"}})),
    );
    t.bot.submit(CREATE, message(",ask hola"));
    await_message(&t).await?;
    tx.send(()).unwrap();
    t.bot.idle().await;
    let c = t.r.take();
    assert!(
        c.iter()
            .any(|c| c.method == Method::Delete && c.path == "channels/300/messages/10001")
    );
    assert!(last(&c)["embeds"].is_array());
    assert_eq!(t.app.store.chat_today(200, 42)?.requests, 0);
    Ok(())
}
#[tokio::test]
async fn test_deleted_live_message_is_sent_again() -> Result<()> {
    let t = Test::config(config).await?;
    let tx = gated(&t, &"respuesta ".repeat(8), delta("fin") + &finish());
    t.bot.submit(CREATE, message(",ask hola"));
    await_message(&t).await?;
    t.r.reply("channels/300/messages/10001", Err(Error::Http(404, 10008)));
    tx.send(()).unwrap();
    t.bot.idle().await;
    let c = t.r.take();
    assert_eq!(c.last().unwrap().path, SEND);
    assert!(text(&last(&c)["content"]).ends_with("fin"));
    Ok(())
}
#[tokio::test]
async fn test_tool_rounds_send_back_claudes_blocks_unchanged() -> Result<()> {
    let t = Test::config(config).await?;
    let raw = json!([{"type":"thinking","thinking":"","signature":"firma"},{"type":"tool_use","id":"toolu_a","name":"calculator","input":{"expression":"2^10"}}]);
    let mut stream = start();
    for i in 0..2 {
        stream += &event(json!({"type":"content_block_start","index":i,"content_block":raw[i]}));
        stream += &event(json!({"type":"content_block_stop","index":i}))
    }
    stream += &event(json!({"type":"message_delta","delta":{"stop_reason":"tool_use"}}));
    sse(&t, stream);
    simple(&t, "1024");
    let c = t.ask("calcula 2^10").await;
    assert_eq!(last(&c)["content"], "1024");
    let b = t.last();
    assert_eq!(b["messages"][1]["content"], raw);
    assert_eq!(b["messages"][2]["content"][0]["content"], "1024");
    assert_eq!(b["output_config"]["effort"], "medium");
    assert_eq!(b["system"][0]["cache_control"]["ttl"], "1h");
    Ok(())
}
#[tokio::test]
async fn test_the_cache_is_renewed_with_the_same_prefix_and_no_output() -> Result<()> {
    let t = Test::with(
        |c| {
            config(c);
            c.images.api_key = "local".into()
        },
        tools::ports,
    )
    .await?;
    t.bot
        .dispatch("READY", json!({"user":user(999,"TagBot"),"guilds":[]}))
        .await;
    simple(&t, "Hola.");
    t.ask("hola").await;
    t.queue(Json(answer(json!([]))));
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(56 * 60)).await;
    tokio::time::resume();
    tokio::time::timeout(Duration::from_secs(4), async {
        while t.bodies().len() < 2 {
            sleep(Duration::from_millis(2)).await
        }
    })
    .await?;
    let requests = t.bodies();
    assert_eq!(requests.len(), 2);
    let real = &requests[0];
    let warm = &requests[1];
    assert_eq!(warm["max_tokens"], 0);
    assert!(warm.get("stream").is_none() && warm.get("cache_control").is_none());
    for k in ["tools", "system", "metadata", "output_config"] {
        assert_eq!(real[k].to_string(), warm[k].to_string())
    }
    assert!(
        real["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["name"] == "generate_image")
    );
    t.bot.shutdown().await;
    Ok(())
}
#[tokio::test]
async fn test_fact_extraction_also_uses_claude() -> Result<()> {
    let t = Test::config(|c| {
        config(c);
        c.chat.memory = true
    })
    .await?;
    simple(&t, "Anotado");
    t.queue(Json(answer(
        json!([{"type":"text","text":"{\"facts\":[\"Se llama Ana\"]}"}]),
    )));
    t.ask("me llamo Ana").await;
    let b = t.last();
    assert!(b.get("stream").is_none() && b.get("tools").is_none());
    assert_eq!(t.app.store.facts(200, 42)?, ["Se llama Ana"]);
    assert_eq!(t.app.store.chat_today(200, 42)?.requests, 1);
    Ok(())
}
struct Seal;
impl Sealer for Seal {
    fn seal<'a>(
        &'a self,
        _: &'a Context,
        _: Delivery,
        mut out: Out,
        mode: &'static str,
        files: bool,
    ) -> BoxFuture<'a, tagbot_discord::Result<Vec<Out>>> {
        Box::pin(async move {
            assert_eq!(mode, "uwu");
            assert!(files);
            out.body["content"] = "sellado".into();
            Ok(vec![out])
        })
    }
}
#[tokio::test]
async fn test_uwulock_skips_streaming_and_uses_the_hook() -> Result<()> {
    let t = Test::with(config, |b| b.state::<Arc<dyn Sealer>>(Arc::new(Seal))).await?;
    t.app.put_lock(200, 42, 1, None, "uwu", false)?;
    for q in [",ask hola", "mat473 hola"] {
        t.queue(Json(answer(json!([{"type":"text","text":"secreto"}]))));
        let c = t.dispatch(message(q)).await;
        assert!(t.last().get("stream").is_none());
        assert_eq!(last(&c)["content"], "sellado");
        assert!(
            c.iter()
                .all(|v| v.method != Method::Patch && !v.data().to_string().contains("secreto"))
        );
    }
    Ok(())
}

#[tokio::test]
async fn test_tool_results_can_carry_images_for_claude() -> Result<()> {
    let t = Test::config(config).await?;
    let url = "https://ejemplo.org/foto.jpg";
    let img = image::RgbImage::new(4, 4);
    let mut bytes = std::io::Cursor::new(Vec::new());
    img.write_to(&mut bytes, image::ImageFormat::Jpeg)?;
    t.file(url, bytes.into_inner(), "image/jpeg");
    let call = json!({"type":"tool_use","id":"toolu_b","name":"fetch_url","input":{"url":url}});
    let stream = start()
        + &event(json!({"type":"content_block_start","index":0,"content_block":call}))
        + &event(json!({"type":"content_block_stop","index":0}))
        + &event(json!({"type":"message_delta","delta":{"stop_reason":"tool_use"}}));
    sse(&t, stream);
    simple(&t, "Foto [1]");
    let c = t.ask("foto").await;
    assert!(description(&c).contains(url));
    let b = t.last();
    let result = &b["messages"][2]["content"][0];
    assert_eq!(result["type"], "tool_result");
    assert!(text(&result["content"][0]["text"]).contains("Imagen de la página adjunta."));
    assert_eq!(result["content"][1]["source"]["media_type"], "image/jpeg");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn simultaneous_command_and_mention_share_the_last_slot() -> Result<()> {
    let t = Test::config(|c| {
        config(c);
        c.chat.daily_limit = 1;
    })
    .await?;
    let tx = gated(&t, &"respuesta ".repeat(8), finish());
    t.bot.submit(CREATE, message(",ask hola"));
    await_message(&t).await?;
    t.bot.submit(CREATE, message("<@999> hola"));
    tokio::time::timeout(Duration::from_secs(3), async {
        while !t
            .r
            .calls()
            .iter()
            .any(|c| c.body.to_string().contains("límite de 1"))
        {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await?;
    assert_eq!(t.bodies().len(), 1);
    tx.send(()).unwrap();
    t.bot.idle().await;
    assert_eq!(t.app.store.chat_today(200, 42)?.requests, 1);
    Ok(())
}

#[tokio::test]
async fn shutdown_drops_the_stream_without_waiting_for_the_provider() -> Result<()> {
    let t = Test::config(config).await?;
    let _tx = gated(&t, &"respuesta ".repeat(8), finish());
    t.bot.submit(CREATE, message(",ask hola"));
    await_message(&t).await?;
    t.bot.cancellation().cancel();
    tokio::time::timeout(Duration::from_secs(2), t.bot.idle()).await?;
    assert!(
        t.r.calls()
            .iter()
            .any(|c| c.method == Method::Delete && c.path == "channels/300/messages/10001")
    );
    assert_eq!(t.app.store.chat_today(200, 42)?.requests, 0);
    Ok(())
}

#[tokio::test]
async fn failed_final_edit_resends_the_complete_answer_once() -> Result<()> {
    let t = Test::config(config).await?;
    let tx = gated(&t, &"respuesta ".repeat(8), delta("fin") + &finish());
    t.bot.submit(CREATE, message(",ask hola"));
    await_message(&t).await?;
    t.r.reply("channels/300/messages/10001", Err(Error::Http(503, 0)));
    tx.send(()).unwrap();
    t.bot.idle().await;
    let calls = t.r.take();
    assert_eq!(calls.iter().filter(|m| m.path == SEND).count(), 2);
    assert!(text(&last(&calls)["content"]).ends_with("fin"));
    assert_eq!(t.app.store.chat_today(200, 42)?.requests, 1);
    Ok(())
}

#[tokio::test]
async fn cache_refresh_respects_later_ban() -> Result<()> {
    let t = Test::config(config).await?;
    simple(&t, "bien");
    t.ask("hola").await;
    t.app.store.ai_ban(42, 1, "veto")?;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(56 * 60)).await;
    tokio::time::resume();
    sleep(Duration::from_millis(60)).await;
    assert_eq!(t.bodies().len(), 1);
    Ok(())
}
