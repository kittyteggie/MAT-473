//! uwulock.py: gancho LockedContext para respuestas, ediciones y seguimientos.
use crate::{
    Cog, events,
    links::image_links,
    media::{self, Outcome, Person},
    text,
};
use futures::future::{BoxFuture, join_all};
use tagbot_app::ports::Sealer;
use tagbot_discord::{Context, Delivery, Error, Out, Result, Value, id, json};
use tagbot_uwu::{PROTECTED, seal};

// También las etiquetas clásicas pueden incluir texto de usuarios. Conservar
// custom_id y value: son las claves del protocolo, no el texto mostrado.
fn seal_components(items: &mut [Value], mode: &str, depth: usize) -> Result {
    if depth > 6 {
        return Err(Error::Input);
    }
    for item in items {
        match item.get("type") {
            Some(t) if matches!(t.as_u64(), Some(1..=3 | 5..=10 | 14 | 17)) => {}
            None if item["custom_id"].is_string() && item.get("media").is_none() => {}
            _ => return Err(Error::Input),
        }
        if let Some(body) = item["content"].as_str() {
            item["content"] = json!(seal(body, mode, &[]));
        }
        text::seal_field(item, "label", mode, 80);
        text::seal_field(item, "placeholder", mode, 150);
        if let Some(options) = item.get_mut("options").and_then(Value::as_array_mut) {
            for option in options {
                text::seal_field(option, "label", mode, 100);
                text::seal_field(option, "description", mode, 100);
            }
        }
        for key in ["components", "children", "items"] {
            if let Some(inner) = item.get_mut(key).and_then(Value::as_array_mut) {
                seal_components(inner, mode, depth + 1)?
            }
        }
        if let Some(extra) = item.get_mut("accessory") {
            seal_components(std::slice::from_mut(extra), mode, depth + 1)?
        }
    }
    Ok(())
}

impl Sealer for Cog {
    fn seal<'a>(
        &'a self,
        ctx: &'a Context,
        delivery: Delivery,
        out: Out,
        mode: &'static str,
        files: bool,
    ) -> BoxFuture<'a, Result<Vec<Out>>> {
        Box::pin(self.send_sealed(ctx, delivery, out, mode, files))
    }
}
impl Cog {
    async fn send_sealed(
        &self,
        ctx: &Context,
        delivery: Delivery,
        mut out: Out,
        mode: &'static str,
        files: bool,
    ) -> Result<Vec<Out>> {
        let guild = ctx.guild_id().ok_or(Error::GuildOnly)?;
        let target = match delivery {
            Delivery::Channel(c) | Delivery::Edit(c, _) => c,
            _ => ctx.channel_id(),
        };
        if self.excluded(&ctx.bot, guild, target) {
            return Ok(vec![out]);
        }
        let p = Person {
            guild,
            user: ctx.user_id(),
            mode,
        };
        let limit = ctx.attachment_limit().min(tagbot_discord::MAX_UPLOAD_BYTES);
        // Out también permite indicar EPHEMERAL en el JSON. Debe valer
        // desde la primera confirmación, incluidos todos los fragmentos.
        out.ephemeral |= out.body["flags"].as_u64().is_some_and(|f| f & 64 != 0);
        let obj = out.body.as_object_mut().ok_or(Error::Input)?;
        if let Some(attachments) = obj.get_mut("attachments").and_then(Value::as_array_mut) {
            for attachment in attachments {
                text::seal_field(attachment, "description", mode, 1024);
                if let Some(name) = attachment["filename"].as_str() {
                    attachment["filename"] = json!(media::rename(name, mode));
                }
            }
        }
        if let Some(rows) = obj.get_mut("components").and_then(Value::as_array_mut) {
            seal_components(rows, mode, 0)?;
        }
        let mut reference = obj.remove("message_reference");
        if reference
            .as_ref()
            .is_some_and(|r| !text::ordinary_reference(r))
        {
            return Err(Error::Input);
        }
        let original = obj.remove("content");
        let content = original
            .as_ref()
            .and_then(Value::as_str)
            .unwrap_or_default();
        if files
            && (!out.files.is_empty() || !image_links(content).is_empty())
            && ctx.is_interaction()
            && !ctx.responded().await
        {
            ctx.defer(out.ephemeral).await?;
        }
        if let Some(embeds) = obj.get_mut("embeds").and_then(Value::as_array_mut) {
            for e in &mut *embeds {
                text::sealed_embed(e, mode, !files)
            }
            text::fit_embeds(embeds);
        }
        if let Some(poll) = obj.get_mut("poll").filter(|v| v.is_object()) {
            *poll = text::sealed_poll(poll, mode, None)
        }
        let mut texts = Vec::new();
        if files {
            let inputs = std::mem::take(&mut out.files);
            let share = limit / inputs.len().max(1);
            let conversions = inputs.iter().map(|file| async move {
                let mime = mime_guess::from_path(&file.filename).first_or_octet_stream();
                let o = self
                    .media
                    .file(&self.app, file, mime.essence_str(), p, share, false)
                    .await;
                if matches!(o, Outcome::Same) {
                    media::as_upload(file.clone(), mode, false)
                } else {
                    o
                }
            });
            let (converted, (content, linked, _)) = tokio::join!(
                join_all(conversions),
                self.links(&ctx.bot, content, p, limit / 4, None)
            );
            if !content.is_empty() {
                texts.push(seal(&content, mode, &[]))
            }
            for (file, outcome) in inputs.iter().zip(converted) {
                let i = out.files.len();
                media::append(
                    outcome,
                    mode,
                    file.filename.starts_with("SPOILER_"),
                    file.description.as_deref(),
                    &mut texts,
                    &mut out.files,
                );
                let old = format!("attachment://{}", file.filename);
                if let Some(embeds) = obj.get_mut("embeds").and_then(Value::as_array_mut) {
                    for e in embeds {
                        for key in ["image", "thumbnail"] {
                            if e[key]["url"] == old {
                                if let Some(upload) = out.files.get(i).filter(|_| i < 10) {
                                    e[key]["url"] =
                                        json!(format!("attachment://{}", upload.filename));
                                } else if let Some(e) = e.as_object_mut() {
                                    e.remove(key);
                                }
                            }
                        }
                    }
                }
            }
            out.files.extend(linked);
            media::fit_files(&mut out.files, &mut texts, limit);
            // No dejar referencias colgantes ni nombres originales en los
            // embeds cuando falta el adjunto o no se pudo convertir.
            if let Some(embeds) = obj.get_mut("embeds").and_then(Value::as_array_mut) {
                for embed in embeds {
                    for key in ["image", "thumbnail"] {
                        if let Some(name) = embed[key]["url"]
                            .as_str()
                            .and_then(|url| url.strip_prefix("attachment://"))
                            && !out.files.iter().any(|file| file.filename == name)
                            && let Some(fields) = embed.as_object_mut()
                        {
                            fields.remove(key);
                        }
                    }
                }
            }
        } else if !content.is_empty() {
            let keep = PROTECTED
                .find_iter(content)
                .map(|m| m.as_str().trim_matches(['<', '>']))
                .collect::<Vec<_>>();
            texts.push(seal(content, mode, &keep));
        }
        // Context::reply pudo resolver la referencia antes de que empezara el listener.
        if !ctx.is_interaction()
            && let Some(mid) = ctx.message_id()
            && reference.as_ref().and_then(|v| id(&v["message_id"])) == Some(mid)
        {
            events::wait(self.events.pending(mid)).await;
            reference = ctx.reference();
        }
        let mut chunks = text::split_message(&texts.join("\n"), 2000);
        // No convertir en envíos públicos los fragmentos de una edición privada.
        if chunks.len() > 1 && !matches!(delivery, Delivery::Send | Delivery::Channel(_)) {
            chunks.truncate(1);
        }
        if let Some(last) = chunks.pop() {
            obj.insert("content".into(), json!(last));
        } else if let Some(v) = original {
            obj.insert(
                "content".into(),
                if v.is_null() { Value::Null } else { json!("") },
            );
        }
        let mut result: Vec<_> = chunks
            .into_iter()
            .map(|text| {
                let mut chunk = Out::from(text);
                chunk.ephemeral = out.ephemeral;
                chunk
            })
            .collect();
        result.push(out);
        if let Some(r) = reference {
            result[0].body["message_reference"] = r;
        }
        Ok(result)
    }
}
