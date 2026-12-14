//! test_uwulock.py: gateway, REST y Store reales con transporte local.
use chrono::{TimeDelta, Utc};
use futures::future::BoxFuture;
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use tagbot_app::{App, Config, services::TagHttp};
use tagbot_discord::{
    Bot, Builder, Command, Error, File, Method, Out, Value, id, json, testkit::*,
};
use tagbot_net::{Download, FetchOptions};
use tagbot_uwu::seal;

#[path = "uwulock/cases.rs"]
mod cases;
#[path = "uwulock/clips.rs"]
mod clips;
#[path = "uwulock/pictures.rs"]
mod pictures;
const CREATE: &str = "MESSAGE_CREATE";
const UPDATE: &str = "MESSAGE_UPDATE";
const HOOK: &str = "webhooks/900/t?wait=true";
const CHANNEL: &str = "channels/300/webhooks";
const USER: u64 = 123456789123456;
const OWNER: u64 = 123456789123457;
const HELPER: u64 = 123456789123458;
const REMOVED: &str = "-# archivo quitado";
fn msg(mid: u64, text: &str) -> Value {
    let mut m = message(text);
    m["id"] = json!(mid.to_string());
    m["author"] = user(USER, "Pepe");
    m["components"] = json!([]);
    m["embeds"] = json!([]);
    m
}
fn channel_guild() -> Value {
    let mut g = guild(200);
    g["channels"][0]["permission_overwrites"] =
        json!([{"id":"999","type":1,"allow":(8192+536870912+65536).to_string(),"deny":"0"}]);
    g["channels"][0]["last_message_id"] = json!("9");
    g
}
fn hook(n: u64) -> Value {
    json!({"id":n.to_string(),"token":"t","user":{"id":"999"}})
}
fn posts(calls: &[Call]) -> Vec<&Call> {
    calls
        .iter()
        .filter(|c| c.path.starts_with("webhooks/") && c.method == Method::Post)
        .collect()
}
fn body(calls: &[Call]) -> &Value {
    posts(calls).last().unwrap().data()
}
fn deleted(calls: &[Call], mid: u64) -> bool {
    calls
        .iter()
        .any(|c| c.method == Method::Delete && c.path == format!("channels/300/messages/{mid}"))
}
fn config() -> Config {
    let mut c = Config::default();
    c.ai_admins.insert(OWNER);
    c.chat.bot_name = "MAT-473".into();
    c
}
#[derive(Default)]
struct Web {
    pages: Mutex<HashMap<String, Download>>,
    hits: Mutex<Vec<String>>,
    stalled: Mutex<Vec<String>>,
}
impl Web {
    fn put(&self, url: &str, data: Vec<u8>, kind: &str) {
        self.pages
            .lock()
            .insert(url.into(), Download::new(data, url, 200, kind));
    }
}
impl TagHttp for Web {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _: FetchOptions,
    ) -> BoxFuture<'a, tagbot_core::Result<Download>> {
        Box::pin(async move {
            self.hits.lock().push(url.into());
            if self.stalled.lock().iter().any(|s| s == url) {
                return std::future::pending().await;
            }
            self.pages
                .lock()
                .get(url)
                .cloned()
                .ok_or_else(|| tagbot_core::TagError::new("404"))
        })
    }
}
struct Rig {
    bot: Bot,
    rest: Recorder,
    app: Arc<App>,
    web: Arc<Web>,
}
impl Rig {
    async fn new() -> Self {
        Self::with(config(), |_| {}).await
    }
    async fn with(config: Config, add: impl FnOnce(&mut Builder)) -> Self {
        let app = App::memory(config).unwrap();
        app.put_lock(200, USER, OWNER, None, "uwu", false).unwrap();
        let mut b = app.builder();
        let web = Arc::new(Web::default());
        b.state::<Arc<dyn TagHttp>>(web.clone());
        tagbot_uwulock::install(&mut b, &app).unwrap();
        add(&mut b);
        let (bot, rest) = b.test().unwrap();
        bot.dispatch("READY", json!({"user":user(999,"TagBot")}))
            .await;
        bot.dispatch("GUILD_CREATE", channel_guild()).await;
        rest.reply(CHANNEL, Ok(json!([hook(900)])));
        Self {
            bot,
            rest,
            app,
            web,
        }
    }
    fn mode(&self, mode: &'static str) {
        self.app
            .put_lock(200, USER, OWNER, None, mode, false)
            .unwrap();
    }
    async fn send(&self, m: Value) -> Vec<Call> {
        self.bot.dispatch(CREATE, m).await;
        self.rest.take()
    }
    fn attachment(&self, name: &str, data: Vec<u8>, kind: &str) -> Value {
        let url = format!("https://cdn.discordapp.com/attachments/1/2/{name}");
        let size = data.len();
        self.web.put(&url, data, kind);
        json!({"filename":name,"size":size,"content_type":kind,"url":url})
    }
    async fn attached(&self, mid: u64, text: &str, items: Vec<Value>) -> Vec<Call> {
        let mut m = msg(mid, text);
        m["attachments"] = json!(items);
        self.send(m).await
    }
}

#[tokio::test]
async fn test_locked_messages_are_reposted_in_uwu_as_the_person() {
    let r = Rig::new().await;
    let mut m = msg(1, "hola, no lo sé <@1>");
    m["flags"] = json!(4096);
    let calls = r.send(m).await;
    assert_eq!(calls[0].method, Method::Delete);
    let v = body(&calls);
    assert_eq!(v["content"], seal("hola, no lo sé <@1>", "uwu", &[]));
    assert_eq!(v["username"], "Pwepe");
    assert_eq!(v["allowed_mentions"]["parse"], json!([]));
    assert_eq!(v["flags"], 4096);
    assert!(
        v["avatar_url"]
            .as_str()
            .unwrap()
            .starts_with("https://cdn.discordapp.com/")
    );
    let calls = r.send(msg(2, "otra vez")).await;
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1].path, HOOK);
}
#[tokio::test]
async fn test_what_is_left_alone() {
    let r = Rig::new().await;
    let mut unknown = msg(6, "hola");
    unknown["guild_id"] = json!("201");
    let mut external = msg(7, "hola");
    external["webhook_id"] = json!("5");
    external["author"] = user(77, "Otra");
    for m in [
        message("hola"),
        msg(2, ",uwulocks"),
        msg(3, "<@999>"),
        msg(4, ""),
        unknown,
        external,
    ] {
        assert!(r.send(m).await.is_empty())
    }
    r.bot.dispatch("GUILD_CREATE", guild(200)).await;
    assert!(r.send(msg(8, "hola")).await.is_empty());
}
#[tokio::test]
async fn test_replies_keep_a_link_and_an_old_webhook_is_reused() {
    let r = Rig::new().await;
    let mut m = msg(1, "vale");
    m["type"] = json!(19);
    m["message_reference"] = json!({"message_id":"9"});
    m["referenced_message"] = json!({"author":user(1,"Ana_")});
    let calls = r.send(m).await;
    assert_eq!(
        body(&calls)["content"],
        format!(
            "-# ↪ [respuesta a Ana\\_](<https://discord.com/channels/200/300/9>)\n{}",
            seal("vale", "uwu", &[])
        )
    );
    assert_eq!(calls.iter().filter(|c| c.path == CHANNEL).count(), 1);
}
#[tokio::test]
async fn test_a_deleted_webhook_is_replaced() {
    let r = Rig::new().await;
    r.send(msg(1, "hola")).await;
    r.rest.reply(HOOK, Err(Error::Http(404, 10015)));
    r.rest.reply(CHANNEL, Ok(json!([])));
    r.rest.reply(CHANNEL, Ok(hook(901)));
    let calls = r.send(msg(2, "hola")).await;
    assert_eq!(posts(&calls)[1].path, "webhooks/901/t?wait=true");
    assert_eq!(
        calls.iter().filter(|c| c.method == Method::Delete).count(),
        1
    );
}
#[tokio::test]
async fn test_missing_webhook_retries_only_the_unsent_chunk() {
    let r = Rig::new().await;
    r.rest.reply(HOOK, Ok(json!({"id":"123"})));
    r.rest.reply(HOOK, Err(Error::Http(404, 10015)));
    r.rest.reply(CHANNEL, Ok(json!([hook(901)])));
    let m = msg(2, &"hola ".repeat(440));
    let calls = r.send(m.clone()).await;
    let sends = posts(&calls);
    assert_eq!(sends[1].data(), sends[2].data());
    assert_ne!(sends[0].data(), sends[1].data());
    assert_eq!(
        id(&r.bot.context(CREATE, m).reference().unwrap()["message_id"]),
        Some(123)
    );
}
#[tokio::test]
async fn test_a_failed_repost_does_not_keep_the_original() {
    let r = Rig::new().await;
    r.rest.reply(HOOK, Err(Error::Http(403, 1)));
    assert!(deleted(&r.send(msg(2, "hola")).await, 2));
    assert_eq!(
        r.bot.context(CREATE, msg(2, "hola")).reference().unwrap()["message_id"],
        "2"
    );
}
#[tokio::test]
async fn test_nothing_is_posted_if_the_original_cannot_be_deleted() {
    let r = Rig::new().await;
    for (i, code) in [(1, 403), (2, 404)] {
        r.rest.reply(
            &format!("channels/300/messages/{i}"),
            Err(Error::Http(code, 1)),
        );
        assert_eq!(r.send(msg(i, "hola")).await.len(), 1)
    }
}
#[tokio::test(start_paused = true)]
async fn test_the_original_is_deleted_before_anything_is_posted() {
    let r = Rig::new().await;
    r.rest
        .reply("channels/300/messages/1", Err(Error::Http(500, 0)));
    let calls = r.send(msg(1, "hola")).await;
    assert!(calls[..2].iter().all(|c| c.method == Method::Delete));
    assert_eq!(posts(&calls).len(), 1);
    let mut g = guild(200);
    g["roles"][0]["permissions"] = json!("11264");
    r.bot.dispatch("GUILD_CREATE", g).await;
    let calls = r.send(msg(2, "hola")).await;
    assert_eq!(calls.len(), 1);
    assert!(deleted(&calls, 2));
}
#[tokio::test]
async fn test_commands_do_not_evade_the_lock() {
    let r = Rig::with(config(), |b| {
        b.command(Command::new("ask", |_| async { Ok(()) }))
    })
    .await;
    for (i, head) in [
        ",ask ",
        ",ask\n",
        "<@999> ",
        "MAT-473, ",
        ", ask ",
        ",noexiste ",
    ]
    .iter()
    .enumerate()
    {
        let text = format!("{head}hola");
        let expected = if i < 4 {
            format!("{head}{}", seal("hola", "uwu", &[]))
        } else {
            seal(&text, "uwu", &[])
        };
        let calls = r.send(msg(i as u64 + 1, &text)).await;
        assert_eq!(body(&calls)["content"], expected);
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_the_bot_replies_to_the_repost() {
    let r = Rig::with(config(), |b| {
        b.command(Command::new("ask", |ctx| async move {
            assert_eq!(ctx.raw["content"], ",ask hola");
            ctx.reply("hola perro").await?;
            Ok(())
        }))
    })
    .await;
    for n in 1..=20 {
        let calls = r.send(msg(n, ",ask hola")).await;
        let last = calls.last().unwrap();
        assert_eq!(last.path, "channels/300/messages");
        assert_eq!(last.data()["content"], seal("hola perro", "uwu", &[]));
        assert_eq!(
            id(&last.data()["message_reference"]["message_id"]),
            Some(9999 + 2 * n)
        );
    }
}
