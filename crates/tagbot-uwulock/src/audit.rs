//! uwulock.py: atribuir respuestas, ecos y webhooks de otros bots.
use crate::{Cog, list, py::decimal, s, space, text};
use indexmap::IndexMap;
use parking_lot::Mutex;
use regex::Regex;
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};
use tagbot_app::{App, Lock};
use tagbot_discord::{Bot, Value, id};
use tagbot_uwu::{is_alphanumeric, is_decimal, unmask};
use tokio::time::Instant;
use unicase::UniCase;

pub fn plain_key(text: &str) -> String {
    UniCase::new(unmask(text))
        .to_folded_case()
        .chars()
        .filter(|c| is_alphanumeric(*c))
        .take(600)
        .collect()
}

// SequenceMatcher(autojunk=False) busca una subcadena contigua. Basta llegar al umbral.
// El índice de posiciones evita comparar todos los pares cuando hay pocas coincidencias.
fn common(a: &[char], b: &[char], need: usize) -> bool {
    let mut positions: HashMap<char, Vec<usize>> = HashMap::new();
    for (i, &ch) in b.iter().enumerate() {
        positions.entry(ch).or_default().push(i + 1)
    }
    let mut run = [(0usize, 0usize); 601];
    for (i, ch) in a.iter().enumerate() {
        if let Some(indices) = positions.get(ch) {
            for &j in indices.iter().rev() {
                let (prev, len) = run[j - 1];
                let n = if prev == i { len + 1 } else { 1 };
                if n >= need {
                    return true;
                }
                run[j] = (i + 1, n);
            }
        }
    }
    false
}
pub fn repeats(said: &str, answer: &str) -> bool {
    let whole = plain_key(said);
    let asked = said
        .trim_start_matches(space)
        .split_once(space)
        .map(|(_, rest)| plain_key(rest.trim_start_matches(space)))
        .unwrap_or_default();
    let chars = whole.chars().collect::<Vec<_>>();
    let asked_len = asked.chars().count();
    for line in answer.lines() {
        let part = plain_key(line);
        let n = part.chars().count();
        if n < 3 {
            continue;
        }
        if (n >= 5 || part == asked) && whole.contains(&part)
            || asked_len >= 3 && part.contains(&asked)
            || chars.len() >= 6 && part.contains(&whole)
        {
            return true;
        }
        let short = n.min(chars.len());
        if short >= 10
            && common(
                &chars,
                &part.chars().collect::<Vec<_>>(),
                8.max((short * 3).div_ceil(5)),
            )
        {
            return true;
        }
    }
    false
}

#[derive(Clone)]
struct Said {
    when: Instant,
    author: u64,
    text: Arc<str>,
    command: bool,
    bot: Option<u64>,
}
type Names = HashMap<String, Vec<String>>;
type Triggers = IndexMap<UniCase<String>, IndexMap<u64, u32>>;
#[derive(Default)]
pub struct Audit {
    names: Mutex<Names>,
    dirty: AtomicBool,
    saving: tokio::sync::Mutex<()>,
    recent: Mutex<IndexMap<u64, u64>>,
    said: Mutex<HashMap<u64, VecDeque<Said>>>,
    triggers: Mutex<Triggers>,
    asked: Mutex<HashMap<u64, (Instant, Option<Instant>)>>,
}

impl Audit {
    pub fn new(app: &App) -> Self {
        let saved = app.store.state("uwu_names", "{}").unwrap_or_default();
        let names = serde_json::from_str(&saved).unwrap_or_else(|_| {
            tracing::warn!("No se pudieron leer los nombres guardados de la gente con uwulock");
            Names::new()
        });
        Self {
            names: Mutex::new(names),
            ..Self::default()
        }
    }
    pub fn note_names(&self, g: u64, u: u64, user: &Value, member: &Value) {
        let key = format!("{g}:{u}");
        for part in [
            &user["username"],
            &user["global_name"],
            &member["nick"],
            &user["nick"],
        ] {
            if let Some(name) = part.as_str() {
                let name = plain_key(name);
                if name.chars().count() < 2 {
                    continue;
                }
                let mut all = self.names.lock();
                let names = all.entry(key.clone()).or_default();
                if !names.contains(&name) {
                    names.push(name);
                    if names.len() > 40 {
                        names.remove(0);
                    }
                    self.dirty.store(true, Ordering::Release);
                }
            }
        }
    }
    pub async fn save_names(&self, app: &Arc<App>) {
        if !self.dirty.load(Ordering::Acquire) {
            return;
        }
        let _guard = self.saving.lock().await;
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return;
        }
        let mut all = self.names.lock().clone();
        let app = app.clone();
        let done = tokio::task::spawn_blocking(move || {
            for v in all.values_mut() {
                v.sort_unstable();
            }
            let Some(json) = serde_json::to_string(&all).ok() else {
                return false;
            };
            app.store.set_state("uwu_names", &json).is_ok()
        })
        .await;
        if !matches!(done, Ok(true)) {
            self.dirty.store(true, Ordering::Release);
            tracing::warn!("No se pudieron guardar los nombres")
        }
    }
    fn impersonated(&self, targets: &[(u64, Lock)], bot: &Bot, g: u64, name: &str) -> bool {
        let key = plain_key(name);
        if key.chars().count() < 2 {
            return false;
        }
        let guild = bot.cache().guild(g);
        for &(u, _) in targets {
            if let Some(m) = guild.as_ref().and_then(|guild| guild.member(u)) {
                self.note_names(g, u, &m["user"], &m)
            }
            if self
                .names
                .lock()
                .get(&format!("{g}:{u}"))
                .is_some_and(|v| v.contains(&key))
            {
                return true;
            }
        }
        false
    }
    fn calls_a_bot(&self, m: &Value, text: &str, me: u64) -> (bool, Option<u64>) {
        static OTHER: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)^(?:[!.?$%^&+=;/\\~>-][a-zİı]|[a-zİı]{1,3}![a-zİı]|pls[\s\x1c-\x1f])")
                .expect("patrón fijo")
        });
        for mention in list(&m["mentions"]) {
            if mention["bot"] == true
                && let Some(u) = id(&mention["id"])
                && u != me
            {
                return (true, Some(u));
            }
        }
        let first = text
            .trim_start_matches(space)
            .split(space)
            .next()
            .unwrap_or_default();
        if let Some((bot, _)) = self
            .triggers
            .lock()
            .get(&Word(first))
            .and_then(|seen| seen.iter().find(|(_, n)| **n >= 2))
        {
            return (true, Some(*bot));
        }
        (OTHER.is_match(text), None)
    }
    pub fn prune(&self, keep: &dyn Fn(u64, Instant) -> bool) {
        self.asked.lock().retain(|&c, (when, _)| keep(c, *when));
        self.said
            .lock()
            .retain(|&c, rows| rows.back().is_some_and(|s| keep(c, s.when)));
    }
    pub fn activate(&self, c: u64, now: Instant) {
        self.asked
            .lock()
            .entry(c)
            .and_modify(|a| a.0 = now)
            .or_insert((now, None));
    }
    // Sin asignaciones en el camino de quien no tiene lock. No se consulta SQLite.
    pub fn note_unlocked(&self, c: u64, m: &Value, me: u64) {
        let active = self
            .asked
            .lock()
            .get(&c)
            .is_some_and(|(when, _)| when.elapsed().as_secs_f64() <= 20.);
        if active
            && self.calls_a_bot(m, s(&m["content"]), me).0
            && let Some(a) = self.asked.lock().get_mut(&c)
        {
            a.1 = Some(Instant::now());
        }
    }
    pub fn note_said(&self, m: &Value, text: &str, head: &str, when: Instant, me: u64) {
        let (Some(g), Some(c), Some(mid), Some(u)) = (
            id(&m["guild_id"]),
            id(&m["channel_id"]),
            id(&m["id"]),
            id(&m["author"]["id"]),
        ) else {
            return;
        };
        self.note_names(g, u, &m["author"], &m["member"]);
        {
            let mut recent = self.recent.lock();
            recent.insert(mid, u);
            if recent.len() > 500 {
                recent.shift_remove_index(0);
            }
        }
        let (command, bot) = if head.is_empty() {
            self.calls_a_bot(m, text, me)
        } else {
            (false, None)
        };
        let mut all = self.said.lock();
        let said = all.entry(c).or_default();
        said.push_back(Said {
            when,
            author: u,
            text: text.into(),
            command,
            bot,
        });
        if said.len() > 5 {
            said.pop_front();
        }
    }
    fn learn(&self, bot: u64, text: &str) {
        let Some(word) = text.split(space).find(|w| !w.is_empty()) else {
            return;
        };
        if !(3..=24).contains(&word.chars().count()) {
            return;
        }
        let mut triggers = self.triggers.lock();
        let count = triggers
            .entry(UniCase::new(word.into()))
            .or_default()
            .entry(bot)
            .or_default();
        *count = count.saturating_add(1);
        if triggers.len() > 300 {
            triggers.shift_remove_index(0);
        }
    }
}
// Consulta sin copiar ni pasar a minúsculas la primera palabra de cada mensaje.

struct Word<'a>(&'a str);
impl std::hash::Hash for Word<'_> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        UniCase::new(self.0).hash(state)
    }
}
impl indexmap::Equivalent<UniCase<String>> for Word<'_> {
    fn equivalent(&self, key: &UniCase<String>) -> bool {
        UniCase::new(self.0) == *key
    }
}
impl Cog {
    pub async fn spoken_for(
        &self,
        bot: &Bot,
        m: &Value,
        edited: bool,
        now: Instant,
        targets: &[(u64, Lock)],
    ) -> bool {
        let Some(g) = id(&m["guild_id"]) else {
            return false;
        };
        let Some(c) = id(&m["channel_id"]) else {
            return false;
        };
        let author = id(&m["author"]["id"]);
        let me = id(&bot.cache().me()["id"]);
        if me.is_some() && author == me {
            return false;
        }
        let hook = id(&m["webhook_id"]);
        if let Some(h) = hook
            && (self.hooks.owns(h) || me.is_some() && id(&m["application_id"]) == me)
        {
            return false;
        }
        let locked = |u| targets.iter().any(|&(id, _)| id == u);
        if let Some(u) = id(&m["interaction_metadata"]["user"]["id"]) {
            return locked(u);
        }
        // El campo antiguo sólo aporta evidencia a favor del borrado.
        if id(&m["interaction"]["user"]["id"]).is_some_and(locked) {
            return true;
        }
        if hook.is_some()
            && self
                .audit
                .impersonated(targets, bot, g, s(&m["author"]["username"]))
        {
            return true;
        }
        let mut tagged = false;
        text::components(list(&m["components"]), 0, &mut |v| {
            tagged |= s(&v["custom_id"])
                .split(|c| !is_decimal(c))
                .filter(|n| !n.is_empty())
                .any(|n| {
                    n.chars()
                        .try_fold(0u64, |v, c| {
                            v.checked_mul(10)?
                                .checked_add(u64::from(decimal(c).to_digit(10)?))
                        })
                        .is_some_and(locked)
                });
        });
        if tagged {
            return true;
        }
        if let Some(mid) = id(&m["message_reference"]["message_id"]) {
            if let Some(&u) = self.audit.recent.lock().get(&mid) {
                return locked(u);
            }
            // discord.py tenía una caché de mensajes. Si Discord omite el padre,
            // consultar sólo el mismo canal, nunca seguir un enlace a otro servidor.
            let fetched;
            let mut parent = &m["referenced_message"];
            if id(&parent["author"]["id"]).is_none() && m["message_reference"]["type"] != 1 {
                if targets.is_empty() {
                    return false;
                }
                let Ok(Ok(value)) = tokio::time::timeout(
                    std::time::Duration::from_secs(2),
                    bot.rest().message(c, mid),
                )
                .await
                else {
                    return true;
                };
                if id(&value["id"]) != Some(mid) || id(&value["author"]["id"]).is_none() {
                    return true;
                }
                fetched = value;
                parent = &fetched;
            }
            if let Some(u) = id(&parent["author"]["id"]) {
                if parent["author"]["bot"] == true {
                    return false;
                }
                if !edited && let Some(a) = author {
                    self.audit.learn(a, s(&parent["content"]));
                }
                return locked(u);
            }
            // Con una instantánea todavía puede ser un eco de lo último que dijo.
        }
        let Some(recent) = self.audit.said.lock().get(&c).cloned() else {
            return false;
        };
        let asked = self.audit.asked.lock().get(&c).and_then(|v| v.1);
        let mut answer = None;
        for (i, said) in recent.iter().rev().enumerate() {
            let age = now.duration_since(said.when).as_secs_f64();
            if age > 20. || !locked(said.author) {
                continue;
            }
            if !edited
                && i == 0
                && age <= 12.
                && said.command
                && (said.bot.is_none() || said.bot == author)
                && !asked.is_some_and(|a| a > said.when && a <= now)
            {
                return true;
            }
            let answer = answer.get_or_insert_with(|| {
                let mut parts = vec![s(&m["content"])];
                for e in list(&m["embeds"]) {
                    text::embed_text(e, &mut parts)
                }
                text::component_text(&m["components"], &mut parts);
                parts.join("\n")
            });
            if repeats(&said.text, answer) {
                return true;
            }
        }
        false
    }
}
