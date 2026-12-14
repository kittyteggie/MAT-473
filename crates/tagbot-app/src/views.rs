//! Vistas comunes de tagbot/tagviews.py y tagbot/pagination.py.
use crate::display_name;
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tagbot_core::{TagError, storage::Listing};
use tagbot_discord::{
    Context, Error, Out, Permissions, Result, Value, id, json, messages,
    ui::{View, button, row, text_input},
};

pub const MODAL_CHARS: usize = 4000;
pub const PAGE_SIZE: usize = 20;
pub const OWNED_TIMEOUT: Duration = Duration::from_secs(300);
pub const LIST_TIMEOUT: Duration = Duration::from_secs(180);
pub const EXPIRED: &str = "Esta lista ha caducado. Usa /tag list o /tag search para abrir otra.";
pub fn is_manager(ctx: &Context) -> bool {
    ctx.guild_permissions().contains(Permissions::MANAGE_GUILD)
}

pub fn owned_view(ctx: &Context) -> View {
    owned_view_with_timeout(ctx, OWNED_TIMEOUT)
}
pub fn owned_view_with_timeout(ctx: &Context, timeout: Duration) -> View {
    let owner = ctx.user_id();
    let original = ctx.clone();
    View::new(timeout)
        .interaction_check(move |c| async move {
            if c.user_id() == owner {
                return Ok(true);
            }
            c.send_ephemeral(messages::notice(
                "Esto lo controla quien escribió el comando.",
            ))
            .await;
            Ok(false)
        })
        .on_timeout(move |_, m| {
            let c = original.clone();
            async move {
                if c.edit(c.channel_id(), m, Out::default().components(vec![]))
                    .await
                    .is_err()
                {
                    tracing::debug!("No se pudieron quitar los botones de un mensaje caducado")
                }
                Ok(())
            }
        })
        .on_error(|c, e| async move {
            let text = match e {
                Error::Tag(e) => e.message,
                e => {
                    tracing::error!(%e,"Error en un menú");
                    "No se pudo completar. Inténtalo otra vez.".into()
                }
            };
            c.send_ephemeral(messages::failure(&text, None)).await;
            Ok(())
        })
}

pub fn undo_view(
    ctx: &Context,
    undo: impl Fn(bool) -> Result<Value> + Send + Sync + 'static,
) -> (Vec<Value>, View) {
    let mut b = button("undo", "Deshacer", 2);
    b["emoji"] = json!({"name":"↩️"});
    let view = owned_view(ctx).item("undo", move |c| {
        let embed = undo(is_manager(&c));
        async move {
            let embed = embed?;
            if let Some(m) = c.message_id() {
                c.bot.stop_view(m)
            }
            c.update(Out::embed(embed).components(vec![])).await?;
            Ok(())
        }
    });
    (vec![row(vec![b])], view)
}

pub async fn text_modal<F, Fut>(
    ctx: &Context,
    title: &str,
    label: &str,
    default: &str,
    long: bool,
    done: F,
) -> Result
where
    F: Fn(Context, String) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result> + Send + 'static,
{
    let mut field = text_input("text", label, long);
    field["max_length"] = json!(if long { MODAL_CHARS } else { 64 });
    if !default.is_empty() {
        field["value"] = json!(default)
    }
    ctx.open_modal(title, vec![field], Duration::from_secs(900), move |c| {
        let text = c.input("text").map(str::to_owned);
        let job = text.map(|s| done(c.clone(), s));
        async move {
            if let Err(e) = job.ok_or(Error::Input)?.await {
                c.send_ephemeral(messages::failure(
                    &messages::error_text(&e, ",", "", ""),
                    None,
                ))
                .await
            }
            Ok(())
        }
    })
    .await
}

#[derive(Clone, Debug, Default)]
pub struct TagRow {
    pub name: String,
    pub alias_of: Option<String>,
    pub imported: bool,
    pub note: String,
}
impl From<Listing> for TagRow {
    fn from(r: Listing) -> Self {
        Self {
            name: r.name,
            alias_of: r.alias_of,
            imported: r.imported,
            note: String::new(),
        }
    }
}
#[derive(Clone, Debug)]
pub struct TagListView {
    pub rows: Arc<[TagRow]>,
    pub owner_id: u64,
    pub query: String,
    pub title: Option<String>,
    pub order_note: String,
    pub numbered: bool,
    page: usize,
}

const NAV: [(&str, &str, &str, u8); 4] = [
    ("first", "Primera", "⏮️", 2),
    ("previous", "Anterior", "◀️", 1),
    ("next", "Siguiente", "▶️", 1),
    ("last", "Última", "⏭️", 2),
];

impl TagListView {
    pub fn new(rows: Vec<TagRow>, owner_id: u64, page: i64) -> tagbot_core::Result<Self> {
        let pages = rows.len().div_ceil(PAGE_SIZE).max(1);
        if !(1..=pages as i64).contains(&page) {
            return Err(TagError::new(format!(
                "La página debe estar entre 1 y {pages}."
            )));
        }
        Ok(Self {
            rows: rows.into(),
            owner_id,
            query: String::new(),
            title: None,
            order_note: String::new(),
            numbered: false,
            page: page as usize,
        })
    }
    pub fn pages(&self) -> usize {
        self.rows.len().div_ceil(PAGE_SIZE).max(1)
    }
    pub fn page(&self) -> usize {
        self.page
    }
    pub fn move_to(&mut self, page: usize) {
        self.page = page.clamp(1, self.pages())
    }
    pub fn navigate(&mut self, key: &str) {
        self.move_to(match key {
            "first" => 1,
            "last" => self.pages(),
            "next" => self.page + 1,
            "previous" => self.page - 1,
            _ => self.page,
        })
    }
    pub fn shown(&self) -> &[TagRow] {
        let start = ((self.page - 1) * PAGE_SIZE).min(self.rows.len());
        &self.rows[start..(start + PAGE_SIZE).min(self.rows.len())]
    }
    pub fn embed(&self) -> Value {
        let mut lines = Vec::new();
        for (i, r) in self.shown().iter().enumerate() {
            let mut line = if self.numbered {
                format!("{}. ", (self.page - 1) * PAGE_SIZE + i + 1)
            } else {
                String::new()
            };
            line.push_str(&display_name(&r.name));
            if r.alias_of.as_ref().is_some_and(|s| !s.is_empty()) {
                line.push_str(" → alias")
            }
            if r.imported {
                line.push_str(" · old")
            }
            if !r.note.is_empty() {
                line.push_str(" · ");
                line.push_str(&r.note)
            }
            lines.push(line);
        }
        let title =
            self.title
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or(if self.query.is_empty() {
                    "Tags del servidor"
                } else {
                    "Resultados de búsqueda"
                });
        let mut footer = format!(
            "Página {}/{} · {} tags",
            self.page,
            self.pages(),
            self.rows.len()
        );
        if !self.order_note.is_empty() {
            footer.push_str(" · ");
            footer.push_str(&self.order_note)
        }
        let mut v = json!({"type":"rich","flags":0,"title":title,"color":0x5865F2,"footer":{"text":footer}});
        if !lines.is_empty() {
            v["description"] = json!(lines.join("\n"))
        }
        v
    }
    pub fn controls(&self, expired: bool) -> Vec<Value> {
        vec![row(NAV
            .iter()
            .enumerate()
            .map(|(i, (key, label, emoji, style))| {
                let mut b = button(&format!("taglist:{key}"), label, *style);
                b["emoji"] = json!({"name":emoji});
                b["disabled"] = json!(
                    expired
                        || if i < 2 {
                            self.page == 1
                        } else {
                            self.page == self.pages()
                        }
                );
                b
            })
            .collect())]
    }
    pub fn output(&self) -> Out {
        Out::embed(self.embed()).components(self.controls(false))
    }
    pub fn base_view(&self, ctx: &Context) -> View {
        let owner = self.owner_id;
        let original = ctx.clone();
        let disabled = self.controls(true);
        View::new(LIST_TIMEOUT)
            .interaction_check(move |c| async move {
                if c.user_id() == owner {
                    return Ok(true);
                }
                c.send_ephemeral(messages::notice(
                    "Esta lista la controla quien la pidió. Usa /tag list para abrir la tuya.",
                ))
                .await;
                Ok(false)
            })
            .on_error(|c, e| async move {
                let text = match e {
                    Error::Tag(e) => e.message,
                    e => {
                        tracing::error!(%e,"Error navegando por tags");
                        "No se pudo actualizar la lista. Vuelve a abrirla con /tag list.".into()
                    }
                };
                c.send_ephemeral(messages::failure(&text, None)).await;
                Ok(())
            })
            .on_timeout(move |_, m| {
                let c = original.clone();
                let controls = disabled.clone();
                async move {
                    if c.edit(c.channel_id(), m, Out::default().components(controls))
                        .await
                        .is_err()
                    {
                        tracing::debug!(
                            "No se pudieron desactivar los botones de una lista caducada"
                        )
                    }
                    Ok(())
                }
            })
    }
    pub fn view(&self, ctx: &Context) -> View {
        let mut view = self.base_view(ctx);
        // View ya serializa los clics y confirma al que espera. Publicar tras la edición.
        let page = Arc::new(AtomicUsize::new(self.page));
        for (key, _, _, _) in NAV {
            let current = page.clone();
            let source = self.clone();
            view = view.item(&format!("taglist:{key}"), move |c| {
                let current = current.clone();
                let mut next = source.clone();
                async move {
                    next.move_to(current.load(Ordering::Relaxed));
                    next.navigate(key);
                    c.update(next.output()).await?;
                    current.store(next.page, Ordering::Relaxed);
                    Ok(())
                }
            })
        }
        view
    }
    pub async fn reply(&self, ctx: &Context) -> Result<Value> {
        let sent = ctx.reply(self.output()).await?;
        ctx.bot
            .attach(id(&sent["id"]).ok_or(Error::Http(0, 0))?, self.view(ctx));
        Ok(sent)
    }
}
