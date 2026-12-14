//! uwulock.py: admisión en orden de gateway, carreras con ediciones y barrido al reconectar.
use crate::{Cog, s, text};
use chrono::{TimeDelta, Utc};
use indexmap::{IndexMap, IndexSet};
use parking_lot::Mutex;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use tagbot_app::Lock;
use tagbot_discord::{Bot, Context, Permissions, Result, Value, id, json, messages};
use tokio::{sync::watch, time::Instant};

type Wait = watch::Receiver<()>;
// Conservar sitio para borrar mensajes de autores con lock aun si los
// conversores están saturados. No acumular una tarea por cada evento descartado.
const MAX_REPOSTS: usize = 128;
const MAX_PENDING: usize = 512;

pub(super) struct Ticket {
    guard: Guard,
    delete_only: bool,
    when: Instant,
    lock: Option<Lock>,
    targets: Vec<(u64, Lock)>,
}
struct Edit {
    patch: Value,
    when: Instant,
    targets: Vec<(u64, Lock)>,
}
struct Pending {
    generation: u64,
    finished: Wait,
    newer: Option<Edit>,
}
#[derive(Default)]
struct Queue {
    working: HashMap<u64, Pending>,
    done: IndexSet<u64>,
    generation: u64,
    active: usize,
    missed: Option<u64>,
    retry_after: Option<Instant>,
    audits: Turns,
    posts: Turns,
    blind: HashMap<u64, Instant>,
}
type Turns = HashMap<u64, IndexMap<u64, Wait>>;

impl Queue {
    fn revisit(&mut self, mid: u64) {
        self.missed = Some(self.missed.map_or(mid, |old| old.min(mid)));
    }
    fn finish(&mut self, mid: u64, deleted: bool) {
        self.working.remove(&mid);
        if deleted {
            self.done.insert(mid);
            if self.done.len() > 500 {
                self.done.shift_remove_index(0);
            }
        }
    }
}

pub(super) struct Guard {
    queue: Arc<Mutex<Queue>>,
    mid: u64,
    channel: u64,
    generation: u64,
    audited: Option<watch::Sender<()>>,
    _finished: watch::Sender<()>,
}

impl Guard {
    // Al cancelar B entre A y C, C debe volver a consultar la cola y esperar
    // también a A. Solo el sucesor inmediato se despierta al retirar un turno.
    pub async fn wait_turn(&self, audit: bool) {
        loop {
            let previous = {
                let q = self.queue.lock();
                let turns = if audit { &q.audits } else { &q.posts };
                let Some(line) = turns.get(&self.channel) else {
                    return;
                };
                let Some(index) = line.get_index_of(&self.generation) else {
                    return;
                };
                let Some(index) = index.checked_sub(1) else {
                    return;
                };
                line.get_index(index).map(|(_, rx)| rx.clone())
            };
            wait(previous).await;
        }
    }
    fn remove(&self, turns: &mut Turns) {
        if let Some(line) = turns.get_mut(&self.channel) {
            line.shift_remove(&self.generation);
            if line.is_empty() {
                turns.remove(&self.channel);
            }
        }
    }
    fn audited(&mut self) {
        if self.audited.is_some() {
            self.remove(&mut self.queue.lock().audits);
            self.audited.take();
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let mut q = self.queue.lock();
        if q.working
            .get(&self.mid)
            .is_some_and(|p| p.generation == self.generation)
        {
            q.working.remove(&self.mid);
            // Cancelación antes de terminar: no avanzar el marcador sobre el original.
            q.revisit(self.mid);
        }
        self.remove(&mut q.audits);
        self.remove(&mut q.posts);
        q.active -= 1;
        // Al soltar los emisores se despiertan también los comandos en espera.
    }
}

#[derive(Default)]
pub struct Events {
    queue: Arc<Mutex<Queue>>,
    seen: AtomicU64,
    before: AtomicU64,
    saved: Mutex<Option<Instant>>,
    swept: AtomicBool,
    sweeping: tokio::sync::Mutex<()>,
}

// Conservar el marcador también al abortar el barrido o fallar la lectura.
struct Sweep<'a> {
    events: &'a Events,
    missed: Option<u64>,
    swept: bool,
}
impl Drop for Sweep<'_> {
    fn drop(&mut self) {
        if let Some(mid) = self.missed {
            let mut q = self.events.queue.lock();
            q.revisit(mid);
            q.retry_after = Some(Instant::now() + std::time::Duration::from_secs(30));
        }
        self.events.swept.store(self.swept, Ordering::Release);
    }
}

pub async fn wait(previous: Option<Wait>) {
    if let Some(mut rx) = previous {
        let _ = rx.changed().await;
    }
}
pub fn merge(base: &mut Value, patch: &Value) {
    if let (Some(dst), Some(src)) = (base.as_object_mut(), patch.as_object()) {
        for (k, v) in src {
            // Un parche no cambia la procedencia del mensaje. En particular, un
            // autor parcial no debe borrar ni el ID ni la marca de bot ya resueltos.
            if matches!(
                k.as_str(),
                "id" | "channel_id" | "guild_id" | "type" | "webhook_id" | "application_id"
            ) {
                continue;
            }
            if k == "author" {
                if let (Some(author), Some(fields)) = (
                    dst.entry(k).or_insert_with(|| json!({})).as_object_mut(),
                    v.as_object(),
                ) {
                    for (key, value) in fields {
                        if key != "id" && key != "bot" {
                            author.insert(key.clone(), value.clone());
                        }
                    }
                }
                continue;
            }
            dst.insert(k.clone(), v.clone());
        }
    }
}
fn valid_identity(m: &Value) -> bool {
    m["author"].get("bot").is_none_or(Value::is_boolean)
        && (m["webhook_id"].is_null() || id(&m["webhook_id"]).is_some())
        && (other(m) || (m["interaction_metadata"].is_null() && m["interaction"].is_null()))
}
fn other(m: &Value) -> bool {
    m["author"]["bot"] == true || !m["webhook_id"].is_null()
}
fn stale(m: &Value) -> bool {
    m.get("edited_timestamp").is_some_and(|v| {
        v.is_null() || text::timestamp(v).is_some_and(|t| Utc::now() - t > TimeDelta::seconds(120))
    })
}
fn complete(m: &Value) -> bool {
    valid_identity(m)
        && id(&m["author"]["id"]).is_some()
        && m["type"].is_u64()
        && m["content"].is_string()
        && m["attachments"].is_array()
}

impl Events {
    pub fn take_edit(&self, mid: u64) -> Option<Value> {
        Some(self.queue.lock().working.get_mut(&mid)?.newer.take()?.patch)
    }
    pub fn prune(&self, keep: &dyn Fn(u64, Instant) -> bool) -> HashSet<u64> {
        let mut q = self.queue.lock();
        q.blind.retain(|&c, when| keep(c, *when));
        q.audits.keys().chain(q.posts.keys()).copied().collect()
    }
    pub fn warn(&self, c: u64) {
        if self.queue.lock().blind.insert(c, Instant::now()).is_none() {
            tracing::warn!("Sin Gestionar mensajes en {c}: ahí el uwulock no hace nada")
        }
    }
    pub fn pending(&self, mid: u64) -> Option<Wait> {
        self.queue
            .lock()
            .working
            .get(&mid)
            .map(|j| j.finished.clone())
    }
    // Se ejecuta al recibir el evento, sin SQLite ni tareas salvo el punto de control periódico.
    pub fn checkpoint(&self, m: &Value) -> bool {
        let Some(mid) = id(&m["id"]) else {
            return false;
        };
        self.seen.fetch_max(mid, Ordering::Relaxed);
        if !self.swept.load(Ordering::Acquire) {
            return false;
        }
        let mut saved = self.saved.lock();
        if saved.is_some_and(|t| t.elapsed().as_secs_f64() <= 30.) {
            return false;
        }
        *saved = Some(Instant::now());
        true
    }
}
pub async fn checkpoint(ctx: Context) -> Result {
    let service = crate::cog(&ctx)?;
    let e = &service.events;
    let seen = e.seen.load(Ordering::Relaxed);
    let previous = e.before.swap(seen, Ordering::Relaxed);
    let mut mark = if previous == 0 { seen } else { previous };
    let earliest = {
        let q = e.queue.lock();
        q.working.keys().copied().chain(q.missed).min()
    };
    if let Some(working) = earliest {
        // history(after=...) es exclusivo. Incluir también al más antiguo en curso.
        mark = mark.min(working.saturating_sub(1));
    }
    let app = service.app.clone();
    tokio::task::spawn_blocking(move || app.store.set_state("uwu_seen", &mark.to_string()))
        .await??;
    Ok(())
}

impl Cog {
    fn targets(&self, g: u64) -> Vec<(u64, Lock)> {
        self.app
            .locks
            .keys()
            .into_iter()
            .filter(|&(guild, _)| guild == g)
            .filter_map(|(_, u)| self.app.locks.get(g, u).map(|lock| (u, lock)))
            .collect()
    }
    // El filtro corre ANTES de lanzar comandos. Reservar aquí, sin depender de qué tarea gane.
    pub(super) fn admit(&self, m: &Value, edit: bool, sweep: bool) -> Option<Ticket> {
        let (c, mid, g) = (id(&m["channel_id"])?, id(&m["id"])?, id(&m["guild_id"])?);
        let author = id(&m["author"]["id"]);
        let me = self.me.load(Ordering::Relaxed);
        let bot = other(m);
        let lock = author.and_then(|u| self.app.locks.get(g, u));
        if !bot && author.is_some() && lock.is_none() && !edit && valid_identity(m) {
            if !sweep {
                self.audit.note_unlocked(c, m, me)
            }
            return None;
        }
        // Antes de la cola: saturada, borraría también los números. Una edición
        // sí entra, porque puede corregir un mensaje que aún se está procesando.
        if !edit && !bot && complete(m) && self.counts(g, c, m) {
            return None;
        }
        let mut q = self.events.queue.lock();
        if let Some(job) = q.working.get_mut(&mid) {
            if edit {
                // Una edición de otro bot puede llegar tras imponer un lock
                // mientras todavía se está comprobando el mensaje anterior.
                let mut patch = job
                    .newer
                    .take()
                    .map_or_else(|| json!({}), |edit| edit.patch);
                merge(&mut patch, m);
                job.newer = Some(Edit {
                    patch,
                    when: Instant::now(),
                    targets: self.targets(g),
                });
            }
            return None;
        }
        if q.done.contains(&mid)
            || author == Some(me)
            || (lock.is_none() && self.app.locks.is_empty())
        {
            return None;
        }
        if !bot && author.is_some() && lock.is_none() && complete(m) {
            drop(q);
            self.audit.note_unlocked(c, m, me);
            return None;
        }
        if edit
            && complete(m)
            && !bot
            && stale(m)
            && m.get("components").is_some()
            && m.get("embeds").is_some()
        {
            return None;
        }
        let delete_only = q.active >= MAX_REPOSTS;
        if q.active >= MAX_PENDING || (delete_only && lock.is_none()) {
            // No borrar indiscriminadamente las respuestas de terceros.
            // No adelantar el marcador de recuperación sobre un evento omitido.
            if q.missed.is_none() {
                tracing::error!("Cola de uwulock saturada, pendiente de repasar desde {mid}");
            }
            q.revisit(mid);
            return None;
        }
        let when = Instant::now();
        if lock.is_some() && !sweep {
            self.audit.activate(c, when)
        }
        // Para un bot o un autor por resolver aún no sabemos de quién es
        // el mensaje. Conservar los locks de entrada también durante el GET.
        let targets = if bot || !complete(m) {
            self.targets(g)
        } else {
            Vec::new()
        };
        let (audited, audit_rx) = watch::channel(());
        let (finished, rx) = watch::channel(());
        q.generation = q.generation.wrapping_add(1);
        let generation = q.generation;
        if !delete_only {
            q.audits.entry(c).or_default().insert(generation, audit_rx);
            if !bot {
                q.posts.entry(c).or_default().insert(generation, rx.clone());
            }
        }
        q.working.insert(
            mid,
            Pending {
                generation,
                finished: rx,
                newer: None,
            },
        );
        q.active += 1;
        Some(Ticket {
            guard: Guard {
                queue: self.events.queue.clone(),
                mid,
                channel: c,
                generation,
                audited: Some(audited),
                _finished: finished,
            },
            when,
            lock,
            targets,
            delete_only,
        })
    }
    pub(super) async fn handle(&self, ctx: &Context, live: bool, ticket: Ticket) -> Result {
        let Some(g) = ctx.guild_id() else {
            return Ok(());
        };
        let Ticket {
            mut guard,
            mut when,
            lock,
            mut targets,
            delete_only,
        } = ticket;
        let (c, mid) = (guard.channel, guard.mid);
        if delete_only {
            if self.delete(&ctx.bot, c, mid).await {
                self.events.queue.lock().finish(mid, true);
            }
            return Ok(());
        }
        let mut m = ctx.raw.clone();
        let edited = &*ctx.event == "MESSAGE_UPDATE";
        guard.wait_turn(true).await;
        let mut deleted = false;
        let mut first = true;
        loop {
            let mut uncertain = false;
            if !complete(&m)
                || (edited
                    && first
                    && (m.get("edited_timestamp").is_none()
                        || m.get("embeds").is_none()
                        || m.get("components").is_none()))
            {
                match tokio::time::timeout(
                    std::time::Duration::from_secs(3),
                    ctx.bot.rest().message(c, mid),
                )
                .await
                {
                    Ok(Ok(mut full)) if complete(&full) && id(&full["id"]) == Some(mid) => {
                        // REST puede ir por detrás del gateway. Respetar el
                        // parche salvo si ya vemos una versión posterior.
                        let newer =
                            text::timestamp(&full["edited_timestamp"]).is_some_and(|fetched| {
                                m.get("edited_timestamp").is_some_and(|event| {
                                    event.is_null()
                                        || text::timestamp(event).is_some_and(|t| fetched > t)
                                })
                            });
                        if edited && first && !newer {
                            merge(&mut full, &m);
                        }
                        uncertain = !complete(&full)
                            || id(&m["author"]["id"])
                                .is_some_and(|u| id(&full["author"]["id"]) != Some(u));
                        full["guild_id"] = json!(g.to_string());
                        full["channel_id"] = json!(c.to_string());
                        m = Arc::new(full);
                    }
                    Ok(Err(e)) if e.not_found() => {
                        deleted = true;
                    }
                    _ => {
                        uncertain = true;
                    }
                }
            }
            // Auditar el original antes del parche: éste puede haber quitado
            // el botón de atribución o el comando que otro bot acaba de leer.
            // repost recoge lo último antes de borrar; si no, lo hace el bucle.
            if !deleted && uncertain {
                if lock.is_some() || !targets.is_empty() {
                    deleted = self.delete(&ctx.bot, c, mid).await;
                }
            } else if !deleted && other(&m) {
                if self
                    .spoken_for(&ctx.bot, &m, edited || !first, when, &targets)
                    .await
                {
                    tracing::info!(
                        "Borrado lo que {} decía por alguien con uwulock",
                        s(&m["author"]["id"])
                    );
                    guard.audited();
                    deleted = self.delete(&ctx.bot, c, mid).await;
                }
            } else if !deleted
                && !(edited && first && stale(&m) && ctx.raw.get("edited_timestamp").is_some())
                && !self.counts(g, c, &m)
                && let Some(u) = id(&m["author"]["id"])
                && let Some(found) = lock.or_else(|| {
                    targets
                        .iter()
                        .find(|(id, _)| *id == u)
                        .map(|(_, found)| *found)
                })
            {
                let content = text::material_text(&m);
                let head = text::command_head(&ctx.bot, &self.app, &content);
                if live {
                    self.audit
                        .note_said(&m, &content, head, when, self.me.load(Ordering::Relaxed))
                }
                guard.audited();
                let (result, ()) = tokio::join!(
                    self.repost(&ctx.bot, &mut m, found, &guard, live),
                    self.audit.save_names(&self.app)
                );
                match result {
                    Ok(removed) => deleted = removed,
                    Err(e) => {
                        tracing::warn!("No se pudo hacer uwulock del mensaje {mid}: {e}");
                        deleted = self.delete(&ctx.bot, c, mid).await;
                    }
                }
            }
            guard.audited();
            first = false;
            // No hay hueco entre decidir que no hay edición y retirar la reserva.
            let patch = {
                let mut q = self.events.queue.lock();
                let edit = q.working.get_mut(&mid).and_then(|j| j.newer.take());
                if deleted || edit.is_none() {
                    q.finish(mid, deleted);
                    break;
                }
                edit
            };
            if let Some(edit) = patch {
                merge(Arc::make_mut(&mut m), &edit.patch);
                when = edit.when;
                targets = edit.targets;
            }
        }
        // Si no hubo nada que publicar (o falló el borrado), mantener la cadena
        // de envíos sin bloquear la recepción de una futura edición de este ID.
        guard.wait_turn(false).await;
        drop(guard);
        self.audit.save_names(&self.app).await;
        Ok(())
    }
    // No esperar a otra reconexión si la cola ya dejó atrás el pico.
    pub async fn recover(&self, bot: &Bot) -> Result {
        {
            let q = self.events.queue.lock();
            if q.missed.is_none()
                || q.active >= MAX_REPOSTS / 2
                || q.retry_after.is_some_and(|t| t > Instant::now())
            {
                return Ok(());
            }
        }
        self.sweep(bot, false).await
    }

    pub async fn sweep(&self, bot: &Bot, ready: bool) -> Result {
        let Ok(_sweep) = self.events.sweeping.try_lock() else {
            return Ok(());
        };
        let missed = self.events.queue.lock().missed.take();
        if !ready && missed.is_none() {
            return Ok(());
        }
        let mut sweep = Sweep {
            events: &self.events,
            missed,
            swept: self.events.swept.swap(false, Ordering::AcqRel),
        };
        let mut failed = false;
        let last = if ready {
            self.app
                .store
                .state("uwu_seen", "0")
                .ok()
                .and_then(|s| s.parse::<u64>().ok())
                .filter(|&v| v != 0)
                .unwrap_or_else(|| {
                    messages::time_snowflake(Utc::now() - TimeDelta::minutes(2), false)
                        .unwrap_or_default()
                })
        } else {
            u64::MAX
        };
        let last = missed.map_or(last, |mid| last.min(mid.saturating_sub(1)));
        let active = self.app.locks.keys();
        for guild in bot.cache().guilds() {
            if !active.iter().any(|(g, _)| *g == guild.id) {
                continue;
            }
            for room in guild.channels() {
                let Some(c) = id(&room["id"]) else { continue };
                if !matches!(room["type"].as_u64(), Some(0 | 2 | 5 | 10..=13))
                    || self.excluded(bot, guild.id, c)
                    || (missed.is_none() && id(&room["last_message_id"]).is_some_and(|m| m <= last))
                    || !bot
                        .bot_permissions(guild.id, c)
                        .contains(Permissions::READ_MESSAGE_HISTORY | Permissions::MANAGE_MESSAGES)
                {
                    continue;
                }
                if let Err(e) = self.sweep_channel(bot, guild.id, c, last).await {
                    failed = true;
                    tracing::warn!("No se pudo repasar el canal {c}: {e}")
                }
            }
        }
        if !failed {
            sweep.missed = None;
        }
        sweep.swept |= ready;
        Ok(())
    }
    async fn sweep_channel(&self, bot: &Bot, g: u64, c: u64, mut after: u64) -> Result {
        for _ in 0..20 {
            let page = bot.rest().history(c, 100, None, Some(after)).await?;
            let last = page.len() < 100;
            for mut m in page {
                let Some(mid) = id(&m["id"]) else { continue };
                after = after.max(mid);
                if let Some(lock) = id(&m["author"]["id"]).and_then(|u| self.app.locks.get(g, u)) {
                    let written = text::timestamp(&m["edited_timestamp"])
                        .or_else(|| text::timestamp(&m["timestamp"]))
                        .unwrap_or_else(|| messages::snowflake_time(mid));
                    if written < lock.since {
                        continue;
                    }
                }
                m["guild_id"] = json!(g.to_string());
                m["channel_id"] = json!(c.to_string());
                if let Some(ticket) = self.admit(&m, false, true) {
                    self.handle(&bot.context("MESSAGE_CREATE", m), false, ticket)
                        .await?;
                }
            }
            if last {
                break;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tagbot_discord::{Method, testkit::*};
    use tokio::time::advance;

    async fn fixture() -> Result<(Bot, Recorder)> {
        let app =
            tagbot_app::App::memory(Default::default()).map_err(tagbot_discord::Error::internal)?;
        app.put_lock(200, 42, 7, None, "uwu", false)?;
        let mut b = app.builder();
        crate::install(&mut b, &app)?;
        let (bot, r) = b.test()?;
        bot.dispatch("READY", json!({"user":user(999,"TagBot")}))
            .await;
        let mut g = guild(200);
        g["roles"][0]["permissions"] = json!("8");
        bot.dispatch("GUILD_CREATE", g).await;
        r.reply(
            "channels/300/webhooks",
            Ok(json!([{"id":"900","token":"t","user":{"id":"999"}}])),
        );
        Ok((bot, r))
    }
    fn msg(mid: u64) -> Value {
        let mut m = message("perroverde");
        m["id"] = json!(mid);
        m
    }
    #[tokio::test]
    async fn channel_deletion_prunes_hooks_and_warnings() -> Result {
        let (bot, _) = fixture().await?;
        let cog = bot.state::<Arc<Cog>>()?;
        bot.dispatch("MESSAGE_CREATE", msg(811)).await;
        assert!(cog.hooks.owns(900));
        cog.events.warn(300);
        cog.threads
            .lock()
            .insert(301, ("hilo".into(), Instant::now()));
        bot.dispatch("CHANNEL_DELETE", json!({"guild_id":200,"id":300}))
            .await;
        assert!(!cog.hooks.owns(900));
        assert!(cog.events.queue.lock().blind.is_empty());
        assert!(cog.threads.lock().is_empty());
        bot.shutdown().await;
        Ok(())
    }

    async fn cancel_during_io(fetch: bool) -> Result {
        let (bot, r) = fixture().await?;
        let cog = bot.state::<Arc<Cog>>()?;
        let mut m = msg(101);
        if fetch {
            m.as_object_mut().unwrap().remove("content");
        }
        let ctx = bot.context("MESSAGE_CREATE", m);
        let ticket = cog.admit(&ctx.raw, false, false).unwrap();
        let mut waiter = cog.events.pending(101).unwrap();
        r.set_latency(Duration::from_secs(1));
        let mut work = Box::pin(cog.handle(&ctx, true, ticket));
        assert!(futures::poll!(&mut work).is_pending());
        if !fetch {
            // DELETE y descubrimiento completos, POST del webhook en curso.
            for _ in 0..2 {
                advance(Duration::from_secs(1)).await;
                assert!(futures::poll!(&mut work).is_pending());
            }
            assert_eq!(r.calls()[0].method, Method::Delete);
            assert_eq!(r.calls()[1].path, "channels/300/webhooks");
        }
        let next = cog.admit(&msg(102), false, false).unwrap();
        drop(work);
        assert!(waiter.changed().await.is_err());
        assert!(cog.events.pending(101).is_none());
        r.set_latency(Duration::ZERO);
        let next_ctx = bot.context("MESSAGE_CREATE", msg(102));
        tokio::time::timeout(Duration::from_secs(1), cog.handle(&next_ctx, true, next))
            .await
            .unwrap()?;
        assert!(
            r.calls()
                .iter()
                .any(|c| c.path == "webhooks/900/t?wait=true")
        );
        {
            let q = cog.events.queue.lock();
            assert_eq!(q.active, 0);
            assert!(q.audits.is_empty() && q.posts.is_empty() && q.working.is_empty());
        }
        bot.shutdown().await;
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn cancellation_during_fetch_releases_waiters() -> Result {
        cancel_during_io(true).await
    }
    #[tokio::test(start_paused = true)]
    async fn cancellation_during_repost_releases_waiters() -> Result {
        cancel_during_io(false).await
    }
    #[tokio::test]
    async fn cancelled_middle_turn_does_not_break_order_or_remove_a_new_generation() -> Result {
        let (bot, _) = fixture().await?;
        let cog = bot.state::<Arc<Cog>>()?;
        let first = cog.admit(&msg(1), false, false).unwrap();
        let middle = cog.admit(&msg(2), false, false).unwrap();
        let last = cog.admit(&msg(3), false, false).unwrap();
        let mut waiting = Box::pin(last.guard.wait_turn(false));
        assert!(futures::poll!(&mut waiting).is_pending());
        drop(middle);
        assert!(futures::poll!(&mut waiting).is_pending());
        cog.events.queue.lock().working.remove(&1);
        let replacement = cog.admit(&msg(1), false, false).unwrap();
        drop(first);
        assert!(futures::poll!(&mut waiting).is_ready());
        assert!(cog.events.pending(1).is_some());
        drop(replacement);
        drop(waiting);
        drop(last);
        bot.shutdown().await;
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn panic_and_cancelled_recovery_keep_the_earliest_checkpoint() -> Result {
        let (bot, rest) = fixture().await?;
        let cog = bot.state::<Arc<Cog>>()?;
        let ticket = cog.admit(&msg(41), false, false).unwrap();
        let mut waiter = cog.events.pending(41).unwrap();
        let err = tokio::spawn(async move {
            let _ticket = ticket;
            panic!("handler");
        })
        .await
        .unwrap_err();
        assert!(err.is_panic());
        assert!(waiter.changed().await.is_err());
        assert!(cog.events.pending(41).is_none());
        rest.set_latency(Duration::from_secs(5));
        let mut sweep = Box::pin(cog.recover(&bot));
        assert!(futures::poll!(&mut sweep).is_pending());
        assert!(!cog.events.swept.load(Ordering::Acquire));
        drop(sweep);
        assert!(cog.events.swept.load(Ordering::Acquire));
        assert_eq!(cog.events.queue.lock().missed, Some(41));
        bot.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn overload_reserves_deletions_bounds_admission_and_keeps_checkpoint() -> Result {
        let (bot, rest) = fixture().await?;
        let cog = bot.state::<Arc<Cog>>()?;
        let mut jobs: Vec<_> = (1..=MAX_PENDING as u64 + 1)
            .filter_map(|mid| cog.admit(&msg(mid), false, false))
            .collect();
        assert_eq!(jobs.len(), MAX_PENDING);
        assert_eq!(jobs.iter().filter(|j| !j.delete_only).count(), MAX_REPOSTS);
        assert_eq!(cog.events.queue.lock().missed, Some(MAX_PENDING as u64 + 1));
        let last = jobs.pop().unwrap();
        let ctx = bot.context("MESSAGE_CREATE", msg(last.guard.mid));
        cog.handle(&ctx, true, last).await?;
        assert_eq!(rest.calls().len(), 1);
        assert_eq!(rest.calls()[0].method, Method::Delete);
        drop(jobs);
        assert_eq!(cog.events.queue.lock().active, 0);
        let mut skipped = msg(MAX_PENDING as u64 + 1);
        skipped["timestamp"] = json!(Utc::now());
        // Cancelar los trabajos anteriores también debe proteger su marcador.
        assert_eq!(cog.events.queue.lock().missed, Some(1));
        rest.reply(
            "channels/300/messages?limit=100&after=0",
            Ok(json!([skipped])),
        );
        cog.recover(&bot).await?;
        assert!(
            rest.calls()
                .iter()
                .any(|c| c.method == Method::Delete && c.path.ends_with("/513"))
        );
        assert!(cog.events.queue.lock().missed.is_none());
        bot.shutdown().await;
        Ok(())
    }
}
