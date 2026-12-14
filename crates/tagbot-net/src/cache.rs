//! services.py — caché de adjuntos y de URLs renovadas.
use crate::{Download, discord_media_key, signature_expiry};
use hashlink::LinkedHashMap;
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{sync::watch, time::Instant};

// Los archivos vacíos y los metadatos no cuentan en el presupuesto del cuerpo.
const MAX_FILES: usize = 4096;
const MAX_URL_BYTES: usize = 8 * 1024 * 1024;
const MAX_URLS: usize = 30_000;

#[derive(Default)]
struct Urls {
    items: LinkedHashMap<String, (f64, Arc<str>)>,
    bytes: usize,
}
impl Urls {
    fn remove(&mut self, key: &str) {
        if let Some((_, url)) = self.items.remove(key) {
            self.bytes -= key.len() + url.len();
        }
    }
}

pub struct MediaCache {
    budget: usize,
    ttl: Duration,
    files: Mutex<Files>,
    urls: Mutex<Urls>,
}

#[derive(Default)]
struct Files {
    items: LinkedHashMap<String, (Instant, Arc<Download>)>,
    size: usize,
    pending: HashMap<String, watch::Sender<Option<Arc<Download>>>>,
}

impl Files {
    fn get(&mut self, key: &str, ttl: Duration) -> Option<Arc<Download>> {
        let (stored, item) = self.items.to_back(key)?;
        if stored.elapsed() > ttl {
            self.remove(key);
            return None;
        }
        // Arc comparte también URL y cabeceras. Un acierto no reserva ni copia nada.
        Some(Arc::clone(item))
    }

    fn remove(&mut self, key: &str) {
        if let Some((_, old)) = self.items.remove(key) {
            self.size -= old.data.len();
        }
    }
}

impl Default for MediaCache {
    fn default() -> Self {
        Self::new(150 * 1024 * 1024, Duration::from_secs(6 * 3600))
    }
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

impl MediaCache {
    pub fn new(budget: usize, ttl: Duration) -> Self {
        Self {
            budget,
            ttl,
            files: Mutex::default(),
            urls: Mutex::default(),
        }
    }

    pub fn size(&self) -> usize {
        self.files.lock().size
    }

    pub fn get(&self, key: &str) -> Option<Arc<Download>> {
        self.files.lock().get(key, self.ttl)
    }

    pub fn put(&self, key: &str, download: impl Into<Arc<Download>>) {
        let download = download.into();
        let len = download.data.len();
        if len > self.budget / 4 {
            return;
        }
        let mut files = self.files.lock();
        files.remove(key);
        files
            .items
            .insert(key.to_owned(), (Instant::now(), download));
        files.size += len;
        while files.size > self.budget || files.items.len() > MAX_FILES {
            if let Some((_, (_, old))) = files.items.pop_front() {
                files.size -= old.data.len();
            }
        }
    }

    pub fn remove(&self, key: &str) {
        self.files.lock().remove(key);
    }

    pub fn refreshed(&self, key: &str) -> Option<Arc<str>> {
        let mut urls = self.urls.lock();
        let (until, url) = urls.items.get(key)?;
        if *until > now() {
            return Some(Arc::clone(url));
        }
        urls.remove(key);
        None
    }

    pub fn remember_url(&self, key: &str, url: &str) {
        let expiry = signature_expiry(url);
        if expiry != 0.0 {
            let mut urls = self.urls.lock();
            urls.remove(key);
            let bytes = key.len() + url.len();
            if bytes > MAX_URL_BYTES || expiry - 300.0 <= now() {
                return;
            }
            urls.items
                .insert(key.to_owned(), (expiry - 300.0, Arc::from(url)));
            urls.bytes += bytes;
            while urls.items.len() > MAX_URLS || urls.bytes > MAX_URL_BYTES {
                if let Some((k, (_, old))) = urls.items.pop_front() {
                    urls.bytes -= k.len() + old.len();
                }
            }
        }
    }

    pub fn fresh_for(&self, key: &str, seconds: f64) -> bool {
        self.urls
            .lock()
            .items
            .get(key)
            .is_some_and(|(until, _)| *until > now() + seconds)
    }

    /// El llamante aplica su propio límite al descargar y contabiliza los bytes al recibirlos.
    /// Si el archivo compartido no cabe, se vuelve a pedir con ese límite, como en TagServices.
    pub async fn get_or_download<F, Fut, E>(
        &self,
        url: &str,
        limit: usize,
        fetch: F,
    ) -> Result<Arc<Download>, E>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Download, E>>,
    {
        let Some(key) = discord_media_key(url) else {
            return fetch().await.map(Arc::new);
        };
        loop {
            let waiting = {
                let mut files = self.files.lock();
                if let Some(hit) = files.get(&key, self.ttl)
                    && hit.data.len() <= limit
                {
                    return Ok(hit);
                }
                if let Some(sender) = files.pending.get(key.as_ref()) {
                    Some(sender.subscribe())
                } else {
                    files
                        .pending
                        .insert(key.to_string(), watch::channel(None).0);
                    None
                }
            };
            if let Some(mut receiver) = waiting {
                if receiver.changed().await.is_ok()
                    && let Some(hit) = receiver.borrow().as_ref()
                    && hit.data.len() <= limit
                {
                    return Ok(Arc::clone(hit));
                }
                continue;
            }
            let mut pending = Pending {
                cache: self,
                key: &key,
                result: None,
            };
            let item = Arc::new(fetch().await?);
            self.put(&key, Arc::clone(&item));
            pending.result = Some(Arc::clone(&item));
            return Ok(item);
        }
    }
}

// Al cancelar la tarea o fallar la descarga se despiertan los demás para que reintenten.
struct Pending<'a> {
    cache: &'a MediaCache,
    key: &'a str,
    result: Option<Arc<Download>>,
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        if let Some(sender) = self.cache.files.lock().pending.remove(self.key) {
            let _ = sender.send(self.result.take());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cap_empty_files_and_url_storage() {
        let cache = MediaCache::default();
        let empty = Arc::new(Download::new(Vec::new(), "url", 200, ""));
        for n in 0..=MAX_FILES {
            cache.put(&n.to_string(), empty.clone());
        }
        assert!(cache.get("0").is_none());
        assert!(cache.get("1").is_some());
        assert_eq!(cache.size(), 0);
        let url = format!("{}?ex=ffffffff", "x".repeat(32_768));
        for n in 0..256 {
            cache.remember_url(&n.to_string(), &url);
        }
        assert!(cache.refreshed("0").is_none());
        assert!(cache.refreshed("1").is_some());
        cache.remember_url("1", "a?ex=ffffffff");
        cache.remember_url("2", "a?ex=1");
        let urls = cache.urls.lock();
        assert_eq!(
            urls.bytes,
            urls.items
                .iter()
                .map(|(k, (_, u))| k.len() + u.len())
                .sum::<usize>()
        );
    }
}
