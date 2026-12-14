//! Pruebas de integración del transporte y de los eventos de tagbot/bot.py.
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tagbot_discord::{testkit::*, ui::View, *};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};

#[tokio::test]
async fn twilight_transmits_files_and_hides_tokens() -> Result {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = socket.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let mut requests = vec![];
        for response in [
            r#"{"id":"101"}"#,
            r#"{"resource":{"message":{"id":"102"}}}"#,
            r#"{"code":50013,"message":"Missing Permissions"}"#,
        ] {
            let (mut stream, _) = socket.accept().await.unwrap();
            let mut bytes = vec![];
            loop {
                let mut chunk = [0; 1024];
                let n = stream.read(&mut chunk).await.unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&chunk[..n]);
                if let Some(start) = bytes.windows(4).position(|s| s == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&bytes[..start]).to_lowercase();
                    let len = headers
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: "))
                        .unwrap_or("0")
                        .parse::<usize>()
                        .unwrap();
                    if bytes.len() >= start + 4 + len {
                        break;
                    }
                }
            }
            requests.push(String::from_utf8(bytes).unwrap());
            let status = if response.contains("50013") {
                "403 Forbidden"
            } else {
                "200 OK"
            };
            stream.write_all(format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{response}",response.len()).as_bytes()).await.unwrap();
        }
        requests
    });
    let client = twilight_http::Client::builder()
        .token("local".into())
        .proxy(address.to_string(), true)
        .build();
    let bot = Builder::default().build(Rest::with_client(client))?;
    let ctx = bot.context("MESSAGE_CREATE", message(",file"));
    let msg = ctx
        .reply(Out::from("texto").file(File::new("prueba.txt", b"datos".to_vec()).spoiler()))
        .await?;
    assert_eq!(msg["id"], "101");
    let ctx = bot.context("INTERACTION_CREATE", slash("x", vec![]));
    assert_eq!(ctx.send(Out::from("hola").ephemeral()).await?["id"], "102");
    assert!(matches!(
        ctx.send("otro").await,
        Err(Error::Http(403, 50013))
    ));
    let v = timeout(Duration::from_secs(2), server)
        .await
        .unwrap()
        .unwrap();
    assert!(v[0].starts_with("POST /api/v10/channels/300/messages "));
    assert!(v[0].to_lowercase().contains("authorization: bot local"));
    assert!(v[0].contains("name=\"files[0]\"; filename=\"SPOILER_prueba.txt\""));
    assert!(
        v[0].contains("name=\"payload_json\"")
            && v[0].contains("datos")
            && v[0].contains("\"parse\":[]")
    );
    assert!(v[1].starts_with("POST /api/v10/interactions/101/test/callback?with_response=true "));
    assert!(v[1].contains("\"flags\":64"));
    assert!(
        !v[1..]
            .iter()
            .any(|s| s.to_lowercase().contains("authorization:"))
    );
    Ok(())
}
#[tokio::test]
async fn test_autocomplete_dispatch_uses_registered_cog_callback() -> Result {
    let mut b = Builder::default();
    b.command(
        Command::port("tag show", |_| async { panic!("no ejecutar") })?.autocomplete(
            |c| async move {
                let input = c.focused().ok_or(Error::Input)?;
                c.choices(vec![json!({"name":"Ana","value":input["value"]}); 30])
                    .await
            },
        ),
    );
    let (bot, r) = b.test()?;
    let mut i = slash(
        "tag",
        vec![
            json!({"name":"show","type":1,"options":[{"name":"name","value":"an","focused":true,"type":3}]}),
        ],
    );
    i["type"] = json!(4);
    bot.dispatch("INTERACTION_CREATE", i).await;
    let v = r.take();
    assert_eq!(v[0].body["type"], 8);
    assert_eq!(v[0].data()["choices"].as_array().unwrap().len(), 25);
    assert_eq!(v[0].data()["choices"][0]["value"], "an");
    Ok(())
}
#[tokio::test]
async fn menu_target() -> Result {
    let mut b = Builder::default();
    b.command(Command::port("Guardar como tag", |ctx| async move {
        ctx.send(ctx.args["target"]["content"].as_str().ok_or(Error::Input)?)
            .await?;
        Ok(())
    })?);
    let (bot, r) = b.test()?;
    let data = json!({"type":3,"name":"Guardar como tag","target_id":"100","resolved":{"messages":{"100":message("hola")}}});
    bot.dispatch("INTERACTION_CREATE", interaction(2, data))
        .await;
    assert_eq!(r.take()[0].data()["content"], "hola");
    assert!(bot.match_prefix(",Guardar como tag").is_none());
    Ok(())
}
#[tokio::test]
async fn no_commands_on_edits_bots_or_invalid_prefixes() -> Result {
    let mut b = Builder::default();
    b.command(Command::port("tag", |ctx| async move {
        ctx.send("OK").await?;
        Ok(())
    })?);
    let seen = Arc::new(AtomicUsize::default());
    b.state(seen.clone());
    b.listen("MESSAGE_UPDATE", |ctx| async move {
        assert!(ctx.raw["message_snapshots"][0]["future_field"] == 42);
        ctx.bot
            .state::<Arc<AtomicUsize>>()?
            .fetch_add(1, Ordering::Relaxed);
        Ok(())
    });
    let (bot, r) = b.test()?;
    for s in [",Tag", ", tag", " ,t", "<@999> t", ",tt", ",desconocido"] {
        bot.submit("MESSAGE_CREATE", message(s))
    }
    let mut m = message(",t");
    m["author"]["bot"] = json!(true);
    bot.submit("MESSAGE_CREATE", m);
    let wait = bot.wait_for("MESSAGE_UPDATE", Duration::from_secs(1), |m| {
        m["id"] == "100"
    });
    bot.dispatch(
        "MESSAGE_UPDATE",
        json!({"id":"100","content":",t","message_snapshots":[{"future_field":42}]}),
    )
    .await;
    assert_eq!(wait.await?["content"], ",t");
    assert_eq!(seen.load(Ordering::Relaxed), 1);
    assert!(r.take().is_empty());
    Ok(())
}
#[tokio::test]
async fn cached_permissions_threads_and_uploads() -> Result {
    let (bot, r) = Builder::default().test()?;
    bot.submit("READY", json!({"user":user(999,"TagBot")}));
    bot.submit("GUILD_CREATE", guild(200));
    assert!(
        bot.bot_permissions(200, 300)
            .contains(Permissions::SEND_MESSAGES)
    );
    let mut ch = channel(300, "privado");
    ch["guild_id"] = json!("200");
    ch["permission_overwrites"] = json!([{"type":1,"id":"999","deny":"2048","allow":"0"}]);
    bot.submit("CHANNEL_UPDATE", ch);
    bot.submit(
        "THREAD_CREATE",
        json!({"id":"401","guild_id":"200","parent_id":"300","type":11}),
    );
    assert!(
        !bot.bot_permissions(200, 401)
            .contains(Permissions::SEND_MESSAGES)
    );
    assert!(bot.find_member(200, 999).await?.is_some());
    assert!(r.take().is_empty());
    assert!(bot.find_member(200, 1000).await?.is_none());
    assert_eq!(r.take()[0].path, "guilds/200/members/1000");
    for (tier, size) in [(0, 10), (1, 10), (2, 50), (3, 100)] {
        assert_eq!(
            messages::upload_limit(&json!({"premium_tier":tier})),
            size << 20
        )
    }
    Ok(())
}
#[tokio::test]
async fn failed_click_runs_on_error_after_defer() -> Result {
    let (bot, r) = Builder::default().test()?;
    r.reply(
        "webhooks/999/test/messages/@original",
        Err(Error::Http(403, 50013)),
    );
    bot.attach(
        11,
        View::new(Duration::from_secs(30))
            .item("x", |c| async move {
                c.defer(false).await?;
                c.update("x").await?;
                Ok(())
            })
            .on_error(|ctx, e| async move {
                assert!(e.forbidden());
                ctx.send_ephemeral(messages::failure("Error", None)).await;
                Ok(())
            }),
    );
    bot.dispatch("INTERACTION_CREATE", click(11, "x")).await;
    let calls = r.take();
    assert_eq!(calls[0].body["type"], 6);
    assert_eq!(calls[1].method, Method::Patch);
    assert!(calls[2].ephemeral());
    bot.shutdown().await;
    Ok(())
}
#[tokio::test(start_paused = true)]
async fn dynamic_cooldown_checks_and_aliases() -> Result {
    let mut b = Builder::default();
    b.command(
        Command::port("imagine", |ctx| async move {
            ctx.send("OK").await?;
            Ok(())
        })?
        .check(|ctx| async move {
            if ctx.user_id() == 42 {
                Ok(())
            } else {
                Err(TagError::new("No.").into())
            }
        })
        .dynamic_cooldown(|_| Some((1, 5.0))),
    );
    let (bot, r) = b.test()?;
    let mut bad = message(",imagine");
    bad["author"] = user(43, "Luz");
    bot.dispatch("MESSAGE_CREATE", bad).await;
    assert_eq!(r.take()[0].data()["embeds"][0]["description"], "No.");
    bot.dispatch("MESSAGE_CREATE", message(",imagine")).await;
    bot.dispatch("MESSAGE_CREATE", message(",imagine")).await;
    assert_eq!(
        r.take()[1].data()["embeds"][0]["description"],
        "Espera 5.0 segundos antes de repetir el comando."
    );
    tokio::time::advance(Duration::from_secs(6)).await;
    bot.dispatch("MESSAGE_CREATE", message(",imagine")).await;
    assert_eq!(r.take()[0].data()["content"], "OK");
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn cooldown_uses_discord_time() -> Result {
    let time = chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
        .unwrap()
        .to_utc();
    let first = messages::time_snowflake(time, false).unwrap();
    assert_eq!(messages::snowflake_time(first), time);
    let mut b = Builder::default();
    b.command(Command::port("guess", |ctx| async move {
        ctx.send("OK").await?;
        Ok(())
    })?);
    let (bot, r) = b.test()?;
    for elapsed in [0, 2500, 4001] {
        let mut m = message(",guess");
        m["id"] = json!((first + (elapsed << 22)).to_string());
        bot.dispatch("MESSAGE_CREATE", m).await;
    }
    let calls = r.take();
    assert_eq!(
        calls[1].data()["embeds"][0]["description"],
        "Espera 1.5 segundos antes de repetir el comando."
    );
    assert_eq!(calls[2].data()["content"], "OK");
    Ok(())
}

#[tokio::test]
async fn thread_parent_controls_nsfw_and_raw_updates_have_previous_name() -> Result {
    let mut b = Builder::default();
    b.listen_if(
        "THREAD_UPDATE",
        |d| d.get("name").is_some(),
        |ctx| async move {
            assert_eq!(ctx.before.as_ref().unwrap()["name"], "uno");
            ctx.channel_send(300, "cambió").await?;
            Ok(())
        },
    );
    let (bot, r) = b.test()?;
    let mut g = guild(200);
    g["channels"][0]["nsfw"] = json!(true);
    bot.submit("GUILD_CREATE", g);
    bot.submit(
        "THREAD_CREATE",
        json!({"id":"400","type":11,"name":"uno","guild_id":"200","parent_id":"300"}),
    );
    bot.dispatch(
        "THREAD_UPDATE",
        json!({"id":"400","name":"dos","guild_id":"200"}),
    )
    .await;
    assert!(bot.cache().guild(200).unwrap().is_nsfw(400));
    assert_eq!(r.take()[0].data()["content"], "cambió");
    Ok(())
}

#[tokio::test]
async fn one_initial_response_across_clones() -> Result {
    let (bot, r) = Builder::default().test()?;
    let c = bot.context("INTERACTION_CREATE", slash("about", vec![]));
    let other = c.clone();
    tokio::try_join!(c.send("a"), other.send("b"))?;
    let calls = r.take();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].body["type"], 4);
    assert_eq!(calls[1].path, "webhooks/999/test?wait=true");
    Ok(())
}

#[tokio::test]
async fn permissions_timeouts_threads_and_overwrite_order() -> Result {
    let (bot, _) = Builder::default().test()?;
    let mut data = guild(200);
    let read = Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY;
    let base = read
        | Permissions::MANAGE_GUILD
        | Permissions::ATTACH_FILES
        | Permissions::SEND_MESSAGES_IN_THREADS;
    data["roles"][0]["permissions"] = json!(base.bits().to_string());
    data["roles"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"55","permissions":"0"}));
    data["roles"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"56","permissions":"0"}));
    data["channels"][0]["permission_overwrites"] = json!([
        {"type":0,"id":"55","deny":"1024","allow":"0"},
        {"type":0,"id":"56","deny":"0","allow":"1024"},
        {"type":0,"id":"200","deny":"1024","allow":"0"},
        {"type":1,"id":"44","deny":"1024","allow":"0"}
    ]);
    bot.submit("GUILD_CREATE", data);
    bot.submit(
        "THREAD_CREATE",
        json!({"id":"4","guild_id":"200","type":11,"parent_id":"300"}),
    );
    let g = bot.cache().guild(200).unwrap();
    let mut m = json!({"roles":["55","56"]});
    assert!(
        g.permissions(43, &m, Some(4))
            .contains(Permissions::ATTACH_FILES)
    );
    assert!(
        !g.permissions(43, &m, Some(300))
            .contains(Permissions::ATTACH_FILES)
    );
    assert!(g.permissions(44, &m, Some(4)).is_empty());
    assert!(
        g.permissions(43, &json!({"roles":[]}), Some(300))
            .is_empty()
    );
    m["communication_disabled_until"] = json!("2099-01-01T00:00:00+00:00");
    assert_eq!(g.permissions(43, &m, None), read);
    assert_eq!(g.permissions(43, &m, Some(4)), read);
    assert_eq!(g.permissions(1, &m, None), Permissions::all());
    bot.submit(
        "GUILD_ROLE_UPDATE",
        json!({"guild_id":"200","role":{"id":"55","permissions":"8"}}),
    );
    assert_eq!(g.permissions(44, &m, Some(300)), Permissions::all());
    bot.submit(
        "GUILD_UPDATE",
        json!({"id":"200","roles":[{"id":"200","permissions":"1024"}]}),
    );
    assert_eq!(g.role_count(), 1);
    assert!(g.permissions(43, &m, None).is_empty());
    Ok(())
}

#[tokio::test]
async fn cache_prunes_threads_and_merges_partial_members() -> Result {
    let (bot, _) = Builder::default().test()?;
    bot.submit("GUILD_CREATE", guild(200));
    let g = bot.cache().guild(200).unwrap();
    bot.submit(
        "GUILD_MEMBER_UPDATE",
        json!({"guild_id":"200","user":{"id":"999"},"nick":"nuevo"}),
    );
    let m = g.member(999).unwrap();
    assert_eq!(m["user"]["username"], "TagBot");
    assert_eq!(m["roles"], json!([]));
    for i in [41, 42, 43] {
        bot.submit(
            "THREAD_CREATE",
            json!({"id":i,"guild_id":"200","type":11,"parent_id":if i==43{"301"}else{"300"}}),
        );
    }
    bot.submit(
        "THREAD_UPDATE",
        json!({"id":41,"guild_id":200,"thread_metadata":{"archived":true}}),
    );
    assert!(g.channel(41).is_none());
    bot.submit(
        "THREAD_LIST_SYNC",
        json!({"guild_id":200,"channel_ids":[300],"threads":[]}),
    );
    assert!(g.channel(42).is_none() && g.channel(43).is_some());
    bot.submit("CHANNEL_DELETE", json!({"id":"301","guild_id":"200"}));
    assert!(g.channel(43).is_none());
    bot.submit("GUILD_DELETE", json!({"id":"200","unavailable":true}));
    assert!(bot.cache().guild(200).is_none());
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn callback_budget_modal_origin_and_file_defer() -> Result {
    let (bot, r) = Builder::default().test()?;
    let slash_ctx = bot.context("INTERACTION_CREATE", slash("about", vec![]));
    let late = slash_ctx.clone();
    slash_ctx
        .send(
            Out::from("foto")
                .file(File::new("a.jpg", vec![1]))
                .ephemeral(),
        )
        .await?;
    let calls = r.take();
    assert_eq!(calls[0].body["type"], 5);
    assert!(calls[0].ephemeral() && calls[1].ephemeral());
    assert_eq!(calls[1].files.len(), 1);
    let modal = bot.context("INTERACTION_CREATE", interaction(5, json!({})));
    modal.defer(false).await?;
    assert_eq!(r.take()[0].body["type"], 5);
    let stale = bot.context("INTERACTION_CREATE", click(2, "x"));
    tokio::time::advance(Duration::from_secs(901)).await;
    assert!(matches!(late.send("x").await, Err(Error::Timeout)));
    assert!(matches!(stale.update("x").await, Err(Error::Timeout)));
    assert!(r.take().is_empty());
    Ok(())
}

#[tokio::test]
async fn role_deletion_and_voice_only_member_lifetime() -> Result {
    let (bot, _) = Builder::default().test()?;
    bot.submit("READY", json!({"user":{"id":"999"}}));
    bot.submit("GUILD_CREATE", guild(200));
    let g = bot.cache().guild(200).unwrap();
    bot.submit(
        "GUILD_ROLE_CREATE",
        json!({"guild_id":"200","role":{"id":"55","permissions":"8"}}),
    );
    bot.submit(
        "GUILD_MEMBER_UPDATE",
        json!({"guild_id":"200","user":{"id":"999"},"roles":["55"]}),
    );
    assert!(
        bot.bot_permissions(200, 300)
            .contains(Permissions::ADMINISTRATOR)
    );
    bot.submit(
        "GUILD_ROLE_DELETE",
        json!({"guild_id":"200","role_id":"55"}),
    );
    assert_eq!(g.member(999).unwrap()["roles"], json!([]));
    assert!(
        bot.bot_permissions(200, 300)
            .contains(Permissions::VIEW_CHANNEL)
    );
    bot.submit("VOICE_STATE_UPDATE",json!({"guild_id":"200","user_id":"66","channel_id":"77","member":{"user":{"id":"66"},"roles":[]}}));
    assert!(g.member(66).is_some());
    for u in ["66", "999"] {
        bot.submit(
            "VOICE_STATE_UPDATE",
            json!({"guild_id":"200","user_id":u,"channel_id":null}),
        );
    }
    assert!(g.member(66).is_none());
    assert!(g.member(999).is_some());
    Ok(())
}

#[tokio::test]
async fn private_followup_cannot_fill_a_public_defer() -> Result {
    let (bot, r) = Builder::default().test()?;
    let original = "webhooks/999/test/messages/@original";
    let ctx = bot.context("INTERACTION_CREATE", slash("test", vec![]));
    ctx.defer(false).await?;
    r.reply(original, Err(Error::Http(403, 50013)));
    assert!(ctx.send(Out::from("privado").ephemeral()).await.is_err());
    let calls = r.take();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1].method, Method::Delete);
    assert_eq!(calls[1].path, original);
    assert!(!calls[1].authenticated);
    ctx.send(Out::from("privado").ephemeral()).await?;
    let calls = r.take();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].method, Method::Delete);
    assert!(calls[1].ephemeral());
    let next = bot.context("INTERACTION_CREATE", slash("test", vec![]));
    next.defer(false).await?;
    next.send("público").await?;
    next.send(Out::from("privado").ephemeral()).await?;
    assert_eq!(r.take().len(), 3);
    Ok(())
}

#[tokio::test]
async fn panicking_predicate_isolated_from_gateway_and_other_listeners() -> Result {
    use futures::FutureExt;
    let mut builder = Builder::default();
    builder.listen_if("MESSAGE_CREATE", |_| panic!("filtro"), |_| async { Ok(()) });
    builder.listen("MESSAGE_CREATE", |ctx| async move {
        ctx.send("recibido").await?;
        Ok(())
    });
    let (bot, rest) = builder.test()?;
    bot.submit("MESSAGE_CREATE", message("prueba"));
    // Solo el doble de pruebas propaga el pánico en idle para que no pase inadvertido.
    assert!(
        std::panic::AssertUnwindSafe(bot.idle())
            .catch_unwind()
            .await
            .is_err()
    );
    assert_eq!(rest.take()[0].data()["content"], "recibido");
    bot.dispatch("GUILD_CREATE", guild(200)).await;
    assert!(bot.cache().guild(200).is_some());
    bot.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn partial_message_resolves_guild_before_filters_but_never_for_dm() -> Result {
    let hits = Arc::new(AtomicUsize::new(0));
    let mut b = Builder::default();
    for event in ["MESSAGE_CREATE", "MESSAGE_UPDATE"] {
        let hits = hits.clone();
        b.listen_if(
            event,
            move |m| {
                if id(&m["guild_id"]) == Some(200) {
                    hits.fetch_add(1, Ordering::Relaxed);
                }
                false
            },
            |_| async { Ok(()) },
        );
    }
    b.command(Command::new("eco", |ctx| async move {
        ctx.reply(ctx.guild_id().unwrap_or_default().to_string())
            .await?;
        Ok(())
    }));
    let (bot, r) = b.test()?;
    bot.submit("GUILD_CREATE", guild(200));
    let mut m = message(",eco");
    m.as_object_mut().unwrap().remove("guild_id");
    bot.dispatch("MESSAGE_CREATE", m.clone()).await;
    assert_eq!(r.take()[0].data()["content"], "200");
    bot.submit("MESSAGE_UPDATE", m.clone());
    m["channel_id"] = json!("99999");
    bot.dispatch("MESSAGE_CREATE", m.clone()).await;
    assert_eq!(r.take()[0].data()["content"], "0");
    m["channel_id"] = json!("300");
    m["guild_id"] = Value::Null;
    bot.dispatch("MESSAGE_CREATE", m).await;
    assert_eq!(r.take()[0].data()["content"], "0");
    assert_eq!(hits.load(Ordering::Relaxed), 2);
    Ok(())
}

#[tokio::test]
async fn multipart_overhead_and_attachment_limits() -> anyhow::Result<()> {
    use tagbot_discord::{File, MAX_UPLOAD_BYTES};
    let (bot, rest) = Builder::default().test()?;
    let mut raw = slash("ask", vec![]);
    raw["attachment_size_limit"] = json!(1234);
    let interaction = bot.context("INTERACTION_CREATE", raw);
    assert_eq!(interaction.attachment_limit(), 1234);
    let ctx = bot.context("MESSAGE_CREATE", message("hola"));
    assert_eq!(ctx.attachment_limit(), 10 << 20);
    let part = File::new("abc.txt", vec![0; 8 << 20]);
    let request = || {
        Out::from("😀".repeat(1900))
            .file(part.clone())
            .file(part.clone())
            .file(part.clone())
    };
    ctx.send(request().file(File::new("x.txt", vec![0; MAX_UPLOAD_BYTES - (24 << 20)])))
        .await?;
    assert_eq!(rest.take().len(), 1);
    assert!(matches!(
        ctx.send(request().file(File::new("x.txt", vec![0; 1 << 20])))
            .await,
        Err(tagbot_discord::Error::Http(413, _))
    ));
    assert!(rest.take().is_empty());
    Ok(())
}
