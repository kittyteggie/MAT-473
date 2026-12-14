//! TagServices de tagbot/services.py, render_async de engine.py y límites de web/render.py.
mod discord;
mod http;
use crate::{App, app, ports::Images};
pub use discord::{find_user, matches_media, message_json, message_media, readable_channel};
pub use http::{Refresh, TagHttp};
use parking_lot::Mutex;
use regex::Regex;
use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use tagbot_core::{Result, StoreError, Tag, TagError, errors::Kind};
use tagbot_discord::{Context, Error, Rest, Value, json, messages};
use tagbot_engine::{
    Engine, IMAGE_FUNCTIONS, RENDER_TIMEOUT, RENDER_WORKERS, RenderResult, SERVICE_TIMEOUT,
    Services, render_timeout_error, service_timeout_error,
};
use tagbot_net::Download;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

type Cache = HashMap<(String, usize), Arc<Download>>;
pub struct TagServices {
    app: Arc<App>,
    ctx: Option<Context>,
    rest: Rest,
    guild: u64,
    offline: bool,
    cache: Mutex<Cache>,
    http: Option<Arc<dyn TagHttp>>,
    used: Mutex<Vec<Tag>>,
    attached: Mutex<Vec<Value>>,
    deferred: AtomicBool,
    stop: CancellationToken,
    worker: Option<tokio_util::task::task_tracker::TaskTrackerToken>,
}
#[derive(Debug)]
pub struct Rendered {
    pub result: RenderResult,
    /// Solo las llamadas anidadas. Añadir a la cadena de la invocación principal.
    pub used: Vec<Tag>,
    pub attached: Vec<Value>,
    pub deferred: bool,
}

fn db_error(e: StoreError) -> TagError {
    match e {
        StoreError::Tag(t) => t,
        e => discord_error(e.into()),
    }
}
fn discord_error(e: Error) -> TagError {
    TagError::new(messages::error_text(&e, ",", "", ""))
}

impl TagServices {
    pub fn new(ctx: &Context) -> tagbot_discord::Result<Self> {
        let mut this = Self::web(
            app(ctx)?.clone(),
            ctx.bot.rest().clone(),
            ctx.guild_id().ok_or(Error::GuildOnly)?,
            false,
        );
        this.http = ctx.bot.try_state::<Arc<dyn TagHttp>>().cloned();
        this.ctx = Some(ctx.clone());
        Ok(this)
    }
    /// Sin Context se impiden operaciones con efectos, imágenes de pago y acceso a Discord.
    pub fn web(app: Arc<App>, rest: Rest, guild: u64, offline: bool) -> Self {
        Self {
            app,
            ctx: None,
            rest,
            guild,
            offline,
            cache: Mutex::default(),
            http: None,
            used: Mutex::default(),
            attached: Mutex::default(),
            deferred: AtomicBool::new(false),
            stop: CancellationToken::new(),
            worker: None,
        }
    }
    /// El permiso viaja con el motor hasta que sale del trabajador, incluso si
    /// el cliente HTTP se desconecta y se descarta el futuro de render_async.
    pub fn tracked_by(mut self, tasks: &tokio_util::task::TaskTracker) -> Self {
        self.worker = Some(tasks.token());
        self
    }
    pub fn with_http(mut self, http: Arc<dyn TagHttp>) -> Self {
        self.http = Some(http);
        self
    }

    fn check_cancelled(&self) -> Result<()> {
        if self.stop.is_cancelled() {
            Err(render_timeout_error())
        } else {
            Ok(())
        }
    }

    fn web_external(&self, name: &str, parts: &[&str], engine: &mut Engine<'_>) -> Result<String> {
        static URL: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r#"^https?://[^\s<>"'`|]+$"#).expect("patrón fijo"));
        match name {
            "attach" | "attachspoiler" => {
                let url = parts
                    .first()
                    .copied()
                    .unwrap_or_default()
                    .trim()
                    .trim_matches(['<', '>']);
                if !URL.is_match(url) {
                    return Err(TagError::new("URL inválida en {attach}."));
                }
                self.attached.lock().push(json!({"url":url,"spoiler":name=="attachspoiler","name":parts.get(1).copied().unwrap_or_default()}));
                Ok(String::new())
            }
            "text" | "textfromhtml" if self.offline => {
                self.deferred.store(true, Ordering::Relaxed);
                Ok(String::new())
            }
            "text" | "textfromhtml" => self
                .wait(engine.deadline, self.http_external(name, parts, engine))
                .map_err(|mut e| {
                    if e.status.is_some_and(|s| s >= 500 || s == 429)
                        || e.message.contains("descargar")
                    {
                        e.kind = Kind::Transient
                    }
                    e
                }),
            _ => Err(TagError::of(
                Kind::DiscordOnly,
                format!("{{{name}}} solo funciona en Discord."),
            )),
        }
    }
    fn wait<T>(&self, deadline: Instant, job: impl Future<Output = Result<T>>) -> Result<T> {
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .min(SERVICE_TIMEOUT);
        // block_on solo en el trabajador de render_async. El temporizador se crea dentro
        // del runtime y se cancela la operación al soltar el futuro exterior.
        let handle = tokio::runtime::Handle::try_current().map_err(|_| service_timeout_error())?;
        handle.block_on(async {
            tokio::select! {
                biased;
                _ = self.stop.cancelled() => Err(render_timeout_error()),
                result = tokio::time::timeout(remaining, job) => {
                    result.unwrap_or_else(|_| Err(service_timeout_error()))
                }
            }
        })
    }

    async fn image(
        &self,
        ctx: &Context,
        name: &str,
        parts: &[&str],
        engine: &mut Engine<'_>,
    ) -> Result<String> {
        let images = ctx.bot.state::<Arc<dyn Images>>().map_err(|_| {
            TagError::new(format!(
                "{{{name}}} necesita las imágenes con IA, que no están activas."
            ))
        })?;
        let inputs = |parts: &[&str]| {
            parts
                .iter()
                .map(|p| p.trim())
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let (prompt, mut urls) = match name {
            "edit" | "editurl" => (
                parts.first().copied().unwrap_or_default().trim().to_owned(),
                inputs(parts.get(1..).unwrap_or_default()),
            ),
            "imagine" | "imagineurl" => (parts.join("|").trim().to_owned(), vec![]),
            _ => {
                let mut urls = inputs(parts);
                urls.truncate(1);
                (String::new(), urls)
            }
        };
        if !name.starts_with("imagine") && urls.is_empty() {
            let found = self.media(ctx, "image", "", engine).await?;
            if !found.is_empty() {
                urls.push(found)
            }
        }
        images.tag_function(ctx, engine, name, &prompt, urls).await
    }
}
impl Services for TagServices {
    fn tag_lookup(&self, key: &str) -> Result<tagbot_engine::Tag> {
        self.check_cancelled()?;
        let store = &self.app.store;
        let nested = match store.get_id(self.guild, key) {
            Err(StoreError::Tag(_)) => store.get(self.guild, key),
            other => other,
        }
        .map_err(db_error)?;
        let chain = store.chain(&nested).map_err(db_error)?;
        if chain.iter().any(|t| t.nsfw) {
            let Some(ctx) = &self.ctx else {
                return Err(TagError::of(Kind::DiscordOnly, "Usa un tag NSFW."));
            };
            if !ctx
                .bot
                .cache()
                .guild(self.guild)
                .is_some_and(|g| g.is_nsfw(ctx.channel_id()))
            {
                return Err(TagError::new(
                    "Este tag solo se puede mostrar en un canal marcado como NSFW.",
                ));
            }
        }
        let t = chain
            .last()
            .ok_or_else(|| TagError::new("No existe ese tag."))?;
        let tag = tagbot_engine::Tag {
            id: t.id.clone(),
            source_id: t.source_id.clone(),
            name: t.name.clone(),
            owner_id: t.owner_id.parse().unwrap_or_default(),
            content: t.content.clone(),
        };
        if self.ctx.is_some() {
            self.used.lock().extend(chain)
        }
        Ok(tag)
    }
    fn storage(
        &self,
        tag_id: &str,
        scope: &str,
        scope_id: u64,
        action: &str,
        key: &str,
        value: Option<&str>,
    ) -> Result<Option<String>> {
        self.check_cancelled()?;
        if self.ctx.is_none() && matches!(action, "set" | "delete") {
            return Ok(Some(String::new()));
        }
        self.app
            .store
            .variable(tag_id, scope, scope_id, action, key, value)
            .map_err(db_error)
    }
    fn external(&self, name: &str, parts: &[&str], engine: &mut Engine<'_>) -> Result<String> {
        self.check_cancelled()?;
        let Some(ctx) = &self.ctx else {
            return self.web_external(name, parts, engine);
        };
        self.wait(engine.deadline, async {
            if IMAGE_FUNCTIONS.contains(&name) {
                return self.image(ctx, name, parts, engine).await;
            }
            match name {
                "attach" | "attachspoiler" | "text" | "textfromhtml" | "request" | "translate" => {
                    self.http_external(name, parts, engine).await
                }
                _ => self.discord(ctx, name, &parts.join("|"), engine).await,
            }
        })
    }
}

struct Cancel(Arc<AtomicBool>, CancellationToken);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
        self.1.cancel()
    }
}
/// El límite incluye la cola. Al cancelar, el trabajador conserva su permiso hasta salir.
pub async fn render_async(
    services: TagServices,
    context: Value,
    arguments: String,
    content: String,
) -> Result<Rendered> {
    static WORKERS: Semaphore = Semaphore::const_new(RENDER_WORKERS);
    let deadline = Instant::now() + RENDER_TIMEOUT;
    let cancel = Cancel(Arc::default(), services.stop.clone());
    let flag = cancel.0.clone();
    tokio::time::timeout(RENDER_TIMEOUT, async move {
        let permit = WORKERS
            .acquire()
            .await
            .map_err(|_| render_timeout_error())?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            services.check_cancelled()?;
            let mut engine = Engine::new(context, &arguments)?.with_services(&services);
            engine.deadline = deadline;
            engine.cancellation = Some(flag);
            let result = engine.into_result(&content)?;
            Ok(Rendered {
                result,
                used: services.used.into_inner(),
                attached: services.attached.into_inner(),
                deferred: services.deferred.into_inner(),
            })
        })
        .await
        .map_err(|e| discord_error(e.into()))?
    })
    .await
    .unwrap_or_else(|_| Err(render_timeout_error()))
}
