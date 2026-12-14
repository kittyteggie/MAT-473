//! Fichas, listas y formularios de tagbot/tagviews.py, test_bot.py y test_menus.py.
use super::*;
fn actions(c: &Call) -> Vec<&str> {
    controls(c, 0)[0]["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["value"].as_str().unwrap())
        .collect()
}
#[tokio::test]
async fn test_info_only_offers_what_each_person_can_do() -> Result<()> {
    let t = Test::new().await?;
    t.tag("mio", "v1")?;
    t.create("suyo", "x", 77)?;
    assert_eq!(
        actions(&t.cmd(",t info mio").await),
        ["edit", "rename", "copy", "alias", "nsfw", "transfer"]
    );
    assert!(actions(&t.cmd(",t info suyo").await).contains(&"claim"));
    t.rest
        .reply("guilds/200/members/77", Ok(member(user(77, "Luis"))));
    assert_eq!(actions(&t.cmd(",t info suyo").await), ["copy", "alias"]);
    t.app.store.set_locked(200, "mio", true)?;
    assert_eq!(actions(&t.cmd(",t info mio").await), ["copy", "alias"]);
    t.tag("largo", &"x".repeat(4001))?;
    assert!(!actions(&t.cmd(",t info largo").await).contains(&"edit"));
    t.manager(true).await;
    assert!(actions(&t.cmd(",t info suyo").await).contains(&"lock"));
    t.finish().await
}
async fn form(t: &Test, action: &str, value: &str) -> Vec<Call> {
    let modal = t.interact(choose(10001, "info:action", action)).await;
    assert_eq!(modal[0].body["type"], 9);
    assert!(modal[1].path.ends_with("messages/10001"));
    if action == "edit" {
        assert_eq!(controls(&modal[0], 0)[0]["value"], "v1")
    }
    t.interact(submit(&modal[0], &[("text", value)], Some(10001)))
        .await
}
#[tokio::test]
async fn info_does_not_show_nsfw_content_in_history_or_edit_forms() -> Result<()> {
    let t = Test::new().await?;
    t.tag("x", "anterior")?;
    t.app.store.edit(200, "x", "nuevo", 42, false)?;
    let menu = t.cmd(",t info x").await;
    assert!(actions(&menu).contains(&"versions"));
    t.app.store.set_nsfw(200, "x", true, 42, false)?;
    for action in ["versions", "edit"] {
        let call = t.one(choose(10001, "info:action", action)).await;
        assert!(call.ephemeral() && desc(&call).contains("NSFW"));
    }
    let menu = t.cmd(",t info x").await;
    assert!(!actions(&menu).contains(&"versions"));
    assert!(!actions(&menu).contains(&"edit"));
    t.finish().await
}

#[tokio::test]
async fn stale_info_actions_never_target_an_import_with_the_same_source_id() -> Result<()> {
    let t = Test::new().await?;
    let tag = t.tag("x", "anterior")?;
    t.cmd(",t info x").await;
    t.app.store.remove(200, "x", 42, false)?;
    let other = t.tag("otro", "nuevo")?;
    t.app.store.db().lock().execute(
        "UPDATE tags SET source_id=? WHERE id=?",
        [&tag.id, &other.id],
    )?;
    let call = t.one(choose(10001, "info:action", "nsfw")).await;
    assert!(call.ephemeral() && desc(&call).contains("ya no existe"));
    assert!(!t.get("otro").nsfw);
    t.finish().await
}

#[tokio::test]
async fn test_info_edits_renames_copies_and_restores() -> Result<()> {
    let t = Test::new().await?;
    t.tag("hola", "v1")?;
    t.cmd(",t info hola").await;
    let done = form(&t, "edit", "v2").await;
    assert_eq!(done[0].body["type"], 7);
    assert_eq!(embed(&done[1])["title"], "✅ Tag actualizado");
    assert_eq!(
        embed(&form(&t, "rename", "nuevo").await[0])["title"],
        "nuevo"
    );
    form(&t, "copy", "copia").await;
    form(&t, "alias", "apodo").await;
    assert_eq!(t.get("copia").content, "v2");
    assert_eq!(t.get("apodo").alias_of, Some(t.get("nuevo").id));
    let out = t.one(choose(10001, "info:action", "versions")).await;
    assert!(desc(&out).contains("v1"));
    assert_eq!(controls(&out, 0)[0]["options"][0]["label"], "1. v1");
    let done = t.interact(choose(10001, "info:version", "1")).await;
    assert_eq!(embed(&done[1])["title"], "✅ Tag restaurado");
    assert_eq!(t.get("nuevo").content, "v1");
    let error = form(&t, "rename", "copia").await;
    assert!(error[0].ephemeral() && desc(&error[0]).contains("Ya existe"));
    t.finish().await
}
fn give(mid: u64, bot: bool) -> Value {
    let mut i = choose(mid, "info:owner", "77");
    i["data"]["component_type"] = json!(5);
    i["data"]["resolved"]["users"]["77"] = user(77, "Luis");
    i["data"]["resolved"]["users"]["77"]["bot"] = json!(bot);
    i
}
#[tokio::test]
async fn test_info_marks_locks_transfers_and_claims() -> Result<()> {
    let t = Test::new().await?;
    t.manager(true).await;
    t.tag("mio", "x")?;
    t.cmd(",t info mio").await;
    for action in ["nsfw", "lock"] {
        t.interact(choose(10001, "info:action", action)).await;
    }
    assert!(t.get("mio").locked && t.get("mio").nsfw);
    t.manager(false).await;
    let denied = t.one(choose(10001, "info:action", "lock")).await;
    assert!(denied.ephemeral() && desc(&denied).contains("Gestionar servidor"));
    t.manager(true).await;
    t.interact(choose(10001, "info:action", "lock")).await;
    assert_eq!(
        controls(&t.one(choose(10001, "info:action", "transfer")).await, 0)[0]["type"],
        5
    );
    assert!(desc(&t.one(give(10001, true)).await).contains("bot"));
    t.interact(give(10001, false)).await;
    assert_eq!(t.get("mio").owner_id, "77");
    let t2 = Test::with(t.app.clone()).await?;
    t.finish().await?;
    let t = t2;
    assert!(actions(&t.cmd(",t info mio").await).contains(&"claim"));
    t.rest
        .reply("guilds/200/members/77", Ok(member(user(77, "Luis"))));
    let claim = choose(10001, "info:action", "claim");
    assert!(desc(t.interact(claim.clone()).await.last().unwrap()).contains("sigue en el servidor"));
    let done = t.interact(claim.clone()).await;
    assert!(!actions(&done[1]).contains(&"claim"));
    assert_eq!(t.get("mio").owner_id, "42");
    assert!(t.one(other(claim)).await.ephemeral());
    t.finish().await
}
#[tokio::test]
async fn test_edit_and_remove_can_be_undone() -> Result<()> {
    let t = Test::new().await?;
    t.cmd(",t create hola v1").await;
    t.cmd(",t edit hola v2").await;
    t.one(click(10002, "undo")).await;
    assert_eq!(t.get("hola").content, "v1");
    t.cmd(",t edit hola v1").await;
    t.one(click(10004, "undo")).await;
    assert_eq!(t.get("hola").content, "v1");
    t.cmd(",t edit hola v3").await;
    t.app.store.edit(200, "hola", "v4", 42, false)?;
    assert!(desc(&t.one(click(10006, "undo")).await).contains("ha cambiado después"));
    t.cmd(",t delete hola").await;
    t.one(click(10008, "undo")).await;
    assert_eq!(t.get("hola").content, "v4");
    t.finish().await
}
#[tokio::test]
async fn test_list_has_views_and_a_trash_to_recover_from() -> Result<()> {
    let t = Test::new().await?;
    for i in 0..22 {
        t.create(
            &format!("tag {i:02}"),
            "x",
            if i % 2 == 1 { 42 } else { 77 },
        )?;
    }
    t.app.store.remove(200, "tag 01", 42, false)?;
    t.app.store.remove(200, "tag 02", 77, false)?;
    assert_eq!(desc(&t.cmd(",t list").await).lines().count(), 20);
    let mine = t.one(choose(10001, "taglist:mode", "mios")).await;
    assert_eq!(embed(&mine)["title"], "Tus tags");
    assert_eq!(desc(&mine).lines().count(), 10);
    assert!(desc(&t.one(choose(10001, "taglist:mode", "nuevos")).await).contains("<t:"));
    let trash = t.one(choose(10001, "taglist:mode", "papelera")).await;
    assert!(desc(&trash).contains("tag 01"));
    assert_eq!(controls(&trash, 2)[0]["placeholder"], "Recuperar un tag…");
    assert!(
        desc(&t.one(choose(10001, "taglist:recover", "tag 02")).await).contains("Solo su autor")
    );
    let done = t.interact(choose(10001, "taglist:recover", "tag 01")).await;
    assert!(desc(&done[0]).starts_with("tag 02"));
    assert_eq!(desc(&done[0]).lines().count(), 1);
    assert_eq!(t.get("tag 01").owner_id, "42");
    tokio::time::pause();
    tokio::time::sleep(Duration::from_secs(181)).await;
    let out = t.rest.take();
    assert_eq!(out[0].data()["components"].as_array().unwrap().len(), 1);
    t.finish().await
}
#[tokio::test]
async fn test_search_also_looks_inside_tags_without_repeating() -> Result<()> {
    let t = Test::new().await?;
    t.tag("gato", "miau gato")?;
    t.tag("otro", "un GATO dentro")?;
    assert_eq!(
        desc(&t.cmd(",t search \"gato\"").await),
        "gato\notro · en el contenido"
    );
    assert_eq!(
        desc(&t.cmd(",t search nada").await),
        "No hay tags que coincidan."
    );
    t.finish().await
}
#[tokio::test]
async fn test_info_alias_inherits_old_and_nsfw() -> Result<()> {
    let t = Test::new().await?;
    t.import(json!({"original":"texto"}))?;
    t.app.store.set_nsfw(200, "original", true, 42, true)?;
    t.alias("alias", &t.get("original"))?;
    let out = t.cmd(",t info alias").await;
    assert_eq!(embed(&out)["footer"]["text"], "old");
    assert!(desc(&out).contains("**NSFW**: Sí") && desc(&out).contains("**Alias de**: `original`"));
    t.finish().await
}
#[tokio::test]
async fn test_raw_uses_notsobot_layout_and_shows_source_visibly() -> Result<()> {
    let t = Test::new().await?;
    t.alias("alias", &t.tag("original", "{user} ```")?)?;
    let out = t.cmd(",t raw alias").await;
    assert_eq!(embed(&out)["author"]["name"], "ID 42");
    assert!(desc(&out).starts_with("```\n{user} ``\u{200b}`\n```\n### Información"));
    assert!(desc(&out).contains("-> <t:") && desc(&out).contains("**Alias de**: `original`"));
    assert!(out.files.is_empty());
    t.finish().await
}
#[tokio::test]
async fn test_raw_empty_and_oversized_sources() -> Result<()> {
    let t = Test::new().await?;
    t.tag("empty", "")?;
    assert!(desc(&t.cmd(",t view empty").await).contains("(vacío)"));
    let big = "🐱".repeat(5000);
    t.tag("big", &big)?;
    let out = t.cmd(",t raw big").await;
    assert!(desc(&out).chars().count() <= 4096 && desc(&out).contains("…\n```\n### Información"));
    assert_eq!(&*out.files[0].data, big.as_bytes());
    t.finish().await
}
#[tokio::test]
async fn test_info_and_raw_author_comes_from_member_or_notsobot_export() -> Result<()> {
    let t = Test::new().await?;
    let mut g = guild(200);
    g["members"] = json!([member(user(42, "Ana"))]);
    t.bot.dispatch("GUILD_CREATE", g).await;
    t.tag("mio", "texto")?;
    assert_eq!(embed(&t.cmd(",t info mio").await)["author"]["name"], "Ana");
    t.import(
        json!({"tags":[{"name":"viejo","content":"x","user":{"id":"77","username":"maria"}}]}),
    )?;
    let out = t.cmd(",t raw viejo").await;
    assert_eq!(embed(&out)["author"]["name"], "maria");
    assert!(desc(&out).contains("<@77>"));
    t.finish().await
}
#[tokio::test]
async fn test_prefix_list_sends_working_buttons() -> Result<()> {
    for cmd in [",t list", ",tag list", ",tags list"] {
        let t = Test::new().await?;
        for i in 0..41 {
            t.tag(&format!("tag {i:02}"), "x")?;
        }
        let out = t.cmd(cmd).await;
        assert_eq!(desc(&out).lines().count(), 20);
        assert_eq!(embed(&out)["footer"]["text"], "Página 1/3 · 41 tags");
        let second = t.one(click(10001, "taglist:next")).await;
        assert_eq!(second.body["type"], 7);
        assert_eq!(embed(&second)["footer"]["text"], "Página 2/3 · 41 tags");
        assert_eq!(controls(&second, 0)[0]["disabled"], false);
        t.finish().await?;
    }
    Ok(())
}
#[tokio::test]
async fn test_slash_list_uses_same_navigation_and_starting_page() -> Result<()> {
    let t = Test::new().await?;
    for i in 0..25 {
        t.tag(&format!("tag {i:02}"), "x")?;
    }
    let out = t
        .one(sub("list", vec![json!({"name":"page","type":4,"value":2})]))
        .await;
    assert_eq!(embed(&out)["footer"]["text"], "Página 2/2 · 25 tags");
    assert_eq!(controls(&out, 0)[2]["disabled"], true);
    t.finish().await
}
#[tokio::test]
async fn test_search_pages_contain_only_casefolded_matches() -> Result<()> {
    let t = Test::new().await?;
    for i in 0..24 {
        t.tag(&format!("Hola {i:02}"), "x")?;
    }
    t.tag("otra", "x")?;
    let out = t.cmd(",t search hOLA").await;
    assert_eq!(
        embed(&out)["footer"]["text"],
        "Página 1/2 · 24 tags · primero por nombre"
    );
    assert!(desc(&out).lines().all(|s| s.starts_with("Hola ")));
    t.finish().await
}
#[tokio::test]
async fn test_list_invalid_page_is_reported_before_sending() -> Result<()> {
    let t = Test::new().await?;
    assert_eq!(
        desc(&t.cmd(",t list 2").await),
        "La página debe estar entre 1 y 1."
    );
    t.finish().await
}
fn autocomplete(name: &str, current: &str) -> Value {
    let mut s = sub(
        name,
        vec![json!({"name":"name","value":current,"type":3,"focused":true})],
    );
    s["type"] = json!(4);
    s
}
#[tokio::test]
async fn test_autocomplete_scoped_filtered_and_limited() -> Result<()> {
    let t = Test::new().await?;
    for i in 0..30 {
        t.tag(&format!("Hola {i}"), "x")?;
    }
    t.app
        .store
        .create(201, "Hola ajeno", "x", 42, None, false)?;
    t.tag("otro", "x")?;
    for cmd in ["show", "edit", "remove", "raw", "info"] {
        let out = t.one(autocomplete(cmd, "HOLA")).await;
        let choices = out.data()["choices"].as_array().unwrap();
        assert_eq!(choices.len(), 25);
        assert!(
            choices.iter().all(
                |v| v["name"] == v["value"] && v["name"].as_str().unwrap().starts_with("Hola ")
            )
        );
    }
    let mut dm = autocomplete("show", "");
    dm["guild_id"] = Value::Null;
    assert_eq!(t.one(dm).await.data()["choices"], json!([]));
    t.finish().await
}
#[tokio::test]
async fn test_autocomplete_dispatch_uses_registered_cog_callback() -> Result<()> {
    let t = Test::new().await?;
    t.tag("saludo", "x")?;
    let out = t.one(autocomplete("show", "alu")).await;
    assert_eq!(out.body["type"], 8);
    assert_eq!(out.data()["choices"][0]["value"], "saludo");
    t.finish().await
}
#[tokio::test]
async fn test_search_lists_the_newest_tags_first_and_list_stays_alphabetical() -> Result<()> {
    let t = Test::new().await?;
    for (i, name) in ["a", "b", "c", "d"].into_iter().enumerate() {
        t.app
            .store
            .set_clock(move || chrono::DateTime::from_timestamp(1000 + i as i64, 0).unwrap());
        t.tag(&format!("hola {name}"), "texto")?;
    }
    assert_eq!(
        desc(&t.cmd(",t search hola").await),
        "hola d\nhola c\nhola b\nhola a"
    );
    assert_eq!(
        desc(&t.cmd(",t list").await),
        "hola a\nhola b\nhola c\nhola d"
    );
    t.finish().await
}

#[tokio::test]
async fn modal_reopens_and_checks_current_permissions() -> Result<()> {
    let t = Test::new().await?;
    t.manager(true).await;
    t.create("suyo", "v1", 77)?;
    t.cmd(",t info suyo").await;
    let first = t.interact(choose(10001, "info:action", "edit")).await;
    let reset = controls(&first[1], 0)[0]["custom_id"].as_str().unwrap();
    assert_ne!(reset, "info:action");
    let modal = t.interact(choose(10001, reset, "edit")).await;
    t.manager(false).await;
    let error = t
        .one(submit(&modal[0], &[("text", "v2")], Some(10001)))
        .await;
    assert!(error.ephemeral() && desc(&error).contains("Solo el autor"));
    assert_eq!(t.get("suyo").content, "v1");
    t.finish().await
}

#[tokio::test]
async fn locked_member_cannot_use_undo_or_restore_a_version() -> Result<()> {
    let t = Test::new().await?;
    t.tag("x", "v1")?;
    t.cmd(",t edit x v2").await;
    t.cmd(",t info x").await;
    t.one(choose(10002, "info:action", "versions")).await;
    t.app.put_lock(200, 42, 7, None, "mock", false)?;
    for action in [click(10001, "undo"), choose(10002, "info:version", "1")] {
        let error = t.one(action).await;
        assert!(error.ephemeral());
        assert_eq!(desc(&error), tagbot_app::LOCKED);
    }
    assert_eq!(t.get("x").content, "v2");
    t.finish().await
}
