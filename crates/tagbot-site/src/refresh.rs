//! web/render.py: renovación conjunta de URLs de adjuntos, también para el bot.
use super::*;
use tagbot_net::{REFRESH_BATCH, discord_media_key, request_refresh, signature_expiry};
pub(crate) static CDN: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r#"https://(?:cdn\.discordapp\.com|media\.discordapp\.net)/attachments/[^\s<>"'`|{}]+"#)
});
pub fn attachment(url: &str) -> bool {
    discord_media_key(url).is_some()
}
type Pending = watch::Sender<Option<String>>;
#[derive(Default)]
pub(super) struct Refresher {
    state: Mutex<State>,
}
#[derive(Default)]
struct State {
    cache: HashMap<String, (f64, String)>,
    pending: HashMap<String, Pending>,
    queue: Vec<String>,
    failed: Option<Instant>,
}
enum Resolution {
    Ready(String, bool),
    Waiting(watch::Receiver<Option<String>>),
}
impl Site {
    fn queue(self: &Shared, url: &str) -> Resolution {
        let Some(key) = discord_media_key(url) else {
            return Resolution::Ready(url.into(), true);
        };
        let time = now();
        if signature_expiry(url) >= time + 600. {
            return Resolution::Ready(url.into(), true);
        }
        let mut s = self.refresh.state.lock();
        if let Some((_, hit)) = s.cache.get(url).filter(|(t, _)| *t > time) {
            return Resolution::Ready(hit.clone(), true);
        }
        if let Some(hit) = self
            .app
            .media_cache
            .refreshed(&key)
            .filter(|u| signature_expiry(u) > time + 600.)
        {
            return Resolution::Ready(hit.to_string(), true);
        }
        if s.failed.is_some_and(|t| t > Instant::now()) {
            return Resolution::Ready(url.into(), false);
        }
        if let Some(tx) = s.pending.get(url) {
            return Resolution::Waiting(tx.subscribe());
        }
        let (tx, rx) = watch::channel(None);
        s.pending.insert(url.into(), tx);
        s.queue.push(url.into());
        if s.queue.len() == 1 {
            let site = self.clone();
            self.spawn(async move {
                sleep(Duration::from_millis(30)).await;
                let urls = std::mem::take(&mut site.refresh.state.lock().queue);
                join_all(
                    urls.chunks(REFRESH_BATCH)
                        .map(|batch| site.send_batch(batch)),
                )
                .await;
            });
        }
        Resolution::Waiting(rx)
    }
    async fn send_batch(&self, batch: &[String]) {
        let result = request_refresh(&tagbot_app::Refresh(self.bot.rest()), batch).await;
        let mut s = self.refresh.state.lock();
        let time = now();
        let refreshed = result.unwrap_or_else(|e| {
            tracing::warn!(
                "No se pudieron renovar {} URLs de Discord: {e}",
                batch.len()
            );
            s.failed = Some(Instant::now() + Duration::from_secs(20));
            Default::default()
        });
        for url in batch {
            let fresh = refreshed.get(url).unwrap_or(url);
            if fresh != url {
                // Las firmas normales ya viven en MediaCache. Solo conservar
                // localmente el margen mínimo de cinco minutos de server.py.
                if signature_expiry(fresh) < time + 900. && url.len() + fresh.len() <= 8192 {
                    if s.cache.len() >= 1024 {
                        s.cache.retain(|_, (t, _)| *t > time);
                        if s.cache.len() >= 1024 {
                            s.cache.clear();
                        }
                    }
                    s.cache.insert(url.clone(), (time + 300., fresh.clone()));
                }
                if let Some(key) = discord_media_key(url) {
                    self.app.media_cache.remember_url(&key, fresh)
                }
            }
            if let Some(tx) = s.pending.remove(url) {
                let _ = tx.send(Some(fresh.clone()));
            }
        }
    }
    pub(super) async fn resolve(self: &Shared, url: &str) -> (String, bool) {
        match self.queue(url) {
            Resolution::Ready(u, b) => (u, b),
            Resolution::Waiting(mut rx) => {
                if matches!(
                    timeout(Duration::from_secs(10), rx.changed()).await,
                    Ok(Ok(()))
                ) && let Some(u) = rx.borrow().as_ref()
                {
                    return (u.clone(), u != url);
                }
                (url.into(), false)
            }
        }
    }
    pub(super) fn prefetch(self: &Shared, content: &str) {
        for m in CDN.find_iter(content) {
            self.queue(m.as_str());
        }
    }
    pub(super) async fn thumb(self: &Shared, url: &str) -> Option<String> {
        if url.is_empty() {
            return None;
        }
        let url = self.resolve(url).await.0;
        Some(render::proxy(&url, "format=webp&width=360&height=480").unwrap_or(url))
    }
}
