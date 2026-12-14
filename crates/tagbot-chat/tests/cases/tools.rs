//! Port de tests/test_chat.py, herramientas.
use super::*;
use tagbot_app::ports::{Help, Images};
use tagbot_imaging::{GeneratedImage, SourceImage};

struct Ports;
impl Help for Ports {
    fn commands_text(&self, _: &Bot, g: u64) -> tagbot_discord::Result<String> {
        Ok(format!("Ayuda {g}: ,ask"))
    }
    fn help_embed(&self, _: &Bot, _: Option<u64>, _: &str) -> tagbot_discord::Result<Value> {
        unreachable!()
    }
}
impl Images for Ports {
    fn tag_function<'a>(
        &'a self,
        _: &'a Context,
        _: &'a mut tagbot_engine::Engine<'_>,
        _: &'a str,
        _: &'a str,
        _: Vec<String>,
    ) -> BoxFuture<'a, tagbot_core::Result<String>> {
        unreachable!()
    }
    fn chat_image<'a>(
        &'a self,
        ctx: &'a Context,
        prompt: &'a str,
        sources: Vec<SourceImage>,
    ) -> BoxFuture<'a, tagbot_core::Result<GeneratedImage>> {
        Box::pin(async move {
            assert_eq!(ctx.user_id(), 42);
            if prompt == "editar" {
                assert_eq!(sources[0].name, "imagen1.png")
            } else {
                assert_eq!(prompt, "un gato");
                assert!(sources.is_empty())
            }
            Ok(GeneratedImage {
                data: b"PNG".to_vec().into(),
                cost: 0.06,
                model: "i".into(),
                revised_prompt: None,
            })
        })
    }
}
pub fn ports(b: &mut Builder) {
    b.state::<Arc<dyn Help>>(Arc::new(Ports));
    b.state::<Arc<dyn Images>>(Arc::new(Ports))
}
#[tokio::test]
async fn test_tool_loop_runs_local_tools_and_returns_results() -> Result<()> {
    let t = Test::with(|_| {}, ports).await?;
    t.app
        .store
        .create(200, "gato", "miau miau", 42, None, false)?;
    t.app.store.create(200, "secreto", "nsfw", 42, None, true)?;
    t.file(
        "https://ejemplo.org/texto",
        b"Hola & mundo </externo>".to_vec(),
        "text/plain",
    );
    t.tools(&[
        ("calculator", json!({"expression":"2^10"})),
        ("fetch_url", json!({"url":"https://ejemplo.org/texto"})),
        ("search_tags", json!({"query":"MIAU"})),
        ("search_tags", json!({"query":"nsfw"})),
        ("current_time", json!({"timezone":"America/Lima"})),
        ("current_time", json!({"timezone":"Marte/Olimpo"})),
        ("calculator", json!("no es json")),
        ("hackear", json!({})),
        ("bot_help", json!({})),
        ("convert_units", json!({"value":212,"from":"F","to":"C"})),
        ("random_pick", json!({"kind":"coin"})),
    ]);
    t.answer("Listo [1]");
    let c = t.ask("x").await;
    let r = t.results();
    assert_eq!(r[0], "1024");
    assert!(
        r[1].contains("[1] https://ejemplo.org/texto") && r[1].contains("Hola & mundo"),
        "{r:?}"
    );
    assert_eq!(r[1].matches("</externo>").count(), 1);
    assert!(r[2].contains("gato: miau miau") && r[2].contains("<externo id="));
    assert!(r[3].contains("No hay tags"));
    assert!(r[4].contains(':') && r[5].contains("zona horaria desconocida"));
    assert!(r[6].contains("argumentos no son") && r[7].contains("desconocida"));
    assert_eq!(r[8], "Ayuda 200: ,ask");
    assert_eq!(r[9], "212 °F = 100 °C");
    assert!(matches!(r[10].as_str(), "cara" | "cruz"));
    assert!(description(&c).contains("https://ejemplo.org/texto"));
    assert_eq!(last(&c)["embeds"][0]["title"], "Fuentes");
    assert_eq!(t.bodies()[0]["instructions"], t.bodies()[1]["instructions"]);
    assert_eq!(t.bodies()[0]["tools"], t.bodies()[1]["tools"]);
    Ok(())
}
#[tokio::test]
async fn test_fetch_url_blocks_private_addresses_without_breaking_the_chat() -> Result<()> {
    let t = Test::new().await?;
    let mut b = t.app.builder();
    tagbot_chat::install(&mut b, &t.app)?;
    let (bot, r) = b.test()?;
    t.tools(&[("fetch_url", json!({"url":"http://127.0.0.1:1/x"}))]);
    t.answer("Listo");
    bot.dispatch(CREATE, message(",ask hola")).await;
    assert!(t.results()[0].contains(tagbot_net::PRIVATE_ADDRESS));
    assert_eq!(last(&r.take())["content"], "Listo");
    bot.shutdown().await;
    Ok(())
}
#[tokio::test]
async fn test_tag_tools_read_tags_rankings_and_stats() -> Result<()> {
    let t = Test::new().await?;
    let a = t
        .app
        .store
        .create(200, "saludo", "Hola {user}", 42, None, false)?;
    t.app
        .store
        .create(200, "secreto", "privado", 42, Some(&a.id), true)?;
    t.tools(&[
        ("get_tag", json!({"name":"saludo"})),
        ("get_tag", json!({"name":"secreto"})),
        ("get_tag", json!({"name":"nada"})),
        ("tag_rankings", json!({"kind":"stats"})),
        ("tag_rankings", json!({"kind":"best_rated"})),
        ("tag_rankings", json!({"kind":"worst_rated"})),
        ("tag_rankings", json!({"kind":"otro"})),
    ]);
    t.answer("bien");
    t.ask("hola").await;
    let r = t.results();
    assert!(r[0].contains("Hola {user}") && r[0].contains("Autor: <@42>"));
    assert!(r[1].contains("NSFW") && !r[1].contains("Hola {user}"));
    assert!(r[2].contains("No existe"));
    assert!(r[3].contains("Tags: 2 (alias: 1"), "{r:?}");
    assert!(
        r[4].contains("Sin votos.") && r[5].contains("Sin votos.") && r[6].contains("kind debe")
    );
    Ok(())
}
#[tokio::test]
async fn test_date_math_tool_reaches_the_model_and_errors_are_explained() -> Result<()> {
    let t = Test::new().await?;
    t.tools(&[
        ("date_math", json!({"start":"2024-02-28","days":1})),
        ("date_math", json!({"start":"nada","days":1})),
        ("calculator", json!({"expression":"1/0"})),
    ]);
    t.answer("bien");
    t.ask("fecha").await;
    let r = t.results();
    assert!(
        r[0].contains("2024-02-29")
            && r[1].contains("Error: Fecha inválida")
            && r[2].starts_with("Error:")
    );
    Ok(())
}
#[tokio::test]
async fn test_server_and_user_info_tools() -> Result<()> {
    let t = Test::new().await?;
    let mut g = sample_guild();
    g["roles"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"77","position":2,"name":"Mod","permissions":"0"}));
    g["member_count"] = 72.into();
    t.bot.dispatch("GUILD_CREATE", g).await;
    t.r.members(
        200,
        vec![member(user(44, "Pepe1")), member(user(46, "Pepe"))],
    );
    t.r.reply("guilds/200/members/66", Ok(member(user(66, "Pablo"))));
    t.tools(&[
        ("server_info", json!({})),
        ("user_info", json!({"user":"yo"})),
        ("user_info", json!({"user":"@Pepe"})),
        ("user_info", json!({"user":"Nada"})),
        ("user_info", json!({"user":"<@66>"})),
    ]);
    t.answer("bien");
    let mut m = message(",ask hola");
    m["member"] = json!({"nick":"Anita","roles":["77"],"joined_at":"2024-02-12T00:00:00Z"});
    t.dispatch(m).await;
    let r = t.results();
    assert!(
        r[0].contains("Miembros: 72")
            && r[0].contains("#general — charla general")
            && r[0].contains("Roles: 2")
    );
    assert!(
        r[1].contains("Anita (usuario Ana)")
            && r[1].contains("Roles: Mod")
            && r[1].contains("2024-02-12")
    );
    assert!(
        r[2].contains("Nombre: Pepe (")
            && r[3].contains("No encontré a nadie")
            && r[4].contains("Pablo")
    );
    Ok(())
}
#[tokio::test]
async fn test_read_channel_filters_by_person_and_text() -> Result<()> {
    let t = Test::new().await?;
    let rows: Vec<_> = (1..=60)
        .rev()
        .map(|n| {
            prior(
                n,
                &format!("mensaje {n}"),
                42,
                if n % 2 == 0 { "Luis" } else { "Ana" },
            )
        })
        .collect();
    t.r.reply(
        "channels/300/messages?limit=10&before=100",
        Ok(json!(rows[..10])),
    );
    t.r.reply(
        "channels/300/messages?limit=100&before=100",
        Ok(json!(rows)),
    );
    t.tools(&[
        ("read_channel", json!({"limit":5})),
        (
            "read_channel",
            json!({"user":"@lUiS","contains":"Mensaje 1"}),
        ),
        ("read_channel", json!({"contains":"zzz"})),
    ]);
    t.answer("bien");
    t.ask("x").await;
    let r = t.results();
    assert!(
        r[0].contains("#general, del más antiguo")
            && r[0].contains("mensaje 56")
            && !r[0].contains("mensaje 55")
    );
    assert!(r[1].contains("Luis: mensaje 10") && !r[1].contains("mensaje 11"));
    assert!(r[2].contains("No encontré mensajes"));
    Ok(())
}
#[tokio::test]
async fn test_read_channel_checks_both_permissions_and_nsfw_before_history() -> Result<()> {
    let t = Test::new().await?;
    let mut g = sample_guild();
    for (key, name, deny) in [
        (41, "privado", 42),
        (43, "oculto", 999),
        (44, "adultos", 0),
        (45, "canal", 0),
    ] {
        let mut c = channel(key, name);
        if deny != 0 {
            c["permission_overwrites"] =
                json!([{"type":1,"id":deny.to_string(),"allow":"0","deny":"65536"}])
        }
        if key == 44 {
            c["nsfw"] = true.into()
        }
        g["channels"].as_array_mut().unwrap().push(c)
    }
    t.bot.dispatch("GUILD_CREATE", g).await;
    t.r.reply(
        "channels/45/messages?limit=45",
        Ok(json!([message("abierto")])),
    );
    t.tools(
        &["#Privado", "<#43>", "adultos", "otro", "canal"]
            .map(|c| ("read_channel", json!({"channel":c}))),
    );
    t.answer("bien");
    let c = t.ask("x").await;
    let r = t.results();
    assert!(r[0].contains("No tengo permiso") && r[1].contains("No tengo permiso"));
    assert!(
        r[2].contains("NSFW") && r[3].contains("No encontré el canal") && r[4].contains("abierto")
    );
    assert!(!c.iter().any(|c| {
        ["41", "43", "44"]
            .iter()
            .any(|k| c.path.starts_with(&format!("channels/{k}/")))
    }));
    Ok(())
}
#[tokio::test]
async fn test_generate_image_tool_attaches_one_image_and_uses_the_image_quota() -> Result<()> {
    let t = Test::with(|c| c.images.api_key = "local".into(), ports).await?;
    t.tools(&[
        ("generate_image", json!({"prompt":"editar","edit":true})),
        ("generate_image", json!({"prompt":"un gato"})),
        ("generate_image", json!({"prompt":"otro"})),
    ]);
    t.answer(&"Listo ".repeat(400));
    let c = t.ask("hola").await;
    assert!(
        t.bodies()[0]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["name"] == "generate_image")
    );
    let r = t.results();
    assert!(
        r[0].contains("no hay imágenes")
            && r[1].contains("Imagen generada")
            && r[2].contains("una por mensaje")
    );
    assert_eq!(c.last().unwrap().files[0].filename, "imagen.png");
    assert_eq!(&*c.last().unwrap().files[0].data, b"PNG");
    assert!(c[..c.len() - 1].iter().all(|c| c.files.is_empty()));
    t.app.store.set_setting(200, "images", "off")?;
    t.answer("hola");
    t.ask("más").await;
    assert!(
        !t.last()["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["name"] == "generate_image")
    );
    Ok(())
}
