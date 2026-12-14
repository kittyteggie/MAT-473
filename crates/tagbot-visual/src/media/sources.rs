//! mediacmds.py: selección de adjuntos, enlaces y texto de los efectos.
use crate::input::{URL, history, link, list, reference_id, text, token_url};
use regex::{Captures, Regex};
use std::sync::LazyLock;
use tagbot_app::util::MENTION;
use tagbot_core::{Result, TagError};
use tagbot_discord::{
    Context, Value,
    messages::{code, user_data},
};
use tagbot_net::DISCORD_CDN;
use url::Url;

const EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff", "avif", "apng", "mp4", "webm",
    "mov", "mkv", "m4v", "avi", "gifv", "mp3", "wav", "ogg", "oga", "opus", "m4a", "flac", "aac",
];

pub fn extension(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|u| Some(u.path().rsplit('.').next()?.to_ascii_lowercase()))
        .filter(|s| EXTENSIONS.contains(&s.as_str()))
        .unwrap_or_else(|| "bin".into())
}

pub fn direct_media(url: &str) -> bool {
    let u = Url::parse(url).ok();
    let host = u.as_ref().and_then(Url::host_str).unwrap_or_default();
    let path = u.as_ref().map_or_else(
        || url.split(['?', '#']).next().unwrap_or_default(),
        Url::path,
    );
    DISCORD_CDN.contains(&host)
        || matches!(
            host,
            "media.tenor.com" | "i.imgur.com" | "i.redd.it" | "media.giphy.com"
        )
        || path
            .rsplit_once('.')
            .is_some_and(|(_, ext)| EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

fn attachments(message: &Value) -> impl Iterator<Item = &str> {
    list(&message["attachments"]).iter().filter_map(|a| {
        let kind = text(&a["content_type"]).split([';', '/']).next()?;
        let ext = text(&a["filename"])
            .rsplit('.')
            .next()?
            .to_ascii_lowercase();
        if matches!(kind, "image" | "video" | "audio") || EXTENSIONS.contains(&ext.as_str()) {
            a["url"].as_str()
        } else {
            None
        }
    })
}

// La versión de TagServices clasifica los adjuntos para {image}. Aquí importan
// también el enlace de la página, los gifv y el orden de preferencia del vídeo.
fn message_media(message: &Value) -> Vec<String> {
    let mut found = Vec::new();
    let mut add = |url: &str| {
        if !url.is_empty() && !found.iter().any(|s| s == url) {
            found.push(url.to_owned());
        }
    };
    for url in attachments(message) {
        add(url)
    }
    for e in list(&message["embeds"]) {
        let video = text(&e["video"]["url"]);
        let image = text(&e["image"]["url"]);
        let thumb = text(&e["thumbnail"]["url"]);
        let url = text(&e["url"]);
        add(match text(&e["type"]) {
            "gifv" if !video.is_empty() => video,
            "video" if !url.is_empty() => {
                if direct_media(video) {
                    video
                } else {
                    url
                }
            }
            "image" if !url.is_empty() => url,
            "image" if !thumb.is_empty() => thumb,
            _ if !image.is_empty() => image,
            _ => thumb,
        });
    }
    for c in URL.captures_iter(text(&message["content"])) {
        add(&c[1])
    }
    found
}

fn readable(ctx: &Context, input: &str) -> String {
    static ROLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<@&(\d+)>").expect("patrón fijo"));
    static CHANNEL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"<#(\d+)>").expect("patrón fijo"));
    let guild = ctx.guild_id().and_then(|g| ctx.bot.cache().guild(g));
    let input = MENTION.replace_all(input, |c: &Captures<'_>| {
        let member = guild.as_ref().and_then(|g| g.member(c[1].parse().ok()?));
        member.map_or_else(
            || "@alguien".into(),
            |m| {
                let data = user_data(&m["user"], &m, ctx.guild_id());
                format!("@{}", text(&data["nick"]))
            },
        )
    });
    let input = ROLE.replace_all(&input, |c: &Captures<'_>| {
        let role = guild.as_ref().and_then(|g| g.role(c[1].parse().ok()?));
        role.map_or_else(|| "@rol".into(), |r| format!("@{}", text(&r["name"])))
    });
    CHANNEL
        .replace_all(&input, |c: &Captures<'_>| {
            let channel = guild.as_ref().and_then(|g| g.channel(c[1].parse().ok()?));
            channel.map_or_else(|| "#canal".into(), |v| format!("#{}", text(&v["name"])))
        })
        .into_owned()
}

fn split_source(ctx: &Context, input: &str, links_only: bool) -> (Option<String>, String) {
    let source = |s: &str| {
        if links_only {
            link(s).map(str::to_owned)
        } else {
            token_url(ctx, s, true)
        }
    };
    let words: Vec<_> = input.split_whitespace().collect();
    if let Some((first, rest)) = words.split_first()
        && let Some(found) = source(first)
    {
        return (Some(found), rest.join(" "));
    }
    if let Some((last, rest)) = words.split_last()
        && !rest.is_empty()
        && let Some(found) = source(last)
    {
        return (Some(found), rest.join(" "));
    }
    (None, input.trim().to_owned())
}

async fn reference_media(ctx: &Context, field: &str) -> Option<String> {
    let mid = reference_id(ctx)?;
    let target = &ctx.raw["referenced_message"];
    let fetched;
    let target = if target.get(field).is_some() {
        target
    } else {
        fetched = ctx.bot.rest().message(ctx.channel_id(), mid).await.ok()?;
        &fetched
    };
    message_media(target).into_iter().next()
}

pub async fn find_source(ctx: &Context, input: &str, links_only: bool) -> Result<(String, String)> {
    let (named, mut rest) = split_source(ctx, input, links_only);
    let source = if let Some(url) = attachments(&ctx.raw).next() {
        if named.is_some() {
            rest = input.trim().to_owned();
        }
        url.to_owned()
    } else if let Some(url) = named {
        url
    } else if let Some(url) = reference_media(ctx, "attachments").await {
        url
    } else {
        history(ctx).await.iter().find_map(|m| message_media(m).into_iter().next())
            .ok_or_else(|| TagError::media("No encontré ningún archivo: adjunta uno, pon un enlace o responde a un mensaje que lo tenga."))?
    };
    if links_only {
        rest = readable(ctx, &rest)
    }
    Ok((source, rest))
}

pub async fn download_url(ctx: &Context, input: &str) -> Result<(String, bool)> {
    let mut words: Vec<_> = input.split_whitespace().collect();
    let audio = words.last().is_some_and(|s| {
        matches!(
            s.to_ascii_lowercase().as_str(),
            "audio" | "mp3" | "sonido" | "-a" | "--audio"
        )
    });
    if audio {
        words.pop();
    }
    let url = match words.into_iter().find_map(link) {
        Some(url) => url.to_owned(),
        None => reference_media(ctx, "content").await.ok_or_else(|| {
            let example = code(&format!("{}dl https://youtu.be/…", ctx.bot.prefix()));
            TagError::media(format!(
                "Pon el enlace, por ejemplo {example} (añade «audio» para el MP3)."
            ))
        })?,
    };
    Ok((url, audio))
}

pub fn convert<'a>(
    ctx: &Context,
    input: &'a str,
) -> Result<(&'static str, std::borrow::Cow<'a, str>)> {
    let fmt = match ctx.invoked_with.as_str() {
        "togif" => "gif",
        "tomp4" | "tovideo" => "mp4",
        "tomp3" | "toaudio" | "audio" => "mp3",
        "topng" => "png",
        "tojpeg" | "tojpg" => "jpg",
        "towebp" => "webp",
        "towav" => "wav",
        "toogg" => "ogg",
        "towebm" => "webm",
        _ => {
            let mut words: Vec<_> = input.split_whitespace().collect();
            let Some((i, fmt)) = words
                .iter()
                .enumerate()
                .find_map(|(i, s)| tagbot_media::output_format(s).ok().map(|fmt| (i, fmt)))
            else {
                let example = code(&format!("{}convert gif", ctx.bot.prefix()));
                return Err(TagError::media(format!(
                    "Dime a qué formato, por ejemplo {example}. Formatos: gif, mp4, webm, mp3, wav, ogg, m4a, flac, png, jpg, webp."
                )));
            };
            words.remove(i);
            return Ok((fmt, words.join(" ").into()));
        }
    };
    Ok((fmt, input.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{kinds_text, safe_name};
    use tagbot_discord::{Builder, json, testkit::*};

    #[test]
    fn reference() -> anyhow::Result<()> {
        let data: Value = serde_json::from_str(include_str!("../../tests/golden/reference.json"))?;
        let (bot, _) = Builder::default().test()?;
        let ctx = bot.context("MESSAGE_CREATE", message(""));
        for row in list(&data["words"]) {
            let s = text(&row[0]);
            let (url, rest) = split_source(&ctx, s, false);
            let (link, caption) = split_source(&ctx, s, true);
            assert_eq!(
                row,
                &json!([
                    s,
                    url,
                    rest,
                    link,
                    caption,
                    safe_name(s),
                    token_url(&ctx, s, false)
                ])
            );
        }
        for row in list(&data["messages"]) {
            assert_eq!(row[1], json!(message_media(&row[0])), "{}", row[0]);
            assert_eq!(row[2], json!(tagbot_app::message_image_urls(&row[0])));
        }
        for row in list(&data["effects"]) {
            assert_eq!(
                row[1],
                kinds_text(tagbot_media::get_effect(text(&row[0])).unwrap())
            );
        }
        Ok(())
    }

    #[test]
    fn test_direct_media_and_message_media() {
        assert!(direct_media("https://cdn.discordapp.com/attachments/1/2/x"));
        assert!(direct_media("https://example.com/a.MP4?x=1"));
        assert!(!direct_media("https://www.youtube.com/watch?v=abc"));
        assert_eq!(
            message_media(&json!({
                "attachments":[{"url":"https://cdn.x/a.mp4","content_type":"video/mp4"},{"url":"https://cdn.x/a.zip","filename":"a.zip"}],
                "embeds":[{"type":"gifv","url":"https://tenor.com/view/x","video":{"url":"https://media.tenor.com/x.mp4"}},
                {"type":"video","url":"https://youtu.be/abc"}],"content":"mira <https://x.com/a/status/1>"
            })),
            [
                "https://cdn.x/a.mp4",
                "https://media.tenor.com/x.mp4",
                "https://youtu.be/abc",
                "https://x.com/a/status/1"
            ]
        );
    }

    #[tokio::test]
    async fn test_text_effects_keep_emoji_and_mentions_as_text() -> anyhow::Result<()> {
        let (bot, _) = Builder::default().test()?;
        let mut g = guild(200);
        g["members"] = json!([member(user(5, "Ana"))]);
        bot.dispatch("GUILD_CREATE", g).await;
        let ctx = bot.context("MESSAGE_CREATE", message(""));
        assert_eq!(
            split_source(&ctx, "hola 😂", true),
            (None, "hola 😂".into())
        );
        assert_eq!(
            split_source(&ctx, "hola https://x.com/a.png", true),
            (Some("https://x.com/a.png".into()), "hola".into())
        );
        assert!(
            split_source(&ctx, "2 😂", false)
                .0
                .unwrap()
                .starts_with("https://cdn.jsdelivr.net")
        );
        assert_eq!(
            readable(&ctx, "<@5> y <@!6> en <#300> <@&2>"),
            "@Ana y @alguien en #general @rol"
        );
        Ok(())
    }
}
