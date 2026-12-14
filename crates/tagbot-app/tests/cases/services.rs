//! Casos de test_adaptation.py, test_images.py, test_bot.py y test_media_cache.py.
use futures::future::BoxFuture;
use parking_lot::Mutex;
use std::{sync::Arc, time::Duration};
use tagbot_app::{
    ports::Images,
    services::{Rendered, TagHttp, find_user, readable_channel},
    *,
};
use tagbot_core::{Result, TagError, errors::Kind, import_tags};
use tagbot_discord::{Context, Value, json, testkit::*};
use tagbot_engine::{Engine, GENERATED_PREFIX};
use tagbot_imaging::{GeneratedImage, SourceImage};
use tagbot_net::{Download, FetchOptions};
const EXPIRED: &str = "https://cdn.discordapp.com/attachments/1/2/gato.png?ex=1&is=2&hm=abc";
const FRESH: &str = "https://cdn.discordapp.com/attachments/1/2/gato.png?ex=ffffffff&is=1&hm=nuevo";
const REFRESH: &str = "attachments/refresh-urls";
#[derive(Default)]
struct Fake(Mutex<Vec<String>>);
impl TagHttp for Fake {
    fn fetch<'a>(&'a self, url: &'a str, o: FetchOptions) -> BoxFuture<'a, Result<Download>> {
        Box::pin(async move {
            self.0.lock().push(url.into());
            tokio::task::yield_now().await;
            if url.ends_with("bad") {
                return Err(TagError {
                    status: Some(403),
                    ..TagError::new("privado")
                });
            }
            if url.ends_with("flaky") {
                return Err(TagError {
                    status: Some(503),
                    ..TagError::new("fallo")
                });
            }
            if url.ends_with("large") || o.limit < 5 {
                return Err(TagError::download_too_large(url));
            }
            if url.ends_with("json") {
                let data = if o.method == "POST" {
                    assert!(!o.raise_for_status);
                    assert_eq!(o.query, [("q".into(), "a|b".into())]);
                    assert_eq!(o.headers["x-fixture"], "sí".as_bytes());
                    json!({"posted":o.data_json,"query":{"q":o.query[0].1}})
                } else {
                    json!({"nested":{"text":"a|b"}})
                };
                return Ok(Download::new(
                    data.to_string(),
                    url,
                    200,
                    "application/json",
                ));
            }
            if url.ends_with("missing") {
                return Ok(Download::new("ausente", url, 404, "text/plain"));
            }
            if url.ends_with("html") {
                return Ok(Download::new(
                    "<p>Hola &amp; mundo</p><p>Otro</p>",
                    url,
                    200,
                    "text/html",
                ));
            }
            if url.contains("translate.googleapis.com") {
                assert!(o.query.contains(&("tl".into(), "fr".into())));
                return Ok(Download::new(
                    r#"[[["Bien"],["venue"]]]"#,
                    url,
                    200,
                    "application/json",
                ));
            }
            let mut r = Download::new("image", url, 200, "image/png");
            r.headers.insert(
                "content-disposition",
                "attachment; filename=\"a;b.png\"".parse().unwrap(),
            );
            Ok(r)
        })
    }
}
async fn fixture() -> anyhow::Result<(Context, Recorder, Arc<Fake>)> {
    let state = App::memory(Config::default())?;
    let (bot, r) = state.builder().test()?;
    bot.dispatch("READY", json!({"user":user(999,"TagBot")}))
        .await;
    let mut g = guild(200);
    g["roles"][0]["permissions"] = json!("68608");
    bot.dispatch("GUILD_CREATE", g).await;
    Ok((
        bot.context("MESSAGE_CREATE", message(",t hola")),
        r,
        Arc::default(),
    ))
}
async fn run(ctx: &Context, fake: &Arc<Fake>, source: &str, context: Value) -> Result<Rendered> {
    render_async(
        TagServices::new(ctx).unwrap().with_http(fake.clone()),
        context,
        String::new(),
        source.into(),
    )
    .await
}
#[tokio::test]
async fn test_import_real_http_download_and_file_presentation() -> anyhow::Result<()> {
    let (ctx, _, http) = fixture().await?;
    for name in [
        "attach",
        "attachment",
        "file",
        "attachspoiler",
        "attachmentspoiler",
        "filespoiler",
    ] {
        let source = format!("{{{name}:https://e.es/redirect|picture.png|Description}}");
        let store = &app(&ctx)?.store;
        import_tags(
            store,
            json!({"tags":[{"name":name,"content":source}]})
                .to_string()
                .as_bytes(),
            200,
            42,
            false,
        )?;
        let tag = store.get(200, name)?;
        let result = run(&ctx, &http, &tag.content, json!({})).await?;
        let out = message_options(&result.result, tag.imported, None, None)?;
        assert_eq!(out.body["content"], "-# old");
        let file = &out.files[0];
        assert_eq!(&*file.data, b"image");
        assert_eq!(file.description.as_deref(), Some("Description"));
        assert_eq!(
            file.filename,
            if name.ends_with("spoiler") {
                "SPOILER_picture.png"
            } else {
                "picture.png"
            }
        );
    }
    let files = run(&ctx, &http, "{attach:https://e.es/a}", json!({}))
        .await?
        .result
        .files;
    assert_eq!(files[0].filename, "a;b.png");
    ctx.bot.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn test_request_matches_notsobot_data_contract_and_preserves_pipes() -> anyhow::Result<()> {
    let (ctx, _, http) = fixture().await?;
    for (options, expected, bytes, status) in [
        (
            json!({"method":"POST","url":"https://e.es/json","headers":{"x-fixture":"sí"},"json":{"x":"a|b"},"query":{"q":"a|b"}}),
            json!({"posted":{"x":"a|b"},"query":{"q":"a|b"}}),
            false,
            200,
        ),
        (
            json!({"url":"https://e.es/missing"}),
            json!("ausente"),
            false,
            404,
        ),
        (
            json!({"url":"https://e.es/file"}),
            json!("aW1hZ2U="),
            true,
            200,
        ),
    ] {
        let rendered = run(&ctx, &http, &format!("{{request:{options}}}"), json!({})).await?;
        let value: Value = serde_json::from_str(&rendered.result.text)?;
        assert_eq!(value["data"], expected);
        assert_eq!(value["data_is_bytes"], bytes);
        assert_eq!(value["status"], status);
        assert_eq!(value["url"], options["url"]);
        assert!(value["headers"].is_object() && value["cookies"].is_object());
    }
    for bad in [
        json!({"method":"TRACE","url":"x"}),
        json!({"headers":{"x":1},"url":"x"}),
        json!({"query":null,"url":"x"}),
    ] {
        assert!(
            run(&ctx, &http, &format!("{{request:{bad}}}"), json!({}))
                .await
                .unwrap_err()
                .message
                .contains("Usa {request")
        );
    }
    ctx.bot.shutdown().await;
    Ok(())
}
#[tokio::test]
async fn test_text_from_html_and_nested_request() -> anyhow::Result<()> {
    let (ctx, _, http) = fixture().await?;
    for (source, value) in [
        ("{textfromhtml:https://e.es/html}", "Hola & mundo\nOtro"),
        ("{traversejson:nested.text|{text:https://e.es/json}}", "a|b"),
        ("{translate:Hola|francés}", "Bienvenue"),
    ] {
        assert_eq!(
            run(&ctx, &http, source, json!({})).await?.result.text,
            value
        );
    }
    ctx.bot.shutdown().await;
    Ok(())
}
#[tokio::test]
async fn test_oversize_attachment_is_linked_without_losing_tag_text() -> anyhow::Result<()> {
    let (ctx, _, http) = fixture().await?;
    for (name, link) in [
        ("attach", "https://e.es/large"),
        ("attachspoiler", "||<https://e.es/large>||"),
    ] {
        let r = run(
            &ctx,
            &http,
            &format!("Un archivo {{{name}:https://e.es/large}}"),
            json!({"max_file_size":4}),
        )
        .await?;
        let out = message_options(&r.result, false, Some("Mi tag"), None)?;
        assert_eq!(
            out.body["content"],
            format!("Mostrando tag: `Mi tag`\nUn archivo \n{link}")
        );
        assert!(out.files.is_empty());
    }
    ctx.bot.shutdown().await;
    Ok(())
}
#[tokio::test]
async fn test_expired_discord_url_is_refreshed_before_download() -> anyhow::Result<()> {
    for limit in [4, 5] {
        let (ctx, r, http) = fixture().await?;
        r.reply(
            REFRESH,
            Ok(json!({"refreshed_urls":[{"original":EXPIRED,"refreshed":FRESH}]})),
        );
        let out = run(
            &ctx,
            &http,
            &format!("{{attach:{EXPIRED}}}"),
            json!({"max_file_size":limit}),
        )
        .await?
        .result;
        if limit == 4 {
            assert_eq!(out.file_links, [(FRESH.into(), false)])
        } else {
            assert_eq!(out.files[0].data, b"image")
        }
        assert_eq!(r.take()[0].body, json!({"attachment_urls":[EXPIRED]}));
        assert_eq!(*http.0.lock(), [FRESH]);
        ctx.bot.shutdown().await;
    }
    Ok(())
}
#[tokio::test]
async fn test_failed_cached_signature_is_renewed_once() -> anyhow::Result<()> {
    let (ctx, r, http) = fixture().await?;
    let key = tagbot_net::discord_media_key(EXPIRED).unwrap();
    let stale = FRESH.replace("nuevo", "bad");
    app(&ctx)?.media_cache.remember_url(&key, &stale);
    r.reply(
        REFRESH,
        Ok(json!({"refreshed_urls":[{"original":EXPIRED,"refreshed":FRESH}]})),
    );
    let out = run(&ctx, &http, &format!("{{attach:{EXPIRED}}}"), json!({})).await?;
    assert_eq!(out.result.files[0].data, b"image");
    assert_eq!(*http.0.lock(), [stale, FRESH.to_owned()]);
    assert_eq!(r.take().len(), 1);
    ctx.bot.shutdown().await;
    Ok(())
}
#[tokio::test]
async fn test_two_shows_at_once_share_one_download() -> anyhow::Result<()> {
    let (ctx, _, http) = fixture().await?;
    let a = TagServices::new(&ctx)?.with_http(http.clone());
    let b = TagServices::new(&ctx)?.with_http(http.clone());
    let (mut e1, mut e2) = (Engine::default(), Engine::default());
    let (x, y) = tokio::join!(
        a.download(FRESH, &mut e1, 10),
        b.download(FRESH, &mut e2, 10)
    );
    assert!(Arc::ptr_eq(&x?, &y?));
    assert_eq!(e1.network_requests + e2.network_requests, 1);
    assert_eq!(e1.network_bytes + e2.network_bytes, 10);
    a.download(FRESH, &mut e1, 10).await?;
    assert_eq!(e1.network_bytes, 5);
    b.download(EXPIRED, &mut e2, 10).await?;
    assert_eq!(e2.network_bytes, 10);
    assert_eq!(http.0.lock().len(), 1);
    for s in [&a, &b] {
        s.download("https://e.es/a", &mut e1, 10).await?;
    }
    assert_eq!(http.0.lock().len(), 3);
    e1.network_bytes = 50 * 1024 * 1024;
    assert!(
        a.download("https://e.es/b", &mut e1, 10)
            .await
            .unwrap_err()
            .message
            .contains("50 MiB")
    );
    e1.network_requests = 15;
    assert!(
        a.download("https://e.es/b", &mut e1, 10)
            .await
            .unwrap_err()
            .message
            .contains("15 solicitudes")
    );
    ctx.bot.shutdown().await;
    Ok(())
}
#[tokio::test]
async fn test_image_looks_at_the_replied_message_before_the_history() -> anyhow::Result<()> {
    let (ctx, r, http) = fixture().await?;
    let mut m = message("");
    m["message_reference"] = json!({"message_id":"77"});
    let ctx = ctx.bot.context("MESSAGE_CREATE", m);
    r.reply(
        "channels/300/messages/77",
        Ok(json!({"attachments":[{"filename":"a.jpg","url":"foto"}]})),
    );
    assert_eq!(
        run(&ctx, &http, "{image}", json!({})).await?.result.text,
        "foto"
    );
    assert_eq!(r.take().len(), 1);
    r.reply(
        "channels/300/messages?limit=25",
        Ok(json!([{"embeds":[{"video":{"url":"clip"}}]}])),
    );
    assert_eq!(
        run(&ctx, &http, "{video}", json!({})).await?.result.text,
        "clip"
    );
    let mut denied = guild(200);
    denied["roles"][0]["permissions"] = json!("1024");
    ctx.bot.dispatch("GUILD_CREATE", denied).await;
    assert!(readable_channel(&ctx, "#general", false).is_ok());
    assert!(readable_channel(&ctx, "", true).is_err());
    ctx.bot.shutdown().await;
    Ok(())
}
#[tokio::test]
async fn messages_members_channels_and_avatars() -> anyhow::Result<()> {
    let (ctx, r, http) = fixture().await?;
    let data = message_json(&ctx.message());
    assert_eq!(data["author"], json!({"id":"42","username":"Ana"}));
    assert_eq!(data["channelId"], "300");
    r.members(200, vec![member(user(55, "Mateo"))]);
    assert_eq!(find_user(&ctx, "Mateo").await?["id"], "55");
    r.reply("users/77", Ok(user(77, "Leo")));
    assert_eq!(
        run(&ctx, &http, "{username:77} {channel:<#300>}", json!({}))
            .await?
            .result
            .text,
        "Leo general"
    );
    r.reply("channels/300/messages/12", Ok(message("contenido")));
    assert_eq!(
        run(&ctx, &http, "{messagecontent:12}", json!({}))
            .await?
            .result
            .text,
        "contenido"
    );
    let mut u = user(88, "Mía");
    u["avatar"] = json!("a_hash");
    assert!(avatar_url(&u, &Value::Null, None).ends_with("/a_hash.png?size=1024"));
    let m = json!({"attachments":[{"filename":"a.JPG","url":"original"},{"content_type":"image/gif","url":"ignore"}],"embeds":[{"image":{"url":"original"},"thumbnail":{"url":"thumb"}}],"content":"ver https://e.es/a.webp?b=2"});
    assert_eq!(
        message_image_urls(&m),
        ["original", "thumb", "https://e.es/a.webp?b=2"]
    );
    assert!(
        util::MENTION.is_match("<@!42>")
            && util::CUSTOM_EMOJI.is_match("<a:gato:1>")
            && util::UNICODE_EMOJI.is_match("👩🏽‍💻")
    );
    assert!(util::twemoji_url("❤️").ends_with("2764.png"));
    assert!(find_person(&ctx, "", "aiban").await?.is_none());
    assert!(
        r.take().last().unwrap().data()["embeds"][0]["description"]
            .as_str()
            .unwrap()
            .contains(",aiban @persona")
    );
    ctx.bot.shutdown().await;
    Ok(())
}
#[tokio::test]
async fn nested_alias_nsfw_storage_and_web_read_only() -> anyhow::Result<()> {
    let (ctx, _, http) = fixture().await?;
    let state = app(&ctx)?;
    let t = state.store.create(200, "inner", "hola", 42, None, false)?;
    state
        .store
        .create(200, "otro", "", 42, Some(&t.id), false)?;
    let context = json!({"storage_tag_id":t.id});
    let out = run(
        &ctx,
        &http,
        "{setglobal:k|valor}{getglobal:k}/{tag:otro}",
        context.clone(),
    )
    .await?;
    assert_eq!(out.result.text, "valor/hola");
    assert_eq!(out.used.len(), 2);
    let web = |offline| {
        TagServices::web(state.clone(), ctx.bot.rest().clone(), 200, offline)
            .with_http(http.clone())
    };
    let out = render_async(
        web(true),
        context.clone(),
        String::new(),
        "{setglobal:k|otro}{getglobal:k}{attachspoiler:https://e.es/x|a}{text:https://e.es/html}"
            .into(),
    )
    .await?;
    assert_eq!(out.result.text, "valor");
    assert!(out.deferred && http.0.lock().is_empty());
    assert_eq!(
        out.attached,
        [json!({"url":"https://e.es/x","name":"a","spoiler":true})]
    );
    let e = render_async(
        web(false),
        context.clone(),
        String::new(),
        "{text:https://e.es/flaky}".into(),
    )
    .await
    .unwrap_err();
    assert_eq!(e.kind, Kind::Transient);
    state.store.set_nsfw(200, "inner", true, 42, false)?;
    assert!(
        run(&ctx, &http, "{tag:otro}", context.clone())
            .await
            .unwrap_err()
            .message
            .contains("NSFW")
    );
    for source in ["{tag:otro}", "{imagine:gato}", "{request:{}}"] {
        assert_eq!(
            render_async(web(false), context.clone(), String::new(), source.into())
                .await
                .unwrap_err()
                .kind,
            Kind::DiscordOnly
        );
    }
    ctx.bot.shutdown().await;
    Ok(())
}
struct ImageFake;
impl Images for ImageFake {
    fn tag_function<'a>(
        &'a self,
        _: &'a Context,
        e: &'a mut Engine<'_>,
        name: &'a str,
        prompt: &'a str,
        urls: Vec<String>,
    ) -> BoxFuture<'a, Result<String>> {
        Box::pin(async move {
            assert_eq!(e.image_ops, 0);
            e.image_ops += 1;
            if name == "imagineurl" {
                assert_eq!(prompt, "gato|luna");
                let key = format!("{GENERATED_PREFIX}1");
                e.generated.insert(key.clone(), b"png".to_vec());
                Ok(key)
            } else {
                assert_eq!(urls, ["foto"]);
                Ok(name.into())
            }
        })
    }
    fn chat_image<'a>(
        &'a self,
        _: &'a Context,
        _: &'a str,
        _: Vec<SourceImage>,
    ) -> BoxFuture<'a, Result<GeneratedImage>> {
        Box::pin(async { Err(TagError::image("sin conexión")) })
    }
}
#[tokio::test]
async fn test_imagine_and_the_url_variants_chain_inside_one_tag() -> anyhow::Result<()> {
    let mut b = App::memory(Config::default())?.builder();
    b.state::<Arc<dyn Images>>(Arc::new(ImageFake));
    let (bot, _) = b.test()?;
    let ctx = bot.context("MESSAGE_CREATE", message(""));
    let http = Arc::default();
    let out = run(&ctx, &http, "{attach:{imagineurl:gato|luna}}", json!({})).await?;
    assert_eq!(out.result.files[0].data, b"png");
    for name in ["edit", "ocr", "identify", "interrogate"] {
        let out = run(
            &ctx,
            &http,
            &format!("{{{name}}}"),
            json!({"media":[{"url":"foto","type":"image/png"}]}),
        )
        .await?;
        assert_eq!(out.result.text, name);
    }
    assert!(http.0.lock().is_empty());
    bot.shutdown().await;
    Ok(())
}
#[tokio::test]
async fn test_early_typing_does_not_hold_up_the_work() -> anyhow::Result<()> {
    let (ctx, r, _) = fixture().await?;
    EarlyTyping::run(&ctx, async {
        assert!(r.calls().is_empty());
        Ok(())
    })
    .await?;
    assert_eq!(r.take()[0].path, "channels/300/typing");
    let slash_ctx = ctx.bot.context("INTERACTION_CREATE", slash("ask", vec![]));
    EarlyTyping::run(&slash_ctx, async {
        assert_eq!(r.take()[0].body["type"], 5);
        Ok(())
    })
    .await?;
    ctx.bot.shutdown().await;
    Ok(())
}
#[derive(Default)]
struct Blocked(tokio::sync::Notify, tokio::sync::Notify);
impl TagHttp for Blocked {
    fn fetch<'a>(&'a self, _: &'a str, _: FetchOptions) -> BoxFuture<'a, Result<Download>> {
        Box::pin(async move {
            struct Wake<'a>(&'a tokio::sync::Notify);
            impl Drop for Wake<'_> {
                fn drop(&mut self) {
                    self.0.notify_one()
                }
            }
            let _wake = Wake(&self.1);
            self.0.notify_one();
            std::future::pending().await
        })
    }
}
#[tokio::test]
async fn cancellation_drops_inflight_request() -> anyhow::Result<()> {
    let (ctx, _, _) = fixture().await?;
    let blocked = Arc::new(Blocked::default());
    let svc = TagServices::new(&ctx)?.with_http(blocked.clone());
    let task = tokio::spawn(render_async(
        svc,
        json!({}),
        String::new(),
        "{text:https://e.es/slow}".into(),
    ));
    tokio::time::timeout(Duration::from_secs(3), blocked.0.notified()).await?;
    task.abort();
    tokio::time::timeout(Duration::from_secs(3), blocked.1.notified()).await?;
    ctx.bot.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn test_prefix_dispatch_executes_imported_attach() -> anyhow::Result<()> {
    use tagbot_discord::{Command, Error};
    let state = App::memory(Config::default())?;
    let fake = Arc::new(Fake::default());
    state.import_tags(
        br#"{"Mi imagen":"{attach:https://e.es/image|original.png}"}"#,
        200,
        42,
        false,
    )?;
    let mut b = state.builder();
    b.state::<Arc<dyn TagHttp>>(fake.clone());
    b.command(Command::port("tag", |_| async { Ok(()) })?);
    b.command(Command::port("tag show", |ctx| async move {
        let name = ctx.args["name"].as_str().ok_or(Error::Input)?;
        ctx.remember_tag(name);
        let tag = app(&ctx)?
            .store
            .get(ctx.guild_id().ok_or(Error::GuildOnly)?, name)?;
        ctx.remember_tag(&tag.name);
        let output = render_async(
            TagServices::new(&ctx)?,
            json!({}),
            String::new(),
            tag.content,
        )
        .await?;
        ctx.reply(message_options(
            &output.result,
            tag.imported,
            Some(&tag.name),
            None,
        )?)
        .await?;
        Ok(())
    })?);
    let (bot, r) = b.test()?;
    bot.dispatch("MESSAGE_CREATE", message(",t show \"mi IMAGEN\""))
        .await;
    let calls = r.take();
    assert_eq!(
        calls[0].data()["content"],
        "Mostrando tag: `Mi imagen`\n-# old"
    );
    assert_eq!(calls[0].data()["message_reference"]["message_id"], "100");
    assert_eq!(calls[0].files[0].filename, "original.png");
    bot.dispatch("INTERACTION_CREATE",slash("tag",vec![json!({"type":1,"name":"show","options":[{"name":"name","value":"Mi imagen","type":3}]})])).await;
    let calls = r.take();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].body["type"], 5);
    assert!(calls[0].files.is_empty());
    assert!(calls[1].path.starts_with("webhooks/"));
    assert!(calls[1].data()["message_reference"].is_null());
    assert_eq!(calls[1].files[0].filename, "original.png");
    assert_eq!(fake.0.lock().len(), 2);
    state.put_lock(200, 42, 1, None, "uwu", false)?;
    let error = state
        .import_tags(br#"{"otro":"texto"}"#, 200, 42, false)
        .unwrap_err();
    assert_eq!(error.to_string(), LOCKED);
    bot.shutdown().await;
    Ok(())
}
