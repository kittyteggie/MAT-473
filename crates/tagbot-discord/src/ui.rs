//! Componentes de tagbot/pagination.py, tagviews.py y votes.py.
use crate::{
    Bot, CancellationToken, Context, Error, Handler, Out, Result, Value, handler, id, json,
};
use futures::future::BoxFuture;
use parking_lot::Mutex;
use regex::Regex;
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::time::Instant;

pub fn row(items: Vec<Value>) -> Value {
    json!({"type":1,"components":items})
}
pub fn button(custom_id: &str, label: &str, style: u8) -> Value {
    json!({"type":2,"style":style,"label":label,"custom_id":custom_id})
}
pub fn link(url: &str, label: &str) -> Value {
    json!({"type":2,"style":5,"label":label,"url":url})
}
pub fn select(custom_id: &str, options: Vec<Value>) -> Value {
    json!({"type":3,"custom_id":custom_id,"options":options})
}
pub fn user_select(custom_id: &str) -> Value {
    json!({"type":5,"custom_id":custom_id})
}
pub fn channel_select(custom_id: &str) -> Value {
    json!({"type":8,"custom_id":custom_id})
}
pub fn text_input(custom_id: &str, label: &str, paragraph: bool) -> Value {
    json!({"type":4,"style":if paragraph{2}else{1},"label":label,"custom_id":custom_id})
}
type Check = Box<dyn Fn(Context) -> BoxFuture<'static, Result<bool>> + Send + Sync>;
type Timeout = Box<dyn Fn(Bot, u64) -> BoxFuture<'static, Result> + Send + Sync>;
type OnError = Box<dyn Fn(Context, Error) -> BoxFuture<'static, Result> + Send + Sync>;
pub struct View {
    items: HashMap<String, Handler>,
    check: Option<Check>,
    on_timeout: Option<Timeout>,
    on_error: Option<OnError>,
    timeout: Duration,
    concurrent: bool,
}
impl View {
    pub fn persistent<F, Fut>(f: F) -> Self
    where
        F: Fn(Context) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        Self::new(Duration::ZERO).item("*", f)
    }
    pub fn new(timeout: Duration) -> Self {
        Self {
            items: HashMap::new(),
            check: None,
            on_timeout: None,
            on_error: None,
            timeout,
            concurrent: false,
        }
    }
    pub fn item<F, Fut>(mut self, key: &str, f: F) -> Self
    where
        F: Fn(Context) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        self.items.insert(key.into(), handler(f));
        self
    }
    pub fn interaction_check<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(Context) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<bool>> + Send + 'static,
    {
        self.check = Some(Box::new(move |ctx| Box::pin(f(ctx))));
        self
    }
    pub fn on_timeout<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(Bot, u64) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        self.on_timeout = Some(Box::new(move |bot, message| Box::pin(f(bot, message))));
        self
    }
    pub fn on_error<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(Context, Error) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        self.on_error = Some(Box::new(move |ctx, e| Box::pin(f(ctx, e))));
        self
    }
    pub(crate) fn is_dynamic(&self) -> bool {
        self.items.contains_key("*")
    }
    pub fn concurrent(mut self) -> Self {
        self.concurrent = true;
        self
    }
}
#[derive(Hash, PartialEq, Eq, Clone)]
enum Key {
    Message(u64),
    Modal(String),
}
struct Entry {
    view: View,
    lock: tokio::sync::Mutex<()>,
    deadline: Mutex<Instant>,
    stop: CancellationToken,
}
impl Entry {
    async fn invoke(&self, ctx: Context, callback: &Handler, modal: bool) -> Result {
        if let Some(check) = &self.view.check
            && !check(ctx.clone()).await?
        {
            return Ok(());
        }
        if self.stop.is_cancelled() {
            return Ok(());
        }
        *self.deadline.lock() = Instant::now() + self.view.timeout;
        let _guard = if self.view.concurrent {
            None
        } else {
            Some(match self.lock.try_lock() {
                Ok(guard) => guard,
                Err(_) => {
                    ctx.defer(false).await?;
                    self.lock.lock().await
                }
            })
        };
        if self.stop.is_cancelled() {
            return Ok(());
        }
        if modal {
            self.stop.cancel()
        }
        callback(ctx).await
    }
}
#[derive(Default)]
pub(crate) struct Views(Mutex<HashMap<Key, Arc<Entry>>>);
pub(crate) struct DynamicItem {
    pub pattern: Regex,
    pub view: View,
}
impl Bot {
    pub fn attach(&self, message: u64, view: View) {
        self.track(Key::Message(message), view)
    }
    pub fn stop_view(&self, message: u64) {
        self.stop_key(&Key::Message(message))
    }
    fn stop_key(&self, key: &Key) {
        if let Some(e) = self.0.views.0.lock().remove(key) {
            e.stop.cancel()
        }
    }
    fn track(&self, key: Key, view: View) {
        if self.0.stop.is_cancelled() {
            return;
        }
        let e = Arc::new(Entry {
            deadline: Mutex::new(Instant::now() + view.timeout),
            view,
            lock: Default::default(),
            stop: self.0.stop.child_token(),
        });
        if let Some(old) = self.0.views.0.lock().insert(key.clone(), e.clone()) {
            old.stop.cancel()
        }
        self.resume_timeout(key, e);
    }
    fn resume_timeout(&self, key: Key, e: Arc<Entry>) {
        let weak = Arc::downgrade(&self.0);
        self.0.background.spawn(async move {
            loop {
                let next = *e.deadline.lock();
                tokio::select! {_=e.stop.cancelled()=>{},_=tokio::time::sleep_until(next)=>{}}
                let _guard = e.lock.lock().await;
                if !e.stop.is_cancelled() && *e.deadline.lock() > Instant::now() {
                    continue;
                }
                if let Some(bot) = weak.upgrade().map(Bot) {
                    tokio::select! {
                        biased;
                        _=bot.0.stop.cancelled()=>bot.stop_key(&key),
                        _=bot.finish_view(key.clone(), e.clone())=>{}
                    }
                }
                break;
            }
        });
    }
    async fn finish_view(&self, key: Key, e: Arc<Entry>) {
        let removed = {
            let mut map = self.0.views.0.lock();
            if !map.get(&key).is_some_and(|v| Arc::ptr_eq(v, &e)) {
                return;
            }
            map.remove(&key)
        };
        if removed.is_some() && !e.stop.is_cancelled() {
            e.stop.cancel();
            if let Key::Message(m) = key
                && let Some(cb) = &e.view.on_timeout
                && let Err(err) = cb(self.clone(), m).await
            {
                tracing::warn!(%err,"Falló la caducidad de la vista")
            }
        }
    }
    pub(crate) async fn component(&self, ctx: Context) -> Result {
        let modal = ctx.interaction_type() == Some(5);
        let key = if modal {
            Key::Modal(ctx.custom_id().into())
        } else {
            Key::Message(ctx.message_id().ok_or(Error::Input)?)
        };
        let entry = self.0.views.0.lock().get(&key).cloned();
        if let Some(e) = entry
            && let Some(cb) = e.view.items.get(ctx.custom_id())
        {
            return match (e.invoke(ctx.clone(), cb, modal).await, &e.view.on_error) {
                (Err(err), Some(f)) => f(ctx, err).await,
                (other, _) => other,
            };
        }
        if modal {
            return Ok(());
        }
        for item in &self.0.dynamic {
            if let Some(caps) = item.pattern.captures(ctx.custom_id()) {
                let mut args = json!({});
                for name in item.pattern.capture_names().flatten() {
                    if let Some(v) = caps.name(name) {
                        args[name] = json!(v.as_str())
                    }
                }
                let mut ctx = ctx.clone();
                ctx.args = args;
                if let Some(cb) = item.view.items.get("*") {
                    let result = async {
                        if let Some(check) = &item.view.check
                            && !check(ctx.clone()).await?
                        {
                            return Ok(());
                        }
                        cb(ctx.clone()).await
                    }
                    .await;
                    return match (result, &item.view.on_error) {
                        (Err(e), Some(f)) => f(ctx, e).await,
                        (result, _) => result,
                    };
                }
            }
        }
        Ok(())
    }
}
impl Context {
    pub async fn send_view(&self, out: impl Into<Out>, view: View) -> Result<Value> {
        let msg = self.send(out).await?;
        self.bot
            .attach(id(&msg["id"]).ok_or(Error::Http(0, 0))?, view);
        Ok(msg)
    }
    pub async fn open_modal<F, Fut>(
        &self,
        title: &str,
        inputs: Vec<Value>,
        timeout: Duration,
        f: F,
    ) -> Result
    where
        F: Fn(Context) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        let key = uuid::Uuid::new_v4().simple().to_string();
        let owner = self.user_id();
        let view = View::new(timeout)
            .item(&key, f)
            .interaction_check(move |c| async move { Ok(c.user_id() == owner) });
        let rows = inputs.into_iter().map(|i| row(vec![i])).collect::<Vec<_>>();
        self.bot.track(Key::Modal(key.clone()), view);
        let result = self
            .modal(json!({"title":title,"custom_id":key,"components":rows}))
            .await;
        if result.is_err() {
            self.bot.stop_key(&Key::Modal(key))
        }
        result
    }
}
