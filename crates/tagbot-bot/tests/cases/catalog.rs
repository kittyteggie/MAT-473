//! test_help.py, test_images.py, test_agent.py y test_media.py.
use super::*;

#[tokio::test]
async fn visible_commands_and_help_pages() -> Result<()> {
    let r = Rig::new().await?;
    let mut pages = String::new();
    for topic in ["", "tags", "ia", "medios", "puntos"] {
        let calls = r.cmd(&format!(",help {topic}")).await;
        let page = desc(sent(&calls));
        assert!(!page.is_empty() && page.chars().count() < 1500);
        if topic == "ia" {
            for name in ["imagine", "edit", "mashup", "interrogate"] {
                assert!(r.bot.get_command(name).is_some() && page.contains(&format!(",{name}")));
                assert!(!r.bot.slash_json().iter().any(|s| s["name"] == name));
            }
            assert!(page.contains(",agent tarea") && page.contains("3 tareas del agente"));
            assert!(r.bot.get_command("agente").is_some());
            assert!(r.bot.slash_json().iter().any(|s| s["name"] == "agent"));
        }
        if topic == "medios" {
            for cmd in [
                "dl", "download", "convert", "togif", "tomp3", "reverse", "caption", "magik",
            ] {
                assert!(r.bot.get_command(cmd).is_some());
            }
            assert!(page.contains(",dl enlace"));
        }
        pages.push_str(page);
    }
    let tag_help = r.cmd(",t").await;
    assert_eq!(
        sent(&tag_help).data()["embeds"][0],
        r.bot
            .state::<Arc<dyn Help>>()?
            .help_embed(&r.bot, Some(200), "tags")?
    );
    for c in r.bot.commands().filter(|c| !c.meta.hidden) {
        // Python presenta show mediante el grupo y la ayuda por su propio selector.
        let syntax = match c.meta.name.as_str() {
            "help" | "Guardar como tag" => continue,
            "tag" | "tag show" => "t nombre".into(),
            "download" => "dl".into(),
            name => name.replacen("tag ", "t ", 1),
        };
        assert!(pages.contains(&format!("`,{syntax}")), "{}", c.meta.name);
    }
    r.bot.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn malformed_gateway_events_do_not_panic() -> Result<()> {
    let r = Rig::new().await?;
    r.app.put_lock(200, 42, OWNER, None, "uwu", false)?;
    for event in [
        "MESSAGE_CREATE",
        "MESSAGE_UPDATE",
        "INTERACTION_CREATE",
        "THREAD_CREATE",
        "THREAD_UPDATE",
        "MESSAGE_REACTION_ADD",
        "GUILD_MEMBER_UPDATE",
        "MESSAGE_DELETE",
        "GUILD_CREATE",
        "GUILD_MEMBERS_CHUNK",
    ] {
        for v in [
            Value::Null,
            json!(false),
            json!(-1),
            json!(u64::MAX),
            json!("🪼"),
            json!([]),
            json!({}),
            json!([{}]),
        ] {
            r.dispatch(event, v.clone()).await;
            let mut m = if event == CLICK {
                slash("tag", vec![])
            } else {
                r.msg(42, ",t")
            };
            for key in [
                "author",
                "content",
                "type",
                "member",
                "attachments",
                "data",
                "message_reference",
                "components",
                "roles",
                "user",
                "thread_metadata",
                "message_snapshots",
            ] {
                m[key] = v.clone();
            }
            r.dispatch(event, m).await;
        }
    }
    r.bot.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn nested_nsfw_is_unavailable_to_the_public_feed_and_channel() -> Result<()> {
    let r = Rig::new().await?;
    let t = r
        .app
        .store
        .create(200, "reservado", SECRET, TARGET, None, true)?;
    r.app.store.create(
        200,
        "visible",
        &format!("{{tag:{}}}", t.id),
        42,
        None,
        false,
    )?;
    r.app
        .store
        .create(200, "alias", "", 42, Some(&t.id), false)?;
    for cmd in [",t visible", ",t alias"] {
        let calls = r.cmd(cmd).await;
        assert!(desc(sent(&calls)).contains("NSFW"));
        assert!(!sent(&calls).body.to_string().contains(SECRET));
    }
    let session = r.web().create_session(200, 42)?;
    let site = Site::new(r.bot.clone())?;
    let feed = api(
        &site,
        &session,
        "GET",
        "/api/feed?mode=random&seed=5&render=1",
        Value::Null,
        200,
    )
    .await?;
    assert!(!feed.to_string().contains(SECRET));
    assert!(
        !feed["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == t.id)
    );
    assert_eq!(r.app.store.get(200, "reservado")?.uses, 0);
    site.close().await;
    r.bot.shutdown().await;
    Ok(())
}
