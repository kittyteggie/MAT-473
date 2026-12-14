//! Casos de tagbot/tags.py de test_bot.py y test_adaptation.py.
use super::*;

fn options(t: &Test) -> &[Value] {
    t.bot
        .slash_json()
        .iter()
        .find(|o| o["name"] == "tag")
        .unwrap()["options"]
        .as_array()
        .unwrap()
}
#[tokio::test]
async fn test_slash_show_and_import_attachment_registered() -> Result<()> {
    let t = Test::new().await?;
    let option = |name: &str| options(&t).iter().find(|o| o["name"] == name).unwrap();
    assert_eq!(option("import")["options"][0]["type"], 11);
    assert_eq!(option("show")["options"][1]["name"], "arguments");
    assert_eq!(t.bot.get_command("t").unwrap().meta.name, "tag");
    t.finish().await
}
#[tokio::test]
async fn test_slash_commands_register_with_valid_parameters() -> Result<()> {
    let t = Test::new().await?;
    assert_eq!(options(&t).len(), 12);
    for o in options(&t) {
        let name = o["name"].as_str().unwrap();
        assert!(t.bot.get_command(&format!("tag {name}")).is_some());
        if name == "list" {
            assert_eq!(o["options"][0]["type"], 4);
            assert_eq!(o["options"][1]["type"], 6)
        }
    }
    t.finish().await
}
fn import(replace: bool) -> Value {
    let mut m = message(if replace {
        ",t import true"
    } else {
        ",t import"
    });
    m["attachments"] = json!([{"url":"https://example.test/t.json","size":50}]);
    m
}
#[tokio::test]
async fn test_prefix_import_parses_attachment_and_replace_flag() -> Result<()> {
    let t = Test::new().await?;
    t.manager(true).await;
    t.tag("nuevo", "antes")?;
    t.msg(import(true)).await;
    assert_eq!(t.get("nuevo").content, "hola");
    let out = t.cmd(",t export").await;
    assert_eq!(out.files[0].filename, "tags-exported-200.json");
    let dump: Value = serde_json::from_slice(&out.files[0].data)?;
    assert_eq!(dump["tags"].as_array().unwrap().len(), 2);
    t.finish().await
}
#[tokio::test]
async fn test_import_denied_without_manage_guild_before_reading_file() -> Result<()> {
    let t = Test::new().await?;
    assert!(desc(&t.msg(import(false)).await).contains("Gestionar servidor"));
    assert!(t.mock.calls.lock().is_empty());
    t.manager(true).await;
    let mut m = import(false);
    m["attachments"][0]["size"] = json!(8388609);
    assert!(desc(&t.msg(m).await).contains("8 MiB"));
    assert!(t.mock.calls.lock().is_empty());
    t.finish().await
}
#[tokio::test]
async fn test_import_command_reports_success_and_old() -> Result<()> {
    let t = Test::new().await?;
    t.manager(true).await;
    let mut i = sub("import", vec![json!({"name":"file","type":11,"value":"8"})]);
    i["data"]["resolved"]["attachments"]["8"] = import(false)["attachments"][0].clone();
    let calls = t.interact(i).await;
    assert_eq!(calls[0].body["type"], 5);
    assert!(calls.iter().all(Call::ephemeral));
    assert!(desc(&calls[1]).contains("2 creados"));
    assert!(desc(&calls[1]).contains("«old»"));
    assert_eq!(calls[1].files[0].filename, "informe-importacion.txt");
    assert!(t.get("nuevo").imported);
    t.finish().await
}
#[tokio::test]
async fn test_show_imported_tag_and_native_tag() -> Result<()> {
    let t = Test::new().await?;
    t.import(json!({"saludo":"Hola {user}"}))?;
    assert_eq!(
        text(&t.cmd(",t saludo").await),
        "Mostrando tag: `saludo`\nHola Ana\n-# old"
    );
    assert_eq!(t.get("saludo").uses, 1);
    t.cmd(",t add x hola").await;
    assert_eq!(text(&t.cmd(",t x").await), "Mostrando tag: `x`\nhola");
    t.finish().await
}
#[tokio::test]
async fn test_imported_embed_has_old_and_alias_keeps_it() -> Result<()> {
    let t = Test::new().await?;
    t.import(json!({"imagen":r#"{embedjson:{"title":"Hola"}}"#}))?;
    t.alias("alias", &t.get("imagen"))?;
    let out = t.cmd(",t alias").await;
    assert_eq!(text(&out), "Mostrando tag: `alias`");
    assert_eq!(embed(&out)["footer"]["text"], "old");
    assert_eq!(t.get("imagen").uses, 1);
    t.finish().await
}
#[tokio::test]
async fn test_nsfw_cannot_be_bypassed_through_alias_chain_or_nested_call() -> Result<()> {
    let t = Test::new().await?;
    let origin = t.tag("original", "secreto")?;
    let protected = t.alias("protegido", &origin)?;
    t.app.store.set_nsfw(200, "protegido", true, 42, false)?;
    t.alias("alias", &protected)?;
    t.tag("llamada", &format!("{{tag:{}}}", protected.id))?;
    for cmd in [",t alias", ",t llamada", ",t raw alias"] {
        assert!(desc(&t.cmd(cmd).await).contains("NSFW"))
    }
    assert_eq!(t.get("original").uses, 0);
    let mut g = guild(200);
    g["channels"][0]["nsfw"] = json!(true);
    t.bot.dispatch("GUILD_CREATE", g).await;
    assert!(text(&t.one(show("llamada")).await).contains("secreto"));
    for name in ["llamada", "original", "protegido"] {
        assert_eq!(t.get(name).uses, 1)
    }
    t.finish().await
}
#[tokio::test]
async fn test_private_messages_rejected() -> Result<()> {
    let t = Test::new().await?;
    for cmd in [",t hola", ",t show hola", ",t add hola texto", ",guess"] {
        let mut m = message(cmd);
        m["guild_id"] = Value::Null;
        assert!(desc(&t.msg(m).await).contains("servidor"))
    }
    t.finish().await
}
#[tokio::test]
async fn test_prefix_quoted_names_are_parsed_without_literal_quotes() -> Result<()> {
    let t = Test::new().await?;
    t.cmd(",t add «mi tag» texto").await;
    for cmd in ["raw", "info"] {
        assert_eq!(
            embed(&t.cmd(&format!(",t {cmd} \"mi tag\"")).await)["title"],
            "mi tag"
        );
    }
    t.cmd(",t remove \"mi tag\"").await;
    assert!(t.app.store.get(200, "mi tag").is_err());
    t.finish().await
}
#[tokio::test]
async fn test_prefix_create_accepts_only_an_attachment() -> Result<()> {
    let t = Test::new().await?;
    let mut m = message(",t add testtest");
    m["attachments"] = json!([{"url":CDN}]);
    let out = t.msg(m).await;
    assert_eq!(embed(&out)["title"], "✅ Tag creado");
    assert!(desc(&out).contains(",tag testtest"));
    assert_eq!(t.get("testtest").content, format!("{{attach:{CDN}}}"));
    t.finish().await
}
#[tokio::test]
async fn test_prefix_create_keeps_text_and_attachment() -> Result<()> {
    let t = Test::new().await?;
    for (cmd, body) in [("create", "Hola"), ("edit", "Nuevo")] {
        let mut m = message(&format!(",t {cmd} mixto {body}"));
        m["attachments"] = json!([{"url":"a"},{"url":"b"}]);
        t.msg(m).await;
        assert_eq!(
            t.get("mixto").content,
            format!("{body}\n{{attach:a}}\n{{attach:b}}")
        );
    }
    let mut i = sub(
        "append",
        vec![
            json!({"name":"name","value":"mixto"}),
            json!({"name":"attachment","type":11,"value":"9"}),
        ],
    );
    i["data"]["resolved"]["attachments"] = json!({"9":{"url":"c"},"10":{"url":"ignorar"}});
    t.one(i).await;
    assert_eq!(
        t.get("mixto").content,
        "Nuevo\n{attach:a}\n{attach:b}\n{attach:c}"
    );
    t.finish().await
}
#[tokio::test]
async fn test_create_without_text_or_attachment_explains_what_is_missing() -> Result<()> {
    let t = Test::new().await?;
    assert!(desc(&t.cmd(",t add x").await).contains("adjunta un archivo"));
    t.finish().await
}
#[tokio::test]
async fn test_mine_and_reserved_names() -> Result<()> {
    let t = Test::new().await?;
    assert!(desc(&t.cmd(",t add list texto").await).contains(",tag show list"));
    assert!(text(&t.cmd(",t show list").await).ends_with("texto"));
    let mut i = sub("list", vec![json!({"name":"user","value":"77"})]);
    i["data"]["resolved"] = json!({"members":{"77":{"roles":[]}},"users":{"77":user(77,"Luis")}});
    assert_eq!(desc(&t.one(i).await), "Luis todavía no tiene tags.");
    t.finish().await
}
#[tokio::test]
async fn test_error_while_showing_a_tag_names_the_tag() -> Result<()> {
    let t = Test::new().await?;
    t.tag("Mi imagen", "{attach:https://x.test/gone}")?;
    let out = t.cmd(",t \"mi imagen\"").await;
    assert_eq!(embed(&out)["title"], "⚠️ No se pudo mostrar «Mi imagen»");
    assert!(desc(&out).contains("ya no está accesible"));
    assert_eq!(t.get("Mi imagen").uses, 0);
    t.finish().await
}
#[tokio::test]
async fn test_slash_error_names_the_tag_and_unknown_tag_uses_typed_name() -> Result<()> {
    let t = Test::new().await?;
    let out = t.one(show("fantasma")).await;
    assert_eq!(embed(&out)["title"], "⚠️ No se pudo mostrar «fantasma»");
    assert!(out.ephemeral());
    t.finish().await
}
#[tokio::test]
async fn test_errors_outside_show_have_no_tag_and_missing_arguments_show_usage() -> Result<()> {
    let t = Test::new().await?;
    let out = t.cmd(",t add").await;
    assert_eq!(embed(&out)["title"], "⚠️ No se pudo completar el comando");
    assert!(desc(&out).contains(",tag create nombre texto"));
    t.finish().await
}
#[tokio::test]
async fn test_help_and_confirmations_are_embeds_without_bold() -> Result<()> {
    let t = Test::new().await?;
    assert_eq!(embed(&t.cmd(",t").await)["title"], "🏷️ Tags");
    for cmd in [",t create x hola", ",t edit x adiós", ",t remove x"] {
        assert!(!desc(&t.cmd(cmd).await).contains("**"))
    }
    t.finish().await
}
#[tokio::test]
async fn test_replies_reference_the_command_message_but_slash_does_not() -> Result<()> {
    let t = Test::new().await?;
    t.tag("x", "@everyone <@99>")?;
    t.bot.remember_repost(100, 500);
    let out = t.cmd(",t x").await;
    assert_eq!(out.body["message_reference"]["message_id"], "500");
    assert_eq!(out.body["message_reference"]["fail_if_not_exists"], false);
    assert_eq!(
        out.body["allowed_mentions"],
        json!({"parse":[],"replied_user":false})
    );
    assert!(t.one(show("x")).await.data()["message_reference"].is_null());
    t.rest
        .reply("channels/300/messages", Err(Error::Http(403, 0)));
    t.cmd(",t x").await;
    assert_eq!(t.get("x").uses, 2);
    t.finish().await
}
#[tokio::test]
async fn test_append() -> Result<()> {
    let t = Test::new().await?;
    t.cmd(",t add lista uno").await;
    t.cmd(",t append lista dos").await;
    assert_eq!(t.get("lista").content, "uno\ndos");
    t.finish().await
}
#[tokio::test]
async fn test_about_reports_status() -> Result<()> {
    let t = Test::new().await?;
    let out = t.cmd(",ping").await;
    assert_eq!(embed(&out)["author"]["name"], "TagBot");
    for label in ["Versión", "Latencia", "Prefijo", "Tags aquí", "Librerías"] {
        assert!(desc(&out).contains(&format!("**{label}**:")))
    }
    t.finish().await
}
fn menu(text: &str) -> Value {
    interaction(
        2,
        json!({"type":3,"name":"Guardar como tag","target_id":"555","resolved":{"messages":{"555":{"content":text,"attachments":[{"url":CDN}]}}}}),
    )
}
#[tokio::test]
async fn test_save_as_tag_menu_opens_prefilled_modal_and_creates_the_tag() -> Result<()> {
    let t = Test::new().await?;
    let modal = t.one(menu("Hola")).await;
    assert_eq!(modal.body["type"], 9);
    let value = controls(&modal, 1)[0]["value"].as_str().unwrap();
    assert_eq!(value, format!("Hola\n{{attach:{CDN}}}"));
    let long = t.one(menu(&"😀".repeat(5000))).await;
    let s = controls(&long, 1)[0]["value"].as_str().unwrap();
    assert!(s.ends_with('}') && s.chars().count() == 4000);
    let fields = [("name", " mi mensaje "), ("content", value)];
    let out = t.one(submit(&modal, &fields, None)).await;
    assert_eq!(embed(&out)["title"], "✅ Tag creado");
    assert_eq!(t.get("mi mensaje").content, value);
    let error = t.one(submit(&long, &fields, None)).await;
    assert!(error.ephemeral() && desc(&error).contains("Ya existe"));
    t.finish().await
}
#[tokio::test]
async fn lock_between_open_and_submit_is_enforced_on_all_writes() -> Result<()> {
    let t = Test::new().await?;
    t.tag("x", "v1")?;
    t.cmd(",t info x").await;
    let edit = t.interact(choose(10001, "info:action", "edit")).await;
    let menu_open = t.one(menu("Hola")).await;
    t.app.put_lock(200, 42, 7, None, "uwu", false)?;
    for i in [
        submit(&menu_open, &[("name", "y"), ("content", "hola")], None),
        submit(&edit[0], &[("text", "v2")], Some(10001)),
        sub("create", vec![]),
    ] {
        let out = t.one(i).await;
        assert!(out.ephemeral());
        assert_eq!(desc(&out), tagbot_app::LOCKED);
    }
    assert_eq!(text(&t.one(menu("no")).await), tagbot_app::LOCKED);
    for cmd in [",t add y hola", ",t append x x", ",t edit x x", ",t import"] {
        assert_eq!(desc(&t.cmd(cmd).await), tagbot_app::LOCKED);
    }
    assert!(t.mock.sealed.lock().iter().all(|(_, files)| *files));
    assert_eq!(t.get("x").content, "v1");
    assert!(t.app.store.get(200, "y").is_err());
    t.finish().await
}
#[tokio::test]
async fn test_add_replying_to_a_message_saves_its_text() -> Result<()> {
    let t = Test::new().await?;
    t.msg(reply(",t add x", " Hola ")).await;
    assert_eq!(t.get("x").content, "Hola");
    t.finish().await
}
#[tokio::test]
async fn test_add_replying_to_a_message_keeps_its_files() -> Result<()> {
    let t = Test::new().await?;
    let mut m = reply(",t add x", "Mira");
    m["referenced_message"]["attachments"] = json!([{"url":CDN}]);
    t.msg(m).await;
    assert_eq!(t.get("x").content, format!("Mira\n{{attach:{CDN}}}"));
    t.finish().await
}
#[tokio::test]
async fn test_what_you_type_wins_over_the_replied_message() -> Result<()> {
    let t = Test::new().await?;
    t.msg(reply(",t add x mío", "otro")).await;
    assert_eq!(t.get("x").content, "mío");
    let mut m = reply(",t add y", "otro");
    m["attachments"] = json!([{"url":"a"}]);
    t.msg(m).await;
    assert_eq!(t.get("y").content, "{attach:a}");
    t.finish().await
}
#[tokio::test]
async fn test_edit_and_append_also_use_the_replied_message() -> Result<()> {
    let t = Test::new().await?;
    t.tag("nota", "Antes")?;
    t.msg(reply(",t append nota", "Después")).await;
    assert_eq!(t.get("nota").content, "Antes\nDespués");
    t.msg(reply(",t edit nota", "Nuevo")).await;
    assert_eq!(t.get("nota").content, "Nuevo");
    t.finish().await
}
#[tokio::test]
async fn test_an_uncached_replied_message_is_fetched() -> Result<()> {
    let t = Test::new().await?;
    let mut m = reply(",t add x", "");
    m["referenced_message"] = Value::Null;
    t.rest
        .reply("channels/300/messages/555", Ok(message("Desde Discord")));
    t.msg(m).await;
    assert_eq!(t.get("x").content, "Desde Discord");
    t.finish().await
}
#[tokio::test]
async fn test_a_deleted_or_unreadable_replied_message_is_explained() -> Result<()> {
    let t = Test::new().await?;
    let mut m = reply(",t add x", "");
    m["referenced_message"] = Value::Null;
    assert!(desc(&t.msg(m.clone()).await).contains("borrado"));
    t.rest
        .reply("channels/300/messages/555", Err(Error::Http(403, 0)));
    assert!(desc(&t.msg(m.clone()).await).contains("No puedo leer"));
    m["message_reference"]["guild_id"] = json!("400");
    assert!(desc(&t.msg(m).await).contains("este servidor"));
    t.finish().await
}
#[tokio::test]
async fn test_replied_embeds_forwards_and_empty_messages() -> Result<()> {
    let t = Test::new().await?;
    let mut m = reply(",t add x", "");
    m["referenced_message"]["embeds"] = json!([{"description":" Bot "}]);
    t.msg(m).await;
    assert_eq!(t.get("x").content, "Bot");
    let mut m = reply(",t add y", "");
    m["referenced_message"]["message_snapshots"] = json!([{"message":{"content":"Hola"}}]);
    t.msg(m).await;
    assert_eq!(t.get("y").content, "Hola");
    assert!(desc(&t.msg(reply(",t add z", "")).await).contains("no tiene texto"));
    t.finish().await
}
#[tokio::test]
async fn test_slash_commands_ignore_the_reply_and_still_ask_for_content() -> Result<()> {
    let t = Test::new().await?;
    let mut i = sub("create", vec![json!({"name":"name","value":"hola"})]);
    i["message"] = message("ignorar");
    assert!(desc(&t.one(i).await).contains("Escribe el contenido"));
    t.finish().await
}
#[tokio::test]
#[ignore = "tagbot-app::services::find_user permite perfiles globales por ID como Python. Pendiente decidir si se limita al servidor."]
async fn explicit_user_lookup_stays_in_the_invoking_guild() -> Result<()> {
    let t = Test::new().await?;
    t.tag("persona", "{user:777777777777777777}")?;
    t.rest.reply(
        "users/777777777777777777",
        Ok(user(777777777777777777, "externo")),
    );
    let calls = t.event(MESSAGE, message(",t persona")).await;
    assert!(
        !calls
            .iter()
            .any(|call| call.path == "users/777777777777777777")
    );
    t.finish().await
}

#[tokio::test]
async fn test_mentioned_user_context_does_not_need_a_network_adapter() -> Result<()> {
    let t = Test::new().await?;
    t.tag("x", "{user:<@43>} / {usernick:Other} / {userid:Ana}")?;
    let mut m = message(",t x");
    m["mentions"] = json!([{"id":"43","username":"Other","member":{"nick":"Nickname"}}]);
    assert!(text(&t.msg(m).await).ends_with("Other / Nickname / 42"));
    t.finish().await
}
#[tokio::test]
async fn test_text_file_and_rename_preserve_the_bytes() -> Result<()> {
    let t = Test::new().await?;
    t.tag(
        "x",
        "{filetext:hello|world}{setfilename:1|example|md}{getfilename:1}",
    )?;
    let out = t.cmd(",t x").await;
    assert!(text(&out).ends_with("example.md"));
    assert_eq!(&*out.files[0].data, b"hello|world");
    t.finish().await
}
#[tokio::test]
async fn test_persistent_variables_survive_restart_and_remain_per_tag_and_scope() -> Result<()> {
    let t = Test::new().await?;
    t.tag("x", "{setserver:score|42}{getserver:score}")?;
    t.tag("y", "{getserver:score|missing}")?;
    assert!(text(&t.cmd(",t x").await).ends_with("42"));
    t.app.store.edit(200, "x", "{getserver:score}", 42, false)?;
    let state = t.app.clone();
    t.finish().await?;
    let t = Test::with(state).await?;
    assert!(text(&t.cmd(",t y").await).ends_with("missing"));
    assert!(text(&t.cmd(",t x").await).ends_with("42"));
    t.finish().await
}
