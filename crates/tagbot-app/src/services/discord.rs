//! Usuarios, canales, mensajes y medios de tagbot/services.py.
use super::{TagServices, discord_error};
use crate::util::{list, string};
use std::sync::Arc;
use tagbot_core::{Result, TagError};
use tagbot_discord::{Context, Permissions, Value, id, json, messages::user_data};
use tagbot_engine::Engine;
use unicase::UniCase;

fn snow(v: &Value) -> String {
    id(v).unwrap_or_default().to_string()
}

pub fn message_json(m: &Value) -> Value {
    if m.is_null() {
        return Value::Null;
    }
    let author = &m["author"];
    let attachments = list(&m["attachments"])
        .iter()
        .map(|a| json!({"url":a["url"],"filename":a["filename"],"contentType":a["content_type"]}))
        .collect::<Vec<_>>();
    json!({"id":snow(&m["id"]),"content":m["content"],"channelId":snow(&m["channel_id"]),
        "userId":snow(&author["id"]),"author":{"id":snow(&author["id"]),"username":author["username"]},"attachments":attachments})
}
pub fn message_media(message: &Value) -> Vec<Value> {
    let mut media = Vec::new();
    for a in list(&message["attachments"]) {
        let kind = a["content_type"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| mime_guess::from_path(string(&a["filename"])).first_raw())
            .unwrap_or_default();
        media.push(json!({"url":a["url"],"type":kind}));
    }
    for embed in list(&message["embeds"]) {
        for (key, mime) in [
            ("image", "image/png"),
            ("thumbnail", "image/png"),
            ("video", "video/mp4"),
        ] {
            if let Some(url) = embed[key]["url"].as_str().filter(|s| !s.is_empty()) {
                media.push(json!({"url":url,"type":mime}))
            }
        }
    }
    media
}
pub fn matches_media(item: &Value, name: &str) -> bool {
    match string(&item["type"]).split('/').next().unwrap_or_default() {
        "image" => matches!(name, "lastattachment" | "image" | "iv" | "media"),
        "video" => matches!(name, "video" | "av" | "iv" | "media"),
        "audio" => matches!(name, "audio" | "av" | "media"),
        _ => false,
    }
}
fn first_media<'a>(items: &'a [Value], name: &str) -> Option<&'a str> {
    items.iter().find(|i| matches_media(i, name))?["url"].as_str()
}
fn missing_channel() -> TagError {
    TagError::new("No se encontró ese canal en el servidor.")
}
fn missing_user() -> TagError {
    TagError::new("No se encontró ese usuario. Usa su ID o una mención.")
}

pub fn readable_channel(ctx: &Context, value: &str, history: bool) -> Result<Arc<Value>> {
    let g = ctx
        .guild_id()
        .and_then(|g| ctx.bot.cache().guild(g))
        .ok_or_else(missing_channel)?;
    let room = if value.is_empty() {
        g.channel(ctx.channel_id())
    } else {
        let key = value.trim().trim_matches(['<', '#', '>']);
        if let Ok(c) = key.parse::<u64>() {
            g.channel(c)
        } else {
            g.channels()
                .into_iter()
                .find(|v| v["name"] == value.trim().trim_start_matches('#'))
        }
        .filter(|v| !matches!(v["type"].as_u64(), Some(10..=12)))
    }
    .ok_or_else(missing_channel)?;
    let c = id(&room["id"]).ok_or_else(missing_channel)?;
    let mut needed = Permissions::VIEW_CHANNEL;
    if history {
        needed |= Permissions::READ_MESSAGE_HISTORY
    }
    if !g
        .permissions(ctx.user_id(), &ctx.raw["member"], Some(c))
        .contains(needed)
        || !ctx.bot.bot_permissions(g.id, c).contains(needed)
    {
        return Err(TagError::new(
            "El usuario y el bot necesitan Ver canal y Leer historial.",
        ));
    }
    Ok(room)
}
pub async fn find_user(ctx: &Context, value: &str) -> Result<Value> {
    let ident = value.trim().trim_matches(['<', '@', '!', '>']);
    let guild = ctx.guild_id();
    let cache = ctx.bot.cache();
    if ident.is_empty() {
        return Ok(user_data(ctx.author(), &ctx.raw["member"], guild));
    }
    let g = guild.and_then(|g| cache.guild(g));
    let data = |m: &Value| user_data(&m["user"], m, guild);
    if let Ok(uid) = ident.parse::<u64>() {
        if let Some(m) = g.and_then(|g| g.member(uid)) {
            return Ok(data(&m));
        }
        let user = match cache.user(uid) {
            Some(u) => u,
            None => match ctx.bot.rest().get(format!("users/{uid}")).await {
                Ok(u) => u,
                Err(e) if e.not_found() => return Err(missing_user()),
                Err(e) => return Err(discord_error(e)),
            },
        };
        return Ok(user_data(&user, &Value::Null, None));
    }
    let matches = |v: &Value| {
        ["name", "nick", "tag"]
            .iter()
            .any(|k| UniCase::new(string(&v[k])) == UniCase::new(ident))
    };
    if let Some(g) = g {
        if let Some(user) = g.members().iter().map(|m| data(m)).find(matches) {
            return Ok(user);
        }
        if let Ok(found) = ctx.bot.query_members(g.id, ident, 10).await
            && let Some(user) = found.iter().map(data).find(matches)
        {
            return Ok(user);
        }
    }
    Err(missing_user())
}
async fn reply(ctx: &Context, media: bool) -> Result<Option<Value>> {
    let m = ctx.message();
    let resolved = &m["referenced_message"];
    if resolved.is_object() && (!media || resolved["attachments"].is_array()) {
        return Ok(Some(resolved.clone()));
    }
    let Some(mid) = id(&m["message_reference"]["message_id"]) else {
        return Ok(None);
    };
    readable_channel(ctx, "", true)?;
    match ctx.bot.rest().message(ctx.channel_id(), mid).await {
        Ok(m) => Ok(Some(m)),
        Err(_) if media => Ok(None),
        Err(e) => Err(discord_error(e)),
    }
}
impl TagServices {
    pub(super) async fn media(
        &self,
        ctx: &Context,
        name: &str,
        arg: &str,
        engine: &mut Engine<'_>,
    ) -> Result<String> {
        let messages = matches!(name, "messagelastid" | "randmessageid");
        if !messages {
            if !arg.is_empty() && name != "lastattachment" {
                if let Some(http) = &self.http {
                    return http.check_url(arg).await;
                }
                return self.app.tag_http.check_url(arg).await.map(str::to_owned);
            }
            if let Some(url) = first_media(list(&engine.context["media"]), name) {
                return Ok(url.into());
            }
        }
        let channel = readable_channel(ctx, if messages { arg } else { "" }, true)?;
        if !messages
            && let Some(m) = reply(ctx, true).await?
            && let Some(url) = first_media(&message_media(&m), name)
        {
            return Ok(url.into());
        }
        let history = self
            .rest
            .history(
                id(&channel["id"]).ok_or_else(missing_channel)?,
                25,
                None,
                None,
            )
            .await
            .map_err(discord_error)?;
        if history.is_empty() {
            return Ok(String::new());
        }
        if messages {
            let index = if name == "randmessageid" {
                engine.rng().choice_index(history.len())
            } else {
                0
            };
            return Ok(snow(&history[index]["id"]));
        }
        for m in history {
            if let Some(url) = first_media(&message_media(&m), name) {
                return Ok(url.into());
            }
        }
        Ok(String::new())
    }
    pub(super) async fn discord(
        &self,
        ctx: &Context,
        name: &str,
        arg: &str,
        engine: &mut Engine<'_>,
    ) -> Result<String> {
        match name {
            "channel" | "channelid" | "channelmention" | "json.channel" => {
                let room = readable_channel(ctx, arg, false)?;
                let id = snow(&room["id"]);
                let mention = format!("<#{id}>");
                Ok(match name {
                    "channel" => string(&room["name"]).into(),
                    "channelid" => id,
                    "channelmention" => mention,
                    _ => json!({
                        "id": id, "name": room["name"],
                        "mention": mention, "guildId": self.guild.to_string()
                    })
                    .to_string(),
                })
            }
            "json.user" | "json.member" | "json.memberoruser" => {
                Ok(find_user(ctx, arg).await?.to_string())
            }
            "replycontent" | "replyuserid" | "json.messagereply" | "messagecontent"
            | "messageuserid" | "json.message" => {
                let message = if name.starts_with("reply") || name == "json.messagereply" {
                    let Some(m) = reply(ctx, false).await? else {
                        return Ok(String::new());
                    };
                    m
                } else if arg.is_empty() {
                    ctx.message().into_owned()
                } else {
                    readable_channel(ctx, "", true)?;
                    let mid = arg
                        .trim()
                        .parse()
                        .map_err(|_| TagError::new("Argumentos inválidos."))?;
                    self.rest
                        .message(ctx.channel_id(), mid)
                        .await
                        .map_err(discord_error)?
                };
                Ok(if name.starts_with("json.") {
                    message_json(&message).to_string()
                } else if name.ends_with("content") {
                    string(&message["content"]).into()
                } else {
                    snow(&message["author"]["id"])
                })
            }
            "lastattachment" | "media" | "image" | "audio" | "video" | "av" | "iv"
            | "messagelastid" | "randmessageid" => self.media(ctx, name, arg, engine).await,
            _ => {
                let key = match name {
                    "user" | "username" | "name" => "name",
                    "usernick" | "nick" => "nick",
                    "userid" | "id" => "id",
                    "usermention" | "mention" => "mention",
                    "useravatar" | "avatar" => "avatar",
                    "usertag" => "tag",
                    "userdiscriminator" | "userdiscrim" | "discrim" => "discriminator",
                    "userstatus" => "status",
                    _ => {
                        return Err(TagError::new(format!(
                            "No existe un adaptador para {{{name}}} con esos argumentos."
                        )));
                    }
                };
                Ok(string(&find_user(ctx, arg).await?[key]).into())
            }
        }
    }
}
