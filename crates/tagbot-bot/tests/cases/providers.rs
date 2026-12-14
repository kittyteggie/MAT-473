//! test_chat.py, test_images.py y test_aiadmin.py con todos los cogs.
use super::*;

#[tokio::test]
async fn test_generate_image_tool_attaches_one_image_and_uses_the_image_quota() -> Result<()> {
    let r = Rig::with(|c| c.images.user_daily_limit = 2).await?;
    r.app.store.set_setting(200, "streak_goal", "37")?;
    r.app
        .store
        .create(200, "pinta", "{imagine:un perro}", 42, None, false)?;
    let first = r.cmd(",t pinta").await;
    assert_eq!(sent(&first).files.len(), 1, "{first:?}");
    assert_eq!(&*sent(&first).files[0].data, STANDARD.decode(PNG)?);
    assert_eq!(r.app.store.image_today(200, 42)?.images, 1);

    r.provider.queue(Json(json!({"output":[
        {"type":"function_call","name":"bot_help","arguments":"{}","call_id":"h"},
        {"type":"function_call","name":"generate_image","arguments":json!({"prompt":"un gato"}).to_string(),"call_id":"i"}
    ]})));
    r.provider.answer(ANSWER);
    let calls = r.cmd(",ask dibuja y explica").await;
    let answer = sent(&calls);
    assert_eq!(answer.data()["content"], ANSWER, "{calls:?}");
    assert_eq!(answer.files.len(), 1);
    assert_eq!(&*answer.files[0].data, STANDARD.decode(PNG)?);
    let bodies = r.provider.requests("/responses");
    assert_eq!(bodies.len(), 2);
    let help = r.bot.state::<Arc<dyn Help>>()?.commands_text(&r.bot, 200)?;
    for text in [
        ",t info nombre",
        ",ajustes",
        ",dl enlace",
        "37 mensajes",
        "TEGCpoints",
    ] {
        assert!(help.contains(text), "{text}");
    }
    assert!(!bodies[0].to_string().contains(",t create"));
    assert!(
        bodies[1]["input"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["call_id"] == "h" && v["output"] == help)
    );
    let today = r.app.store.image_today(200, 42)?;
    assert_eq!((today.images, today.cost), (2, 0.126));
    for cmd in [",imagine imposible", ",t pinta"] {
        let out = r.cmd(cmd).await;
        assert!(
            sent(&out).body.to_string().contains("límite de 2"),
            "{out:?}"
        );
    }
    let images = r.provider.requests("/images/generations");
    assert_eq!(images.len(), 2);
    assert_eq!(images[0]["prompt"], "un perro");
    assert_eq!(images[1]["prompt"], "un gato");
    r.bot.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn test_banning_stops_a_running_agent_task() -> Result<()> {
    let r = Rig::new().await?;
    r.provider.hold.cancel();
    for g in [200, 201] {
        let mut m = r.msg(TARGET, ",agent calcula");
        m["guild_id"] = json!(g.to_string());
        r.bot.submit(CREATE, m);
        timeout(WAIT, r.provider.started.notified()).await?;
    }
    // Una escritura durante ambos streams necesita la misma conexión.
    let mut ban = r.msg(OWNER, &format!(",aiban <@{TARGET}> motivo"));
    ban["mentions"] = json!([user(TARGET, "Luz")]);
    r.bot.submit(CREATE, ban);
    timeout(WAIT, async {
        while !r
            .rest
            .calls()
            .iter()
            .any(|c| c.body.to_string().contains("IA bloqueada"))
        {
            tokio::time::sleep(Duration::from_millis(2)).await
        }
    })
    .await?;
    assert!(r.app.ai_banned(TARGET)?);
    let mut paths = r
        .provider
        .calls
        .lock()
        .iter()
        .filter(|(_, v)| v["events"][0]["type"] == "user.interrupt")
        .map(|(s, _)| s.clone())
        .collect::<Vec<_>>();
    paths.sort();
    assert_eq!(
        paths,
        ["/v1/sessions/sesn_1/events", "/v1/sessions/sesn_2/events"]
    );
    r.provider.release.cancel();
    timeout(WAIT, r.bot.idle()).await?;
    r.rest.take();
    r.app
        .store
        .create(200, "dibuja", "{imagine:un perro}", 42, None, false)?;
    for cmd in [",t dibuja", ",ask hola", ",agent hola", ",imagine hola"] {
        let out = r.dispatch(CREATE, r.msg(TARGET, cmd)).await;
        assert!(
            sent(&out)
                .body
                .to_string()
                .contains("No puedes usar las funciones de IA."),
            "{out:?}"
        );
    }
    assert!(r.provider.requests("/images/generations").is_empty());
    assert!(r.provider.requests("/responses").is_empty());
    r.bot.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn test_about_shows_the_chat_and_search_provider() -> Result<()> {
    for enabled in [true, false] {
        let r = Rig::with(|c| c.chat.web_search = enabled).await?;
        let out = r.cmd(",about").await;
        assert_eq!(
            desc(sent(&out)).contains("**Chat IA**: `gpt-6.1-sol` · buscador"),
            enabled,
            "{out:?}"
        );
        r.bot.shutdown().await;
    }
    Ok(())
}

#[tokio::test]
async fn shutdown_refunds_inflight_tag_image_on_its_original_day() -> Result<()> {
    let r = Rig::new().await?;
    let before = "2026-12-31T23:59:59Z".parse::<chrono::DateTime<chrono::Utc>>()?;
    r.app.store.set_clock(move || before);
    r.app
        .store
        .create(200, "pinta", "{imagine:un gato}", 42, None, false)?;
    r.provider.hold.cancel();
    r.bot.submit(CREATE, r.msg(42, ",t pinta"));
    timeout(WAIT, r.provider.started.notified()).await?;
    assert_eq!(r.app.store.image_today(200, 42)?.images, 1);
    r.app
        .store
        .set_clock(move || before + chrono::TimeDelta::seconds(2));
    timeout(WAIT, r.bot.shutdown()).await?;
    assert_eq!(r.app.store.image_today(200, 42)?.images, 0);
    assert_eq!(
        r.app
            .store
            .image_usage_on(before.date_naive(), 200, 42)?
            .images,
        0
    );
    Ok(())
}

#[tokio::test]
async fn replies_trigger_only_one_provider_and_respect_channel_policy() -> Result<()> {
    let r = Rig::new().await?;
    r.provider.answer("Respuesta del chat.");
    for (cmd, mid) in [(",ask hola", 901), (",agent prueba", 902)] {
        r.rest.reply(SEND, Ok(json!({"id":mid.to_string()})));
        let calls = r.cmd(cmd).await;
        assert_eq!(calls.iter().filter(|c| c.path == SEND).count(), 1);
    }
    assert!(r.app.store.agent_message(902)?.is_some());
    assert!(r.app.store.chat_message(901)?.is_some());
    let reply = |mid: u64, text: &str| {
        let mut m = r.msg(42, text);
        m["message_reference"] = json!({"message_id":mid.to_string(),"channel_id":"300"});
        m["referenced_message"] = json!({"id":mid.to_string(),"content":"Respuesta\n-# 💬","channel_id":"300","author":{"id":"999","bot":true,"username":"Bot"}});
        m["type"] = json!(19);
        m
    };
    for (mid, cmd, expected) in [
        (902, "continúa", ANSWER),
        (901, "continúa", "Chat."),
        (902, "<@999> hola", "Chat."),
    ] {
        if expected == "Chat." {
            r.provider.answer(expected)
        }
        let calls = r.dispatch(CREATE, reply(mid, cmd)).await;
        assert_eq!(
            calls.iter().filter(|c| c.path == SEND).count(),
            1,
            "{calls:?}"
        );
        assert_eq!(sent(&calls).data()["content"], expected);
    }
    assert_eq!(r.provider.requests("/responses").len(), 3);
    assert_eq!(r.provider.requests("/events").len(), 2);
    r.app.store.set_setting(200, "chat_channels", "400")?;
    r.cmd("<@999> hola").await;
    r.dispatch(CREATE, reply(902, "otra")).await;
    assert_eq!(r.provider.requests("/responses").len(), 3);
    assert_eq!(r.provider.requests("/events").len(), 2);
    let mut g = guild(200);
    g["channels"][0]["type"] = json!(11);
    g["channels"][0]["parent_id"] = json!("400");
    r.bot.dispatch("GUILD_CREATE", g).await;
    r.provider.answer("Hilo.");
    let calls = r.cmd("<@999> hola").await;
    assert_eq!(sent(&calls).data()["content"], "Hilo.");
    r.app.store.ai_ban(42, OWNER, "")?;
    for mid in [901, 902] {
        r.dispatch(CREATE, reply(mid, "segunda")).await;
    }
    assert_eq!(r.provider.requests("/responses").len(), 4);
    assert_eq!(r.provider.requests("/events").len(), 2);
    r.bot.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn agent_rejection_refunds_the_original_utc_day() -> Result<()> {
    let r = Rig::new().await?;
    let before = "2026-12-31T23:59:59Z".parse::<chrono::DateTime<chrono::Utc>>()?;
    r.app.store.set_clock(move || before);
    r.provider.reject_session.cancel();
    r.bot.submit(CREATE, r.msg(42, ",agent prueba"));
    timeout(WAIT, r.provider.started.notified()).await?;
    assert_eq!(r.app.store.agent_today(200, 42)?.runs, 1);
    r.app
        .store
        .set_clock(move || before + chrono::TimeDelta::seconds(2));
    r.provider.release.cancel();
    timeout(WAIT, r.bot.idle()).await?;
    let yesterday = r.app.store.agent_usage_on(before.date_naive(), 200, 42)?;
    let today = r.app.store.agent_today(200, 42)?;
    assert_eq!((yesterday.runs, today.runs), (0, 0));
    r.bot.shutdown().await;
    Ok(())
}
