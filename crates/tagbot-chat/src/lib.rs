//! Port de tagbot/chat/__init__.py y cog.py. Cada pregunta comparte el cliente y los límites.
mod history;
mod live;
mod media;
mod memory;
mod service;
mod tools;

use indexmap::IndexMap;
use live::{LiveReply, Streamed};
use parking_lot::Mutex;
use service::Service;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tagbot_ai::{
    ChatReply, ChatSettings,
    config::KEY_NAMES,
    text::{CHUNK, split_message, worth_noting},
};
use tagbot_app::{App, views::is_manager};
use tagbot_discord::{
    Builder, Command, Context, Error, File, Guild, Out, Result, TagError, Value, id, json, messages,
};
use tokio::{sync::Semaphore, time::Instant};

struct Chat {
    app: Arc<App>,
    service: Service,
    slots: Semaphore,
    pending: Mutex<HashMap<(u64, u64), u64>>,
    answers: Mutex<IndexMap<u64, Arc<str>>>,
    unreadable: Mutex<HashMap<u64, Instant>>,
    warming: AtomicBool,
}

pub fn install(b: &mut Builder, state: &Arc<App>) -> Result {
    let chat = Arc::new(Chat {
        app: state.clone(),
        service: Service::new(&state.config.chat)?,
        slots: Semaphore::new(16),
        pending: Mutex::default(),
        answers: Mutex::default(),
        unreadable: Mutex::default(),
        warming: AtomicBool::new(false),
    });
    b.state(chat);
    b.prune_channels(|bot, keep| {
        if let Some(chat) = bot.try_state::<Arc<Chat>>() {
            chat.unreadable.lock().retain(|&c, when| keep(c, *when));
        }
    });
    let mut ask = Command::port("ask", |ctx| async move {
        let req = Request::new(&ctx)?;
        req.converse(string(&ctx.args["question"]), None).await
    })?;
    ask.defer_ephemeral = false;
    b.command(ask);
    b.command(Command::port("memory", memory::memory)?);
    let app = state.clone();
    // El flujo normal del canal no necesita tarea, consulta a SQLite ni copia del mensaje.
    b.listen_if(
        "MESSAGE_CREATE",
        move |m| {
            let Some(g) = id(&m["guild_id"]) else {
                return false;
            };
            if m["author"]["bot"] == true || !app.ai_allowed(g) {
                return false;
            }
            let text = string(&m["content"]);
            !text.starts_with(&app.config.prefix)
                && (text.starts_with("<@")
                    || !m["message_reference"]["message_id"].is_null()
                    || app.name_pattern.is_match(text))
        },
        on_message,
    );
    if state.config.chat.claude() && state.config.chat.enabled() {
        b.listen("READY", |ctx| async move {
            let chat = ctx.bot.state::<Arc<Chat>>()?.clone();
            if !chat.warming.swap(true, Ordering::Relaxed) {
                ctx.bot
                    .background(async move { chat.service.keep_warm(&chat).await });
            }
            Ok(())
        });
    }
    Ok(())
}

fn string(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn first(text: &str, n: usize) -> &str {
    text.char_indices().nth(n).map_or(text, |(i, _)| &text[..i])
}
fn problem(msg: impl Into<String>) -> Error {
    TagError::chat(msg, None).into()
}

// El cupo se reserva antes de gastar y se libera incluso al abandonar el futuro.
// Una ronda ya facturada cuenta en el presupuesto aunque falle la respuesta final.
struct Charge<'a> {
    chat: &'a Chat,
    key: (u64, u64),
    reply: ChatReply,
    settled: bool,
}
impl Charge<'_> {
    fn record(&self, requests: i64) -> Result {
        let r = &self.reply;
        self.chat.app.store.chat_record(
            self.key.0,
            self.key.1,
            r.searches as i64,
            r.tokens as i64,
            r.cost,
            requests,
        )?;
        Ok(())
    }
    fn finish(mut self) -> Result<ChatReply> {
        // El siguiente solicitante debe ver el uso confirmado o la reserva, nunca ambos.
        let mut pending = self.chat.pending.lock();
        self.record(1)?;
        self.release(&mut pending);
        self.settled = true;
        Ok(std::mem::take(&mut self.reply))
    }
    fn release(&self, pending: &mut HashMap<(u64, u64), u64>) {
        if let Some(n) = pending.get_mut(&self.key) {
            *n -= 1;
            if *n == 0 {
                pending.remove(&self.key);
            }
        }
    }
}
impl Drop for Charge<'_> {
    fn drop(&mut self) {
        if self.reply.calls > 0
            && let Err(e) = self.record(0)
        {
            tracing::error!("No se pudo guardar el coste parcial del chat: {e}");
        }
        if !self.settled {
            self.release(&mut self.chat.pending.lock());
        }
    }
}

impl Chat {
    async fn check_budget(&self, g: u64, u: u64, incurred: f64) -> Result {
        let budget = self.app.config.chat.daily_budget;
        if budget != 0. {
            let app = self.app.clone();
            if tokio::task::spawn_blocking(move || app.store.chat_cost_today(g)).await?? + incurred
                >= budget
            {
                return Err(problem(format!(
                    "El servidor ya gastó el presupuesto de IA de hoy (${budget:.2}). Se reinicia a medianoche UTC."
                )));
            }
        }
        if self.app.ai_banned(u)? {
            return Err(problem("No puedes usar las funciones de IA."));
        }
        Ok(())
    }
}

struct Request<'a> {
    chat: &'a Arc<Chat>,
    ctx: &'a Context,
    g: u64,
    u: u64,
    me: u64,
    guild: Option<Arc<Guild>>,
}
impl<'a> Request<'a> {
    fn new(ctx: &'a Context) -> Result<Self> {
        let g = ctx
            .guild_id()
            .ok_or_else(|| problem("El chat solo funciona dentro de un servidor."))?;
        Ok(Self {
            chat: ctx.bot.state()?,
            ctx,
            g,
            u: ctx.user_id(),
            me: id(&ctx.bot.cache().me()["id"]).unwrap_or_default(),
            guild: ctx.bot.cache().guild(g),
        })
    }
    fn settings(&self) -> &ChatSettings {
        &self.chat.app.config.chat
    }
    fn room(&self) -> Option<Arc<Value>> {
        self.guild.as_ref()?.channel(self.ctx.channel_id())
    }
    fn nsfw(&self) -> bool {
        self.guild
            .as_ref()
            .is_some_and(|g| g.is_nsfw(self.ctx.channel_id()))
    }
    fn channel_allowed(&self) -> Result<bool> {
        let parent = self.room().and_then(|c| {
            matches!(c["type"].as_u64(), Some(10..=12))
                .then(|| id(&c["parent_id"]))
                .flatten()
        });
        Ok(self
            .chat
            .app
            .channel_allowed(self.g, self.ctx.channel_id(), parent)?)
    }
    async fn check_allowed(&self) -> Result {
        let app = &self.chat.app;
        let s = self.settings();
        if !app.ai_allowed(self.g) {
            return Err(problem("La IA no está disponible en este servidor."));
        }
        if app.ai_banned(self.u)? {
            return Err(problem("No puedes usar las funciones de IA."));
        }
        if !s.enabled() {
            let key = KEY_NAMES
                .get(s.provider.as_str())
                .copied()
                .unwrap_or("OPENAI_API_KEY");
            return Err(problem(format!(
                "El chat con IA todavía no está configurado: falta la clave `{key}`."
            )));
        }
        if !app.guild_enabled(self.g)? {
            return Err(problem(format!(
                "El chat está desactivado en este servidor. Quien gestione el servidor puede activarlo con {}.",
                messages::code(&format!("{}ajustes", self.ctx.bot.prefix()))
            )));
        }
        let manager = is_manager(self.ctx);
        if !manager && !self.channel_allowed()? {
            let places = app
                .allowed_channels(self.g)?
                .iter()
                .map(|i| format!("<#{i}>"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(problem(format!(
                "Aquí no me dejan charlar: solo respondo en {places}."
            )));
        }
        self.chat.check_budget(self.g, self.u, 0.).await?;
        self.check_limit(manager, 0)
    }
    fn check_limit(&self, manager: bool, pending: u64) -> Result {
        let limit = self.settings().daily_limit;
        if limit > 0
            && !manager
            && (self
                .chat
                .app
                .store
                .chat_today(self.g, self.u)?
                .requests
                .max(0) as u64)
                .saturating_add(pending)
                >= limit
        {
            return Err(problem(format!(
                "Llegaste al límite de {limit} mensajes de IA por día. Se reinicia a medianoche UTC."
            )));
        }
        Ok(())
    }
    fn reserve(&self) -> Result<Charge<'_>> {
        let key = (self.g, self.u);
        let mut pending = self.chat.pending.lock();
        self.check_limit(
            is_manager(self.ctx),
            pending.get(&key).copied().unwrap_or_default(),
        )?;
        *pending.entry(key).or_default() += 1;
        Ok(Charge {
            chat: self.chat,
            key,
            reply: ChatReply::default(),
            settled: false,
        })
    }
    async fn converse(&self, question: &str, parent: Option<Value>) -> Result {
        self.check_allowed().await?;
        let started = Instant::now();
        let locked = self.chat.app.uwu_mode(self.g, self.u).is_some();
        let mut live = (self.settings().claude() && !locked).then(|| LiveReply::new(self.ctx));
        // También en slash: Context serializa el defer y la primera respuesta.
        let stop = self.ctx.bot.cancellation();
        let result = tokio::select! {
            biased;
            _ = stop.cancelled() => Err(Error::Timeout),
            pair = async { tokio::join!(biased; self.ctx.typing(),self.prepare_and_ask(question,parent,started,live.as_mut())) } => {
                if let Err(e) = pair.0 {
                    tracing::debug!("No se pudo mostrar «escribiendo…»: {e}")
                }
                pair.1
            },
        };
        let streamed = match live {
            Some(l) => l.stop().await,
            None => None,
        };
        let (reply, remembered) = match result {
            Ok(r) => r,
            Err(e) => {
                if let Some(m) = streamed {
                    let _ = self
                        .ctx
                        .bot
                        .rest()
                        .delete(format!(
                            "channels/{}/messages/{}",
                            self.ctx.channel_id(),
                            m.id
                        ))
                        .await;
                }
                if stop.is_cancelled() {
                    return Ok(());
                }
                return Err(e);
            }
        };
        let (chat, g, u) = (self.chat.clone(), self.g, self.u);
        if self.settings().memory {
            chat.app.store.memory_add(
                g,
                u,
                first(&remembered, 500),
                first(&reply.text, 800),
                20,
            )?;
        }
        self.deliver(reply, streamed).await?;
        if self.settings().memory && worth_noting(&remembered) {
            self.ctx.bot.spawn(async move {
                tokio::select! {
                    biased;
                    _ = stop.cancelled() => (),
                    result = chat.learn(g, u, &remembered) => if result.is_err() {
                        tracing::warn!("No se pudieron extraer datos de la persona")
                    }
                }
            });
        }
        Ok(())
    }
    async fn prepare_and_ask(
        &self,
        question: &str,
        parent: Option<Value>,
        started: Instant,
        live: Option<&mut LiveReply>,
    ) -> Result<(ChatReply, String)> {
        // Los adjuntos, incluidos los GIF enlazados, se preparan mientras llega el historial.
        let (channel, (parent, initial)) = tokio::join!(self.channel_context(), async {
            let parent = if parent.is_some() || self.ctx.is_interaction() {
                parent
            } else {
                self.replied_message(&self.ctx.raw).await
            };
            let initial = self.initial_input(question, parent.as_ref()).await;
            (parent, initial)
        });
        let mut channel = channel?;
        let quoted = if let Some(p) = &parent {
            self.quoted_text(p)?
        } else {
            String::new()
        };
        if !quoted.is_empty()
            && let Some(key) = parent.as_ref().and_then(|p| id(&p["id"]))
        {
            channel.seen.insert(key);
        }
        let (input, history) = tokio::try_join!(
            self.read_input(initial, channel.scanned.first().map(|(_, m)| m)),
            self.history(parent.as_ref(), &channel)
        )?;
        let mut input = input;
        input.channel = channel.body;
        input.history = history;
        input.quoted = quoted;
        input.memory = self.memory_block()?;
        input.place = self.place_block();
        let asked = Instant::now();
        let mut reply = {
            let _permit = self.chat.slots.acquire().await.map_err(Error::internal)?;
            self.ask(&input, live).await?
        };
        reply.notes.push(format!(
            "tiempo=prep:{:.1}s/ia:{:.1}s llamadas={}",
            (asked - started).as_secs_f64(),
            asked.elapsed().as_secs_f64(),
            reply.calls
        ));
        reply.notes.push(format!(
            "contexto=canal:{}/hilo:{}",
            input.channel.lines().count(),
            input.history.len()
        ));
        Ok((reply, input.remembered))
    }
    async fn deliver(&self, mut reply: ChatReply, streamed: Option<Streamed>) -> Result {
        let chunks = split_message(&reply.text, CHUNK);
        let sources = reply.all_sources();
        let full: Arc<str> = Arc::from(reply.text);
        let n = chunks.len();
        for (i, chunk) in chunks.into_iter().enumerate() {
            let mut out = Out::from(chunk.as_str());
            if i + 1 == n {
                if !sources.is_empty() {
                    let lines = sources
                        .iter()
                        .take(6)
                        .enumerate()
                        .map(|(j, (title, url))| {
                            format!("{}. [{}]({url})", j + 1, messages::display_name(title))
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    let mut embed = messages::notice(first(&lines, 4096));
                    embed["title"] = "Fuentes".into();
                    out.body["embeds"] = json!([embed]);
                }
                let mut room = tagbot_discord::MAX_UPLOAD_BYTES;
                let limit = self.ctx.attachment_limit();
                let mut removed = false;
                for (name, data) in reply.files.drain(..) {
                    if data.len() > room.min(limit) || out.files.len() == 10 {
                        removed = true;
                        continue;
                    }
                    room -= data.len();
                    out.files.push(File::new(name, data));
                }
                if removed {
                    out.body["content"] = json!(format!("{chunk}\n-# archivo quitado"));
                }
            }
            let mid = if i != 0 {
                id(&self.ctx.send(out).await?["id"])
            } else if let Some(m) = &streamed {
                if out.body["content"] == m.shown
                    && out.files.is_empty()
                    && out.body["embeds"].is_null()
                {
                    Some(m.id)
                } else {
                    match self
                        .ctx
                        .edit(self.ctx.channel_id(), m.id, out.clone())
                        .await
                    {
                        Ok(_) => Some(m.id),
                        // El permiso de editar puede faltar aunque todavía se pueda enviar.
                        Err(Error::Http(..) | Error::Timeout) => {
                            id(&self.ctx.reply(out).await?["id"])
                        }
                        Err(e) => return Err(e),
                    }
                }
            } else {
                id(&self.ctx.reply(out).await?["id"])
            };
            if let Some(mid) = mid {
                let chat = self.chat.clone();
                let text = full.clone();
                {
                    let mut cache = chat.answers.lock();
                    cache.insert(mid, text.clone());
                    if cache.len() > 500 {
                        cache.shift_remove_index(0);
                    }
                }
                // La poda de las respuestas antiguas se hace fuera del bucle.
                tokio::task::spawn_blocking(move || {
                    chat.app.store.chat_message_add(mid, &text, 14)
                })
                .await??;
            }
        }
        tracing::info!(
            "chat servidor={} persona={} modelo={} coste=${:.5} tokens={} caché={}/{} búsquedas={} {}",
            self.g,
            self.u,
            reply.model,
            reply.cost,
            reply.tokens,
            reply.cached_tokens,
            reply.prompt_tokens,
            reply.searches,
            reply.notes.join(" ")
        );
        Ok(())
    }
}
async fn on_message(ctx: Context) -> Result {
    let req = Request::new(&ctx)?;
    let text = string(&ctx.raw["content"]);
    let mut parent = None;
    let question = if let Some(rest) = text
        .strip_prefix("<@")
        .map(|s| s.strip_prefix('!').unwrap_or(s))
        .and_then(|s| s.split_once('>'))
        .filter(|(s, _)| req.me != 0 && *s == req.me.to_string())
        .map(|(_, q)| q)
    {
        rest.trim()
    } else if let Some(m) = req.chat.app.name_pattern.find(text) {
        text[m.end()..].trim()
    } else {
        if !ctx.raw["referenced_message"].is_object()
            && id(&ctx.raw["message_reference"]["channel_id"]) != Some(ctx.channel_id())
        {
            return Ok(());
        }
        parent = req.replied_message(&ctx.raw).await;
        let Some(p) = &parent else { return Ok(()) };
        if !req.is_chat_message(p)? {
            return Ok(());
        }
        // Una respuesta del agente puede contener el pie antiguo del chat.
        // Su registro explícito gana y solo un listener inicia un turno de pago.
        if let Some(mid) = id(&p["id"])
            && req.chat.app.store.agent_message(mid)?.is_some()
        {
            return Ok(());
        }
        text.trim()
    };
    if req.chat.app.ai_banned(req.u)?
        || (req.settings().enabled() && !is_manager(&ctx) && !req.channel_allowed()?)
    {
        return Ok(());
    }
    let msg = match req.converse(question, parent).await {
        Ok(()) | Err(Error::Http(403, _)) => return Ok(()),
        Err(Error::Tag(e)) => e.message,
        Err(e) => {
            tracing::error!("Error en el chat: {e}");
            "No se pudo completar la respuesta. Inténtalo de nuevo.".to_owned()
        }
    };
    if ctx
        .reply(Out::embed(messages::failure(&msg, None)))
        .await
        .is_err()
    {
        tracing::warn!(
            "No se pudo avisar del error de chat en el canal {}",
            ctx.channel_id()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tagbot_discord::testkit::*;

    #[tokio::test]
    async fn final_reply_limits_sources_and_files_after_formatting() -> anyhow::Result<()> {
        let app = App::memory(Default::default())?;
        let mut b = app.builder();
        install(&mut b, &app)?;
        let (bot, rest) = b.test()?;
        let mut raw = slash("ask", vec![]);
        raw["attachment_size_limit"] = json!(7);
        let ctx = bot.context("INTERACTION_CREATE", raw);
        let req = Request::new(&ctx)?;
        let reply = ChatReply {
            text: "😀".repeat(1901),
            sources: vec![("🌱".repeat(5000), "https://example.invalid".into())],
            files: vec![("uno".into(), vec![0; 7]), ("dos".into(), vec![0; 8])],
            ..Default::default()
        };
        req.deliver(reply, None).await?;
        let calls = rest.take();
        assert_eq!(calls.len(), 2);
        for c in &calls {
            assert!(c.data()["content"].as_str().unwrap().chars().count() <= 2000);
        }
        let last = &calls[1];
        let embeds = last.data()["embeds"].as_array().unwrap();
        assert_eq!(embeds.len(), 1);
        assert_eq!(
            embeds[0]["description"].as_str().unwrap().chars().count(),
            4096
        );
        assert!(messages::embed_len(&embeds[0]) <= 6000);
        assert_eq!(last.files.len(), 1);
        assert_eq!(last.files[0].data.len(), 7);
        assert!(
            last.data()["content"]
                .as_str()
                .unwrap()
                .ends_with("archivo quitado")
        );
        // Una respuesta ya visible también debe recibir el aviso si se
        // retiran todos los archivos y no queda ningún embed que enviar.
        let ctx = bot.context("MESSAGE_CREATE", message(",ask hola"));
        let req = Request::new(&ctx)?;
        req.deliver(
            ChatReply {
                text: "hola".into(),
                files: vec![("grande".into(), vec![0; ctx.attachment_limit() + 1])],
                ..Default::default()
            },
            Some(Streamed {
                id: 730,
                shown: "hola".into(),
            }),
        )
        .await?;
        let edit = rest.take();
        assert_eq!(edit[0].data()["content"], "hola\n-# archivo quitado");
        assert!(edit[0].files.is_empty());
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn unreadable_warning_expires_and_tracks_channel_lifetime() -> anyhow::Result<()> {
        let app = App::memory(Default::default())?;
        let mut b = app.builder();
        install(&mut b, &app)?;
        let (bot, _) = b.test()?;
        bot.dispatch("READY", json!({})).await;
        bot.dispatch("GUILD_CREATE", guild(200)).await;
        let chat = bot.state::<Arc<Chat>>()?;
        chat.unreadable.lock().insert(300, Instant::now());
        chat.unreadable.lock().insert(301, Instant::now());
        bot.dispatch("THREAD_DELETE", json!({"guild_id":200, "id":301}))
            .await;
        assert_eq!(chat.unreadable.lock().len(), 1);
        tokio::time::advance(std::time::Duration::from_secs(3601)).await;
        tokio::task::yield_now().await;
        assert!(chat.unreadable.lock().is_empty());
        chat.unreadable.lock().insert(300, Instant::now());
        bot.dispatch("GUILD_DELETE", json!({"id":200})).await;
        assert!(chat.unreadable.lock().is_empty());
        bot.shutdown().await;
        Ok(())
    }
}
