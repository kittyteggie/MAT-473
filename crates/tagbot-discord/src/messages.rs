//! Respuestas y formatos de tagbot/messages.py y tagbot/discordutil.py.
use crate::{Error, Value, id, json, list, string};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime};
use regex::{Captures, Regex};
use std::sync::LazyLock;

pub fn discord_time(iso: &str, style: &str) -> String {
    if iso.is_empty() {
        return "—".into();
    }
    let time = DateTime::parse_from_rfc3339(iso)
        .map(|d| d.timestamp_micros())
        .ok()
        .or_else(|| {
            let naive = iso.parse::<NaiveDateTime>().ok().or_else(|| {
                NaiveDate::parse_from_str(iso, "%Y-%m-%d")
                    .ok()?
                    .and_hms_opt(0, 0, 0)
            })?;
            Some(
                naive
                    .and_local_timezone(Local)
                    .earliest()?
                    .timestamp_micros(),
            )
        });
    match time {
        Some(t) => format!("<t:{}:{style}>", t / 1_000_000),
        None => iso.chars().take(100).collect(),
    }
}
pub fn when(iso: &str) -> String {
    if iso.is_empty() {
        "Nunca".into()
    } else {
        format!("{}\n-> {}", discord_time(iso, "R"), discord_time(iso, "F"))
    }
}
pub fn information(rows: &[(&str, &str)], title: &str) -> String {
    let text = rows
        .iter()
        .map(|(k, v)| format!("**{k}**: {v}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!("### {title}\n{text}")
}
fn shortened(s: &str, n: usize) -> String {
    if let Some((end, _)) = s.char_indices().nth(n) {
        format!("{}…", &s[..end])
    } else {
        s.into()
    }
}
pub fn code(text: &str) -> String {
    format!("`{}`", shortened(&text.replace('`', "´"), 90))
}
pub fn usage(prefix: &str, name: &str) -> String {
    if name.contains(crate::space) {
        code(&format!("{prefix}tag \"{name}\""))
    } else {
        code(&format!("{prefix}tag {name}"))
    }
}
pub fn display_name(s: &str) -> String {
    static MENTION: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"@(everyone|here|[!&]?[0-9]{17,20})").unwrap());
    static MARKDOWN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?m)(<[^: >]+:/[^ >]+>|(?:https?|steam)://[^\s<]+[^<.,:;"'\]\s])|[_\\~|*`]|^>(?:>>)?\s|\[.+\]\(.+\)|^#{1,3}|^\s*-"#).unwrap()
    });
    let s = MENTION.replace_all(s, "@\u{200b}$1");
    MARKDOWN
        .replace_all(&s, |c: &Captures<'_>| {
            if c.get(1).is_some() {
                c[0].to_owned()
            } else {
                format!("\\{}", &c[0])
            }
        })
        .into_owned()
}
pub fn notice(text: &str) -> Value {
    let mut e = json!({"type":"rich","flags":0,"color":0x99aab5});
    if !text.is_empty() {
        e["description"] = json!(text)
    }
    e
}
pub fn success(title: &str, description: &str) -> Value {
    let mut e = notice(description);
    e["title"] = json!(format!("✅ {title}"));
    e["color"] = json!(0x57f287);
    e
}
pub fn failure(text: &str, tag: Option<&str>) -> Value {
    let mut e = notice(text);
    e["color"] = json!(0xed4245);
    e["title"] = json!(match tag.filter(|s| !s.is_empty()) {
        Some(name) => format!(
            "⚠️ No se pudo mostrar «{}»",
            shortened(&display_name(name), 80)
        ),
        None => "⚠️ No se pudo completar el comando".into(),
    });
    e
}
pub fn error_text(error: &Error, prefix: &str, usage: &str, topic: &str) -> String {
    match error {
        Error::Tag(e) => e.message.chars().take(1800).collect(),
        Error::GuildOnly => "Esto solo funciona dentro de un servidor.".into(),
        Error::MissingPermissions => "Necesitas el permiso «Gestionar servidor».".into(),
        Error::Cooldown(t) => format!("Espera {t:.1} segundos antes de repetir el comando."),
        Error::MissingAttachment => {
            format!("Adjunta el archivo JSON exportado de NotSoBot al comando {prefix}tag import.")
        }
        Error::Input => {
            let hint = if usage.is_empty() {
                String::new()
            } else {
                format!("\nUso: {}", code(usage))
            };
            format!("Faltan argumentos o tienen un formato inválido.{hint}\nMás ayuda: {prefix}help {topic}").trim_end().into()
        }
        Error::Http(403, _) => {
            "Me faltan permisos para enviar mensajes, archivos o embeds en este canal.".into()
        }
        Error::Http(..) => {
            "Discord no pudo procesar el mensaje. Revisa el contenido y los permisos del canal."
                .into()
        }
        _ => {
            tracing::error!(%error,"Error del comando");
            "No se pudo completar el comando. Revisa el registro del bot.".into()
        }
    }
}
pub fn embed_len(e: &Value) -> usize {
    let len = |x: &Value| string(x).chars().count();
    len(&e["title"])
        + len(&e["description"])
        + len(&e["footer"]["text"])
        + len(&e["author"]["name"])
        + list(&e["fields"])
            .iter()
            .map(|f| len(&f["name"]) + len(&f["value"]))
            .sum::<usize>()
}
pub fn is_nsfw(channel: &Value) -> bool {
    channel["nsfw"] == true && !matches!(channel["type"].as_u64(), Some(1 | 3 | 10..=12))
}
pub fn upload_limit(guild: &Value) -> usize {
    (match guild["premium_tier"].as_u64() {
        Some(3) => 100,
        Some(2) => 50,
        _ => 10,
    }) * 1024
        * 1024
}
pub fn user_data(user: &Value, member: &Value, guild: Option<u64>) -> Value {
    let uid = id(&user["id"]).unwrap_or_default();
    let name = string(&user["username"]);
    let nick = member["nick"]
        .as_str()
        .or_else(|| user["global_name"].as_str())
        .unwrap_or(name);
    let disc = user["discriminator"].as_str().unwrap_or("0");
    let tag = if disc == "0" {
        name.into()
    } else {
        format!("{name}#{disc}")
    };
    let cdn = "https://cdn.discordapp.com";
    let avatar_url = |key: &str, path: String| {
        let ext = if key.starts_with("a_") { "gif" } else { "png" };
        format!("{cdn}/{path}/{key}.{ext}?size=1024")
    };
    let avatar = if let (Some(g), Some(key)) = (guild, member["avatar"].as_str()) {
        avatar_url(key, format!("guilds/{g}/users/{uid}/avatars"))
    } else if let Some(key) = user["avatar"].as_str() {
        avatar_url(key, format!("avatars/{uid}"))
    } else {
        let index = if disc == "0" {
            (uid >> 22) % 6
        } else {
            disc.parse::<u64>().unwrap_or_default() % 5
        };
        format!("{cdn}/embed/avatars/{index}.png")
    };
    json!({"id":uid.to_string(),"name":name,"nick":nick,"mention":format!("<@{uid}>"),"avatar":avatar,
        "tag":tag,"discriminator":disc,"username":name,"avatarUrl":avatar,"status":member["status"].as_str().unwrap_or("offline")})
}

const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;
pub fn snowflake_time(snowflake: u64) -> chrono::DateTime<chrono::Utc> {
    // Los 42 bits de tiempo siempre caben en el intervalo de chrono.
    chrono::DateTime::from_timestamp_millis(DISCORD_EPOCH_MS + (snowflake >> 22) as i64)
        .unwrap_or(chrono::DateTime::UNIX_EPOCH)
}
pub fn time_snowflake(time: chrono::DateTime<chrono::Utc>, high: bool) -> Option<u64> {
    let ms = u64::try_from(time.timestamp_millis() - DISCORD_EPOCH_MS).ok()?;
    ms.checked_mul(1 << 22)?
        .checked_add(if high { (1 << 22) - 1 } else { 0 })
}
