//! uwulock.py: formato de texto, reenvíos, encuestas y límites de Discord.
use crate::{list, s, space};
use chrono::{DateTime, Utc};
use regex::Regex;
use std::sync::LazyLock;
use tagbot_app::App;
use tagbot_discord::{Bot, Value, id, json, messages};
use tagbot_uwu::{PROTECTED, seal, seal_short};

pub fn short(text: &str, mode: &str, limit: usize) -> String {
    seal_short(text, mode).chars().take(limit).collect()
}

pub fn command_head<'a>(bot: &Bot, app: &App, content: &'a str) -> &'a str {
    if let Some(rest) = content.strip_prefix(bot.prefix()) {
        let first = rest.split(space).next().unwrap_or_default();
        if !first.is_empty() && bot.get_command(&first.to_lowercase()).is_some() {
            return &content[..bot.prefix().len() + first.len()];
        }
        return "";
    }
    if let Some(tail) = content.strip_prefix("<@")
        && let Some((number, _)) = tail.split_once('>')
        && let Some(me) = id(&bot.cache().me()["id"])
        && number.strip_prefix('!').unwrap_or(number) == me.to_string()
    {
        return &content[..number.len() + 3];
    }
    app.name_pattern.find(content).map_or("", |m| m.as_str())
}

pub fn transform(content: &str, head: &str, mode: &str) -> String {
    let tail = content
        .strip_prefix(head)
        .unwrap_or(content)
        .trim_start_matches(space);
    if tail.is_empty() {
        return content.into();
    }
    let mut out = content[..content.len() - tail.len()].to_owned();
    out.push_str(&seal(tail, mode, &[]));
    out
}
pub fn webhook_username(name: &str) -> String {
    static BANNED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("(?i)d[iİı]scord|clyde").expect("patrón fijo"));
    let name = BANNED.replace_all(name, |c: &regex::Captures<'_>| {
        let mut word = c[0].to_owned();
        if let Some((i, _)) = word.char_indices().nth(3) {
            word.insert(i, '\u{200b}')
        }
        word
    });
    let name = name.trim_matches(space);
    if name.is_empty() {
        "?".into()
    } else {
        name.chars().take(80).collect()
    }
}

pub fn split_message(mut text: &str, limit: usize) -> Vec<String> {
    static MASKED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\[[^\]\n]*\]\(<?https?://[^)\s]*\)").expect("patrón fijo")
    });
    let mut chunks = Vec::new();
    while !text.is_empty() {
        let (mut used, mut size, mut end) = (0, 0, 0);
        for c in text.chars() {
            used += c.len_utf16();
            if used > limit && size > 0 {
                break;
            }
            size += 1;
            end += c.len_utf8();
        }
        if end == text.len() {
            chunks.push(text.into());
            break;
        }
        let mid = text[..end]
            .char_indices()
            .nth(size / 2)
            .map_or(0, |(i, _)| i);
        let mut cut = ['\n', ' ']
            .into_iter()
            .find_map(|ch| text[..end].rfind(ch).filter(|&i| i > 0 && i >= mid))
            .unwrap_or(end);
        for pattern in [&*MASKED, &*PROTECTED] {
            for m in pattern.find_iter(text) {
                if m.start() >= cut {
                    break;
                }
                if m.start() > 0 && m.end() > cut {
                    cut = m.start();
                    break;
                }
            }
        }
        while let Some((prev, c)) = text[..cut].char_indices().next_back() {
            if prev == 0
                || !(c == '\u{200d}'
                    || text[cut..].starts_with(['\u{200d}', '\u{fe0f}'])
                    || matches!(text[cut..].chars().next(), Some('🏻'..='🏿')))
            {
                break;
            }
            cut = prev;
        }
        chunks.push(text[..cut].into());
        text = text[cut..].trim_start_matches(['\n', ' ']);
    }
    chunks
}

pub fn embed_text<'a>(embed: &'a Value, parts: &mut Vec<&'a str>) {
    parts.extend([
        s(&embed["author"]["name"]),
        s(&embed["title"]),
        s(&embed["description"]),
    ]);
    for field in list(&embed["fields"]) {
        parts.extend([s(&field["name"]), s(&field["value"])]);
    }
    parts.push(s(&embed["footer"]["text"]));
}
pub fn components<'a>(items: &'a [Value], depth: usize, f: &mut impl FnMut(&'a Value)) {
    if depth > 6 {
        return;
    }
    for item in items {
        f(item);
        for name in ["children", "components", "items"] {
            if let Some(inner) = item[name].as_array() {
                components(inner, depth + 1, f)
            }
        }
        if item["accessory"].is_object() {
            components(std::slice::from_ref(&item["accessory"]), depth + 1, f)
        }
    }
}
pub fn component_text<'a>(items: &'a Value, parts: &mut Vec<&'a str>) {
    components(list(items), 0, &mut |v| {
        parts.extend([s(&v["content"]), s(&v["label"]), s(&v["placeholder"])]);
        for option in list(&v["options"]) {
            parts.extend([s(&option["label"]), s(&option["description"])]);
        }
    });
}
pub fn material_text(msg: &Value) -> String {
    let mut parts = vec![s(&msg["content"])];
    for copy in list(&msg["message_snapshots"]) {
        let m = &copy["message"];
        parts.push(s(&m["content"]));
        for e in list(&m["embeds"]) {
            if e["type"] == "rich" {
                embed_text(e, &mut parts)
            }
        }
        component_text(&m["components"], &mut parts);
    }
    parts.retain(|p| !p.is_empty());
    parts.join("\n")
}
pub fn timestamp(v: &Value) -> Option<DateTime<Utc>> {
    Some(DateTime::parse_from_rfc3339(v.as_str()?).ok()?.to_utc())
}
pub fn sealed_poll(p: &Value, mode: &str, start: Option<DateTime<Utc>>) -> Value {
    let duration = p["duration"]
        .as_f64()
        .or_else(|| {
            let diff = timestamp(&p["expiry"])? - start?;
            Some(diff.num_milliseconds() as f64 / 3_600_000.)
        })
        .unwrap_or(1.)
        .round_ties_even()
        .clamp(1., 768.) as u32;
    let question = s(&p["question"]["text"]);
    let answers: Vec<_> = list(&p["answers"])
        .iter()
        .map(|a| {
            let m = &a["poll_media"];
            let mut out = json!({"text":short(s(&m["text"]),mode,55)});
            if m["emoji"].is_object() {
                out["emoji"] = m["emoji"].clone()
            }
            json!({"poll_media":out})
        })
        .collect();
    json!({"question":{"text":short(if question.is_empty(){"?"}else{question},mode,300)},"answers":answers,"duration":duration,"allow_multiselect":p["allow_multiselect"]==true,"layout_type":1})
}

pub fn seal_field(e: &mut Value, key: &str, mode: &str, n: usize) {
    if let Some(text) = e[key].as_str().filter(|v| !v.is_empty()) {
        e[key] = json!(short(text, mode, n))
    }
}
pub fn sealed_embed(e: &mut Value, mode: &str, media: bool) {
    if !media {
        // Un tag puede controlar también el destino del título, iconos y
        // nombres de adjuntos. Solo conservar imágenes locales que se van a
        // cotejar con el resultado de la conversión.
        if let Some(obj) = e.as_object_mut() {
            for key in ["url", "provider", "video"] {
                obj.remove(key);
            }
            for key in ["author", "footer"] {
                if let Some(part) = obj.get_mut(key).and_then(Value::as_object_mut) {
                    part.retain(|k, _| matches!(k.as_str(), "name" | "text"));
                }
            }
            for key in ["image", "thumbnail"] {
                if let Some(img) = obj.get_mut(key) {
                    if s(&img["url"]).starts_with("attachment://") {
                        *img = json!({"url":img["url"]});
                    } else {
                        obj.remove(key);
                    }
                }
            }
        }
    }
    seal_field(e, "title", mode, 256);
    if let Some(desc) = e["description"].as_str().filter(|d| !d.is_empty()) {
        e["description"] = json!(seal(desc, mode, &[]).chars().take(4096).collect::<String>());
    }
    for (k, field, n) in [("author", "name", 256), ("footer", "text", 2048)] {
        if let Some(part) = e.get_mut(k) {
            seal_field(part, field, mode, n);
        }
    }
    if let Some(fields) = e.get_mut("fields").and_then(Value::as_array_mut) {
        fields.truncate(25);
        for f in fields {
            seal_field(f, "name", mode, 256);
            seal_field(f, "value", mode, 1024);
        }
    }
}
pub fn fit_embeds(embeds: &mut Vec<Value>) {
    embeds.truncate(10);
    loop {
        let total = embeds.iter().map(messages::embed_len).sum::<usize>();
        if total <= 6000 {
            break;
        }
        let Some((i, len)) = embeds
            .iter()
            .enumerate()
            .map(|(i, e)| (i, s(&e["description"]).chars().count()))
            .rev()
            .max_by_key(|&(_, n)| n)
        else {
            break;
        };
        if len > 20 {
            let desc = s(&embeds[i]["description"])
                .chars()
                .take(len.saturating_sub(total - 6000 + 1).max(19))
                .collect::<String>();
            embeds[i]["description"] = json!(format!("{}…", desc.trim_end_matches(space)));
        } else if let Some(f) = embeds
            .iter_mut()
            .rev()
            .filter_map(|e| e.get_mut("fields")?.as_array_mut())
            .find(|f| !f.is_empty())
        {
            f.pop();
        } else {
            embeds.pop();
        }
    }
}
// El tipo 0 sólo cita un ID. El 1 publica una copia sin pasar por el sellador.
pub fn ordinary_reference(r: &Value) -> bool {
    r.is_null() || r.is_object() && r.get("type").is_none_or(|t| t == 0)
}

pub fn reply_line(m: &Value, g: u64, c: u64, app: &App, mode: &str) -> String {
    if !list(&m["message_snapshots"]).is_empty() {
        return "-# ↪ reenviado\n".into();
    }
    let r = &m["message_reference"];
    let Some(mid) = id(&r["message_id"]).filter(|_| m["type"] == 19) else {
        return String::new();
    };
    let parent = &m["referenced_message"];
    let name = if parent["author"].is_object() {
        let user = messages::user_data(&parent["author"], &parent["member"], Some(g));
        let nick = s(&user["nick"]);
        let uid = id(&parent["author"]["id"]);
        let locked = if uid == id(&m["author"]["id"]) {
            Some(mode)
        } else {
            uid.and_then(|u| app.uwu_mode(g, u))
        };
        let sealed = locked.map(|mode| seal_short(nick, mode));
        format!(
            " a {}",
            messages::display_name(sealed.as_deref().unwrap_or(nick))
        )
    } else {
        String::new()
    };
    let channel = id(&r["channel_id"]).unwrap_or(c);
    format!("-# ↪ [respuesta{name}](<https://discord.com/channels/{g}/{channel}/{mid}>)\n")
}
