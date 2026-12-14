//! Listas, papelera, búsqueda y autocompletado de tagbot/tags.py y tagviews.py.
use super::*;
use parking_lot::Mutex;
use std::collections::HashSet;
use tagbot_app::views::{TagListView, TagRow};
use tagbot_discord::ui::{row, select};
use unicase::UniCase;

pub(super) async fn autocomplete(ctx: Context) -> Result {
    let Some(g) = ctx.guild_id() else {
        return ctx.choices(vec![]).await;
    };
    // El autocompletado muestra y devuelve el nombre literal, sin sellador.
    if app(&ctx)?.uwu_mode(g, ctx.user_id()).is_some() {
        return ctx.choices(vec![]).await;
    }
    let current = string(&ctx.focused().ok_or(Error::Input)?["value"]).to_owned();
    let store = app(&ctx)?.store.clone();
    let rows = spawn_blocking(move || store.listing(g, &current, Some(25), None, false)).await??;
    ctx.choices(
        rows.into_iter()
            .filter(|r| !r.name.is_empty())
            .map(|r| json!({"name":r.name,"value":r.name}))
            .collect(),
    )
    .await
}
pub(super) async fn search(ctx: Context) -> Result {
    let g = scope(&ctx)?;
    let query = ctx.args["query"].as_str().ok_or(Error::Input)?;
    let query = query
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .filter(|s| !s.is_empty())
        .unwrap_or(query)
        .to_owned();
    let store = app(&ctx)?.store.clone();
    let (rows, query) = spawn_blocking(move || -> Result<_> {
        let names = store.listing(g, &query, None, None, true)?;
        let mut rows = Vec::with_capacity(names.len());
        let mut seen = HashSet::with_capacity(names.len());
        for r in names {
            seen.insert(r.name_key);
            rows.push(TagRow {
                name: r.name,
                alias_of: r.alias_of,
                imported: r.imported,
                note: String::new(),
            });
        }
        for r in store.find(g, &query, 500)? {
            if !seen.contains(&r.name_key) {
                rows.push(TagRow {
                    note: "en el contenido".into(),
                    ..r.into()
                });
            }
        }
        Ok((rows, query))
    })
    .await??;
    if rows.is_empty() {
        ctx.reply(Out::embed(notice("No hay tags que coincidan.")))
            .await?;
    } else {
        let mut list = TagListView::new(rows, ctx.user_id(), 1)?;
        list.query = query;
        list.order_note = "primero por nombre".into();
        list.reply(&ctx).await?;
    }
    Ok(())
}
const MODES: [(&str, &str, &str); 4] = [
    ("todos", "Todos, por nombre", "🔤"),
    ("nuevos", "Los más nuevos", "🆕"),
    ("mios", "Los míos", "👤"),
    ("papelera", "Papelera", "🗑️"),
];

#[derive(Clone)]
struct ServerList {
    page: TagListView,
    mode: &'static str,
    indexed: bool,
}
impl ServerList {
    async fn load(ctx: &Context, mode: &'static str, page: i64) -> Result<Self> {
        let g = scope(ctx)?;
        let owner = ctx.user_id();
        let store = app(ctx)?.store.clone();
        let rows = spawn_blocking(move || -> Result<Vec<TagRow>> {
            Ok(match mode {
                "papelera" => store
                    .trash(g, 50)?
                    .into_iter()
                    .map(|r| TagRow {
                        name: r.name,
                        note: format!("{} · <@{}>", discord_time(&r.deleted, "R"), r.deleted_by),
                        ..Default::default()
                    })
                    .collect(),
                "nuevos" => store
                    .recent(g, 100)?
                    .into_iter()
                    .map(|r| TagRow {
                        name: r.name,
                        alias_of: r.alias_of,
                        imported: r.imported,
                        note: discord_time(&r.created, "R"),
                    })
                    .collect(),
                _ => store
                    .listing(g, "", None, (mode == "mios").then_some(owner), false)?
                    .into_iter()
                    .map(Into::into)
                    .collect(),
            })
        })
        .await??;
        let mut page = TagListView::new(rows, owner, page)?;
        page.title = match mode {
            "mios" => Some("Tus tags".into()),
            "nuevos" => Some("Tags más nuevos".into()),
            "papelera" => Some("Papelera".into()),
            _ => None,
        };
        Ok(Self {
            page,
            mode,
            indexed: false,
        })
    }
    fn output(&self) -> Out {
        let mut e = self.page.embed();
        if self.page.rows.is_empty() {
            e["description"] = json!(match self.mode {
                "mios" => "Todavía no tienes tags.",
                "papelera" => "La papelera está vacía.",
                _ => "Este servidor todavía no tiene tags.",
            })
        }
        let mut controls = self.page.controls(false);
        let modes = MODES.iter().map(|(key,label,emoji)| {
            json!({"label": label, "value": key, "emoji": {"name": emoji}, "default": *key == self.mode})
        }).collect();
        let mut mode = select("taglist:mode", modes);
        mode["placeholder"] = json!("Ver…");
        controls.push(row(vec![mode]));
        if self.mode == "papelera" && !self.page.rows.is_empty() {
            // Conservar la grafía más reciente y el orden de la última aparición.
            let mut names: Vec<&str> = vec![];
            for tag in self.page.shown().iter().rev() {
                if let Some(old) = names
                    .iter_mut()
                    .find(|s| UniCase::new(**s) == UniCase::new(tag.name.as_str()))
                {
                    *old = &tag.name
                } else {
                    names.push(&tag.name)
                }
            }
            let mut recover = select(
                "taglist:recover",
                names
                    .into_iter()
                    .rev()
                    .map(|name| {
                        // Con lock tampoco mandar el nombre literal en value.
                        // Resolver contra la misma página, aunque cambie el lock.
                        let value = if self.indexed {
                            self.page
                                .shown()
                                .iter()
                                .position(|r| r.name == name)
                                .map(|i| i.to_string())
                                .unwrap_or_default()
                        } else {
                            name.to_owned()
                        };
                        json!({"label":name,"value":value})
                    })
                    .collect(),
            );
            recover["placeholder"] = json!("Recuperar un tag…");
            controls.push(row(vec![recover]));
        }
        Out::embed(e).components(controls)
    }
    fn view(self, ctx: &Context) -> View {
        let mut view = self.page.base_view(ctx);
        let current = Arc::new(Mutex::new(self));
        let guild = ctx.guild_id();
        for key in ["first", "previous", "next", "last", "mode", "recover"] {
            let current = current.clone();
            view = view.item(&format!("taglist:{key}"), move |c| {
                let current = current.clone();
                async move {
                    if c.guild_id() != guild {
                        return Err(Error::GuildOnly);
                    }
                    let mut next = current.lock().clone();
                    let mut recovered = None;
                    match key {
                        "mode" => {
                            let value = selected(&c)?;
                            let mode = MODES.iter().find(|m| m.0 == value).ok_or(Error::Input)?.0;
                            next = Self::load(&c, mode, 1).await?;
                        }
                        "recover" => {
                            let selected = selected(&c)?;
                            let name = if next.indexed {
                                let index: usize = selected.parse().map_err(|_| Error::Input)?;
                                next.page
                                    .shown()
                                    .get(index)
                                    .ok_or(Error::Input)?
                                    .name
                                    .as_str()
                            } else {
                                selected
                            };
                            if next.mode != "papelera"
                                || !next.page.shown().iter().any(|t| t.name == name)
                            {
                                return Err(Error::Input);
                            }
                            let tag = app(&c)?.store.undelete(
                                scope(&c)?,
                                name,
                                c.user_id(),
                                is_manager(&c),
                            )?;
                            let page = next.page.page();
                            next = Self::load(&c, "papelera", 1).await?;
                            next.page.move_to(page);
                            recovered = Some(tag.name);
                        }
                        _ => next.page.navigate(key),
                    }
                    next.indexed = app(&c)?.uwu_mode(guild, c.user_id()).is_some();
                    c.update(next.output()).await?;
                    *current.lock() = next;
                    if let Some(name) = recovered {
                        c.send(Out::embed(success(
                            "Tag recuperado",
                            &format!("{} volvió con sus usos y su autor.", code(&name)),
                        )))
                        .await?;
                    }
                    Ok(())
                }
            })
        }
        view
    }
}
pub(super) async fn list_tags(ctx: Context) -> Result {
    let g = scope(&ctx)?;
    let page = ctx.args["page"].as_i64().filter(|n| *n != 0).unwrap_or(1);
    let member = &ctx.args["user"];
    if let Some(uid) = id(&member["user"]["id"]) {
        let user = user_data(&member["user"], member, Some(g));
        let display = string(&user["nick"]);
        let store = app(&ctx)?.store.clone();
        let rows = spawn_blocking(move || store.listing(g, "", None, Some(uid), false)).await??;
        if rows.is_empty() {
            ctx.reply(Out::embed(notice(&format!(
                "{display} todavía no tiene tags."
            ))))
            .await?;
        } else {
            let mut list = TagListView::new(
                rows.into_iter().map(Into::into).collect(),
                ctx.user_id(),
                page,
            )?;
            list.title = Some(format!("Tags de {display}"));
            list.reply(&ctx).await?;
        }
        return Ok(());
    }
    let list = ServerList::load(&ctx, "todos", page).await?;
    reply_view(&ctx, list.output(), list.view(&ctx)).await
}
