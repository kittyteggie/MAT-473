//! Port del historial y contexto de tagbot/chat/cog.py.
use crate::{Request, id, list, string};
use indexmap::IndexMap;
use regex::{Captures, Regex};
use std::{
    borrow::Cow,
    collections::HashSet,
    sync::{Arc, LazyLock},
};
use tagbot_ai::{config::*, text::*};
use tagbot_discord::{Permissions, Result, Value, messages::snowflake_time};

#[derive(Default)]
pub(crate) struct Channel {
    pub body: String,
    pub scanned: IndexMap<u64, Value>,
    pub seen: HashSet<u64>,
}
#[derive(PartialEq)]
pub(crate) struct Description {
    pub who: String,
    pub text: String,
    pub bot: bool,
}

pub(crate) fn display<'a>(user: &'a Value, member: &'a Value) -> &'a str {
    [&member["nick"], &user["global_name"], &user["username"]]
        .into_iter()
        .filter_map(Value::as_str)
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}
pub(crate) fn words(text: &str) -> String {
    scrub(text)
        .split(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
fn legacy_clean(text: &str) -> &str {
    text.rsplit_once(MARKER).map_or(text, |(s, _)| s.trim())
}
fn with_extras(m: &Value, mut text: String, bot: bool) -> String {
    if bot {
        let embeds = bot_embeds(m);
        if !embeds.is_empty() {
            if !text.is_empty() {
                text.push_str(" — ")
            }
            text.push_str(&embeds);
        }
    }
    format!("{text} {}", attachment_note(m)).trim().into()
}
pub(crate) fn aged(m: &Value, line: String) -> String {
    let age = short_age(id(&m["id"]).map(snowflake_time), None);
    if age.is_empty() {
        line
    } else {
        format!("[{age}] {line}")
    }
}
impl Request<'_> {
    pub(crate) fn author_name(&self) -> &str {
        display(self.ctx.author(), &self.ctx.raw["member"])
    }
    fn who(&self, m: &Value) -> String {
        if m["member"].is_object() {
            return display(&m["author"], &m["member"]).into();
        }
        let member = id(&m["author"]["id"]).and_then(|u| self.guild.as_ref()?.member(u));
        display(&m["author"], member.as_deref().unwrap_or(&Value::Null)).into()
    }
    // Message.clean_content de discord.py, antes de scrub y de compactar espacios.
    fn clean_content<'m>(&self, m: &'m Value) -> Cow<'m, str> {
        static MENTION: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"<(@[!&]?|#)([0-9]{15,20})>").expect("patrón fijo"));
        static ESCAPE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"@(everyone|here|[!&]?[0-9]{17,20})").expect("patrón fijo")
        });
        let raw = string(&m["content"]);
        let clean = MENTION.replace_all(raw, |c: &Captures| {
            let key = c[2].parse::<u64>().ok();
            let guild = self.guild.as_ref();
            match &c[1] {
                "#" => key.and_then(|k| guild?.channel(k)).map_or_else(
                    || "#deleted-channel".into(),
                    |r| format!("#{}", string(&r["name"])),
                ),
                "@&" => key.and_then(|k| guild?.role(k)).map_or_else(
                    || "@deleted-role".into(),
                    |r| format!("@{}", string(&r["name"])),
                ),
                _ => {
                    if let Some(member) = key.and_then(|k| guild?.member(k)) {
                        format!("@{}", display(&member["user"], &member))
                    } else if let Some(u) =
                        list(&m["mentions"]).iter().find(|u| id(&u["id"]) == key)
                    {
                        format!("@{}", display(u, &u["member"]))
                    } else {
                        "@deleted-user".into()
                    }
                }
            }
        });
        if let Cow::Owned(escaped) = ESCAPE.replace_all(&clean, "@\u{200b}$1") {
            Cow::Owned(escaped)
        } else {
            clean
        }
    }
    pub(crate) fn place_block(&self) -> String {
        let room = self.room();
        let c = room.as_deref().unwrap_or(&self.ctx.raw["channel"]);
        let guild = self.guild.as_ref().map(|g| g.info());
        let name = clean_name(c["name"].as_str().unwrap_or("?"));
        let server = clean_name(
            guild
                .as_ref()
                .and_then(|g| g["name"].as_str())
                .unwrap_or("?"),
        );
        let mut text = format!("Servidor «{server}», canal #{name}");
        let topic = words(string(&c["topic"]));
        if !topic.is_empty() {
            text.push_str(&format!(" (tema del canal: {})", trim(&topic, 200)))
        }
        text.push('.');
        text
    }
    fn own(&self, m: &Value) -> bool {
        id(&m["author"]["id"]) == Some(self.me)
    }
    fn answer_text(&self, m: &Value) -> Result<Option<Arc<str>>> {
        let Some(key) = id(&m["id"]) else {
            return Ok(None);
        };
        if let Some(hit) = self.chat.answers.lock().get(&key).cloned() {
            return Ok(Some(hit));
        }
        Ok(self.chat.app.store.chat_message(key)?.map(Arc::from))
    }
    pub(crate) fn is_chat_message(&self, m: &Value) -> Result<bool> {
        Ok(self.own(m)
            && (self.answer_text(m)?.is_some() || string(&m["content"]).contains(MARKER)))
    }
    fn own_output(m: &Value, known: bool) -> bool {
        let text = string(&m["content"]);
        !known
            && !text.contains(MARKER)
            && (!list(&m["embeds"]).is_empty()
                || !list(&m["attachments"]).is_empty()
                || text.starts_with(TAG_HEADING))
    }
    fn chat_question<'t>(&self, text: &'t str) -> Option<&'t str> {
        let Some(command) = text.strip_prefix(self.ctx.bot.prefix()) else {
            return Some(text);
        };
        let (word, rest) = command.split_once(' ').unwrap_or((command, ""));
        let word = word.trim().to_lowercase();
        (!word.is_empty() && self.ctx.bot.get_command(&word)?.meta.name == "ask")
            .then(|| rest.trim())
    }
    pub(crate) fn describe(&self, m: &Value) -> Result<Option<Description>> {
        let mut text = words(&self.clean_content(m));
        let (who, bot) = if self.own(m) {
            let known = self.answer_text(m)?;
            let name = self.settings().bot_name.clone();
            if !Self::own_output(m, known.is_some()) {
                let text = words(known.as_deref().unwrap_or_else(|| legacy_clean(&text)));
                return Ok((!text.is_empty()).then_some(Description {
                    who: name,
                    text,
                    bot: false,
                }));
            }
            if is_notice(m) {
                return Ok(None);
            }
            (name, true)
        } else {
            let bot = m["author"]["bot"] == true;
            if !bot && text.starts_with(self.ctx.bot.prefix()) {
                let Some(q) = self.chat_question(&text) else {
                    return Ok(None);
                };
                text = q.into()
            }
            (self.who(m), bot)
        };
        let text = with_extras(m, text, bot);
        Ok((!text.is_empty()).then_some(Description { who, text, bot }))
    }
    pub(crate) fn reply_target(&self, m: &Value) -> String {
        let p = &m["referenced_message"];
        if !p.is_object() {
            String::new()
        } else if self.own(p) {
            "tú".into()
        } else {
            clean_name(&self.who(p))
        }
    }
    fn channel_line(&self, m: &Value, d: &Description, cap: usize) -> String {
        let mut who = d.who.clone();
        if self.own(m) && !d.bot {
            who.push_str(" (tú)")
        }
        let target = self.reply_target(m);
        if !target.is_empty() {
            who.push_str(" → ");
            who.push_str(&target)
        }
        aged(m, speaker_line(&who, &trim(&d.text, cap), d.bot))
    }
    pub(crate) async fn channel_context(&self) -> Result<Channel> {
        let mut out = Channel::default();
        let s = self.settings();
        let (limit, budget) = (s.channel_context as usize, s.channel_chars as usize);
        if limit == 0 {
            return Ok(out);
        }
        let c = self.ctx.channel_id();
        if self
            .guild
            .as_ref()
            .and_then(|g| g.member(self.me))
            .is_some()
            && !self
                .ctx
                .bot
                .bot_permissions(self.g, c)
                .contains(Permissions::READ_MESSAGE_HISTORY)
        {
            if self
                .chat
                .unreadable
                .lock()
                .insert(c, tokio::time::Instant::now())
                .is_none()
            {
                tracing::warn!(
                    "No tengo el permiso «Leer el historial de mensajes» en el canal {c}: no puedo ver el contexto de la charla."
                );
            }
            return Ok(out);
        }
        let mut before = self.ctx.message_id();
        let mut remaining = CHANNEL_SCAN.max(limit.saturating_mul(2));
        let (mut used, mut lines, mut last) = (0, vec![], None);
        'pages: while remaining > 0 {
            let count = remaining.min(100);
            let Ok(rows) = self
                .ctx
                .bot
                .rest()
                .history(c, count as u8, before, None)
                .await
            else {
                return Ok(Channel::default());
            };
            let size = rows.len();
            before = rows.last().and_then(|m| id(&m["id"]));
            for m in rows {
                let Some(key) = id(&m["id"]) else { continue };
                let described = self.describe(&m)?;
                let m = out.scanned.entry(key).or_insert(m);
                let Some(d) = described else { continue };
                if last.as_ref() == Some(&d) {
                    continue;
                }
                let cap = if lines.is_empty() {
                    CHANNEL_LINE * 3
                } else {
                    CHANNEL_LINE
                };
                let mut line = self.channel_line(m, &d, cap);
                last = Some(d);
                if used + line.chars().count() + 1 > budget {
                    if !lines.is_empty() {
                        break 'pages;
                    }
                    line = trim(&line, budget).into_owned();
                }
                used += line.chars().count() + 1;
                lines.push(line);
                out.seen.insert(key);
                if lines.len() >= limit {
                    break 'pages;
                }
            }
            if size < count || before.is_none() {
                break;
            }
            remaining -= count;
        }
        lines.reverse();
        out.body = lines.join("\n");
        Ok(out)
    }
    pub(crate) async fn replied_message(&self, m: &Value) -> Option<Value> {
        let key = id(&m["message_reference"]["message_id"])?;
        if m["referenced_message"].is_object() {
            return Some(m["referenced_message"].clone());
        }
        self.ctx
            .bot
            .rest()
            .message(self.ctx.channel_id(), key)
            .await
            .ok()
    }
    pub(crate) fn quoted_text(&self, p: &Value) -> Result<String> {
        let (mut who, mut text, bot) = if let Some(d) = self.describe(p)? {
            (d.who, d.text, d.bot)
        } else {
            let text = words(&self.clean_content(p));
            let embeds = bot_embeds(p);
            (
                self.who(p),
                [text, embeds]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" — "),
                p["author"]["bot"] == true,
            )
        };
        if self.own(p) && !bot {
            who = format!("{} (tú)", self.settings().bot_name);
            text = scrub(self.answer_text(p)?.as_deref().unwrap_or(&text)).into_owned();
        }
        if text.is_empty() {
            return Ok(text);
        }
        Ok(aged(p, speaker_line(&who, &trim(&text, 6000), bot)))
    }
    pub(crate) async fn history(
        &self,
        parent: Option<&Value>,
        channel: &Channel,
    ) -> Result<Vec<(bool, String)>> {
        let mut turns = Vec::new();
        if self.ctx.is_interaction() {
            return Ok(turns);
        }
        let mut current = Cow::Borrowed(self.ctx.raw.as_ref());
        let mut total = 0;
        for hop in 0..MAX_HOPS {
            let Some(key) = id(&current["message_reference"]["message_id"]) else {
                break;
            };
            let prev = if let Some(p) = parent.filter(|_| hop == 0) {
                Cow::Borrowed(p)
            } else if current["referenced_message"].is_object() {
                Cow::Owned(current["referenced_message"].clone())
            } else if let Some(m) = channel.scanned.get(&key) {
                Cow::Borrowed(m)
            } else if let Ok(p) = self
                .ctx
                .bot
                .rest()
                .message(self.ctx.channel_id(), key)
                .await
            {
                Cow::Owned(p)
            } else {
                break;
            };
            current = prev;
            if channel.seen.contains(&key) {
                continue;
            }
            let m = &*current;
            let own = self.own(m);
            let known = if own { self.answer_text(m)? } else { None };
            let assistant = own && !Self::own_output(m, known.is_some());
            let line = if assistant {
                let text = scrub(
                    known
                        .as_deref()
                        .unwrap_or_else(|| legacy_clean(string(&m["content"]))),
                );
                format!("{} {}", text.trim(), attachment_note(m))
                    .trim()
                    .to_owned()
            } else {
                if own && is_notice(m) {
                    continue;
                }
                let bot = own || m["author"]["bot"] == true;
                let text = with_extras(m, words(&self.clean_content(m)), bot);
                if text.is_empty() {
                    continue;
                }
                let who = if own {
                    self.settings().bot_name.clone()
                } else {
                    self.who(m)
                };
                speaker_line(&who, &text, bot)
            };
            if line.is_empty() {
                continue;
            }
            let line = trim(&line, 1500).into_owned();
            total += line.chars().count();
            if total > HISTORY_CHARS {
                break;
            }
            turns.push((assistant, line));
        }
        while turns.last().is_some_and(|(assistant, _)| *assistant) {
            turns.pop();
        }
        turns.reverse();
        Ok(turns)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tagbot_app::{App, Config};
    use tagbot_discord::{json, testkit::*};
    #[tokio::test]
    async fn golden_describe_channel_line_and_quoted_text() -> anyhow::Result<()> {
        let state = App::memory(Config::default())?;
        let mut builder = state.builder();
        crate::install(&mut builder, &state)?;
        let (bot, _) = builder.test()?;
        bot.dispatch("READY", json!({"user":user(999,"TagBot"),"guilds":[]}))
            .await;
        let ctx = bot.context("MESSAGE_CREATE", message("hola"));
        let req = Request::new(&ctx)?;
        let cases: Value = serde_json::from_str(include_str!("../tests/golden/chat.json"))?;
        for case in list(&cases["messages"]) {
            let m = &case["message"];
            let desc = req.describe(m)?;
            let actual = desc
                .as_ref()
                .map(|d| json!([d.who, d.text, d.bot]))
                .unwrap_or_default();
            assert_eq!(actual, case["desc"], "{m}");
            let line = desc
                .as_ref()
                .map(|d| req.channel_line(m, d, 400))
                .unwrap_or_default();
            assert_eq!(line, case["line"], "{m}");
            assert_eq!(req.quoted_text(m)?, case["quoted"], "{m}");
        }
        bot.shutdown().await;
        Ok(())
    }
}
