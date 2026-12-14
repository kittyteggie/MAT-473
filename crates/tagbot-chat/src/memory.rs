//! Port de memoria y MemoryView de tagbot/chat/cog.py y del extractor de chat/service.py.
use crate::{Chat, Request, history::words, service::digest, string};
use parking_lot::Mutex;
use std::sync::Arc;
use tagbot_ai::{ChatReply, prompt::NOTES_PROMPT, text::*};
use tagbot_app::{App, views::owned_view};
use tagbot_discord::{
    Context, Error, Out, Result, Value, id, json, messages,
    ui::{button, row, select},
};

impl Request<'_> {
    pub(crate) fn memory_block(&self) -> Result<String> {
        if !self.settings().memory {
            return Ok(String::new());
        }
        let store = &self.chat.app.store;
        let facts = store.facts(self.g, self.u)?;
        let mut lines = vec![];
        if !facts.is_empty() {
            let joined = facts
                .iter()
                .filter(|f| !INJECTION.is_match(f))
                .map(|f| scrub(f))
                .collect::<Vec<_>>()
                .join("; ");
            lines.push(format!("Datos: {}", trim(&joined, 4200)));
        }
        let name = clean_name(self.author_name());
        for item in store.memory_recent(self.g, self.u, 6)? {
            let q = words(&item.question);
            let a = words(&item.answer);
            lines.push(format!(
                "- {}: {} → tú: {}",
                ago(&item.created, None),
                speaker_line(&name, &trim(&q, 120), false),
                trim(&a, 160)
            ))
        }
        Ok(lines.join("\n"))
    }
}
impl Chat {
    fn extractor_payload(&self, u: u64, text: &str, known: &[String]) -> Value {
        let notes = known
            .iter()
            .enumerate()
            .map(|(i, f)| format!("{}. {}", i + 1, scrub(f)))
            .collect::<Vec<_>>()
            .join("\n");
        let content = format!(
            "Notas actuales:\n{}\n\nMensaje:\n{}",
            if notes.is_empty() {
                "(ninguna)"
            } else {
                &notes
            },
            trim(&scrub(text), 1500)
        );
        let mut payload = json!({"model":self.app.config.chat.model,
            "messages":[{"role":"system","content":NOTES_PROMPT},{"role":"user","content":content}],
            "max_tokens":1500,"safety_identifier":digest(&format!("facts:{u}"))});
        if let Some(effort) = self.service.effort(true, false) {
            payload["reasoning"] = json!({"effort":effort})
        }
        payload
    }
    pub(crate) async fn learn(&self, g: u64, u: u64, text: &str) -> Result {
        // Solo su propio mensaje: ni el canal, ni adjuntos, ni herramientas pueden dirigir las notas.
        let store = &self.app.store;
        self.check_budget(g, u, 0.).await?;
        let known = store.facts(g, u)?;
        let payload = self.extractor_payload(u, text, &known);
        let data = self.service.send(&payload, None).await?;
        let reply = ChatReply::from_response(&data);
        store.chat_record(g, u, 0, reply.tokens as i64, reply.cost, 0)?;
        let (facts, outdated, forget) = parse_facts(&reply.text, &known);
        let (mut removed, mut saved) = (0, 0);
        for f in outdated {
            removed += usize::from(store.fact_remove(g, u, &f)?)
        }
        if forget {
            store.exchanges_clear(g, u)?
        }
        for f in facts {
            saved += usize::from(store.fact_add(g, u, &f, 25)?)
        }
        if removed + saved > 0 {
            tracing::info!("Datos de {u}: +{saved} −{removed}")
        }
        Ok(())
    }
}

struct Menu {
    app: Arc<App>,
    g: u64,
    u: u64,
    title: String,
    facts: Mutex<Vec<String>>,
}
impl Menu {
    fn render(&self, initial: bool) -> Result<(Out, Vec<String>, bool)> {
        let facts = self.app.store.facts(self.g, self.u)?;
        let exchanges = self.app.store.memory_recent(self.g, self.u, 20)?;
        let view = !initial || !facts.is_empty() || !exchanges.is_empty();
        let description = if view {
            let listed = if facts.is_empty() {
                "ninguno".to_owned()
            } else {
                facts
                    .iter()
                    .map(|f| format!("\n• {}", trim(f, 120)))
                    .collect()
            };
            let total = format!("{} (las últimas 20, hasta 60 días)", exchanges.len());
            let mut rows = vec![
                ("Datos", listed.as_str()),
                ("Conversaciones guardadas", total.as_str()),
            ];
            let last;
            if let Some(item) = exchanges.last() {
                last = ago(&item.created, None);
                rows.push(("Última", &last));
            }
            messages::information(&rows, "Lo que recuerdo de ti")
        } else if self.app.config.chat.memory {
            format!(
                "Todavía no recuerdo nada de ti. Escríbeme con {} y empiezo a tomar nota.",
                messages::code(&format!("{}ask", self.app.config.prefix))
            )
        } else {
            "La memoria está desactivada en este bot.".into()
        };
        let mut embed = messages::notice(&description);
        embed["title"] = self.title.clone().into();
        let mut out = Out::embed(embed);
        if view {
            let mut rows = vec![];
            if !facts.is_empty() {
                let options = facts
                    .iter()
                    .take(25)
                    .enumerate()
                    .map(|(i, f)| json!({"label":trim(f,100),"value":i.to_string()}))
                    .collect();
                let mut choices = select("memory:forget", options);
                choices["placeholder"] = "Olvidar un dato…".into();
                rows.push(row(vec![choices]));
            }
            let mut clear = button("memory:clear", "Borrar todo", 4);
            clear["emoji"] = json!({"name":"🗑️"});
            rows.push(row(vec![clear]));
            out = out.components(rows)
        }
        Ok((out, facts, view))
    }
    // El clic por MD conserva su token y canal. Solo la política de envío
    // necesita el servidor de la vista, incluso si el lock cambió después.
    async fn update(&self, mut click: Context, out: Out) -> Result {
        Arc::make_mut(&mut click.raw)["guild_id"] = json!(self.g.to_string());
        click.update(out).await?;
        Ok(())
    }
    async fn forget(&self, click: Context) -> Result {
        let index = click
            .values()
            .first()
            .and_then(|v| string(v).parse::<usize>().ok())
            .ok_or(Error::Input)?;
        // Usar la nota mostrada; un extractor podría haber cambiado la numeración.
        let fact = self.facts.lock().get(index).cloned().ok_or(Error::Input)?;
        self.app.store.fact_remove(self.g, self.u, &fact)?;
        let (out, facts, _) = self.render(false)?;
        self.update(click, out).await?;
        *self.facts.lock() = facts;
        Ok(())
    }
    async fn clear(&self, click: Context) -> Result {
        let (exchanges, facts) = self.app.store.memory_clear(self.g, self.u)?;
        if let Some(mid) = click.message_id() {
            click.bot.stop_view(mid)
        }
        let message = messages::success(
            "Memoria borrada",
            &format!("Olvidé {exchanges} conversaciones y {facts} datos tuyos."),
        );
        self.update(click, Out::embed(message).components(vec![]))
            .await
    }
}
pub(crate) async fn memory(ctx: Context) -> Result {
    let req = Request::new(&ctx)?;
    let menu = Arc::new(Menu {
        app: req.chat.app.clone(),
        g: req.g,
        u: req.u,
        title: format!("Memoria de {}", req.author_name()),
        facts: Mutex::default(),
    });
    let (out, facts, active) = menu.render(true)?;
    // Como en Python: con prefijo Discord ignora ephemeral y la ficha sale en el canal
    // (decisión del dueño, 2026-12-14); con slash solo la ve quien la pidió.
    let msg = ctx.reply(out.ephemeral()).await?;
    if active && let Some(mid) = id(&msg["id"]) {
        *menu.facts.lock() = facts;
        let select = menu.clone();
        let mut view = owned_view(&ctx)
            .item("memory:forget", move |click| {
                let m = select.clone();
                async move { m.forget(click).await }
            })
            .item("memory:clear", move |click| {
                let m = menu.clone();
                async move { m.clear(click).await }
            });
        if ctx.is_interaction() {
            let original = ctx.clone();
            view = view.on_timeout(move |_, _| {
                let c = original.clone();
                async move {
                    c.edit_original(Out::default().components(vec![])).await?;
                    Ok(())
                }
            });
        } else if let Some(channel) = id(&msg["channel_id"]) {
            let original = ctx.clone();
            view = view.on_timeout(move |_, message| {
                let c = original.clone();
                async move {
                    c.edit(channel, message, Out::default().components(vec![]))
                        .await?;
                    Ok(())
                }
            });
        }
        ctx.bot.attach(mid, view);
    }
    Ok(())
}
