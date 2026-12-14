//! Fuentes comunes de imagecmds.py y mediacmds.py.
use regex::Regex;
use std::sync::LazyLock;
use tagbot_app::{
    avatar_url,
    util::{CUSTOM_EMOJI, MENTION, UNICODE_EMOJI, twemoji_url},
};
use tagbot_discord::{Context, Value, id, messages};

pub fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

pub fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

pub static URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<?(https?://[^\s<>]+)>?").expect("patrón fijo"));

pub fn full<'a>(re: &Regex, value: &'a str) -> Option<regex::Captures<'a>> {
    re.captures(value).filter(|c| c[0].len() == value.len())
}

pub fn link(token: &str) -> Option<&str> {
    Some(full(&URL, token)?.get(1)?.as_str())
}

pub fn token_url(ctx: &Context, token: &str, animated: bool) -> Option<String> {
    if animated {
        if let Some(url) = link(token) {
            return Some(url.to_owned());
        }
    } else {
        static IMAGE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^https?://\S+$").expect("patrón fijo"));
        let bare = token.trim_matches(['<', '>']);
        if IMAGE.is_match(bare) {
            return Some(bare.to_owned());
        }
    }
    if let Some(c) = full(&MENTION, token) {
        let uid = c[1].parse().ok()?;
        let cached = ctx
            .guild_id()
            .and_then(|g| ctx.bot.cache().guild(g))
            .and_then(|g| g.member(uid));
        let (user, member) = if let Some(m) = &cached {
            (&m["user"], &**m)
        } else {
            let u = list(&ctx.raw["mentions"])
                .iter()
                .find(|u| id(&u["id"]) == Some(uid))?;
            (u, &u["member"])
        };
        if animated {
            let data = messages::user_data(user, member, ctx.guild_id());
            let avatar = text(&data["avatar"]);
            if avatar.ends_with(".gif?size=1024") {
                return Some(avatar.replace("?size=1024", "?size=512"));
            }
        }
        return Some(avatar_url(user, member, ctx.guild_id()));
    }
    if let Some(c) = full(&CUSTOM_EMOJI, token) {
        let ext = if animated && token.starts_with("<a:") {
            "gif"
        } else {
            "png"
        };
        return Some(format!(
            "https://cdn.discordapp.com/emojis/{}.{ext}?size=256",
            &c[1]
        ));
    }
    full(&UNICODE_EMOJI, token).map(|_| twemoji_url(token))
}

pub fn reference_id(ctx: &Context) -> Option<u64> {
    let reference = &ctx.raw["message_reference"];
    if id(&reference["channel_id"]).is_some_and(|channel| channel != ctx.channel_id()) {
        return None;
    }
    id(&reference["message_id"]).filter(|&m| m != 0)
}

pub async fn history(ctx: &Context) -> Vec<Value> {
    ctx.bot
        .rest()
        .history(ctx.channel_id(), 15, ctx.message_id(), None)
        .await
        .unwrap_or_else(|_| {
            tracing::debug!("No pude mirar los mensajes anteriores en busca de un archivo");
            Vec::new()
        })
}
