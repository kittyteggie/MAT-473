//! tagbot/agent.py: entrega de la respuesta, archivos y cierre de cuentas.
use super::{Key, Provider, Reservation};
use tagbot_agentapi::{AgentResult, AgentSettings, MAX_OUTPUT_BYTES, clean_filename};
use tagbot_ai::text::{CHUNK, split_message};
use tagbot_app::{App, app};
use tagbot_discord::{Context, Error, File, MAX_UPLOAD_BYTES, Out, Result, Value, id};

pub async fn send(ctx: &Context, out: Out, reference: bool) -> Result<Value> {
    if !ctx.is_interaction() {
        return if reference {
            ctx.reply(out).await
        } else {
            ctx.send(out).await
        };
    }
    // Tras 15 minutos caduca el webhook. Volver a pasar por el sellado, incluso en el canal.
    match ctx.send(out.clone()).await {
        Err(Error::Http(..)) if ctx.channel_id() != 0 => {
            ctx.channel_send(ctx.channel_id(), out).await
        }
        result => result,
    }
}

fn budget_note(s: &AgentSettings) -> String {
    format!(
        "💸 Esta conversación llegó a su tope de ${:.2}; la próxima petición empieza de cero.",
        s.session_budget
    )
}
pub(crate) fn chunks(s: &AgentSettings, result: &AgentResult) -> Vec<String> {
    let mut text = result.text.as_str();
    let mut notes = vec![];
    match result.stop.as_str() {
        "refusal" => {
            if text.is_empty() {
                text = "No puedo ayudar con eso."
            }
        }
        "timeout" => notes.push(format!(
            "⏱️ Lo corté a los {} min. Responde a este mensaje para que siga.",
            s.timeout / 60
        )),
        "budget_reached" => notes.push(budget_note(s)),
        stop if matches!(stop, "retries_exhausted" | "terminated")
            || (!result.errors.is_empty() && text.is_empty()) =>
        {
            notes.push("⚠️ El agente tuvo un error y no pudo terminar. Inténtalo de nuevo.".into())
        }
        _ => {}
    }
    if !result.skipped_files.is_empty() {
        notes.push(format!(
            "No pude adjuntar: {}",
            result.skipped_files[..result.skipped_files.len().min(5)].join(", ")
        ))
    }
    if text.is_empty() && result.files.is_empty() && notes.is_empty() {
        text = "(El agente terminó sin decir nada.)"
    }
    let mut body = text.to_owned();
    if !notes.is_empty() {
        if !body.is_empty() {
            body.push_str("\n\n")
        }
        body.push_str("-# ");
        body.push_str(&notes.join("\n-# "));
    }
    split_message(&body, CHUNK)
}

struct Sent {
    mid: u64,
    original: String,
    displayed: Option<String>,
}
type Last = Option<Sent>;
async fn deliver(ctx: &Context, (g, u): Key, result: &mut AgentResult) -> Result<Last> {
    let state = app(ctx)?;
    // Comprobar también los bytes reales por si el proveedor declaró mal el tamaño.
    let limit = ctx
        .attachment_limit()
        .min(MAX_OUTPUT_BYTES as usize)
        .min(MAX_UPLOAD_BYTES);
    result.files.retain(|(name, data)| {
        if data.len() <= limit {
            true
        } else {
            result.skipped_files.push(name.clone());
            false
        }
    });
    let mut parts = chunks(&state.config.agent, result);
    let first_upload = parts.len().saturating_sub(1);
    // Cuatro archivos válidos por separado pueden superar el máximo de una petición.
    let mut files = result.files.iter().peekable();
    let mut last = None;
    let mut i = 0;
    while i < parts.len() {
        let chunk = &parts[i];
        let mut out = Out::from(chunk.as_str());
        if i >= first_upload {
            let mut room = MAX_UPLOAD_BYTES;
            while let Some((name, data)) =
                files.next_if(|(_, data)| data.len() <= room && out.files.len() < 10)
            {
                room -= data.len();
                out.files
                    .push(File::new(clean_filename(name), data.as_ref()));
            }
        }
        let m = send(ctx, out, i == 0).await?;
        if let Some(mid) = id(&m["id"]) {
            let store = state.store.clone();
            tokio::task::spawn_blocking(move || store.agent_message_add(mid, g, u, 14)).await??;
            // Conservar el texto sin transformar para que una edición no lo selle dos veces.
            last = Some(Sent {
                mid,
                original: chunk.clone(),
                displayed: m["content"]
                    .as_str()
                    .filter(|s| *s != chunk)
                    .map(str::to_owned),
            });
        }
        i += 1;
        if i == parts.len() && files.peek().is_some() {
            parts.push(String::new());
        }
    }
    Ok(last)
}

fn account(app: &App, (g, u): Key, sid: &str, result: &AgentResult) -> Result {
    app.store.transaction(|tx| {
        tx.agent_record(g, u, 0, result.cost)?;
        // Puede haber llegado «reset» mientras OpenAI publicaba el uso.
        if tx.agent_session(g, u)?.is_some_and(|r| r.session_id == sid) {
            if matches!(result.stop.as_str(), "budget_reached" | "terminated") {
                tx.agent_session_clear(g, u)?;
            } else {
                tx.agent_session_touch(g, u, result.total_cost)?;
            }
        }
        Ok(())
    })?;
    Ok(())
}

pub struct Turn {
    pub sid: String,
    pub previous: f64,
    pub fresh: bool,
    pub result: AgentResult,
}
impl Turn {
    fn log(&self, (g, u): Key) {
        let r = &self.result;
        let mut tools = r.tools.iter().collect::<Vec<_>>();
        tools.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        let tools = tools
            .iter()
            .map(|(k, v)| format!("{k}×{v}"))
            .collect::<Vec<_>>()
            .join(",");
        let errors = r.errors.join(",");
        tracing::info!(
            "agente servidor={g} persona={u} coste=${:.4} sesión=${:.4} {:.0}s fin={} nueva={} herramientas={} archivos={} errores={}",
            r.cost,
            r.total_cost,
            r.seconds,
            r.stop,
            if self.fresh { "True" } else { "False" },
            if tools.is_empty() { "-" } else { &tools },
            r.files.len(),
            if errors.is_empty() { "-" } else { &errors }
        );
    }

    pub async fn finish(mut self, ctx: &Context, mut reservation: Reservation) -> Result {
        reservation.refund = false;
        let key @ (g, u) = reservation.key;
        let state = app(ctx)?;
        if matches!(reservation.agent.client, Provider::Claude(_)) {
            account(state, key, &self.sid, &self.result)?;
            deliver(ctx, key, &mut self.result).await?;
            self.log(key);
            return Ok(());
        }
        let sent = async {
            if self.result.stop == "terminated" {
                state.store.agent_session_clear(g, u)?;
            } else {
                state.store.agent_session_touch(g, u, self.previous)?;
            }
            deliver(ctx, key, &mut self.result).await
        }
        .await;
        // El cobro sigue siendo obligatorio si Discord rechazó la respuesta.
        let (last, outcome) = match sent {
            Ok(last) => (last, Ok(())),
            Err(e) => (None, Err(e)),
        };
        // No retener megabytes de adjuntos ya enviados mientras esperamos el uso.
        for (_, data) in &mut self.result.files {
            *data = Default::default();
        }
        self.result.text = String::new();
        reservation.settling();
        let context = ctx.clone();
        ctx.bot.spawn(async move {
            if let Err(e) = self.settle(&context, reservation, last).await {
                tracing::error!("Error al cerrar las cuentas de ,agent para {g}/{u}: {e}");
            }
        });
        outcome
    }

    async fn settle(mut self, ctx: &Context, reservation: Reservation, last: Last) -> Result {
        let state = app(ctx)?;
        let key = reservation.key;
        let Provider::OpenAI(client) = &reservation.agent.client else {
            return Err(Error::Check);
        };
        let warned = self.result.stop == "budget_reached";
        let stop = ctx.bot.cancellation();
        {
            let settle = client.settle_and_record(&self.sid, &mut self.result, self.previous, key);
            tokio::pin!(settle);
            tokio::select! {
                outcome=&mut settle=>outcome?,
                _=stop.cancelled()=>tokio::time::timeout(std::time::Duration::from_secs(10),&mut settle).await.map_err(|_|Error::Timeout)??,
            }
        }
        drop(reservation);
        if !warned
            && self.result.stop == "budget_reached"
            && let Some(Sent {
                mid,
                original,
                displayed,
            }) = last
        {
            // Si el lock venció entre el envío y el cobro, no restaurar el original sin sellar.
            let text = if state.uwu_mode(key.0, key.1).is_none() {
                displayed.unwrap_or(original)
            } else {
                original
            };
            let edited = format!("{text}\n\n-# {}", budget_note(&state.config.agent));
            if edited.chars().count() <= 2000 {
                let _ = ctx.edit(ctx.channel_id(), mid, edited).await;
            }
        }
        self.log(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tagbot_discord::{json, testkit::*};

    #[tokio::test]
    async fn emoji_chunks_and_real_attachment_sizes_on_the_wire() -> anyhow::Result<()> {
        let app = App::memory(Default::default())?;
        let (bot, rest) = app.builder().test()?;
        let ctx = bot.context("MESSAGE_CREATE", message(",agent"));
        let mut result = AgentResult {
            text: "😀".repeat(1900),
            files: vec![("a.txt".into(), vec![0; MAX_OUTPUT_BYTES as usize].into()); 3],
            ..Default::default()
        };
        assert_eq!(chunks(&app.config.agent, &result), [result.text.clone()]);
        result.text.push('😀');
        assert_eq!(chunks(&app.config.agent, &result).len(), 2);
        deliver(&ctx, (200, 42), &mut result).await?;
        let calls = rest.take();
        assert_eq!(
            calls.iter().map(|c| c.files.len()).collect::<Vec<_>>(),
            [0, 2, 1]
        );
        assert_eq!(
            calls
                .iter()
                .map(|c| c.data()["content"].as_str().unwrap())
                .collect::<String>(),
            result.text
        );
        for call in &calls {
            assert!(call.data()["content"].as_str().unwrap().chars().count() <= 2000);
            assert!(call.files.iter().map(|f| f.data.len()).sum::<usize>() <= MAX_UPLOAD_BYTES);
        }
        drop(calls);
        let mut raw = slash("agent", vec![]);
        raw["attachment_size_limit"] = json!(8);
        let ctx = bot.context("INTERACTION_CREATE", raw);
        result.files = vec![
            ("ok.txt".into(), vec![0; 8].into()),
            ("grande.txt".into(), vec![0; 9].into()),
        ];
        result.text = "hola".into();
        deliver(&ctx, (200, 42), &mut result).await?;
        let calls = rest.take();
        let sent = calls.last().unwrap();
        assert_eq!(sent.files.len(), 1);
        assert_eq!(sent.files[0].data.len(), 8);
        assert!(
            sent.data()["content"]
                .as_str()
                .unwrap()
                .contains("grande.txt")
        );
        Ok(())
    }
}
