//! Registro, listeners y tratamiento de errores de tagbot/bot.py.
use crate::{
    Cache, CancellationToken, Command, Context, Delivery, Error, Out, Registry, Rest, Result,
    Value, id, json, list, string,
    ui::{DynamicItem, View, Views},
};
use futures::{FutureExt, future::BoxFuture};
use parking_lot::Mutex;
use std::{
    any::{Any, TypeId},
    collections::{HashMap, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::{broadcast, watch};
use tokio_util::task::TaskTracker;
use twilight_gateway::MessageSender;

pub(crate) type Handler = Arc<dyn Fn(Context) -> BoxFuture<'static, Result> + Send + Sync>;
pub(crate) fn handler<F, Fut>(f: F) -> Handler
where
    F: Fn(Context) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result> + Send + 'static,
{
    Arc::new(move |ctx| Box::pin(f(ctx)))
}
type SendHook =
    Box<dyn Fn(Context, Delivery, Out) -> BoxFuture<'static, Result<Vec<Out>>> + Send + Sync>;
type States = HashMap<TypeId, Box<dyn Any + Send + Sync>>;

enum Dispatch {
    Shared(Handler),
    Once(Box<dyn FnOnce(Context) -> BoxFuture<'static, Result> + Send>),
}
type Listener = Box<dyn Fn(&Bot, &Value) -> Option<Dispatch> + Send + Sync>;

pub struct Builder {
    prefix: String,
    commands: Vec<Command>,
    listeners: HashMap<String, Vec<Listener>>,
    state: States,
    hook: Option<SendHook>,
    checks: Vec<fn(&Context) -> Result>,
    dynamic: Vec<DynamicItem>,
}
impl Default for Builder {
    fn default() -> Self {
        Self::new(",")
    }
}
impl Builder {
    pub fn new(prefix: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into(),
            commands: vec![],
            listeners: HashMap::new(),
            state: HashMap::new(),
            hook: None,
            checks: vec![],
            dynamic: vec![],
        }
    }
    pub fn state<T: Send + Sync + 'static>(&mut self, value: T) {
        self.state.insert(TypeId::of::<T>(), Box::new(value));
    }
    pub fn command(&mut self, command: Command) {
        self.commands.push(command)
    }
    pub fn listen<F, Fut>(&mut self, event: &str, f: F)
    where
        F: Fn(Context) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        self.listen_if(event, |_| true, f)
    }
    /// Filtro síncrono y barato. Se ejecuta en el lector de eventos, nunca debe bloquear.
    pub fn listen_if<F, Fut>(
        &mut self,
        event: &str,
        accepts: impl Fn(&Value) -> bool + Send + Sync + 'static,
        f: F,
    ) where
        F: Fn(Context) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        let call = handler(f);
        self.listeners
            .entry(event.into())
            .or_default()
            .push(Box::new(move |_, data| {
                accepts(data).then(|| Dispatch::Shared(call.clone()))
            }));
    }
    /// Admite en orden de gateway. La tarea posee la reserva desde antes de su
    /// primer sondeo, de modo que incluso cancelar sin iniciarla ejecuta Drop.
    pub fn listen_reserved<T, F, Fut>(
        &mut self,
        event: &str,
        reserve: impl Fn(&Bot, &Value) -> Option<T> + Send + Sync + 'static,
        f: F,
    ) where
        T: Send + 'static,
        F: Fn(Context, T) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        let f = Arc::new(f);
        self.listeners
            .entry(event.into())
            .or_default()
            .push(Box::new(move |bot, data| {
                let ticket = reserve(bot, data)?;
                let f = f.clone();
                Some(Dispatch::Once(Box::new(move |ctx| {
                    Box::pin(f(ctx, ticket))
                })))
            }));
    }
    /// Las bajas incluyen los hilos retirados junto con su padre. El reloj
    /// elimina también entradas inactivas tras eventos perdidos o un nuevo READY.
    pub fn prune_channels(&mut self, prune: fn(&Bot, &dyn Fn(u64, tokio::time::Instant) -> bool)) {
        for event in [
            "GUILD_DELETE",
            "CHANNEL_DELETE",
            "THREAD_DELETE",
            "THREAD_LIST_SYNC",
            "THREAD_UPDATE",
        ] {
            self.listen_if(
                event,
                move |m| event != "THREAD_UPDATE" || m["thread_metadata"]["archived"] == true,
                move |ctx| async move {
                    prune(&ctx.bot, &|c, _| ctx.bot.cache().channel(c).is_some());
                    Ok(())
                },
            );
        }
        let started = std::sync::atomic::AtomicBool::new(false);
        self.listen_if(
            "READY",
            move |_| !started.swap(true, Ordering::Relaxed),
            move |ctx| async move {
                let inner = Arc::downgrade(&ctx.bot.0);
                ctx.bot.background(async move {
                    loop {
                        tokio::time::sleep(Duration::from_secs(300)).await;
                        let Some(inner) = inner.upgrade() else { break };
                        prune(&Bot(inner), &|_, last| {
                            last.elapsed() < Duration::from_secs(3600)
                        });
                    }
                });
                Ok(())
            },
        );
    }
    /// bot_check de discord.py: antes de permisos, cooldown y conversión de argumentos.
    pub fn global_check(&mut self, check: fn(&Context) -> Result) {
        self.checks.push(check);
    }
    pub fn send_hook<F, Fut>(&mut self, f: F)
    where
        F: Fn(Context, Delivery, Out) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Vec<Out>>> + Send + 'static,
    {
        self.hook = Some(Box::new(move |ctx, delivery, out| {
            Box::pin(f(ctx, delivery, out))
        }))
    }
    pub fn dynamic_item(&mut self, pattern: &str, view: View) -> Result {
        if !view.is_dynamic() {
            return Err(Error::Internal("Se requiere View::persistent".into()));
        }
        let pattern =
            regex::Regex::new(&format!("\\A(?:{pattern})\\z")).map_err(Error::internal)?;
        self.dynamic.push(DynamicItem { pattern, view });
        Ok(())
    }
    pub fn build(self, rest: Rest) -> Result<Bot> {
        let jobs = TaskTracker::new();
        jobs.close();
        Ok(Bot(Arc::new(Inner {
            prefix: self.prefix,
            registry: Registry::compile(self.commands)?,
            state: self.state,
            listeners: self.listeners,
            hook: self.hook,
            checks: self.checks,
            dynamic: self.dynamic,
            rest,
            cache: Cache::default(),
            views: Views::default(),
            panics: Mutex::new(vec![]),
            jobs,
            background: TaskTracker::new(),
            stop: CancellationToken::new(),
            abort_jobs: CancellationToken::new(),
            reposts: Mutex::default(),
            gateway: Mutex::default(),
            queries: Mutex::default(),
            latency: AtomicU64::new(0),
            ready: watch::channel(false).0,
            events: broadcast::channel(512).0,
        })))
    }
}
#[derive(Clone)]
pub struct Bot(pub(crate) Arc<Inner>);
pub(crate) struct Inner {
    prefix: String,
    registry: Registry,
    state: States,
    listeners: HashMap<String, Vec<Listener>>,
    pub hook: Option<SendHook>,
    pub checks: Vec<fn(&Context) -> Result>,
    pub dynamic: Vec<DynamicItem>,
    pub views: Views,
    rest: Rest,
    cache: Cache,
    panics: Mutex<Vec<Box<dyn Any + Send>>>,
    jobs: TaskTracker,
    pub background: TaskTracker,
    pub stop: CancellationToken,
    pub abort_jobs: CancellationToken,
    reposts: Mutex<VecDeque<(u64, u64)>>,
    pub gateway: Mutex<Option<MessageSender>>,
    pub queries: Mutex<crate::gateway::MemberQueries>,
    pub latency: AtomicU64,
    pub ready: watch::Sender<bool>,
    events: broadcast::Sender<(Arc<str>, Arc<Value>)>,
}
impl Bot {
    pub fn prefix(&self) -> &str {
        &self.0.prefix
    }
    pub fn cache(&self) -> &Cache {
        &self.0.cache
    }
    pub fn rest(&self) -> &Rest {
        &self.0.rest
    }
    /// Para capacidades opcionales, sin construir un error en cada ausencia.
    pub fn try_state<T: Send + Sync + 'static>(&self) -> Option<&T> {
        self.0
            .state
            .get(&TypeId::of::<T>())
            .and_then(|s| s.downcast_ref())
    }
    pub fn state<T: Send + Sync + 'static>(&self) -> Result<&T> {
        self.try_state().ok_or_else(|| {
            Error::Internal(format!("Falta el estado {}", std::any::type_name::<T>()))
        })
    }
    pub fn commands(&self) -> impl Iterator<Item = &Command> {
        self.0.registry.all.values().map(Arc::as_ref)
    }
    pub fn get_command(&self, name: &str) -> Option<&Command> {
        self.0.registry.all.get(name).map(Arc::as_ref).or_else(|| {
            self.0
                .registry
                .lookup(name)
                .filter(|(_, _, tail)| tail.is_empty())
                .map(|(c, _, _)| c.as_ref())
        })
    }
    pub fn match_prefix(&self, content: &str) -> Option<&Command> {
        self.0
            .registry
            .lookup(content.strip_prefix(self.prefix())?)
            .map(|(c, _, _)| c.as_ref())
    }
    pub fn slash_json(&self) -> &[Value] {
        &self.0.registry.slash
    }
    pub fn latency(&self) -> Duration {
        Duration::from_micros(self.0.latency.load(Ordering::Relaxed))
    }
    pub fn remember_repost(&self, original: u64, replacement: u64) {
        let mut entries = self.0.reposts.lock();
        entries.push_back((original, replacement));
        if entries.len() > 500 {
            entries.pop_front();
        }
    }
    pub(crate) fn repost(&self, m: u64) -> Option<u64> {
        self.0
            .reposts
            .lock()
            .iter()
            .rev()
            .find_map(|(k, v)| (*k == m).then_some(*v))
    }
    pub fn cancellation(&self) -> CancellationToken {
        self.0.stop.clone()
    }
    pub fn spawn(&self, f: impl Future<Output = ()> + Send + 'static) {
        if self.0.abort_jobs.is_cancelled() {
            return;
        }
        let abort = self.0.abort_jobs.clone();
        let f = async move {
            tokio::select! {biased; _=abort.cancelled()=>{},_=f=>{}}
        };
        if matches!(self.rest().0, crate::Backend::Fake(_)) {
            let inner = self.0.clone();
            self.0.jobs.spawn(async move {
                if let Err(panic) = std::panic::AssertUnwindSafe(f).catch_unwind().await {
                    inner.panics.lock().push(panic)
                }
            });
        } else {
            self.0.jobs.spawn(f);
        }
    }
    pub fn background(&self, f: impl Future<Output = ()> + Send + 'static) {
        let stop = self.cancellation();
        if stop.is_cancelled() {
            return;
        }
        self.0.background.spawn(async move {
            tokio::select! {biased; _=stop.cancelled()=>{},_=f=>{}}
        });
    }
    pub async fn idle(&self) {
        self.0.jobs.wait().await;
        if let Some(panic) = self.0.panics.lock().pop() {
            std::panic::resume_unwind(panic)
        }
    }
    pub async fn shutdown(&self) {
        self.0.stop.cancel();
        self.0.background.close();
        // Los trabajos de fondo pueden lanzar tareas finitas durante su limpieza.
        self.0.background.wait().await;
        self.idle().await;
        self.0.abort_jobs.cancel();
        self.0.background.wait().await;
    }
    pub async fn wait_until_ready(&self) -> Result {
        let mut rx = self.0.ready.subscribe();
        tokio::select! {_=self.0.stop.cancelled()=>Err(Error::Timeout),v=rx.wait_for(|r|*r)=>v.map(|_|()).map_err(Error::internal)}
    }
    pub fn wait_for(
        &self,
        event: &str,
        timeout: Duration,
        check: impl Fn(&Value) -> bool + Send + 'static,
    ) -> impl Future<Output = Result<Arc<Value>>> + Send + 'static {
        let mut rx = self.0.events.subscribe();
        let event = event.to_string();
        let stop = self.cancellation();
        async move {
            let receive = async move {
                loop {
                    let (name, v) = rx.recv().await.map_err(Error::internal)?;
                    if name.as_ref() == event && check(&v) {
                        return Ok(v);
                    }
                }
            };
            tokio::select! {_=stop.cancelled()=>Err(Error::Timeout),r=tokio::time::timeout(timeout,receive)=>r.map_err(|_|Error::Timeout)?}
        }
    }
    pub fn context(&self, event: &str, data: Value) -> Context {
        Context::new(self.clone(), event, Arc::new(data), None)
    }
    /// Actualiza la caché en orden antes de ceder el trabajo a las tareas asíncronas.
    pub fn submit(&self, event: &str, mut data: Value) {
        // Un mensaje parcial debe pasar por los mismos filtros que el comando.
        // En concreto, UwuLock registra el repost antes de que salga la respuesta.
        if matches!(event, "MESSAGE_CREATE" | "MESSAGE_UPDATE")
            && data.get("guild_id").is_none()
            && let Some(g) = id(&data["channel_id"]).and_then(|c| self.cache().channel_guild(c))
        {
            data["guild_id"] = json!(g.to_string());
        }
        let before = self.cache().update(event, &data);
        self.publish(event, data, before)
    }
    pub(crate) fn publish(&self, event: &str, data: Value, before: Option<Arc<Value>>) {
        if event == "READY" {
            self.0.ready.send_replace(true);
        }
        if event == "GUILD_MEMBERS_CHUNK" {
            self.0.queries.lock().resolve(&data);
        }
        let route = match event {
            "INTERACTION_CREATE" => true,
            "MESSAGE_CREATE" => {
                data["author"]["bot"] != true
                    && self.match_prefix(string(&data["content"])).is_some()
            }
            _ => false,
        };
        // No crear contexto ni tareas para mensajes descartados por todos los filtros.
        let listeners: smallvec::SmallVec<[Dispatch; 4]> = self
            .0
            .listeners
            .get(event)
            .into_iter()
            .flatten()
            .filter_map(|l| {
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| l(self, &data))) {
                    Ok(accept) => accept,
                    Err(panic) => {
                        if matches!(self.rest().0, crate::Backend::Fake(_)) {
                            self.0.panics.lock().push(panic);
                        }
                        tracing::error!(event, "Pánico en el filtro de un listener");
                        None
                    }
                }
            })
            .collect();
        let waiting = self.0.events.receiver_count() > 0;
        if !route && listeners.is_empty() && !waiting {
            return;
        }
        let ctx = Context::new(self.clone(), event, Arc::new(data), before);
        if waiting {
            let _ = self.0.events.send((ctx.event.clone(), ctx.raw.clone()));
        }
        if route {
            let ctx = ctx.clone();
            self.spawn(async move { ctx.bot.clone().route(ctx).await });
        }
        for callback in listeners {
            let ctx = ctx.clone();
            self.spawn(async move {
                let future = match callback {
                    Dispatch::Shared(call) => call(ctx),
                    Dispatch::Once(call) => call(ctx),
                };
                if let Err(err) = future.await {
                    tracing::error!(%err,"Falló un listener")
                }
            });
        }
    }
    pub async fn dispatch(&self, event: &str, data: Value) {
        self.submit(event, data);
        self.idle().await
    }
    async fn route(&self, mut ctx: Context) {
        let raw = ctx.raw.clone();
        if !ctx.is_interaction() {
            let Some(text) = string(&raw["content"]).strip_prefix(self.prefix()) else {
                return;
            };
            let Some((cmd, name, tail)) = self.0.registry.lookup(text) else {
                return;
            };
            ctx.command = Some(cmd.clone());
            ctx.invoked_with = name.to_owned();
            if let Err(e) = cmd.invoke(ctx.clone(), tail, &[]).await {
                ctx.report(e).await
            }
            return;
        }
        let kind = ctx.interaction_type();
        let mut opts = list(&raw["data"]["options"]);
        if matches!(kind, Some(2 | 4)) {
            let mut name = string(&raw["data"]["name"]).to_owned();
            while let Some(o) = opts
                .iter()
                .find(|o| matches!(o["type"].as_u64(), Some(1 | 2)))
            {
                name.push(' ');
                name.push_str(string(&o["name"]));
                opts = list(&o["options"]);
            }
            if !self.0.registry.slash_names.contains(&name) {
                return;
            }
            let Some(cmd) = self.0.registry.all.get(&name) else {
                return;
            };
            ctx.invoked_with = name.rsplit(' ').next().unwrap_or_default().into();
            ctx.command = Some(cmd.clone());
        } else if !matches!(kind, Some(3 | 5)) {
            return;
        }
        let work = async {
            let result = match &ctx.command {
                Some(cmd) => cmd.invoke(ctx.clone(), "", opts).await,
                None => self.component(ctx.clone()).await,
            };
            if let Err(e) = result {
                if kind == Some(4) {
                    let _ = ctx.choices(vec![]).await;
                } else {
                    ctx.report(e).await
                }
            }
        };
        // El primer envío normalmente confirma la interacción en una sola llamada.
        // Discord hereda la visibilidad de la primera confirmación. Una espera automática
        // pública podría publicar un enlace de acceso de /web.
        let (delay, private) = ctx
            .command
            .as_ref()
            .map_or((Duration::from_millis(2300), false), |cmd| {
                (cmd.defer_after, cmd.defer_ephemeral)
            });
        tokio::pin!(work);
        tokio::select! {
            _=&mut work=>{},
            _=tokio::time::sleep_until(ctx.received+delay)=>{
                let confirm=async{
                    if kind==Some(4){let _=ctx.choices(vec![]).await;}else{let _=ctx.defer(private).await;}
                };
                tokio::join!(work,confirm);
            }
        }
    }
}
