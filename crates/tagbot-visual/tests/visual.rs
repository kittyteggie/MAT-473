//! Integración sin red externa de imagecmds.py y mediacmds.py.
#[path = "cases/images.rs"]
mod images;
#[path = "cases/media.rs"]
mod media;

use futures::future::BoxFuture;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};
use tagbot_app::{App, Config, services::TagHttp};
use tagbot_core::TagError;
use tagbot_discord::{Bot, Context, Error, Value, json, testkit::*};
use tagbot_net::{Download, FetchOptions};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfixture-image";
const EVENT: &str = "MESSAGE_CREATE";
const URL: &str = "https://example.org/photo.png";

#[derive(Default)]
struct Http {
    calls: Mutex<Vec<(String, usize)>>,
    replies: Mutex<VecDeque<tagbot_core::Result<Download>>>,
    delay: Duration,
}

impl Http {
    fn enqueue(&self, result: tagbot_core::Result<Download>) {
        self.replies.lock().unwrap().push_back(result)
    }
    fn urls(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|x| x.0.clone())
            .collect()
    }
}

impl TagHttp for Http {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        options: FetchOptions,
    ) -> BoxFuture<'a, tagbot_core::Result<Download>> {
        Box::pin(async move {
            self.calls.lock().unwrap().push((url.into(), options.limit));
            let result = self
                .replies
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Ok(Download::new(PNG, url, 200, "image/png")));
            if !self.delay.is_zero() {
                tokio::time::sleep(self.delay).await
            }
            result
        })
    }
}

fn attachment(url: &str, mime: &str) -> Value {
    json!({"filename":"x.png","content_type":mime,"url":url})
}

fn attached(command: &str, url: &str, mime: &str) -> Value {
    let mut msg = message(command);
    msg["attachments"] = json!([attachment(url, mime)]);
    msg
}

fn reply(command: &str, target: Value) -> Value {
    let mut msg = message(command);
    msg["message_reference"] = json!({"message_id":"5","channel_id":"300"});
    msg["referenced_message"] = target;
    msg["type"] = json!(19);
    msg
}

async fn setup(state: &Arc<App>, http: Option<Arc<Http>>) -> anyhow::Result<(Bot, Recorder)> {
    let mut builder = state.builder();
    tagbot_visual::install(&mut builder, state)?;
    if let Some(http) = http {
        builder.state::<Arc<dyn TagHttp>>(http);
    }
    let (bot, rest) = builder.test()?;
    bot.dispatch("READY", json!({"user":user(999,"TagBot"),"guilds":[]}))
        .await;
    let mut g = guild(200);
    g["roles"][0]["permissions"] = json!("68608");
    g["premium_tier"] = json!(2);
    bot.dispatch("GUILD_CREATE", g).await;
    rest.take();
    Ok((bot, rest))
}

async fn dispatch(bot: &Bot, rest: &Recorder, msg: Value) -> Call {
    bot.dispatch(EVENT, msg).await;
    let calls = rest.take();
    calls
        .iter()
        .rev()
        .find(|c| c.path == "channels/300/messages")
        .unwrap_or_else(|| panic!("{calls:?}"))
        .clone()
}
fn embed(call: &Call) -> &Value {
    &call.data()["embeds"][0]
}
fn contains(call: &Call, s: &str) {
    assert!(
        embed(call)["description"]
            .as_str()
            .unwrap_or_default()
            .contains(s),
        "esperaba {s} en {:?}",
        call.data()
    )
}
