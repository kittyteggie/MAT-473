//! uwulock.py: un webhook por canal padre y vistas previas temporales.
use crate::{list, s, text};
use indexmap::IndexMap;
use parking_lot::Mutex;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};
use tagbot_discord::{Bot, Error, Out, Result, Value, id, json, messages};
use tagbot_uwu::seal_short;
use tokio::{
    sync::{Mutex as AsyncMutex, OnceCell},
    time::{Instant, sleep},
};

struct Hook {
    id: u64,
    token: String,
}
type Slot = Arc<AsyncMutex<Option<Arc<Hook>>>>;
#[derive(Default)]
pub struct Hooks {
    slots: Mutex<HashMap<u64, (Slot, Instant)>>,
    mine: Mutex<HashMap<u64, (u64, Instant)>>,
}
impl Hooks {
    pub fn owns(&self, h: u64) -> bool {
        self.mine.lock().contains_key(&h)
    }
    pub fn prune(&self, keep: &dyn Fn(u64, Instant) -> bool) {
        // No sustituir el mutex que descubre el webhook mientras haya usuarios.
        let mut slots = self.slots.lock();
        slots.retain(|&parent, (slot, last)| Arc::strong_count(slot) > 1 || keep(parent, *last));
        self.mine
            .lock()
            .retain(|_, (parent, last)| slots.contains_key(parent) && keep(*parent, *last));
    }
    async fn get(&self, bot: &Bot, parent: u64, failed: Option<u64>) -> Result<Arc<Hook>> {
        let slot = {
            let mut slots = self.slots.lock();
            let (slot, last) = slots
                .entry(parent)
                .or_insert_with(|| (Slot::default(), Instant::now()));
            *last = Instant::now();
            slot.clone()
        };
        let mut current = slot.lock().await;
        if let Some(h) = current.as_ref()
            && Some(h.id) != failed
        {
            self.mine.lock().insert(h.id, (parent, Instant::now()));
            return Ok(h.clone());
        }
        *current = None;
        let me = id(&bot.cache().me()["id"]).ok_or(Error::Input)?;
        let hooks = bot.rest().webhooks(parent).await?;
        let parse = |v: &Value| -> Option<Hook> {
            let token = v["token"].as_str()?.to_owned();
            (!token.is_empty()).then_some(Hook {
                id: id(&v["id"])?,
                token,
            })
        };
        let found = list(&hooks)
            .iter()
            .filter(|h| id(&h["user"]["id"]) == Some(me))
            .find_map(parse);
        let hook = Arc::new(match found {
            Some(h) => h,
            None => parse(&bot.rest().create_webhook(parent, "TagBot uwu").await?)
                .ok_or(Error::Input)?,
        });
        self.mine.lock().insert(hook.id, (parent, Instant::now()));
        *current = Some(hook.clone());
        Ok(hook)
    }
}

struct Stage {
    bot: Bot,
    channel: u64,
    id: u64,
    hook: Arc<Hook>,
    thread: Option<u64>,
    keep: bool,
}
impl Drop for Stage {
    fn drop(&mut self) {
        if !self.keep {
            let path = format!("channels/{}/messages/{}", self.channel, self.id);
            let rest = self.bot.rest().clone();
            self.bot.spawn(async move {
                let _ = rest.delete(path).await;
            });
        }
    }
}
type Previews = HashMap<String, Arc<OnceCell<Vec<Value>>>>;
pub struct Sender<'a> {
    bot: &'a Bot,
    hooks: &'a Hooks,
    parent: u64,
    thread: Option<u64>,
    options: Value,
    staged: Mutex<IndexMap<String, Stage>>,
    previews: Mutex<Previews>,
}
impl<'a> Sender<'a> {
    pub async fn new(bot: &'a Bot, hooks: &'a Hooks, m: &Value, mode: &str) -> Result<Self> {
        let c = id(&m["channel_id"]).ok_or(Error::Input)?;
        let channel = bot.cache().channel(c).ok_or(Error::Input)?;
        let thread = matches!(channel["type"].as_u64(), Some(10..=12)).then_some(c);
        let parent = if thread.is_some() {
            id(&channel["parent_id"]).ok_or(Error::Input)?
        } else {
            c
        };
        hooks.get(bot, parent, None).await?;
        let user = messages::user_data(&m["author"], &m["member"], id(&m["guild_id"]));
        let username = text::webhook_username(&seal_short(s(&user["nick"]), mode));
        let options = json!({"username":username,"avatar_url":user["avatar"],"allowed_mentions":{"parse":[],"replied_user":false},"flags":m["flags"].as_u64().unwrap_or(0)&4096});
        Ok(Self {
            bot,
            hooks,
            parent,
            thread,
            options,
            staged: Mutex::default(),
            previews: Mutex::default(),
        })
    }
    async fn post(&self, mut out: Out) -> Result<(u64, Arc<Hook>)> {
        out.body
            .as_object_mut()
            .ok_or(Error::Input)?
            .extend(self.options.as_object().ok_or(Error::Input)?.clone());
        let mut hook = self.hooks.get(self.bot, self.parent, None).await?;
        let mut result = self
            .bot
            .rest()
            .webhook(hook.id, &hook.token, self.thread, None, Some(out.clone()))
            .await;
        if result.as_ref().is_err_and(Error::not_found) {
            hook = self.hooks.get(self.bot, self.parent, Some(hook.id)).await?;
            result = self
                .bot
                .rest()
                .webhook(hook.id, &hook.token, self.thread, None, Some(out))
                .await;
        }
        Ok((id(&result?["id"]).ok_or(Error::Input)?, hook))
    }
    pub async fn send(&self, out: Out) -> Result<u64> {
        self.post(out).await.map(|r| r.0)
    }
    pub async fn preview(&self, url: &str) -> Vec<Value> {
        // Un paréntesis sin escapar cerraría el enlace y dejaría texto sin revisar.
        if url.contains(['(', ')', '\\', '[', ']', '<', '>']) {
            return vec![];
        }
        let cell = self
            .previews
            .lock()
            .entry(url.to_owned())
            .or_default()
            .clone();
        cell.get_or_init(|| async {
            let Ok((mid, hook)) = self.post(format!("[gif]({url})").into()).await else {
                return vec![];
            };
            self.staged.lock().insert(
                url.into(),
                Stage {
                    bot: self.bot.clone(),
                    channel: self.thread.unwrap_or(self.parent),
                    id: mid,
                    hook: hook.clone(),
                    thread: self.thread,
                    keep: false,
                },
            );
            for seconds in [1, 2] {
                sleep(Duration::from_secs(seconds)).await;
                let Ok(m) = self
                    .bot
                    .rest()
                    .webhook(hook.id, &hook.token, self.thread, Some(mid), None)
                    .await
                else {
                    break;
                };
                if !list(&m["embeds"]).is_empty() {
                    return list(&m["embeds"]).to_vec();
                }
            }
            vec![]
        })
        .await
        .clone()
    }
    pub async fn finish(&self, kept: &HashSet<String>, hidden: &HashSet<String>) -> Option<u64> {
        let staged = std::mem::take(&mut *self.staged.lock());
        let mut first = None;
        for (url, mut stage) in staged {
            if kept.contains(&url) {
                first.get_or_insert(stage.id);
                stage.keep = true;
                if !hidden.contains(&url) {
                    let _ = self
                        .bot
                        .rest()
                        .webhook(
                            stage.hook.id,
                            &stage.hook.token,
                            stage.thread,
                            Some(stage.id),
                            Some(url.into()),
                        )
                        .await;
                }
            } else {
                // Borrar con el token original incluso si acabamos de perder permisos.
                // Si desapareció el webhook queda la ruta del canal como alternativa.
                let mut path = format!(
                    "webhooks/{}/{}/messages/{}",
                    stage.hook.id, stage.hook.token, stage.id
                );
                if let Some(t) = stage.thread {
                    path.push_str(&format!("?thread_id={t}"));
                }
                stage.keep = self.bot.rest().delete(path).await.is_ok();
                if !stage.keep {
                    let path = format!("channels/{}/messages/{}", stage.channel, stage.id);
                    stage.keep = self.bot.rest().delete(path).await.is_ok();
                }
            }
        }
        first
    }
}
