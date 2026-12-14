//! Ficha, código fuente e historial de tagbot/tags.py y tagviews.py.
use super::*;
use chrono::DateTime;
use chrono_tz::America::Lima;
use std::sync::atomic::{AtomicBool, Ordering};
use tagbot_app::{
    display_name,
    views::{MODAL_CHARS, owned_view, text_modal},
};
use tagbot_core::storage::HistoryEntry;
use tagbot_discord::{
    messages::when,
    ui::{button, row, select, user_select},
};
use write::{reserved, strip};

fn owner_identity(ctx: &Context, tag: &Tag) -> Value {
    if let Ok(uid) = tag.owner_id.parse() {
        let cache = ctx.bot.cache();
        let member = cache.guild(tag.guild_id).and_then(|g| g.member(uid));
        let user = member
            .as_ref()
            .map(|m| m["user"].clone())
            .or_else(|| cache.user(uid));
        if let Some(user) = user {
            let data = user_data(
                &user,
                member.as_deref().unwrap_or(&Value::Null),
                Some(tag.guild_id),
            );
            return json!({"name":shorten(string(&data["tag"]),256),"icon_url":data["avatar"]});
        }
    }
    let source = serde_json::from_str::<Value>(&tag.source_json).unwrap_or_default();
    let fallback = format!("ID {}", tag.owner_id);
    let name = source["user"]["username"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(&fallback);
    json!({"name":shorten(name,256)})
}

fn info_rows(ctx: &Context, tag: &Tag, chain: &[Tag], detailed: bool) -> Result<String> {
    let mut rows = vec![
        ("Creado", when(&tag.created)),
        ("Editado", when(tag.edited.as_deref().unwrap_or_default())),
    ];
    if detailed {
        rows.push((
            "Último uso",
            when(tag.last_used.as_deref().unwrap_or_default()),
        ))
    }
    rows.push((
        "ID",
        code(
            tag.source_id
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or(&tag.id),
        ),
    ));
    if tag.alias_of.is_some() {
        rows.push(("Alias de", code(&chain.last().ok_or(Error::Input)?.name)))
    }
    rows.push((
        "NSFW",
        if chain.iter().any(|t| t.nsfw) {
            "Sí"
        } else {
            "No"
        }
        .into(),
    ));
    if detailed {
        rows.push(("Bloqueado", if tag.locked { "Sí" } else { "No" }.into()))
    }
    rows.push(("Autor", format!("<@{}>", tag.owner_id)));
    rows.push(("Usos", number(tag.uses)));
    if detailed {
        rows.push(("Alias", number(app(ctx)?.store.alias_count(&tag.id)?)))
    }
    Ok(information(&rows, "Información"))
}
fn tag_embed(ctx: &Context, tag: &Tag, raw: bool) -> Result<Out> {
    let chain = app(ctx)?.store.chain(tag)?;
    if raw {
        render::check_nsfw(ctx, &chain)?
    }
    let mut details = info_rows(ctx, tag, &chain, !raw)?;
    let mut footers = vec![];
    if chain.iter().any(|t| t.imported) {
        footers.push("old")
    }
    let mut out = Out::default();
    if raw {
        let source = &chain.last().ok_or(Error::Input)?.content;
        let mut visible = source.replace("```", "``\u{200b}`");
        if visible.is_empty() {
            visible = "(vacío)".into();
        }
        let budget = 4096_usize.saturating_sub(details.chars().count() + 12);
        if visible.chars().count() > budget {
            visible = format!(
                "{}\n…",
                shorten(&visible, budget.saturating_sub(2)).trim_end()
            );
            footers.push("el código completo va adjunto");
            out = out.file(File::new("tag-source.txt", source.as_bytes()));
        }
        details = format!("```\n{visible}\n```\n{details}");
    }
    let mut embed = notice(&details);
    embed["title"] = json!(shorten(&display_name(&tag.name), 256));
    embed["author"] = owner_identity(ctx, tag);
    if !footers.is_empty() {
        embed["footer"] = json!({"text":footers.join(" · ")})
    }
    out.body["embeds"] = json!([embed]);
    Ok(out)
}
pub(super) async fn raw(ctx: Context) -> Result {
    let tag = app(&ctx)?.store.get(scope(&ctx)?, name(&ctx)?)?;
    ctx.reply(tag_embed(&ctx, &tag, true)?).await?;
    Ok(())
}
fn preview(text: &str, size: usize) -> String {
    let s = text
        .split(|c: char| c.is_whitespace() || matches!(c, '\x1c'..='\x1f'))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if s.is_empty() {
        "(vacío)".into()
    } else {
        shorten(&s, size).replace('`', "´")
    }
}
fn local_date(stamp: &str) -> String {
    DateTime::parse_from_rfc3339(stamp)
        .map(|d| d.with_timezone(&Lima).format("%d/%m/%Y %H:%M").to_string())
        .unwrap_or_else(|_| stamp.into())
}
struct Info {
    g: u64,
    tag_id: String,
    orphan: AtomicBool,
}
impl Info {
    fn tag(&self, c: &Context) -> Result<Tag> {
        if scope(c)? != self.g {
            return Err(Error::GuildOnly);
        }
        Ok(exact_tag(&app(c)?.store, self.g, &self.tag_id)?)
    }
    fn editable(&self, c: &Context, t: &Tag) -> bool {
        (t.owner_id == c.user_id().to_string() && !t.locked) || is_manager(c)
    }
    fn options(&self, c: &Context, t: &Tag, history: bool) -> Vec<Value> {
        let mut opts = vec![];
        let mut add = |label: &str, value: &str, emoji: &str| {
            opts.push(json!({"label":label,"value":value,"emoji":{"name":emoji}}))
        };
        let editable = self.editable(c, t);
        let show_content = !t.nsfw || render::is_nsfw(c);
        if editable
            && show_content
            && t.alias_of.is_none()
            && t.content.chars().count() <= MODAL_CHARS
        {
            add("Editar el texto", "edit", "✏️");
        }
        if editable {
            add("Cambiar el nombre", "rename", "🔤");
        }
        if history && show_content {
            add("Versiones anteriores", "versions", "🕑");
        }
        add("Copiar con otro nombre", "copy", "📋");
        add("Añadir otro nombre (alias)", "alias", "🔗");
        if editable {
            add(
                if t.nsfw {
                    "Quitar la marca NSFW"
                } else {
                    "Marcar como NSFW"
                },
                "nsfw",
                "🔞",
            );
            add("Ceder a otra persona", "transfer", "🎁");
        }
        if is_manager(c) {
            add(
                if t.locked {
                    "Desbloquear"
                } else {
                    "Bloquear: solo moderadores lo editan"
                },
                "lock",
                if t.locked { "🔓" } else { "🔒" },
            );
        }
        if self.orphan.load(Ordering::Relaxed) && !t.locked {
            add("Reclamar (su autor ya no está)", "claim", "🙋");
        }
        opts
    }
    fn history(&self, c: &Context, t: &Tag) -> Result<Vec<HistoryEntry>> {
        if t.alias_of.is_some() {
            return Ok(vec![]);
        }
        if t.nsfw && !render::is_nsfw(c) {
            return Ok(vec![]);
        }
        Ok(app(c)?.store.transaction(|tx| {
            let current = exact_tag(tx, self.g, &t.id)?;
            if current.nsfw && !render::is_nsfw(c) {
                return Ok(vec![]);
            }
            tx.history(self.g, &current.name)
        })?)
    }
    fn menu(&self, c: &Context, t: &Tag) -> Result<Vec<Value>> {
        // Un ID distinto hace que Discord quite la marca aunque no cambien las opciones.
        let key = if c.custom_id() == "info:action" {
            "info:again"
        } else {
            "info:action"
        };
        let mut items = select(key, self.options(c, t, !self.history(c, t)?.is_empty()));
        items["placeholder"] = json!("Hacer algo con este tag…");
        Ok(vec![row(vec![items])])
    }
    fn output(&self, c: &Context, t: &Tag, mode: &str) -> Result<Out> {
        if mode == "info" {
            return Ok(tag_embed(c, t, false)?.components(self.menu(c, t)?));
        }
        let mut rows = vec![];
        let out = if mode == "versions" {
            render::check_nsfw(c, std::slice::from_ref(t))?;
            let versions = self.history(c, t)?;
            if self.editable(c, t) && !versions.is_empty() {
                let choices = versions
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        json!({
                            "label": format!("{}. {}", i + 1, preview(&v.content, 80)),
                            "value": (i + 1).to_string(),
                            "description": local_date(&v.saved)
                        })
                    })
                    .collect();
                let mut values = select("info:version", choices);
                values["placeholder"] = json!("Volver a una versión…");
                rows.push(row(vec![values]));
            }
            let description = versions
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    format!(
                        "{}. {} · <@{}>\n└ `{}`",
                        i + 1,
                        discord_time(&v.saved, "R"),
                        v.editor_id,
                        preview(&v.content, 70)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            let title = format!("Versiones de {}", display_name(&t.name));
            Out::embed(json!({
                "type": "rich", "flags": 0, "title": shorten(&title,256),
                "description": shorten(&description,4000), "color": 0x5865f2
            }))
        } else {
            let mut owner = user_select("info:owner");
            owner["placeholder"] = json!("¿A quién se lo cedes?");
            rows.push(row(vec![owner]));
            tag_embed(c, t, false)?
        };
        rows.push(row(vec![button("info:back", "Volver", 2)]));
        Ok(out.components(rows))
    }
    async fn update(&self, c: &Context, mode: &str) -> Result {
        c.update(self.output(c, &self.tag(c)?, mode)?).await?;
        Ok(())
    }
    async fn done(&self, c: &Context, title: &str, text: String) -> Result {
        self.update(c, "info").await?;
        c.send(Out::embed(success(title, &text))).await?;
        Ok(())
    }
    async fn submit(&self, c: Context, action: &str, text: String) -> Result {
        let g = scope(&c)?;
        if g != self.g {
            return Err(Error::GuildOnly);
        }
        let (user, manager) = (c.user_id(), is_manager(&c));
        let new = strip(&text);
        let old = app(&c)?.store.transaction(|tx| {
            let tag = exact_tag(tx, g, &self.tag_id)?;
            match action {
                "edit" => tx.edit(g, &tag.name, &text, user, manager)?,
                "rename" => tx.rename(g, &tag.name, new, user, manager)?,
                "copy" => {
                    tx.copy(g, &tag.name, new, user)?;
                }
                _ => {
                    tx.create(g, new, "", user, Some(&tag.id), false)?;
                }
            }
            Ok(tag.name)
        })?;
        let (old, note, new) = (code(&old), reserved(new, c.bot.prefix()), code(new));
        let (title, text) = match action {
            "edit" => ("Tag actualizado", format!("{old} tiene el texto nuevo.")),
            "rename" => (
                "Tag renombrado",
                format!("{old} ahora se llama {new}.{note}"),
            ),
            "copy" => ("Tag copiado", format!("{old} se copió como {new}.{note}")),
            _ => ("Alias creado", format!("{new} muestra {old}.{note}")),
        };
        self.done(&c, title, text).await
    }
    async fn open_form(self: &Arc<Self>, c: &Context, action: &str, t: &Tag) -> Result {
        // El formulario no pasa por el gancho de envío. El guard de escritura
        // ya impide estas acciones, pero tampoco exponer el valor inicial.
        if app(c)?.uwu_mode(self.g, c.user_id()).is_some() {
            return Err(TagError::new(tagbot_app::LOCKED).into());
        }
        let (title, label, default) = match action {
            "edit" => ("Editar el tag", "Contenido", t.content.as_str()),
            "rename" => ("Cambiar el nombre", "Nombre nuevo", t.name.as_str()),
            "copy" => ("Copiar el tag", "Nombre de la copia", ""),
            "alias" => ("Añadir otro nombre", "El otro nombre", ""),
            _ => return Err(Error::Input),
        };
        if action == "edit" {
            render::check_nsfw(c, std::slice::from_ref(t))?;
        }
        if matches!(action, "edit" | "rename") {
            app(c)?.store.require_edit(t, c.user_id(), is_manager(c))?
        }
        let view = self.clone();
        let key = action.to_owned();
        text_modal(
            c,
            title,
            label,
            default,
            action == "edit",
            move |submit, text| {
                let view = view.clone();
                let action = key.clone();
                async move { view.submit(submit, &action, text).await }
            },
        )
        .await?;
        // Discord mantiene marcada la selección hasta que reemplazamos el menú.
        if let Some(mid) = c.message_id()
            && let Err(e) = c
                .edit(
                    c.channel_id(),
                    mid,
                    Out::default().components(self.menu(c, t)?),
                )
                .await
        {
            tracing::debug!("No se pudo reiniciar el menú de un tag: {e}")
        }
        Ok(())
    }
    async fn claim(&self, c: &Context, t: &Tag) -> Result {
        if let Ok(uid) = t.owner_id.parse()
            && let Some(owner) = c.bot.find_member(self.g, uid).await?
        {
            let u = user_data(&owner["user"], &owner, Some(self.g));
            return Err(TagError::new(format!(
                "{} sigue en el servidor y es el autor del tag.",
                string(&u["nick"])
            ))
            .into());
        }
        let user = c.user_id();
        app(c)?.store.transaction(|tx| {
            // Durante la consulta a Discord el dueño puede cambiar o un moderador bloquear el tag.
            let current = exact_tag(tx, self.g, &self.tag_id)?;
            if current.locked
                || current.owner_id != t.owner_id
                || !self.orphan.load(Ordering::Relaxed)
            {
                return Err(TagError::new(
                    "El tag ha cambiado después. Mira sus versiones en su ficha.",
                )
                .into());
            }
            tx.transfer(self.g, &current.name, user, user, true)
        })?;
        self.orphan.store(false, Ordering::Relaxed);
        self.done(
            c,
            "Tag reclamado",
            format!("Ahora eres el autor de {}.", code(&t.name)),
        )
        .await
    }
    async fn click(self: Arc<Self>, c: Context) -> Result {
        let tag = self.tag(&c)?;
        let (g, user, manager) = (self.g, c.user_id(), is_manager(&c));
        let action = match c.custom_id() {
            "info:back" => return self.update(&c, "info").await,
            "info:version" => "restore",
            "info:owner" => "owner",
            _ => selected(&c)?,
        };
        let store = &app(&c)?.store;
        let (title, text) = match action {
            "versions" | "transfer" => return self.update(&c, action).await,
            "nsfw" => {
                let (name, enabled) = store.transaction(|tx| {
                    let current = exact_tag(tx, g, &tag.id)?;
                    tx.set_nsfw(g, &current.name, !current.nsfw, user, manager)?;
                    Ok((current.name, !current.nsfw))
                })?;
                let name = name.as_str();
                if enabled {
                    (
                        "Tag marcado como NSFW",
                        format!("{} solo se muestra en canales NSFW.", code(name)),
                    )
                } else {
                    (
                        "Tag sin marca NSFW",
                        format!("{} se muestra en todos.", code(name)),
                    )
                }
            }
            "lock" => {
                if !manager {
                    return Err(TagError::new("Necesitas el permiso «Gestionar servidor».").into());
                }
                let current = store.transaction(|tx| {
                    let current = exact_tag(tx, g, &tag.id)?;
                    tx.set_locked(g, &current.name, !current.locked)?;
                    Ok(current)
                })?;
                let name = current.name.as_str();
                if current.locked {
                    (
                        "Tag desbloqueado",
                        format!("Su autor vuelve a poder editar {}.", code(name)),
                    )
                } else {
                    (
                        "Tag bloqueado",
                        format!(
                            "Solo quien gestione el servidor puede editar {}.",
                            code(name)
                        ),
                    )
                }
            }
            "claim" => return self.claim(&c, &tag).await,
            "restore" => {
                let version = selected(&c)?.parse().map_err(|_| Error::Input)?;
                let name = store.transaction(|tx| {
                    let current = exact_tag(tx, g, &tag.id)?;
                    tx.restore(g, &current.name, version, user, manager)?;
                    Ok(current.name)
                })?;
                let name = name.as_str();
                (
                    "Tag restaurado",
                    format!("{} volvió a esa versión.", code(name)),
                )
            }
            "owner" => {
                let uid = selected(&c)?;
                let person = &c.raw["data"]["resolved"]["users"][uid];
                let new = id(&person["id"]).ok_or(Error::Input)?;
                if person["bot"] == true {
                    return Err(TagError::new("No puedes ceder un tag a un bot.").into());
                }
                let name = store.transaction(|tx| {
                    let current = exact_tag(tx, g, &tag.id)?;
                    tx.transfer(g, &current.name, new, user, manager)?;
                    Ok(current.name)
                })?;
                let name = name.as_str();
                (
                    "Tag cedido",
                    format!("{} ahora es de <@{new}>.", code(name)),
                )
            }
            _ => return self.open_form(&c, action, &tag).await,
        };
        self.done(&c, title, text).await
    }
    fn view(self: Arc<Self>, ctx: &Context) -> View {
        let mut view = owned_view(ctx);
        for key in [
            "info:action",
            "info:again",
            "info:back",
            "info:version",
            "info:owner",
        ] {
            let info = self.clone();
            view = view.item(key, move |c| info.clone().click(c));
        }
        view
    }
}
pub(super) async fn info(ctx: Context) -> Result {
    let g = scope(&ctx)?;
    let store = &app(&ctx)?.store;
    let tag = store.get(g, name(&ctx)?)?;
    let orphan = match tag.owner_id.parse() {
        Ok(uid) if uid == ctx.user_id() => false,
        Ok(uid) => ctx.bot.find_member(g, uid).await?.is_none(),
        Err(_) => true,
    };
    let info = Arc::new(Info {
        g,
        tag_id: tag.id.clone(),
        orphan: AtomicBool::new(orphan),
    });
    reply_view(&ctx, info.output(&ctx, &tag, "info")?, info.view(&ctx)).await
}
