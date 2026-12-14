//! Adjuntos y renovación de tagbot/tags.py, test_media_cache.py y test_adaptation.py.
use super::*;
use tagbot_net::discord_media_key;

// La red de producción rechaza loopback. Este transporte solo está en las pruebas.
struct Local {
    base: String,
    client: reqwest::Client,
}
impl TagHttp for Local {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        opts: FetchOptions,
    ) -> BoxFuture<'a, tagbot_core::Result<Download>> {
        Box::pin(async move {
            assert!(url.starts_with(&self.base));
            let response = self.client.get(url).send().await.unwrap();
            let url = response.url().to_string();
            let bytes = response.bytes().await.unwrap();
            assert!(bytes.len() <= opts.limit);
            Ok(Download::new(bytes, url, 200, "image/png"))
        })
    }
}
async fn loopback(n: usize) -> Result<(Test, String, tokio::task::JoinHandle<()>)> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(4))
        .build()?;
    let local = Local {
        base: base.clone(),
        client,
    };
    let t = Test::with_http(App::memory(Config::default())?, Some(Arc::new(local))).await?;
    let server = tokio::spawn(async move {
        for _ in 0..n {
            for path in ["/redirect", "/image.png"] {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(stream.read_u8().await.unwrap())
                }
                assert!(request.starts_with(format!("GET {path} ").as_bytes()));
                let reply = if path == "/redirect" {
                    "HTTP/1.1 302 Found\r\nLocation: /image.png\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                } else {
                    "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Type: image/png\r\nConnection: close\r\n\r\nimage"
                };
                stream.write_all(reply.as_bytes()).await.unwrap();
            }
        }
    });
    Ok((t, base, server))
}

#[tokio::test]
async fn test_tag_upload_limit() -> Result<()> {
    let t = Test::new().await?;
    t.tag("foto", "{attach:https://example.test/foto.png}")?;
    for (tier, mib) in [(0, 20), (1, 20), (2, 50), (3, 50)] {
        let mut g = guild(200);
        g["premium_tier"] = json!(tier);
        t.bot.dispatch("GUILD_CREATE", g).await;
        t.cmd(",t show foto").await;
        assert_eq!(t.mock.calls.lock().last().unwrap().1, mib * 1024 * 1024);
    }
    t.finish().await
}
#[tokio::test]
async fn test_imported_attach_runs_through_show_with_real_download() -> Result<()> {
    let (t, base, server) = loopback(1).await?;
    t.import(json!({"image":format!("{{attach:{base}/redirect|test.png}}")}))?;
    let calls = t.interact(show("image")).await;
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].body["type"], 5);
    assert!(!calls[0].ephemeral());
    let out = &calls[1];
    assert_eq!(out.path, "webhooks/999/test?wait=true");
    assert_eq!(out.files[0].filename, "test.png");
    assert_eq!(&*out.files[0].data, b"image");
    assert_eq!(text(out), "Mostrando tag: `image`\n-# old");
    assert_eq!(t.get("image").uses, 1);
    server.await?;
    t.finish().await
}
#[tokio::test]
async fn test_slash_show_answers_directly_when_the_tag_is_quick() -> Result<()> {
    let t = Test::new().await?;
    t.tag("simple", "hola")?;
    let out = t.one(show("simple")).await;
    assert_eq!(out.body["type"], 4);
    assert_eq!(text(&out), "Mostrando tag: `simple`\nhola");
    t.finish().await
}
#[tokio::test]
async fn even_cached_uploads_acknowledge_before_sending_the_file() -> Result<()> {
    let t = Test::new().await?;
    t.tag("image", &format!("{{attach:{CDN}}}"))?;
    for _ in 0..2 {
        let calls = t.interact(show("image")).await;
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].body["type"], 5);
        assert!(!calls[0].ephemeral());
        let out = &calls[1];
        assert_eq!(out.path, "webhooks/999/test?wait=true");
        assert_eq!(text(out), "Mostrando tag: `image`");
        assert_eq!(out.files[0].filename, "image.png");
        assert_eq!(&*out.files[0].data, b"image");
    }
    assert_eq!(t.mock.calls.lock().len(), 1);
    t.finish().await
}
#[tokio::test]
async fn test_slash_show_defers_when_the_tag_is_slow() -> Result<()> {
    let t = Test::new().await?;
    t.tag("lento", "{attach:https://example.test/slow.png}")?;
    let out = t.interact(show("lento")).await;
    assert_eq!(out[0].body["type"], 5);
    assert!(!out[0].ephemeral());
    assert_eq!(text(&out[1]), "Mostrando tag: `lento`");
    assert_eq!(out[1].path, "webhooks/999/test?wait=true");
    t.finish().await
}
#[tokio::test]
async fn test_prefix_dispatch_executes_imported_attach() -> Result<()> {
    let t = Test::new().await?;
    t.import(json!({"image":format!("{{attach:{CDN}}}")}))?;
    for _ in 0..2 {
        let out = t.cmd(",t image").await;
        assert_eq!(&*out.files[0].data, b"image");
        assert_eq!(text(&out), "Mostrando tag: `image`\n-# old");
    }
    let out = t.cmd(",t image \"").await;
    assert!(desc(&out).contains("comillas sin cerrar"));
    assert_eq!(t.get("image").uses, 2);
    t.finish().await
}
#[tokio::test]
async fn test_import_real_http_download_and_file_presentation() -> Result<()> {
    let (t, base, server) = loopback(6).await?;
    for function in [
        "attach",
        "attachment",
        "file",
        "attachspoiler",
        "attachmentspoiler",
        "filespoiler",
    ] {
        let source = format!("{{{function}:{base}/redirect|picture.png|Description}}");
        t.import(json!({"tags":[{"name":function,"content":source}]}))?;
        let out = t.cmd(&format!(",t show {function}")).await;
        assert_eq!(&*out.files[0].data, b"image");
        assert_eq!(out.files[0].description.as_deref(), Some("Description"));
        assert_eq!(
            out.files[0].filename,
            if function.ends_with("spoiler") {
                "SPOILER_picture.png"
            } else {
                "picture.png"
            }
        );
        assert_eq!(t.get(function).content, source);
        assert!(text(&out).ends_with("-# old"));
    }
    server.await?;
    t.finish().await
}
#[tokio::test]
async fn test_request_matches_notsobot_data_contract_and_preserves_pipes() -> Result<()> {
    let t = Test::new().await?;
    t.tag("req",r#"{request:{"method":"POST","url":"https://example.test/json","json":{"x":"a|b"},"query":{"q":"a|b"}}}"#)?;
    let out = t.cmd(",t req").await;
    let value: Value = serde_json::from_str(text(&out).split_once('\n').unwrap().1)?;
    assert_eq!(value["status"], 200);
    assert_eq!(value["data_is_bytes"], false);
    assert_eq!(value["data"]["posted"]["x"], "a|b");
    assert_eq!(value["data"]["query"][0][1], "a|b");
    t.finish().await
}
#[tokio::test]
async fn test_text_from_html_and_nested_request() -> Result<()> {
    let t = Test::new().await?;
    t.tag("html", "{textfromhtml:https://example.test/html}")?;
    assert!(text(&t.cmd(",t html").await).ends_with("Hola & mundo"));
    t.tag("nested",r#"{traversejson:data.posted.x|{request:{"method":"POST","url":"https://example.test/json","json":{"x":"a|b"}}}}"#)?;
    assert!(text(&t.cmd(",t nested").await).ends_with("a|b"));
    t.finish().await
}
#[tokio::test]
async fn test_oversize_attachment_is_linked_without_losing_tag_text() -> Result<()> {
    let t = Test::new().await?;
    let url = "https://example.test/large";
    for (f, link) in [
        ("attach", url.to_string()),
        ("attachspoiler", format!("||<{url}>||")),
    ] {
        t.tag(f, &format!("Un archivo {{{f}:{url}}}"))?;
        let out = t.cmd(&format!(",t {f}")).await;
        assert!(out.files.is_empty());
        assert_eq!(
            text(&out),
            format!("Mostrando tag: `{f}`\nUn archivo \n{link}")
        );
    }
    t.finish().await
}
#[tokio::test]
async fn test_expired_discord_url_is_refreshed_before_download() -> Result<()> {
    for url in [CDN.to_owned(), CDN.replace("image.png", "large.png")] {
        let t = Test::new().await?;
        t.tag("image", &format!("{{attach:{EXPIRED}}}"))?;
        t.rest.reply(
            REFRESH,
            Ok(json!({"refreshed_urls":[{"original":EXPIRED,"refreshed":url}]})),
        );
        let out = t.event(MESSAGE, message(",t image")).await;
        assert_eq!(out[0].body["attachment_urls"], json!([EXPIRED]));
        assert_eq!(t.mock.calls.lock()[0].0, url);
        if url == CDN {
            assert_eq!(&*out[1].files[0].data, b"image")
        } else {
            assert!(text(&out[1]).ends_with(&url))
        }
        t.finish().await?;
    }
    Ok(())
}
#[tokio::test]
async fn test_the_next_random_tag_is_ready_before_it_is_asked_for() -> Result<()> {
    let t = Test::new().await?;
    for name in ["uno", "dos"] {
        t.tag(
            name,
            &format!("{{attach:{}}}", CDN.replace("/2/", &format!("/{name}/"))),
        )?;
    }
    t.cmd(",t rs").await;
    assert_eq!(t.mock.calls.lock().len(), 2);
    let second = t.cmd(",t random").await;
    assert_eq!(second.files[0].filename, "image.png");
    assert_eq!(t.mock.calls.lock().len(), 2);
    t.finish().await
}
#[tokio::test]
async fn test_all_tag_urls_are_refreshed_in_batches_and_reused() -> Result<()> {
    // Activar el ciclo de producción sobre el Store en memoria, sin abrir la ruta de Config.
    let app = App::with_store(Config::default(), tagbot_core::Store::memory()?)?;
    let mut urls = vec![];
    for i in 0..60 {
        let url = EXPIRED.replace("/2/", &format!("/{i}/"));
        let fresh = url.replace("ex=1", "ex=ffffffff");
        app.store.create(
            200,
            &format!("t{i}"),
            &format!("{{attach:{url}}} y {url}"),
            42,
            None,
            false,
        )?;
        urls.push(json!({"original":url,"refreshed":fresh}));
    }
    let mut b = app.builder();
    let mock = Arc::new(Mock::default());
    b.state::<Arc<dyn TagHttp>>(mock.clone());
    tagbot_tags::install(&mut b, &app)?;
    let (bot, rest) = b.test()?;
    for chunk in urls.chunks(50) {
        rest.reply(REFRESH, Ok(json!({"refreshed_urls":chunk})));
    }
    for _ in 0..2 {
        bot.dispatch("READY", json!({"user":user(999,"TagBot")}))
            .await;
    }
    let last = discord_media_key(urls[59]["original"].as_str().unwrap()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while app.media_cache.refreshed(&last).is_none() {
            tokio::time::sleep(Duration::from_millis(10)).await
        }
    })
    .await?;
    let calls = rest.take();
    assert_eq!(
        calls
            .iter()
            .map(|c| c.body["attachment_urls"].as_array().unwrap().len())
            .collect::<Vec<_>>(),
        [50, 10]
    );
    bot.dispatch(MESSAGE, message(",t t7")).await;
    assert_eq!(rest.take().len(), 1);
    assert_eq!(mock.calls.lock()[0].0, urls[7]["refreshed"]);
    app.store.create(
        200,
        "nuevo",
        &format!("{{attach:{EXPIRED}}}").replace("/2/", "/extra/"),
        42,
        None,
        false,
    )?;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(43201)).await;
    tokio::time::resume();
    tokio::time::timeout(Duration::from_secs(3), async {
        while rest.calls().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await
        }
    })
    .await?;
    let later = rest.take();
    assert_eq!(later.len(), 1);
    assert_eq!(
        later[0].body["attachment_urls"],
        json!([EXPIRED.replace("/2/", "/extra/")])
    );
    bot.shutdown().await;
    Ok(())
}
#[tokio::test]
async fn multiple_attachments_are_deduplicated_and_cached() -> Result<()> {
    let t = Test::new().await?;
    let other = CDN.replace("image.png", "other.png");
    t.tag(
        "f",
        &format!("{{attach:{CDN}}}{{attachspoiler:{other}}}{{attach:{CDN}}}"),
    )?;
    let out = t.cmd(",t f").await;
    assert_eq!(out.files.len(), 3);
    assert_eq!(out.files[1].filename, "SPOILER_other.png");
    assert_eq!(t.mock.calls.lock().len(), 2);
    t.finish().await
}

struct FakeImages;
impl tagbot_app::ports::Images for FakeImages {
    fn tag_function<'a>(
        &'a self,
        ctx: &'a Context,
        engine: &'a mut tagbot_engine::Engine<'_>,
        name: &'a str,
        prompt: &'a str,
        urls: Vec<String>,
    ) -> BoxFuture<'a, tagbot_core::Result<String>> {
        Box::pin(async move {
            assert_eq!(ctx.user_id(), 42);
            assert_eq!(name, "imagineurl");
            assert_eq!(prompt, "gato|luna");
            assert!(urls.is_empty());
            let key = format!("{}1", tagbot_engine::GENERATED_PREFIX);
            engine.generated.insert(key.clone(), b"png".to_vec());
            Ok(key)
        })
    }
    fn chat_image<'a>(
        &'a self,
        _: &'a Context,
        _: &'a str,
        _: Vec<tagbot_imaging::SourceImage>,
    ) -> BoxFuture<'a, tagbot_core::Result<tagbot_imaging::GeneratedImage>> {
        unreachable!()
    }
}
#[tokio::test]
async fn nested_image_from_registered_provider() -> Result<()> {
    let state = App::memory(Config::default())?;
    state.store.create(
        200,
        "gato",
        "{attach:{imagineurl:gato|luna}}",
        42,
        None,
        false,
    )?;
    let mut b = state.builder();
    tagbot_tags::install(&mut b, &state)?;
    b.state::<Arc<dyn tagbot_app::ports::Images>>(Arc::new(FakeImages));
    b.state::<Arc<dyn TagHttp>>(Arc::new(Mock::default()));
    let (bot, rest) = b.test()?;
    bot.dispatch(MESSAGE, message(",t gato")).await;
    let out = rest.take();
    assert_eq!(&*out[0].files[0].data, b"png");
    bot.shutdown().await;
    Ok(())
}
#[tokio::test]
async fn test_two_shows_at_once_share_one_download() -> Result<()> {
    let t = Test::new().await?;
    t.tag("x", &format!("{{attach:{CDN}}}"))?;
    t.tag(
        "y",
        &format!("{{attach:{}}}", CDN.replace("hm=new", "hm=otro")),
    )?;
    for cmd in [",t x", ",t y"] {
        t.bot.submit(MESSAGE, message(cmd));
    }
    t.bot.idle().await;
    assert_eq!(t.rest.take().len(), 2);
    assert_eq!(t.mock.calls.lock().len(), 1);
    t.finish().await
}
