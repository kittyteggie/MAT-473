//! tagbot/web/__init__.py y server.py. El binario es dueño del puerto y del cierre.
use axum::{Router, http::StatusCode};
use futures::{StreamExt, future::join_all, stream};
use parking_lot::Mutex;
use py::{casefold, prefix};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    future::IntoFuture,
    sync::{Arc, LazyLock},
    time::Duration,
};
use tagbot_app::{App, services::TagHttp};
use tagbot_discord::{Bot, Builder, CancellationToken, Guild, Permissions, id, messages};
use tagbot_web::{
    WebStore,
    store::{self, OwnerId, Tag, TagRow},
};
use tokio::{
    sync::{Notify, Semaphore, watch},
    time::{Instant, sleep, timeout},
};
use tokio_util::task::TaskTracker;
mod assets;
mod cog;
mod feed;
mod index;
mod people;
mod py;
mod refresh;
mod render;
mod server;
mod social;
mod unfurl;

pub const VERSION: &str = env!("SITE_VERSION");
const PREFS: [&str; 5] = [
    "notify_all",
    "notify_comments",
    "notify_mentions",
    "notify_votes",
    "notify_follows",
];
static MENTION: LazyLock<Regex> = LazyLock::new(|| pattern(r"<@!?(\d{15,21})>"));
fn pattern(s: &str) -> Regex {
    Regex::new(s).expect("patrón fijo")
}
fn now() -> f64 {
    chrono::Utc::now().timestamp_micros() as f64 / 1e6
}
fn string(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn truth(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::String(s) => !s.is_empty(),
        Value::Number(n) => n.as_f64() != Some(0.),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}
fn merge(mut a: Value, b: Value) -> Value {
    if let (Some(a), Value::Object(b)) = (a.as_object_mut(), b) {
        a.extend(b)
    }
    a
}
fn token<const N: usize>() -> Result<String> {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(internal)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

#[derive(Clone, Debug)]
struct Fail(StatusCode, String);
type Result<T> = std::result::Result<T, Fail>;
fn fail(status: u16, message: impl Into<String>) -> Fail {
    Fail(
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        message.into(),
    )
}
fn internal(e: impl std::fmt::Display) -> Fail {
    tracing::error!("Fallo en la web: {e}");
    fail(500, "Algo falló. Prueba otra vez.")
}
impl From<store::StoreError> for Fail {
    fn from(e: store::StoreError) -> Self {
        match e {
            store::StoreError::Tag(t) => fail(400, t.message),
            e => internal(e),
        }
    }
}
impl From<tagbot_core::StoreError> for Fail {
    fn from(e: tagbot_core::StoreError) -> Self {
        match e {
            tagbot_core::StoreError::Tag(t) => fail(400, t.message),
            e => internal(e),
        }
    }
}
#[derive(Clone)]
struct Viewer {
    uid: u64,
    member: Arc<Value>,
    manager: bool,
}
type Timed<T> = (Instant, T);
type Shared = Arc<Site>;
pub struct Site {
    app: Arc<App>,
    bot: Bot,
    gid: u64,
    db: WebStore,
    tasks: TaskTracker,
    stop: CancellationToken,
    wake: Notify,
    http: Option<Arc<dyn TagHttp>>,
    renderer: Semaphore,
    refresh: refresh::Refresher,
    unfurl: unfurl::Unfurler,
    people: Arc<people::People>,
    feed: feed::Feed,
    rounds: Mutex<HashMap<String, social::Round>>,
    recent: Mutex<HashMap<(u64, String), Instant>>,
    throttle: Mutex<HashMap<(u64, &'static str), Instant>>,
    online: Mutex<HashMap<u64, Instant>>,
    collection_changes: Mutex<()>,
}
struct CommandWorkers(TaskTracker);

pub fn install(b: &mut Builder, state: &Arc<App>) -> tagbot_discord::Result {
    let settings = &state.config.web;
    if let Some(gid) = settings.guild_id.filter(|_| settings.enabled) {
        people::install(b, gid);
        b.state(CommandWorkers(TaskTracker::new()));
        b.state(WebStore::new(state.store.db()).map_err(tagbot_discord::Error::internal)?);
        b.command(tagbot_discord::Command::port("web", cog::web)?);
    }
    Ok(())
}
/// Enlaza antes de devolver. Cancelar el token y esperar el handle antes de cerrar el Store.
pub async fn start(
    bot: Bot,
    stop: CancellationToken,
) -> anyhow::Result<tokio::task::JoinHandle<std::io::Result<()>>> {
    let commands = bot.state::<CommandWorkers>()?.0.clone();
    let site = Site::new(bot)?;
    let cfg = &site.app.config.web;
    let listener = tokio::net::TcpListener::bind((cfg.host.as_str(), cfg.port)).await?;
    tracing::info!("Web en http://{} ({})", listener.local_addr()?, cfg.url);
    Ok(tokio::spawn(async move {
        let worker = site.clone();
        site.spawn(async move { worker.index_loop().await });
        let worker = site.clone();
        site.spawn(async move { worker.weekly_loop().await });
        let cancel = site.stop.clone();
        let server = axum::serve(listener, site.router()).with_graceful_shutdown(async move {
            stop.cancelled().await;
            cancel.cancel()
        });
        let result = drain(server.into_future(), &site.stop).await;
        // El plazo es para sockets lentos. Una tarea que ya toca SQLite tiene
        // que terminar incluso si desaparece su manejador o su cliente.
        commands.close();
        tokio::join!(site.close(), commands.wait());
        result
    }))
}
async fn drain(
    server: impl Future<Output = std::io::Result<()>>,
    stop: &CancellationToken,
) -> std::io::Result<()> {
    tokio::select! {
        result = server => result,
        _ = async { stop.cancelled().await; sleep(Duration::from_secs(5)).await } => {
            tracing::warn!("Se agotó el plazo de cierre de las conexiones web");
            Ok(())
        }
    }
}
impl Site {
    /// Para ensayos locales se puede montar el router sin iniciar el índice ni el resumen.
    pub fn new(bot: Bot) -> anyhow::Result<Shared> {
        let app = bot.state::<Arc<App>>()?.clone();
        let gid = app
            .config
            .web
            .guild_id
            .ok_or_else(|| anyhow::anyhow!("Falta WEB_GUILD_ID"))?;
        Ok(Arc::new(Self {
            gid,
            db: bot.state::<WebStore>()?.clone(),
            people: bot.state::<Arc<people::People>>()?.clone(),
            http: bot.try_state::<Arc<dyn TagHttp>>().cloned(),
            bot,
            app,
            tasks: TaskTracker::new(),
            stop: CancellationToken::new(),
            wake: Notify::new(),
            renderer: Semaphore::new(8),
            refresh: Default::default(),
            unfurl: Default::default(),

            feed: Default::default(),
            rounds: Default::default(),
            recent: Default::default(),
            throttle: Default::default(),
            online: Default::default(),
            collection_changes: Default::default(),
        }))
    }
    pub fn router(self: &Shared) -> Router {
        Router::new()
            .fallback(server::handle)
            .with_state(self.clone())
    }
    pub async fn close(&self) {
        self.stop.cancel();
        self.tasks.close();
        self.tasks.wait().await
    }
    fn spawn(&self, f: impl Future<Output = ()> + Send + 'static) {
        let stop = self.stop.clone();
        self.tasks.spawn(async move {
            tokio::select! {_ = stop.cancelled()=>(),_ = f=>()}
        });
    }
    async fn scan<T: Send + 'static>(
        self: &Shared,
        work: impl FnOnce(&Self) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let site = self.clone();
        self.tasks
            .spawn_blocking(move || work(&site))
            .await
            .map_err(internal)?
    }
    fn guild(&self) -> Result<Arc<Guild>> {
        self.bot.cache().guild(self.gid).ok_or_else(|| {
            fail(
                503,
                "El bot todavía se está conectando. Prueba en unos segundos.",
            )
        })
    }
    fn link(&self, path: &str) -> String {
        format!("{}{path}", self.app.config.web.url.trim_end_matches('/'))
    }
    fn tag_link(&self, name: &str) -> String {
        const SAFE: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
            .remove(b'-')
            .remove(b'_')
            .remove(b'.')
            .remove(b'~');
        self.link(&format!(
            "/t/{}",
            percent_encoding::utf8_percent_encode(name, SAFE)
        ))
    }
    fn unlocked(&self, uid: u64) -> Result<()> {
        if self.app.uwu_mode(Some(self.gid), uid).is_some() {
            Err(fail(403, "Con uwulock no puedes publicar en la web."))
        } else {
            Ok(())
        }
    }
    // Solo en un trabajador: WebStore comparte la conexión, pero no el guard de Store.
    fn publish<T>(&self, uid: u64, write: impl FnOnce() -> Result<T>) -> Result<T> {
        self.app
            .with_unlocked(self.gid, uid, write)
            .ok_or_else(|| fail(403, "Con uwulock no puedes publicar en la web."))?
    }
    fn limit(&self, uid: u64, action: &'static str, ms: u64) -> Result<()> {
        let now = Instant::now();
        let mut cache = self.throttle.lock();
        if cache.get(&(uid, action)).is_some_and(|t| *t > now) {
            return Err(fail(429, "Vas muy rápido. Espera unos segundos."));
        }
        if cache.len() > 10000 {
            cache.clear()
        }
        cache.insert((uid, action), now + Duration::from_millis(ms));
        Ok(())
    }
    async fn fetch(
        &self,
        url: &str,
        opts: tagbot_net::FetchOptions,
    ) -> tagbot_core::Result<tagbot_net::Download> {
        if let Some(http) = &self.http {
            http.fetch(url, opts).await
        } else {
            self.app.tag_http.fetch(url, opts).await
        }
    }
}

#[cfg(test)]
mod tests;
