//! tagbot/agent.py: estado efímero de las tareas largas.
use super::send;
use parking_lot::Mutex;
use std::{collections::VecDeque, time::Duration};
use tagbot_discord::{Context, Error, Result, id, messages::code};
use tokio::time::{Instant, sleep};

pub struct Progress {
    started: Instant,
    steps: Mutex<VecDeque<String>>,
}
impl Progress {
    pub fn new() -> Self {
        Self {
            started: Instant::now(),
            steps: Mutex::default(),
        }
    }
    pub fn elapsed(&self) -> String {
        let s = self.started.elapsed().as_secs();
        if s >= 60 {
            format!("{} min {} s", s / 60, s % 60)
        } else {
            format!("{s} s")
        }
    }
    pub fn current(&self) -> String {
        self.steps
            .lock()
            .back()
            .cloned()
            .unwrap_or_else(|| "Pensando…".into())
    }
    pub fn step(&self, text: String) {
        let mut steps = self.steps.lock();
        if !text.is_empty() && steps.back() != Some(&text) {
            if steps.len() == 4 {
                steps.pop_front();
            }
            steps.push_back(text)
        }
    }
    pub(crate) fn render(&self, prefix: &str) -> String {
        let mut text = format!("⏳ **Trabajando…** · {}", self.elapsed());
        let steps = self.steps.lock();
        if steps.is_empty() {
            text.push_str("\n-# 🧠 Pensando…")
        }
        for step in steps.iter() {
            text.push_str("\n-# ");
            text.push_str(step)
        }
        text.push_str(&format!(
            "\n-# {} lo para.",
            code(&format!("{prefix}agent stop"))
        ));
        text.chars().take(1900).collect()
    }

    // En Python EVERY es 6 s, pero el bucle duerme EVERY / 3, incluso entre ediciones.
    pub async fn track<T>(
        &self,
        ctx: &Context,
        work: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let mut message = None;
        let mut shown = String::new();
        let result = {
            let refresh = async {
                sleep(Duration::from_secs(8)).await;
                loop {
                    let text = self.render(ctx.bot.prefix());
                    if text != shown {
                        let response = match message {
                            Some(mid) => ctx.edit(ctx.channel_id(), mid, text.clone()).await,
                            None => send(ctx, text.clone().into(), true).await,
                        };
                        match response {
                            Ok(m) => {
                                message = message.or_else(|| id(&m["id"]));
                                shown = text
                            }
                            // Un mensaje borrado o sin permiso no se recupera reintentando cada 2 s.
                            Err(Error::Http(403 | 404, _)) => {
                                message = None;
                                return;
                            }
                            Err(e) => {
                                tracing::debug!("No se pudo actualizar el estado del agente: {e}")
                            }
                        }
                    }
                    sleep(Duration::from_secs(2)).await;
                }
            };
            tokio::pin!(work);
            tokio::select! {biased; result=&mut work=>result, _=refresh=>work.await}
        };
        if let Some(mid) = message {
            let _ = ctx
                .bot
                .rest()
                .delete(format!("channels/{}/messages/{mid}", ctx.channel_id()))
                .await;
        }
        result
    }
}
