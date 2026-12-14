//! Creación, edición, papelera y menú de mensajes de tagbot/tags.py.
use super::*;
use tagbot_app::views::{MODAL_CHARS, undo_view};
use tagbot_core::storage::RESERVED_NAMES;
use tagbot_discord::{
    messages::{failure, usage},
    ui::text_input,
};
use unicase::UniCase;

pub(super) fn strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || matches!(c, '\x1c'..='\x1f'))
}
pub(super) fn reserved(name: &str, prefix: &str) -> String {
    if RESERVED_NAMES
        .iter()
        .any(|s| UniCase::new(*s) == UniCase::new(strip(name)))
    {
        format!(
            "\nNota: «{name}» coincide con un subcomando, así que se muestra con `{prefix}tag show {name}`."
        )
    } else {
        String::new()
    }
}
fn attachments(files: &[Value]) -> impl Iterator<Item = String> + '_ {
    files
        .iter()
        .filter_map(|a| a["url"].as_str())
        .map(|url| format!("{{attach:{url}}}"))
}
fn message_as_tag(msg: &Value) -> String {
    let mut parts = vec![];
    let mut add = |m: &Value| {
        let text = strip(string(&m["content"]));
        if !text.is_empty() {
            parts.push(text.to_owned());
        }
        parts.extend(attachments(list(&m["attachments"])));
    };
    if string(&msg["content"]).is_empty() && list(&msg["attachments"]).is_empty() {
        for snap in list(&msg["message_snapshots"]) {
            add(snap.get("message").unwrap_or(snap));
        }
    } else {
        add(msg);
    }
    if parts.is_empty() {
        parts.extend(
            list(&msg["embeds"])
                .iter()
                .filter_map(|e| e["description"].as_str())
                .filter(|s| !s.is_empty())
                .map(|s| strip(s).to_owned()),
        );
    }
    parts.join("\n")
}

async fn tag_content(ctx: &Context) -> Result<String> {
    let content = strip(string(&ctx.args["content"]));
    let msg = &ctx.raw;
    let files = if ctx.is_interaction() {
        std::slice::from_ref(&ctx.args["attachment"])
    } else {
        list(&msg["attachments"])
    };
    let mut parts = vec![];
    if !content.is_empty() {
        parts.push(content.to_owned())
    }
    parts.extend(attachments(files));
    if !parts.is_empty() {
        return Ok(parts.join("\n"));
    }
    let reference = &msg["message_reference"];
    if !ctx.is_interaction()
        && let Some(mid) = id(&reference["message_id"])
    {
        if id(&reference["guild_id"]).is_some_and(|g| Some(g) != ctx.guild_id()) {
            return Err(TagError::new("Solo puedo usar mensajes de este servidor.").into());
        }
        let fetched;
        let reply = if msg["referenced_message"]["content"].is_string() {
            &msg["referenced_message"]
        } else {
            let channel = id(&reference["channel_id"])
                .filter(|c| {
                    ctx.guild_id()
                        .and_then(|g| ctx.bot.cache().guild(g))
                        .and_then(|g| g.channel(*c))
                        .is_some()
                })
                .unwrap_or(ctx.channel_id());
            fetched = ctx
                .bot
                .rest()
                .message(channel, mid)
                .await
                .map_err(|e| match e {
                    Error::Http(404, _) => TagError::new(
                        "No encuentro el mensaje al que respondes: puede que se haya borrado.",
                    )
                    .into(),
                    Error::Http(403, _) => {
                        TagError::new("No puedo leer el mensaje al que respondes.").into()
                    }
                    other => other,
                })?;
            &fetched
        };
        let text = message_as_tag(reply);
        if text.is_empty() {
            return Err(TagError::new(
                "El mensaje al que respondes no tiene texto ni archivos que guardar.",
            )
            .into());
        }
        return Ok(text);
    }
    Err(
        TagError::new("Escribe el contenido del tag, adjunta un archivo o responde a un mensaje.")
            .into(),
    )
}

fn create_tag(ctx: &Context, name: &str, text: &str) -> Result<Out> {
    let g = scope(ctx)?;
    app(ctx)?
        .store
        .transaction(|tx| tx.create(g, name, text, ctx.user_id(), None, false))?;
    let prefix = ctx.bot.prefix();
    Ok(Out::embed(success(
        "Tag creado",
        &format!(
            "{} está listo. Muéstralo con {}.{}",
            code(name),
            usage(prefix, name),
            reserved(name, prefix)
        ),
    )))
}

pub(super) async fn create(ctx: Context) -> Result {
    let text = tag_content(&ctx).await?;
    ctx.reply(create_tag(&ctx, name(&ctx)?, &text)?).await?;
    Ok(())
}
pub(super) async fn save_as_tag(ctx: Context) -> Result {
    let g = scope(&ctx)?;
    if app(&ctx)?.uwu_mode(g, ctx.user_id()).is_some() {
        ctx.send(Out::from(tagbot_app::LOCKED).ephemeral()).await?;
        return Ok(());
    }
    let message = &ctx.args["target"];
    let files = attachments(list(&message["attachments"]))
        .collect::<Vec<_>>()
        .join("\n");
    let room = MODAL_CHARS.saturating_sub(files.chars().count() + 1);
    let text = shorten(string(&message["content"]), room);
    let default = [text, &files]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let mut name = text_input("name", "Nombre del tag", false);
    name["max_length"] = json!(64);
    let mut content = text_input("content", "Contenido", true);
    content["max_length"] = json!(MODAL_CHARS);
    content["value"] = json!(shorten(&default, MODAL_CHARS));
    ctx.open_modal(
        "Guardar como tag",
        vec![name, content],
        Duration::from_secs(900),
        move |c| async move {
            if scope(&c)? != g {
                return Err(Error::GuildOnly);
            }
            let result = create_tag(
                &c,
                strip(c.input("name").ok_or(Error::Input)?),
                c.input("content").ok_or(Error::Input)?,
            );
            match result {
                Ok(out) => {
                    c.send(out).await?;
                }
                Err(e) => {
                    c.send_ephemeral(failure(
                        &messages::error_text(&e, c.bot.prefix(), "", ""),
                        None,
                    ))
                    .await
                }
            }
            Ok(())
        },
    )
    .await
}
pub(super) async fn edit(ctx: Context) -> Result {
    change(ctx, false).await
}
pub(super) async fn append(ctx: Context) -> Result {
    change(ctx, true).await
}
async fn change(ctx: Context, append: bool) -> Result {
    let text = tag_content(&ctx).await?;
    let (g, user, manager, name) = (scope(&ctx)?, ctx.user_id(), is_manager(&ctx), name(&ctx)?);
    let store = app(&ctx)?.store.clone();
    // Leer y guardar la revisión bajo el mismo bloqueo que protege la escritura.
    let (before, saved, stamp) = store.transaction(|tx| {
        let before = tx.get(g, name)?.content;
        let tag = if append {
            tx.append(g, name, &text, user, manager)?
        } else {
            tx.edit(g, name, &text, user, manager)?;
            tx.get(g, name)?
        };
        Ok((before, tag.id, tag.edited))
    })?;
    let (rows, view) = undo_view(&ctx, move |manager| {
        let name = store.transaction(|tx| {
            let tag = exact_tag(tx, g, &saved)?;
            if tag.edited != stamp {
                return Err(TagError::new(
                    "El tag ha cambiado después. Mira sus versiones en su ficha.",
                )
                .into());
            }
            tx.edit(g, &tag.name, &before, user, manager)?;
            Ok(tag.name)
        })?;
        Ok(success(
            "Cambio deshecho",
            &format!("{} está como antes.", code(&name)),
        ))
    });
    let embed = if append {
        success(
            "Tag ampliado",
            &format!("Se añadió el texto al final de {}.", code(name)),
        )
    } else {
        success(
            "Tag actualizado",
            &format!("{} tiene el contenido nuevo.", code(name)),
        )
    };
    reply_view(&ctx, Out::embed(embed).components(rows), view).await
}
pub(super) async fn remove(ctx: Context) -> Result {
    let (g, user, name) = (scope(&ctx)?, ctx.user_id(), name(&ctx)?.to_owned());
    let store = app(&ctx)?.store.clone();
    store.remove(g, &name, user, is_manager(&ctx))?;
    let embed = success(
        "Tag eliminado",
        &format!(
            "{} está en la papelera ({}) durante 30 días.",
            code(&name),
            code(&format!("{}t list", ctx.bot.prefix()))
        ),
    );
    let (rows, view) = undo_view(&ctx, move |manager| {
        let tag = store.undelete(g, &name, user, manager)?;
        Ok(success(
            "Tag recuperado",
            &format!("{} volvió con sus usos.", code(&tag.name)),
        ))
    });
    reply_view(&ctx, Out::embed(embed).components(rows), view).await
}
