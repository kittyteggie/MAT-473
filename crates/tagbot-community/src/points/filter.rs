//! Descarte en memoria de mensajes de tagbot/points.py.
use parking_lot::Mutex;
use std::{
    collections::{HashSet, VecDeque},
    sync::OnceLock,
    time::Duration,
};
use tagbot_discord::{Bot, Value, id};
use tokio::time::Instant;

pub(crate) const COOLDOWN: u64 = 15;

pub(crate) fn space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}

// Solo se guardan los autores de los últimos 15 segundos. Una cola evita
// recorrer todos los usuarios al limpiar el límite.
#[derive(Default)]
struct Cooldown {
    active: HashSet<(u64, u64)>,
    queue: VecDeque<(Instant, (u64, u64))>,
}
impl Cooldown {
    fn take(&mut self, key: (u64, u64)) -> bool {
        let now = Instant::now();
        while let Some(&(start, k)) = self.queue.front() {
            if now.duration_since(start) < Duration::from_secs(COOLDOWN) {
                break;
            }
            self.queue.pop_front();
            self.active.remove(&k);
        }
        if !self.active.insert(key) {
            return false;
        }
        self.queue.push_back((now, key));
        true
    }
}

#[derive(Default)]
pub(super) struct Filter {
    names: OnceLock<HashSet<String>>,
    cooldown: Mutex<Cooldown>,
}
impl Filter {
    pub(super) fn init(&self, bot: &Bot) {
        self.names.get_or_init(|| {
            bot.commands()
                .filter(|c| !c.meta.name.contains(' '))
                .flat_map(|c| std::iter::once(&c.meta.name).chain(&c.meta.aliases))
                .cloned()
                .collect()
        });
    }
    // Sin I/O ni creación de tareas para mensajes descartados. Antes del primer
    // READY puede faltar el catálogo: resolver ese primer prefijo en el callback.
    pub(super) fn known(&self, name: &str) -> bool {
        self.names.get().is_some_and(|names| {
            names.contains(name)
                || (!name
                    .bytes()
                    .all(|b| b.is_ascii() && !b.is_ascii_uppercase())
                    && names.contains(&name.to_lowercase()))
        })
    }
    pub(super) fn accept(&self, m: &Value, prefix: &str) -> bool {
        let guild = &m["guild_id"];
        if guild.is_null() {
            return false;
        }
        let author = &m["author"];
        if author["bot"] == true || !m["webhook_id"].is_null() {
            return false;
        }
        let (Some(g), Some(u)) = (id(guild), id(&author["id"])) else {
            return false;
        };
        let content = m["content"]
            .as_str()
            .unwrap_or_default()
            .trim_matches(space);
        if content.is_empty() && m["attachments"].as_array().is_none_or(Vec::is_empty) {
            return false;
        }
        if let Some(name) = command_word(content, prefix) {
            return !self.known(name);
        }
        self.take((g, u))
    }
    pub(super) fn take(&self, key: (u64, u64)) -> bool {
        self.cooldown.lock().take(key)
    }
}
pub(super) fn command_word<'a>(content: &'a str, prefix: &str) -> Option<&'a str> {
    content
        .strip_prefix(prefix)?
        .trim_start_matches(space)
        .split(space)
        .next()
        .filter(|s| !s.is_empty())
}
