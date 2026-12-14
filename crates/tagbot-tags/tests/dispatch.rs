//! Pruebas de tagbot/tags.py con el enrutador real y transporte local.
use anyhow::Result;
use futures::future::BoxFuture;
use parking_lot::Mutex;
use std::{sync::Arc, time::Duration};
use tagbot_app::{
    App, Config,
    ports::{Help, Sealer},
    services::TagHttp,
};
use tagbot_core::{Tag, TagError};
use tagbot_discord::{
    Bot, Context, Delivery, Error, Out, Result as DiscordResult, Value, json, testkit::*, ui::row,
};
use tagbot_net::{Download, FetchOptions};
#[path = "cases/commands.rs"]
mod commands;
#[path = "cases/games.rs"]
mod games;
#[path = "cases/media.rs"]
mod media;
#[path = "cases/menus.rs"]
mod menus;

const CLICK: &str = "INTERACTION_CREATE";
const MESSAGE: &str = "MESSAGE_CREATE";
const KERT: u64 = 100000000000000001;
const CDN: &str = "https://cdn.discordapp.com/attachments/1/2/image.png?ex=ffffffff&hm=new";
const EXPIRED: &str = "https://cdn.discordapp.com/attachments/1/2/image.png?ex=1&hm=old";
const REFRESH: &str = "attachments/refresh-urls";
#[derive(Default)]
struct Mock {
    calls: Mutex<Vec<(String, usize)>>,
    sealed: Mutex<Vec<(Delivery, bool)>>,
}
impl Help for Mock {
    fn help_embed(&self, _: &Bot, g: Option<u64>, topic: &str) -> DiscordResult<Value> {
        assert_eq!((g, topic), (Some(200), "tags"));
        Ok(json!({"title":"🏷️ Tags"}))
    }
    fn commands_text(&self, _: &Bot, _: u64) -> DiscordResult<String> {
        unreachable!()
    }
}
impl Sealer for Mock {
    fn seal<'a>(
        &'a self,
        _: &'a Context,
        d: Delivery,
        o: Out,
        _: &'static str,
        files: bool,
    ) -> BoxFuture<'a, DiscordResult<Vec<Out>>> {
        self.sealed.lock().push((d, files));
        Box::pin(async move { Ok(vec![o]) })
    }
}
impl TagHttp for Mock {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        opts: FetchOptions,
    ) -> BoxFuture<'a, tagbot_core::Result<Download>> {
        Box::pin(async move {
            self.calls.lock().push((url.into(), opts.limit));
            if url.contains("/slow") {
                tokio::time::sleep(Duration::from_millis(1600)).await;
            }
            if url.contains("/large") {
                return Err(TagError::download_too_large(url));
            }
            if url.ends_with("/gone") {
                return Err(TagError::new("El archivo ya no está accesible."));
            }
            if url.ends_with("/json") {
                return Ok(Download::new(
                    json!({"posted":opts.data_json,"query":opts.query}).to_string(),
                    url,
                    200,
                    "application/json",
                ));
            }
            if url.ends_with("/html") {
                return Ok(Download::new(
                    "<p>Hola &amp; mundo</p>",
                    url,
                    200,
                    "text/html",
                ));
            }
            if url.ends_with(".json") {
                return Ok(Download::new(
                    r#"{"nuevo":"hola","incompatible":"{python:1}"}"#,
                    url,
                    200,
                    "application/json",
                ));
            }
            Ok(Download::new("image", url, 200, "image/png"))
        })
    }
}

struct Test {
    app: Arc<App>,
    bot: Bot,
    rest: Recorder,
    mock: Arc<Mock>,
}
impl Test {
    async fn new() -> Result<Self> {
        Self::with(App::memory(Config::default())?).await
    }
    async fn with(app: Arc<App>) -> Result<Self> {
        Self::with_http(app, None).await
    }
    async fn with_http(app: Arc<App>, http: Option<Arc<dyn TagHttp>>) -> Result<Self> {
        let mut b = app.builder();
        let mock = Arc::new(Mock::default());
        b.state::<Arc<dyn TagHttp>>(http.unwrap_or_else(|| mock.clone()));
        b.state::<Arc<dyn Help>>(mock.clone());
        b.state::<Arc<dyn Sealer>>(mock.clone());
        tagbot_tags::install(&mut b, &app)?;
        let (bot, rest) = b.test()?;
        bot.dispatch("READY", json!({"user":user(999,"TagBot")}))
            .await;
        bot.dispatch("GUILD_CREATE", guild(200)).await;
        Ok(Self {
            app,
            bot,
            rest,
            mock,
        })
    }
    async fn manager(&self, yes: bool) {
        let mut g = guild(200);
        if yes {
            g["owner_id"] = json!("42")
        }
        self.bot.dispatch("GUILD_CREATE", g).await;
    }
    fn tag(&self, name: &str, source: &str) -> Result<Tag> {
        self.create(name, source, 42)
    }
    fn create(&self, name: &str, source: &str, owner: u64) -> Result<Tag> {
        Ok(self
            .app
            .store
            .create(200, name, source, owner, None, false)?)
    }
    fn alias(&self, name: &str, target: &Tag) -> Result<Tag> {
        Ok(self
            .app
            .store
            .create(200, name, "", 42, Some(&target.id), false)?)
    }
    fn get(&self, name: &str) -> Tag {
        self.app.store.get(200, name).unwrap()
    }
    fn import(&self, payload: Value) -> Result<()> {
        self.app
            .import_tags(&serde_json::to_vec(&payload)?, 200, 42, false)?;
        Ok(())
    }
    async fn event(&self, kind: &str, data: Value) -> Vec<Call> {
        self.bot.dispatch(kind, data).await;
        self.rest.take()
    }
    async fn msg(&self, m: Value) -> Call {
        self.event(MESSAGE, m).await.pop().unwrap()
    }
    async fn cmd(&self, content: &str) -> Call {
        self.msg(message(content)).await
    }
    async fn interact(&self, i: Value) -> Vec<Call> {
        self.event(CLICK, i).await
    }
    async fn one(&self, i: Value) -> Call {
        let mut calls = self.interact(i).await;
        assert_eq!(calls.len(), 1, "{calls:?}");
        calls.pop().unwrap()
    }
    async fn finish(self) -> Result<()> {
        self.bot.shutdown().await;
        Ok(())
    }
}
fn sub(name: &str, options: Vec<Value>) -> Value {
    slash("tag", vec![json!({"name":name,"type":1,"options":options})])
}
fn show(name: &str) -> Value {
    sub("show", vec![json!({"name":"name","type":3,"value":name})])
}
fn choose(mid: u64, custom: &str, value: &str) -> Value {
    let mut i = click(mid, custom);
    i["data"]["values"] = json!([value]);
    i["data"]["component_type"] = json!(3);
    i
}
fn other(mut i: Value) -> Value {
    i["member"]["user"] = user(77, "Luis");
    i
}
fn submit(modal: &Call, values: &[(&str, &str)], mid: Option<u64>) -> Value {
    let fields: Vec<_> = values
        .iter()
        .map(|(key, value)| row(vec![json!({"type":4,"custom_id":key,"value":value})]))
        .collect();
    let mut i = interaction(
        5,
        json!({"custom_id":modal.data()["custom_id"],"components":fields}),
    );
    if let Some(mid) = mid {
        i["message"] = json!({"id":mid.to_string()})
    }
    i
}
fn embed(c: &Call) -> &Value {
    &c.data()["embeds"][0]
}
fn desc(c: &Call) -> &str {
    embed(c)["description"].as_str().unwrap()
}
fn text(c: &Call) -> &str {
    c.data()["content"].as_str().unwrap()
}
fn controls(c: &Call, n: usize) -> &[Value] {
    c.data()["components"][n]["components"].as_array().unwrap()
}
fn reply(command: &str, content: &str) -> Value {
    let mut m = message(command);
    m["message_reference"] = json!({"channel_id":"300","guild_id":"200","message_id":"555"});
    m["referenced_message"] = message(content);
    m
}

#[tokio::test]
async fn python_reference() -> Result<()> {
    let t = Test::new().await?;
    let cases: Value = serde_json::from_str(include_str!("golden/cases.json"))?;
    for v in cases["shows"].as_array().unwrap() {
        let name = v["name"].as_str().unwrap();
        let tag = t.tag(name, v["source"].as_str().unwrap())?;
        if v["old"] == true {
            t.app
                .store
                .db()
                .lock()
                .execute("UPDATE tags SET imported=1 WHERE id=?", [tag.id])?;
        }
        let mut m = message(&format!(",t show {name} amigo mío"));
        m["member"]["nick"] = json!("Anita");
        let out = t.msg(m).await;
        assert_eq!(out.data()["content"], v["content"], "{name}");
        assert_eq!(!out.files.is_empty(), v["file"] == true);
    }
    for (i, v) in cases["replies"].as_array().unwrap().iter().enumerate() {
        let name = format!("r{i}");
        let mut m = reply(&format!(",t add {name}"), "");
        let files: Vec<_> = (0..v["count"].as_u64().unwrap())
            .map(|i| json!({"url":format!("https://cdn.discordapp.com/attachments/1/{i}/a.png")}))
            .collect();
        let target = &mut m["referenced_message"];
        if v["forward"] == true {
            target["message_snapshots"] =
                json!([{"message":{"content":v["text"],"attachments":files}}]);
        } else {
            target["content"] = v["text"].clone();
            target["attachments"] = json!(files);
        }
        if v["embed"] == true {
            target["embeds"] = json!([{"description":" Hola del bot "}])
        }
        let out = t.msg(m).await;
        if v["expected"] == "" {
            assert!(desc(&out).contains("no tiene texto ni archivos"))
        } else {
            assert_eq!(t.get(&name).content, v["expected"])
        }
    }
    t.finish().await
}
