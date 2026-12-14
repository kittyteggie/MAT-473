//! Dobles de Discord para los cogs, como en tests/test_bot.py y test_uwulock.py.
use crate::{Backend, Bot, Builder, Error, File, Method, Rest, Result, Value, json, string};
use parking_lot::Mutex;
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

#[derive(Clone, Debug)]
pub struct Call {
    pub method: Method,
    pub path: String,
    pub body: Value,
    pub files: Vec<File>,
    pub authenticated: bool,
}
impl Call {
    pub fn data(&self) -> &Value {
        if self.path.starts_with("interactions/") {
            &self.body["data"]
        } else {
            &self.body
        }
    }
    pub fn ephemeral(&self) -> bool {
        self.data()["flags"].as_u64().unwrap_or_default() & 64 != 0
    }
}
#[derive(Default)]
struct Log {
    delay: std::time::Duration,
    calls: Vec<Call>,
    replies: HashMap<String, VecDeque<Result<Value>>>,
    next: u64,
    members: HashMap<u64, Vec<Value>>,
}
#[derive(Clone, Default)]
pub struct Recorder(Arc<Mutex<Log>>);
impl Recorder {
    /// Latencia por solicitud para reproducir esperas y carreras sin red.
    pub fn set_latency(&self, delay: std::time::Duration) {
        self.0.lock().delay = delay;
    }
    pub(crate) fn latency(&self) -> std::time::Duration {
        self.0.lock().delay
    }

    pub fn calls(&self) -> Vec<Call> {
        self.0.lock().calls.clone()
    }
    pub fn take(&self) -> Vec<Call> {
        std::mem::take(&mut self.0.lock().calls)
    }
    pub fn reply(&self, path: &str, result: Result<Value>) {
        self.0
            .lock()
            .replies
            .entry(path.into())
            .or_default()
            .push_back(result)
    }
    pub fn members(&self, guild: u64, rows: Vec<Value>) {
        self.0.lock().members.insert(guild, rows);
    }
    pub(crate) fn query(&self, guild: u64, query: &str, limit: u8) -> Vec<Value> {
        self.0
            .lock()
            .members
            .get(&guild)
            .into_iter()
            .flatten()
            .filter(|v| {
                [
                    &v["user"]["username"],
                    &v["user"]["global_name"],
                    &v["nick"],
                ]
                .iter()
                .any(|s| string(s).starts_with(query))
            })
            .take(limit as usize)
            .cloned()
            .collect()
    }
    pub(crate) fn respond(
        &self,
        method: Method,
        path: String,
        body: Value,
        files: Vec<File>,
        authenticated: bool,
    ) -> Result<Value> {
        let mut log = self.0.lock();
        log.calls.push(Call {
            method,
            path: path.clone(),
            body: body.clone(),
            files,
            authenticated,
        });
        if let Some(r) = log.replies.get_mut(&path).and_then(VecDeque::pop_front) {
            return r;
        }
        if method == Method::Get {
            if path.contains("/messages?") || path.ends_with("/webhooks") {
                return Ok(json!([]));
            }
            if path == "users/@me" {
                return Ok(user(999, "TagBot"));
            }
            return Err(Error::Http(404, 10008));
        }
        if matches!(method, Method::Delete | Method::Put) || path.ends_with("/typing") {
            return Ok(Value::Null);
        }
        log.next += 1;
        let callback = path.starts_with("interactions/");
        if callback && !matches!(body["type"].as_u64(), Some(4 | 7)) {
            return Ok(Value::Null);
        }
        let mut msg = if callback { body["data"].clone() } else { body };
        if msg.is_object() {
            let mid = if method == Method::Patch {
                path.split('?')
                    .next()
                    .and_then(|p| p.rsplit('/').next())
                    .and_then(|n| n.parse().ok())
            } else {
                None
            };
            msg["id"] = json!(mid.unwrap_or(10_000 + log.next).to_string());
            msg["channel_id"] = json!(
                path.strip_prefix("channels/")
                    .and_then(|p| p.split('/').next())
                    .unwrap_or("300")
            );
        }
        if callback {
            Ok(json!({"resource":{"message":msg}}))
        } else {
            Ok(msg)
        }
    }
}
impl Builder {
    pub fn test(self) -> Result<(Bot, Recorder)> {
        let recorder = Recorder::default();
        let bot = self.build(Rest(Backend::Fake(recorder.clone())))?;
        Ok((bot, recorder))
    }
}
pub fn user(id: u64, name: &str) -> Value {
    json!({"id":id.to_string(),"username":name,"discriminator":"0","avatar":null,"bot":false})
}
pub fn member(u: Value) -> Value {
    json!({"user":u,"roles":[]})
}
pub fn channel(id: u64, name: &str) -> Value {
    json!({"id":id.to_string(),"name":name,"type":0,"permission_overwrites":[]})
}
pub fn guild(id: u64) -> Value {
    json!({"id":id.to_string(),"owner_id":"1","name":"Servidor","premium_tier":0,
    "roles":[{"id":id.to_string(),"permissions":"3072"}],"members":[member(user(999,"TagBot"))],"channels":[channel(300,"general")]})
}
pub fn message(content: &str) -> Value {
    json!({"id":"100","author":user(42,"Ana"),"channel_id":"300","guild_id":"200","member":{"roles":[]},"type":0,"content":content,"mentions":[],"attachments":[]})
}
pub fn interaction(kind: u8, data: Value) -> Value {
    json!({"id":"101","type":kind,"application_id":"999","token":"test","member":member(user(42,"Ana")),"channel_id":"300","guild_id":"200","data":data})
}
pub fn slash(name: &str, options: Vec<Value>) -> Value {
    interaction(2, json!({"type":1,"name":name,"options":options}))
}
pub fn click(message: u64, custom_id: &str) -> Value {
    let mut i = interaction(3, json!({"component_type":2,"custom_id":custom_id}));
    i["message"] = json!({"id":message.to_string()});
    i
}
