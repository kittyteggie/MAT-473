//! Ensayos sin red externa de tests/test_chat.py, test_claude.py, test_web.py y permisos.
use anyhow::Result;
use axum::{
    Json, Router,
    body::Body,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use futures::future::BoxFuture;
use parking_lot::Mutex;
use std::{collections::VecDeque, sync::Arc, time::Duration};
use tagbot_app::{App, Config, services::TagHttp};
use tagbot_core::TagError;
use tagbot_discord::{Bot, Builder, Context, Error, Method, Out, Value, json, testkit::*};
use tagbot_net::{Download, FetchOptions};
use tokio::time::sleep;
#[path = "cases/claude.rs"]
mod claude;
#[path = "cases/context.rs"]
mod context;
#[path = "cases/media.rs"]
mod media;
#[path = "cases/memory.rs"]
mod memory;
#[path = "cases/service.rs"]
mod service;
#[path = "cases/tools.rs"]
mod tools;

const CREATE: &str = "MESSAGE_CREATE";
const CLICK: &str = "INTERACTION_CREATE";
const HISTORY: &str = "channels/300/messages?limit=80&before=100";
const SEND: &str = "channels/300/messages";

#[derive(Default)]
struct Fake {
    bodies: Mutex<Vec<Value>>,
    responses: Mutex<VecDeque<Response>>,
    downloads: Mutex<Vec<(String, FetchOptions)>>,
    files: Mutex<std::collections::HashMap<String, Download>>,
}
impl TagHttp for Fake {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        options: FetchOptions,
    ) -> BoxFuture<'a, tagbot_core::Result<Download>> {
        Box::pin(async move {
            self.downloads.lock().push((url.into(), options));
            self.files
                .lock()
                .get(url)
                .cloned()
                .ok_or_else(|| TagError::new("No se encontró la página."))
        })
    }
}
async fn respond(State(f): State<Arc<Fake>>, Json(body): Json<Value>) -> Response {
    f.bodies.lock().push(body);
    f.responses.lock().pop_front().unwrap_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":{"message":"Sin respuesta preparada"}})),
        )
            .into_response()
    })
}
struct Test {
    app: Arc<App>,
    bot: Bot,
    r: Recorder,
    f: Arc<Fake>,
    server: tokio::task::JoinHandle<()>,
}
impl Drop for Test {
    fn drop(&mut self) {
        self.bot.cancellation().cancel();
        self.server.abort()
    }
}
impl Test {
    async fn new() -> Result<Self> {
        Self::with(|_| {}, |_| {}).await
    }
    async fn config(c: impl FnOnce(&mut Config)) -> Result<Self> {
        Self::with(c, |_| {}).await
    }
    async fn with(c: impl FnOnce(&mut Config), b: impl FnOnce(&mut Builder)) -> Result<Self> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let mut cfg = Config::default();
        cfg.chat.api_key = "local".into();
        cfg.chat.base_url = format!("http://{}", listener.local_addr()?);
        cfg.chat.memory = false;
        c(&mut cfg);
        let app = App::memory(cfg)?;
        let f = Arc::new(Fake::default());
        let routes = Router::new()
            .route("/responses", post(respond))
            .route("/v1/messages", post(respond))
            .with_state(f.clone());
        let server = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        let mut builder = app.builder();
        tagbot_chat::install(&mut builder, &app)?;
        builder.state::<Arc<dyn TagHttp>>(f.clone());
        b(&mut builder);
        let (bot, r) = builder.test()?;
        bot.dispatch("READY", json!({"user":user(999,"TagBot"),"guilds":[]}))
            .await;
        bot.dispatch("GUILD_CREATE", sample_guild()).await;
        r.take();
        Ok(Self {
            app,
            bot,
            r,
            f,
            server,
        })
    }
    fn file(&self, url: &str, data: Vec<u8>, mime: &str) {
        self.f
            .files
            .lock()
            .insert(url.into(), Download::new(data, url, 200, mime));
    }
    fn queue(&self, response: impl IntoResponse) {
        self.f.responses.lock().push_back(response.into_response())
    }
    fn answer(&self, text: &str) {
        self.queue(Json(json!({"model":"local","output":[{"type":"message","content":[{"type":"output_text","text":text}]}],"usage":{"input_tokens":100,"output_tokens":10,"input_tokens_details":{"cached_tokens":50}}})))
    }
    fn error(&self, status: StatusCode, msg: &str) {
        self.queue((status, Json(json!({"error":{"message":msg}}))))
    }
    fn tools(&self, calls: &[(&str, Value)]) {
        let output:Vec<_>=calls.iter().enumerate().map(|(i,(name,args))|json!({"type":"function_call","name":name,"call_id":format!("id{i}"),"arguments":args.as_str().map(str::to_owned).unwrap_or_else(||args.to_string())})).collect();
        self.queue(Json(json!({"output":output})))
    }
    fn bodies(&self) -> Vec<Value> {
        self.f.bodies.lock().clone()
    }
    fn last(&self) -> Value {
        self.f.bodies.lock().last().expect("petición").clone()
    }
    fn results(&self) -> Vec<String> {
        self.last()["input"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m["output"].as_str().map(str::to_owned))
            .collect()
    }
    async fn dispatch(&self, m: Value) -> Vec<Call> {
        self.bot.dispatch(CREATE, m).await;
        self.r.take()
    }
    async fn ask(&self, s: &str) -> Vec<Call> {
        self.dispatch(message(&format!(",ask {s}"))).await
    }
    async fn interaction(&self, m: Value) -> Vec<Call> {
        self.bot.dispatch(CLICK, m).await;
        self.r.take()
    }
}
fn sample_guild() -> Value {
    let mut g = guild(200);
    g["roles"][0]["permissions"] = "68608".into();
    g["channels"][0]["topic"] = "charla general".into();
    g
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap()
}
fn last(c: &[Call]) -> &Value {
    c.last().unwrap().data()
}
fn description(c: &[Call]) -> &str {
    text(&last(c)["embeds"][0]["description"])
}
fn prior(i: u64, t: &str, uid: u64, name: &str) -> Value {
    let mut m = message(t);
    m["id"] = i.to_string().into();
    m["author"] = user(uid, name);
    m["author"]["bot"] = json!(uid == 999 || uid == 77);
    m
}
fn reply(mut m: Value, p: Value) -> Value {
    m["message_reference"] = json!({"channel_id":"300","message_id":p["id"]});
    m["referenced_message"] = p;
    m
}
#[tokio::test]
async fn test_commands_are_registered_for_prefix_and_slash() -> Result<()> {
    let t = Test::new().await?;
    for k in ["ask", "chat", "ia", "memory", "memoria"] {
        assert!(t.bot.get_command(k).is_some())
    }
    assert_eq!(t.bot.slash_json().len(), 2);
    Ok(())
}
#[tokio::test]
async fn test_ask_answers_records_usage_and_marks_message() -> Result<()> {
    let t = Test::new().await?;
    t.answer("Hola");
    let calls = t.ask("hola").await;
    assert_eq!(calls[0].path, "channels/300/typing");
    assert_eq!(calls[1].path, HISTORY);
    assert_eq!(last(&calls)["content"], "Hola");
    assert_eq!(last(&calls)["message_reference"]["message_id"], "100");
    assert_eq!(t.app.store.chat_message(10001)?.as_deref(), Some("Hola"));
    let usage = t.app.store.chat_today(200, 42)?;
    assert_eq!((usage.requests, usage.tokens), (1, 110));
    assert!((usage.cost - 0.000205).abs() < 1e-9);
    let body = t.last();
    assert!(text(&body["input"][1]["content"]).ends_with("Mensaje actual:\nAna: hola"));
    assert_eq!(body["store"], false);
    assert_eq!(body["reasoning"]["effort"], "low");
    assert_eq!(body["max_output_tokens"], 6000);
    Ok(())
}
#[tokio::test]
async fn test_long_answers_are_split_and_slash_has_no_name_prefix() -> Result<()> {
    let t = Test::new().await?;
    let long = "hola ".repeat(800);
    t.answer(&long);
    let calls = t
        .interaction(slash(
            "ask",
            vec![json!({"type":3,"name":"question","value":"más"})],
        ))
        .await;
    assert_eq!(calls[0].body["type"], 5);
    assert!(!calls[0].ephemeral());
    assert!(text(&t.last()["input"][1]["content"]).ends_with("Mensaje actual:\nmás"));
    let messages: Vec<_> = calls
        .iter()
        .filter(|c| c.path.starts_with("webhooks/"))
        .collect();
    assert_eq!(messages.len(), 3);
    assert!(
        messages
            .iter()
            .all(|c| text(&c.data()["content"]).chars().count() <= 1900
                && c.data()["message_reference"].is_null())
    );
    for i in 10002..=10004 {
        assert_eq!(t.app.store.chat_message(i)?.as_deref(), Some(long.trim()))
    }
    Ok(())
}
#[tokio::test]
async fn test_guards_unconfigured_disabled_empty_and_daily_limit() -> Result<()> {
    let disabled = Test::config(|c| c.chat.api_key.clear()).await?;
    assert!(description(&disabled.ask("hola").await).contains("OPENAI_API_KEY"));
    let t = Test::config(|c| c.chat.daily_limit = 1).await?;
    t.app.store.set_setting(200, "chat", "off")?;
    assert!(description(&t.ask("hola").await).contains("desactivado"));
    t.app.store.set_setting(200, "chat", "on")?;
    assert!(description(&t.ask("").await).contains("Escribe tu pregunta"));
    t.answer("bien");
    t.ask("hola").await;
    assert!(description(&t.ask("hola").await).contains("límite de 1"));
    assert_eq!(t.bodies().len(), 1);
    Ok(())
}
#[tokio::test]
async fn test_daily_server_budget_stops_the_chat_until_midnight() -> Result<()> {
    let t = Test::config(|c| c.chat.daily_budget = 0.25).await?;
    t.app.store.chat_record(200, 2, 0, 0, 0.25, 1)?;
    assert!(description(&t.ask("hola").await).contains("($0.25)"));
    assert!(t.bodies().is_empty());
    Ok(())
}
#[tokio::test]
async fn test_ai_only_works_in_the_allowed_server() -> Result<()> {
    let t = Test::config(|c| c.ai_guilds = [333].into()).await?;
    assert!(description(&t.ask("hola").await).contains("no está disponible"));
    let mut m = message("<@999> hola");
    m["message_reference"] = json!({"message_id":"5","channel_id":"300"});
    assert!(t.dispatch(m).await.is_empty());
    assert!(t.bodies().is_empty());
    Ok(())
}
#[tokio::test]
async fn test_banned_people_cannot_use_any_ai_feature() -> Result<()> {
    let t = Test::new().await?;
    t.app.store.ai_ban(42, 1, "veto")?;
    assert!(description(&t.ask("hola").await).contains("No puedes usar"));
    for m in ["<@999> hola", "mat473 hola"] {
        assert!(t.dispatch(message(m)).await.is_empty())
    }
    assert!(t.bodies().is_empty());
    Ok(())
}
#[tokio::test]
async fn test_chat_can_be_limited_to_some_channels() -> Result<()> {
    let t = Test::new().await?;
    t.app.store.set_setting(200, "chat_channels", "600,400")?;
    assert!(description(&t.ask("hola").await).contains("<#400>, <#600>"));
    assert!(t.dispatch(message("<@999> hola")).await.is_empty());
    let mut manager = message("mat473, hola");
    manager["author"] = user(1, "Manager");
    t.answer("ok");
    assert_eq!(last(&t.dispatch(manager).await)["content"], "ok");
    let mut g = sample_guild();
    g["channels"][0]["type"] = 11.into();
    g["channels"][0]["parent_id"] = "400".into();
    t.bot.dispatch("GUILD_CREATE", g).await;
    t.answer("hilo");
    assert_eq!(last(&t.ask("hola").await)["content"], "hilo");
    Ok(())
}
#[tokio::test]
async fn test_listener_triggers_on_mention_or_reply_to_chat_answers_only() -> Result<()> {
    let t = Test::new().await?;
    for s in [
        "<@999> hola",
        "<@!999>hola",
        "MAT-473, hola",
        "mat473: hola",
        "  mat 473! hola",
        ",ia hola",
        ",chat hola",
    ] {
        t.answer("sí");
        assert_eq!(last(&t.dispatch(message(s)).await)["content"], "sí", "{s}");
        assert!(text(&t.last()["input"][1]["content"]).ends_with("Ana: hola"))
    }
    for s in [
        "x <@999>",
        "mat4730",
        ",otro <@999>",
        "@mat473 hola",
        "<@1>",
    ] {
        assert!(t.dispatch(message(s)).await.is_empty())
    }
    for m in [
        prior(99, "texto", 999, "Bot"),
        prior(89, "-# 💬", 42, "Ana"),
    ] {
        assert!(t.dispatch(reply(message("hola"), m)).await.is_empty())
    }
    t.app
        .store
        .chat_message_add(777, "Mi respuesta\ncompleta", 14)?;
    for p in [
        prior(777, "en parte", 999, "Bot"),
        prior(57, "hola -# 💬 viejo", 999, "Bot"),
    ] {
        t.answer("otra");
        assert_eq!(
            last(&t.dispatch(reply(message("y eso"), p)).await)["content"],
            "otra"
        );
        assert!(text(&t.last()["input"][1]["content"]).ends_with("Ana → tú: y eso"));
    }
    Ok(())
}
#[tokio::test]
async fn test_custom_bot_name_changes_the_trigger() -> Result<()> {
    let t = Test::config(|c| c.chat.bot_name = "R2 D2".into()).await?;
    assert!(t.dispatch(message("mat473 hola")).await.is_empty());
    t.answer("sí");
    assert_eq!(
        last(&t.dispatch(message("R2-D2 hola")).await)["content"],
        "sí"
    );
    Ok(())
}
#[tokio::test]
async fn test_on_message_answers_and_reports_errors_as_embeds() -> Result<()> {
    let t = Test::new().await?;
    t.error(StatusCode::BAD_REQUEST, "inválido");
    let c = t.dispatch(message("<@999> hola")).await;
    assert!(description(&c).contains("inválido"));
    assert_eq!(last(&c)["message_reference"]["message_id"], "100");
    Ok(())
}
#[tokio::test]
async fn test_there_is_no_cooldown_and_messages_can_overlap() -> Result<()> {
    let t = Test::new().await?;
    for _ in 0..4 {
        t.answer("sí");
        t.bot.submit(CREATE, message(",ask hola"))
    }
    t.bot.idle().await;
    assert_eq!(t.app.store.chat_today(200, 42)?.requests, 4);
    Ok(())
}

#[tokio::test]
async fn explicit_agent_message_wins_over_legacy_chat_marker() -> Result<()> {
    let t = Test::new().await?;
    t.app.store.agent_message_add(876, 200, 42, 14)?;
    let m = reply(
        message("continúa"),
        prior(876, "respuesta\n-# 💬", 999, "Bot"),
    );
    assert!(t.dispatch(m).await.is_empty());
    assert!(t.bodies().is_empty());
    Ok(())
}
