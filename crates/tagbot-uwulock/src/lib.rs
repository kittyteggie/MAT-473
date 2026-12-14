//! uwulock.py y uwumedia.py: instalación, reacciones y nombres de hilo.
mod admin;
mod audit;
mod events;
mod links;
mod media;
mod ocr;
mod paint;
mod py;
mod repost;
mod send;
mod text;
mod video;
mod webhook;

use parking_lot::{Mutex, RwLock};
use py::space;
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU64, Ordering},
    },
};
use tagbot_app::{App, ports::Sealer};
use tagbot_discord::{Builder, Command, Context, Method, Result, Value, id, json};
use tagbot_uwu::{EMOJI_LETTER, unmask};

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
struct Cog {
    app: Arc<App>,
    audit: audit::Audit,
    hooks: webhook::Hooks,
    media: media::Media,
    events: events::Events,
    threads: Mutex<HashMap<u64, (String, tokio::time::Instant)>>,
    pub(super) excluded: RwLock<HashMap<u64, HashSet<u64>>>,
    me: AtomicU64,
}
impl Cog {
    async fn load_exclusion(&self, guild: u64) -> Result {
        let store = self.app.store.clone();
        let channels = tokio::task::spawn_blocking(move || {
            store.setting(guild, "uwu_delist", "")
        })
        .await??
        .split(',')
        .filter_map(|s| s.parse::<u64>().ok())
        .collect();
        self.excluded.write().insert(guild, channels);
        Ok(())
    }

    async fn load_exclusions(&self, bot: &tagbot_discord::Bot) -> Result {
        for guild in bot.cache().guilds() {
            self.load_exclusion(guild.id).await?;
        }
        Ok(())
    }

    fn is_excluded(&self, guild: u64, channel: u64) -> bool {
        self.excluded
            .read()
            .get(&guild)
            .is_some_and(|channels| channels.contains(&channel))
    }
}
fn cog(ctx: &Context) -> Result<&Arc<Cog>> {
    ctx.bot.state::<Arc<Cog>>()
}
pub fn install(b: &mut Builder, state: &Arc<App>) -> Result {
    let service = Arc::new(Cog {
        app: state.clone(),
        audit: audit::Audit::new(state),
        hooks: Default::default(),
        media: Default::default(),
        events: Default::default(),
        threads: Default::default(),
        excluded: Default::default(),
        me: AtomicU64::new(0),
    });
    b.state::<Arc<dyn Sealer>>(service.clone());
    b.state(service.clone());
    b.prune_channels(|bot, keep| {
        if let Some(cog) = bot.try_state::<Arc<Cog>>() {
            let busy = cog.events.prune(keep);
            cog.audit
                .prune(&|c, last| busy.contains(&c) || keep(c, last));
            cog.hooks.prune(keep);
            cog.threads.lock().retain(|&c, (_, last)| keep(c, *last));
        }
    });
    for name in ["uwulock", "uwuunlock"] {
        b.command(Command::port(name, admin::change)?)
    }
    b.command(Command::port("uwulocks", admin::locks)?);
    b.command(Command::port("uwudelist", admin::delist)?);
    for (event, edit) in [("MESSAGE_CREATE", false), ("MESSAGE_UPDATE", true)] {
        let service = service.clone();
        b.listen_reserved(
            event,
            move |bot, m| {
                if id(&m["guild_id"]).is_some() {
                    if id(&m["guild_id"])
                        .zip(id(&m["channel_id"]))
                        .is_some_and(|(g, c)| service.is_excluded(g, c))
                    {
                        return None;
                    }
                    return service.admit(m, edit, false).map(|ticket| (ticket, None));
                }
                // El gateway ya completa los campos ausentes. En un evento
                // malformado consultar el canal antes de descartar la moderación.
                if service.app.locks.is_empty() {
                    return None;
                }
                let g = bot.cache().channel_guild(id(&m["channel_id"])?)?;
                if id(&m["channel_id"]).is_some_and(|c| service.is_excluded(g, c)) {
                    return None;
                }
                let mut full = m.clone();
                full["guild_id"] = json!(g.to_string());
                service
                    .admit(&full, edit, false)
                    .map(|ticket| (ticket, Some(full)))
            },
            |mut ctx, (ticket, full)| async move {
                if let Some(full) = full {
                    ctx.raw = Arc::new(full);
                }
                let service = cog(&ctx)?;
                service.handle(&ctx, true, ticket).await?;
                service.recover(&ctx.bot).await
            },
        );
    }
    let seen = service.clone();
    b.listen_if(
        "MESSAGE_CREATE",
        move |m| seen.events.checkpoint(m),
        events::checkpoint,
    );
    b.listen("READY", |ctx| async move {
        let cog = cog(&ctx)?;
        cog.me.store(
            id(&ctx.raw["user"]["id"]).unwrap_or_default(),
            Ordering::Relaxed,
        );
        cog.load_exclusions(&ctx.bot).await?;
        cog.sweep(&ctx.bot, true).await
    });
    b.listen("GUILD_CREATE", |ctx| async move {
        let service = cog(&ctx)?;
        if let Some(g) = id(&ctx.raw["id"]) {
            service.load_exclusion(&ctx.bot, g).await?;
        }
        Ok(())
    });
    let locks = state.locks.clone();
    b.listen_if(
        "MESSAGE_REACTION_ADD",
        move |m| {
            id(&m["guild_id"])
                .zip(id(&m["user_id"]))
                .is_some_and(|(g, u)| locks.get(g, u).is_some())
        },
        reaction,
    );
    for event in ["THREAD_CREATE", "THREAD_UPDATE"] {
        b.listen(event, thread)
    }
    Ok(())
}
async fn reaction(ctx: Context) -> Result {
    static LETTERS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[🇦-🇿🅰🅱🅾🅿Ⓜℹ🆎🔠-🔤]\uFE0F?$").expect("patrón fijo"));
    let e = &ctx.raw["emoji"];
    let name = s(&e["name"]);
    let emoji = if let Some(eid) = id(&e["id"]) {
        if !EMOJI_LETTER.is_match(name) {
            return Ok(());
        }
        format!("{name}:{eid}")
    } else {
        if !LETTERS.is_match(name) {
            let plain = unmask(name);
            if plain == name
                || plain.is_empty()
                || !plain.chars().all(py::alpha)
                || name.starts_with(['❌', '⭕', '✖', '✘', '💯', '💲'])
            {
                return Ok(());
            }
        }
        name.into()
    };
    if let (Some(mid), Some(u)) = (id(&ctx.raw["message_id"]), id(&ctx.raw["user_id"])) {
        let _ = ctx
            .bot
            .rest()
            .react(ctx.channel_id(), mid, &emoji, Some(u))
            .await;
    }
    Ok(())
}

async fn thread(ctx: Context) -> Result {
    let (Some(g), Some(t)) = (ctx.guild_id(), id(&ctx.raw["id"])) else {
        return Ok(());
    };
    let Some(current) = ctx.bot.cache().channel(t) else {
        return Ok(());
    };
    let (Some(u), Some(name)) = (id(&current["owner_id"]), current["name"].as_str()) else {
        return Ok(());
    };
    let service = cog(&ctx)?;
    if ctx.before.as_ref().is_some_and(|v| v["name"] == name)
        || service
            .threads
            .lock()
            .get(&t)
            .is_some_and(|(v, _)| v == name)
    {
        return Ok(());
    }
    let Some(lock) = service.app.locks.get(g, u) else {
        return Ok(());
    };
    let next = text::short(name, lock.mode, 100);
    if next == name {
        return Ok(());
    }
    service
        .threads
        .lock()
        .insert(t, (next.clone(), tokio::time::Instant::now()));
    if let Err(e) = ctx
        .bot
        .rest()
        .request(Method::Patch, format!("channels/{t}"), json!({"name":next}))
        .await
    {
        service.threads.lock().remove(&t);
        tracing::warn!("No se pudo cambiar el nombre del hilo {t}: {e}")
    }
    Ok(())
}
#[cfg(test)]
mod tests;
