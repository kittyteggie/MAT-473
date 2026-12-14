//! Port de tagbot/chat/live.py. Un único escritor, independiente de la lectura de SSE.
use crate::{Context, first, id};
use parking_lot::Mutex;
use std::{sync::Arc, time::Duration};
use tagbot_ai::text::{AnswerBuffer, defang_mentions, thin_miau};
use tagbot_discord::CancellationToken;
use tagbot_engine::formatting::format_discord;
use tokio::{
    sync::Notify,
    task::JoinHandle,
    time::{Instant, sleep_until},
};

const FIRST_WAIT: Duration = Duration::from_millis(800);
const EVERY: Duration = Duration::from_millis(1200);

pub(crate) fn polished(text: &str, keep: Option<bool>) -> String {
    let rendered = format_discord(text);
    defang_mentions(&thin_miau(&rendered, 0.25, keep)).into_owned()
}

pub(crate) struct Streamed {
    pub id: u64,
    pub shown: String,
}

#[derive(Default)]
struct Buffer {
    text: Mutex<AnswerBuffer>,
    wake: Notify,
    closed: CancellationToken,
}
pub(crate) struct LiveReply {
    ctx: Context,
    buffer: Arc<Buffer>,
    task: Option<JoinHandle<Option<Streamed>>>,
    pub keep: bool,
}

impl LiveReply {
    pub fn new(ctx: &Context) -> Self {
        Self {
            ctx: ctx.clone(),
            buffer: Arc::default(),
            task: None,
            keep: uuid::Uuid::new_v4().as_bytes()[0] < 64,
        }
    }
    pub fn begin_round(&mut self) {
        self.buffer.text.lock().clear();
    }
    pub fn add(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        self.buffer.text.lock().push(delta);
        if self.task.is_none() {
            self.task = Some(tokio::spawn(run(
                self.ctx.clone(),
                self.buffer.clone(),
                self.keep,
                Instant::now(),
            )));
        }
        self.buffer.wake.notify_one();
    }
    pub async fn stop(mut self) -> Option<Streamed> {
        self.buffer.closed.cancel();
        self.task.as_mut()?.await.ok().flatten()
    }
}
impl Drop for LiveReply {
    fn drop(&mut self) {
        self.buffer.closed.cancel();
        // También si se cancela stop() mientras espera una edición HTTP.
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}
fn display(buffer: &Buffer, keep: bool) -> String {
    let raw = buffer.text.lock().text().to_owned();
    let text = polished(&raw, Some(keep));
    let text = text.trim();
    let head = first(text, 1900);
    if head.len() < text.len() {
        format!("{} …", head.trim_end())
    } else {
        text.into()
    }
}
async fn run(ctx: Context, b: Arc<Buffer>, keep: bool, start: Instant) -> Option<Streamed> {
    let mut message: Option<Streamed> = None;
    let mut last = start;
    loop {
        tokio::select! {biased; _=b.closed.cancelled()=>break, _=b.wake.notified()=>{}}
        // Agrupar deltas durante la espera. Al terminar se puede enviar el texto final ya.
        let mut text = display(&b, keep);
        if text.is_empty() || message.as_ref().is_some_and(|m| m.shown == text) {
            continue;
        }
        let due = if message.is_some() {
            last + EVERY
        } else if text.chars().count() < 60 {
            start + FIRST_WAIT
        } else {
            start
        };
        if due > Instant::now() {
            tokio::select! {biased; _=b.closed.cancelled()=>break, _=sleep_until(due)=>{}}
            text = display(&b, keep);
        }
        if text.is_empty() || message.as_ref().is_some_and(|m| m.shown == text) {
            continue;
        }
        let result = match &message {
            Some(m) => ctx
                .edit(ctx.channel_id(), m.id, text.as_str())
                .await
                .map(|_| Some(m.id)),
            None => ctx.reply(text.as_str()).await.map(|v| id(&v["id"])),
        };
        match result {
            Ok(Some(id)) => message = Some(Streamed { id, shown: text }),
            Ok(None) => break,
            Err(e) => {
                tracing::info!("No se pudo mostrar la respuesta en directo: {e}");
                break;
            }
        }
        last = Instant::now();
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;
    use tagbot_discord::{Builder, Method, testkit::message};
    use tokio::time::advance;
    async fn tick(ms: u64) {
        advance(Duration::from_millis(ms)).await;
        tokio::task::yield_now().await;
    }
    #[tokio::test(start_paused = true)]
    async fn test_stream_cadence_and_round_reset() -> anyhow::Result<()> {
        let (bot, r) = Builder::default().test()?;
        let ctx = bot.context("MESSAGE_CREATE", message(",ask hola"));
        let mut live = LiveReply::new(&ctx);
        live.add("Hola");
        tick(0).await;
        tick(799).await;
        assert!(r.calls().is_empty());
        tick(1).await;
        assert_eq!(r.take()[0].data()["content"], "Hola");
        live.add(" Ana");
        tick(0).await;
        tick(1199).await;
        assert!(r.calls().is_empty());
        live.add("!");
        tick(1).await;
        let edit = r.take();
        assert_eq!(edit.len(), 1);
        assert_eq!(edit[0].method, Method::Patch);
        assert_eq!(edit[0].data()["content"], "Hola Ana!");
        live.begin_round();
        live.add(&"é".repeat(2100));
        tick(1200).await;
        let expected = "é".repeat(1900) + " …";
        assert_eq!(r.take()[0].data()["content"], expected);
        live.add(" resto");
        tick(1200).await;
        assert!(r.calls().is_empty());
        assert_eq!(live.stop().await.unwrap().shown, expected);
        Ok(())
    }
    #[tokio::test(start_paused = true)]
    async fn test_stopping_short_text_does_not_wait_for_discord_cadence() -> anyhow::Result<()> {
        let (bot, r) = Builder::default().test()?;
        let ctx = bot.context("MESSAGE_CREATE", message(",ask hola"));
        let mut live = LiveReply::new(&ctx);
        live.add("respuesta");
        tick(0).await;
        let start = Instant::now();
        assert!(live.stop().await.is_none());
        assert!(r.calls().is_empty());
        assert_eq!(start.elapsed(), Duration::ZERO);
        Ok(())
    }
}

#[cfg(test)]
mod cancellation {
    use super::*;
    use tagbot_discord::{Builder, testkit::message};

    #[tokio::test(start_paused = true)]
    async fn dropping_reply_or_stop_during_http_edit_aborts_writer() -> anyhow::Result<()> {
        for during_stop in [false, true] {
            let (bot, rest) = Builder::default().test()?;
            let ctx = bot.context("MESSAGE_CREATE", message(",ask hola"));
            let mut live = LiveReply::new(&ctx);
            live.add(&"😀".repeat(1900));
            tokio::task::yield_now().await;
            assert_eq!(rest.take()[0].data()["content"], "😀".repeat(1900));
            live.begin_round();
            live.add(&"🦊".repeat(1901));
            assert_eq!(display(&live.buffer, true), "🦊".repeat(1900) + " …");
            rest.set_latency(Duration::from_secs(10));
            tokio::time::advance(EVERY).await;
            tokio::task::yield_now().await;
            let handle = live.task.as_ref().unwrap().abort_handle();
            if during_stop {
                let mut stop = Box::pin(live.stop());
                assert!(futures::poll!(&mut stop).is_pending());
                drop(stop);
            } else {
                drop(live);
            }
            tokio::task::yield_now().await;
            assert!(handle.is_finished());
            tokio::time::advance(Duration::from_secs(20)).await;
            assert!(rest.take().is_empty());
        }
        Ok(())
    }
}
