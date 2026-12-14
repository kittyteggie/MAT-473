//! uwulock.py: cargar lo que desaparecerá al borrar y sólo después publicar el reemplazo.
use crate::{
    Cog, list,
    media::{self, Outcome, Person},
    s, text,
    webhook::Sender,
};
use futures::future::join_all;
use std::{sync::Arc, time::Duration};
use tagbot_app::Lock;
use tagbot_discord::{Bot, Error, File, Out, Permissions, Result, Value, id, messages};
use tagbot_uwu::seal_short;
use tokio::time::{Instant, sleep, timeout};

struct Item {
    id: Option<u64>,
    url: Option<String>,
    name: String,
    kind: String,
    description: Option<String>,
    sticker: bool,
    limit: usize,
}
impl Item {
    fn collect(m: &Value, limit: usize) -> Vec<Self> {
        let mut room = limit;
        let mut items = Vec::new();
        let sources = std::iter::once(m).chain(
            list(&m["message_snapshots"])
                .iter()
                .map(|copy| &copy["message"]),
        );
        for src in sources.clone() {
            for a in list(&src["attachments"]) {
                let size = a["size"]
                    .as_u64()
                    .and_then(|v| usize::try_from(v).ok())
                    .filter(|&v| v <= room);
                let url = size.and_then(|v| {
                    room -= v;
                    a["url"].as_str().map(str::to_owned)
                });
                items.push(Self {
                    id: id(&a["id"]),
                    url,
                    name: s(&a["filename"]).to_owned(),
                    kind: s(&a["content_type"]).into(),
                    description: a["description"].as_str().map(str::to_owned),
                    sticker: false,
                    limit: size.unwrap_or_default(),
                });
            }
        }
        for src in sources {
            let stickers = src.get("sticker_items").unwrap_or(&src["stickers"]);
            for sticker in list(stickers) {
                let ext = match sticker["format_type"].as_u64() {
                    Some(1 | 2) => "png",
                    Some(4) => "gif",
                    _ => "",
                };
                let url = id(&sticker["id"]).filter(|_| !ext.is_empty()).map(|id| {
                    format!(
                        "https://{}.discordapp.{}/stickers/{id}.{ext}",
                        if ext == "gif" { "media" } else { "cdn" },
                        if ext == "gif" { "net" } else { "com" }
                    )
                });
                items.push(Self {
                    id: id(&sticker["id"]),
                    url,
                    name: format!("sticker.{ext}"),
                    kind: "image/png".into(),
                    description: None,
                    sticker: true,
                    limit,
                });
            }
        }
        items
    }
}
fn changed_media(m: &Value, patch: &Value) -> bool {
    [
        "attachments",
        "sticker_items",
        "stickers",
        "message_snapshots",
    ]
    .iter()
    .any(|k| patch.get(*k).is_some_and(|v| v != &m[*k]))
}
fn forced(m: &Value) -> bool {
    // Una instantánea o un componente desconocido no prueba que el mensaje esté limpio.
    m.as_object().is_none_or(|obj| {
        obj.keys().any(|k| {
            !matches!(
                k.as_str(),
                "id" | "channel_id"
                    | "guild_id"
                    | "type"
                    | "author"
                    | "member"
                    | "content"
                    | "timestamp"
                    | "edited_timestamp"
                    | "tts"
                    | "mention_everyone"
                    | "mentions"
                    | "mention_roles"
                    | "mention_channels"
                    | "attachments"
                    | "embeds"
                    | "reactions"
                    | "nonce"
                    | "pinned"
                    | "webhook_id"
                    | "application_id"
                    | "message_reference"
                    | "flags"
                    | "message_snapshots"
                    | "referenced_message"
                    | "thread"
                    | "components"
                    | "sticker_items"
                    | "stickers"
                    | "position"
                    | "poll"
            )
        })
    }) || !m["content"].is_string()
        || !m["attachments"].is_array()
        || !list(&m["message_snapshots"]).is_empty()
        || !list(&m["attachments"]).is_empty()
        || !m["poll"].is_null()
        || !list(&m["components"]).is_empty()
        || !list(&m["embeds"]).is_empty()
        || !text::ordinary_reference(&m["message_reference"])
        || m.get("flags")
            .is_some_and(|v| v.as_u64().is_none_or(|flags| flags & !(4 | 4096) != 0))
        || ["sticker_items", "stickers"]
            .iter()
            .any(|k| list(&m[*k]).iter().any(|v| v["format_type"] != 3))
        || [
            "message_snapshots",
            "components",
            "embeds",
            "stickers",
            "sticker_items",
        ]
        .iter()
        .any(|k| !m[*k].is_null() && !m[*k].is_array())
}
impl Cog {
    pub async fn delete(&self, bot: &Bot, c: u64, mid: u64) -> bool {
        for attempt in 0..2 {
            match bot
                .rest()
                .delete(format!("channels/{c}/messages/{mid}"))
                .await
            {
                Ok(()) => return true,
                Err(e) if e.not_found() => return false,
                Err(e) => {
                    tracing::warn!("No se pudo borrar {mid} con uwulock: {e}");
                    if attempt != 0 || e.forbidden() {
                        return false;
                    }
                    sleep(Duration::from_secs(1)).await;
                }
            }
        }
        false
    }
    async fn load(&self, bot: &Bot, items: &[Item]) -> Vec<Option<File>> {
        let reads = items.iter().map(|item| async move {
            let response = self.download(bot, item.url.as_deref()?, item.limit).await?;
            Some(media::data_file(&item.name, &response.data))
        });
        timeout(Duration::from_secs(20), join_all(reads))
            .await
            .unwrap_or_else(|_| vec![None; items.len()])
    }
    async fn convert(
        &self,
        items: &[Item],
        loaded: Vec<Option<File>>,
        p: Person,
        limit: usize,
    ) -> Vec<Option<Outcome>> {
        let share = limit / items.len().max(1);
        join_all(items.iter().zip(loaded).map(|(item, file)| async move {
            let Some(file) = file else {
                return (!item.sticker).then_some(Outcome::Gone);
            };
            let result = self
                .media
                .file(&self.app, &file, &item.kind, p, share, !item.sticker)
                .await;
            Some(if matches!(result, Outcome::Same) {
                media::as_upload(file, p.mode, item.sticker)
            } else {
                result
            })
        }))
        .await
    }
    pub async fn repost(
        &self,
        bot: &Bot,
        m: &mut Arc<Value>,
        lock: Lock,
        guard: &crate::events::Guard,
        live: bool,
    ) -> Result<bool> {
        let (Some(g), Some(c), Some(mid), Some(user)) = (
            id(&m["guild_id"]),
            id(&m["channel_id"]),
            id(&m["id"]),
            id(&m["author"]["id"]),
        ) else {
            return Err(Error::Input);
        };
        let mode = lock.mode;
        let p = Person {
            guild: g,
            user,
            mode,
        };
        let perms = bot.bot_permissions(g, c);
        if !perms.is_empty() && !perms.contains(Permissions::MANAGE_MESSAGES) {
            self.events.warn(c);
            return Ok(false);
        }
        match m["type"].as_u64() {
            Some(0 | 19) => {}
            Some(18) if seal_short(s(&m["content"]), mode) == m["content"] => return Ok(false),
            _ => return Ok(self.delete(bot, c, mid).await),
        }
        let limit = bot
            .cache()
            .guild(g)
            .map_or(10 * 1024 * 1024, |guild| {
                messages::upload_limit(&guild.info())
            })
            .min(tagbot_discord::MAX_UPLOAD_BYTES);
        let mut content = text::material_text(m);
        let mut head = text::command_head(bot, &self.app, &content).to_owned();
        let mut transformed = text::transform(&content, &head, mode);
        if transformed == content && !forced(m) {
            return Ok(false);
        }
        if perms.is_empty() {
            // Tras READY puede faltar el canal, su padre o el miembro del
            // bot. Como en el except de handle, intentar sólo el borrado.
            return Ok(self.delete(bot, c, mid).await);
        }
        let mut items = Item::collect(m, limit);
        let grace = !list(&m["attachments"]).is_empty()
            && m["flags"].as_u64().unwrap_or_default() & 8192 == 0
            && (!head.is_empty() || !m["message_reference"].is_null());
        let start = Instant::now();
        let mut loaded = self.load(bot, &items).await;
        if grace {
            tokio::time::sleep_until(start + Duration::from_secs(4)).await
        }
        if let Some(patch) = self.events.take_edit(mid) {
            let reload = changed_media(m, &patch);
            crate::events::merge(Arc::make_mut(m), &patch);
            content = text::material_text(m);
            head = text::command_head(bot, &self.app, &content).to_owned();
            if live {
                self.audit.note_said(
                    m,
                    &content,
                    &head,
                    Instant::now(),
                    self.me.load(std::sync::atomic::Ordering::Relaxed),
                );
            }
            transformed = text::transform(&content, &head, mode);
            if reload {
                items = Item::collect(m, limit);
                loaded = self.load(bot, &items).await;
            }
        }
        // Sólo se hace OCR si el borrado tuvo éxito. Nunca republicar tras un 404 o 403.
        if !self.delete(bot, c, mid).await {
            return Ok(false);
        }
        if !perms.contains(Permissions::MANAGE_WEBHOOKS) {
            return Ok(true);
        }
        // Una edición puede coincidir con el DELETE o su reintento.
        // Ya no es posible bajar los adjuntos nuevos.
        if let Some(patch) = self.events.take_edit(mid) {
            let changed = changed_media(m, &patch);
            crate::events::merge(Arc::make_mut(m), &patch);
            content = text::material_text(m);
            head = text::command_head(bot, &self.app, &content).to_owned();
            transformed = text::transform(&content, &head, mode);
            if live {
                self.audit.note_said(
                    m,
                    &content,
                    &head,
                    Instant::now(),
                    self.me.load(std::sync::atomic::Ordering::Relaxed),
                );
            }
            if changed {
                // Una descripción nueva, un cambio de orden o la retirada de
                // otro archivo no invalidan los bytes del mismo adjunto.
                let updated = Item::collect(m, limit);
                loaded = updated
                    .iter()
                    .map(|new| {
                        let i = items.iter().position(|old| {
                            old.id.is_some()
                                && old.id == new.id
                                && old.sticker == new.sticker
                                && old.url == new.url
                                && old.limit == new.limit
                                && old.name == new.name
                                && old.kind == new.kind
                        })?;
                        loaded[i].take()
                    })
                    .collect();
                items = updated;
            }
        }
        let result = async {
            let sender = Sender::new(bot, &self.hooks, m, mode).await?;
            let (outcomes, (new, linked, mut first)) = tokio::join!(
                self.convert(&items, loaded, p, limit),
                self.links(bot, &content, p, limit / 4, Some(&sender))
            );
            if new != content {
                transformed = text::transform(&new, &head, mode);
            }
            let mut texts = vec![transformed];
            let mut files = Vec::new();
            for (item, outcome) in items.iter().zip(outcomes) {
                if let Some(o) = outcome {
                    media::append(
                        o,
                        mode,
                        item.name.starts_with("SPOILER_"),
                        item.description.as_deref(),
                        &mut texts,
                        &mut files,
                    )
                }
            }
            files.extend(linked);
            media::fit_files(&mut files, &mut texts, limit);
            texts.retain(|v| !v.is_empty());
            let body = texts.join("\n");
            // El borrado y la conversión no esperan al mensaje anterior. Los envíos sí.
            guard.wait_turn(false).await;
            if !body.is_empty() || !files.is_empty() || m["poll"].is_object() {
                let line = text::reply_line(m, g, c, &self.app, mode) + &body;
                let mut chunks = text::split_message(&line, 2000);
                let last = chunks.pop().unwrap_or_default();
                for chunk in chunks {
                    first.get_or_insert(sender.send(chunk.into()).await?);
                }
                let mut out = Out::from(last);
                out.files = files;
                if m["poll"].is_object() {
                    out.body["poll"] = text::sealed_poll(
                        &m["poll"],
                        mode,
                        text::timestamp(&m["timestamp"])
                            .or_else(|| Some(messages::snowflake_time(mid))),
                    )
                }
                first.get_or_insert(sender.send(out).await?);
            }
            if let Some(replacement) = first {
                bot.remember_repost(mid, replacement)
            }
            Ok::<_, Error>(())
        }
        .await;
        if let Err(e) = result {
            tracing::warn!("No se pudo hacer uwulock del mensaje {mid}: {e}")
        }
        Ok(true)
    }
}
