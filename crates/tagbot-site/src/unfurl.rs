//! web/render.py: vistas previas, con una petición en curso por clave y caché persistente.
use super::*;
use render::{stable, valid_url};
use tagbot_ai::web::{self, CHALLENGE, DISCORD, GIF_PAGE, Reader, WebReader, X_HOSTS, host_of};
use tagbot_core::{TagError, errors::Kind};
use url::Url;
static JUNK: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)^\s*(?:instagram|abrir en la app|open in app|tiktok(?: - make your day)?|x|log ?in.*|iniciar sesi[oó]n.*|sign ?in.*|redirecting.*|untitled|error|not found|404.*|403.*|access denied)?\s*$",
    )
});
struct Http<'a>(&'a Site);
impl web::Fetch for Http<'_> {
    async fn fetch(
        &self,
        url: &str,
        options: web::FetchOptions,
    ) -> tagbot_core::Result<web::Download> {
        let mut opts = tagbot_net::FetchOptions {
            limit: options.limit,
            truncate: options.truncate,
            raise_for_status: options.raise_for_status,
            ..Default::default()
        };
        for &(k, v) in options.headers {
            opts.headers.insert(
                reqwest::header::HeaderName::from_bytes(k.as_bytes())
                    .map_err(|_| TagError::new("Cabecera inválida."))?,
                reqwest::header::HeaderValue::from_static(v),
            );
        }
        let d = self.0.fetch(url, opts).await?;
        Ok(web::Download {
            data: d.data.to_vec(),
            url: d.url,
            status: d.status,
            content_type: d.content_type,
            charset: d.charset,
        })
    }
}
pub(super) struct Unfurler {
    memory: Mutex<HashMap<String, (f64, Value)>>,
    inflight: Mutex<HashMap<String, watch::Receiver<Option<Value>>>>,
    gate: Semaphore,
}
impl Default for Unfurler {
    fn default() -> Self {
        Self {
            memory: Default::default(),
            inflight: Default::default(),
            gate: Semaphore::new(4),
        }
    }
}
fn short(text: &str) -> String {
    if text.chars().nth(280).is_some() {
        format!("{}…", prefix(text, 279).trim_end())
    } else {
        text.into()
    }
}
fn ttl(items: &Value) -> f64 {
    let mut limit: f64 = 30. * 86400.;
    for item in list(items) {
        let url = string(&item["url"]);
        if item["type"] == "link" || stable(url) {
            continue;
        }
        let seconds = Url::parse(url)
            .ok()
            .and_then(|u| {
                u.query_pairs()
                    .find(|(k, _)| k == "oe")
                    .and_then(|(_, v)| u64::from_str_radix(&v, 16).ok())
            })
            .map_or(3600., |t| (t as f64 - now() - 1800.).min(86400.));
        limit = limit.min(seconds)
    }
    limit.max(300.)
}
impl Site {
    pub(super) fn forget(&self, url: &str) -> Result<()> {
        for k in ["media:", "link:"] {
            let key = format!("{k}{url}");
            self.unfurl.memory.lock().remove(&key);
            self.db.drop_unfurl(&key)?
        }
        Ok(())
    }
    fn peek(&self, key: &str) -> Option<Value> {
        if let Some((_, hit)) = self
            .unfurl
            .memory
            .lock()
            .get(key)
            .filter(|(t, _)| *t > now())
        {
            return Some(hit.clone());
        }
        let stored = self.db.unfurl(key).ok()??;
        self.unfurl.memory.lock().insert(key.into(), stored.clone());
        Some(stored.1)
    }
    pub(super) async fn unfurl(self: &Shared, url: &str, media: bool, offline: bool) -> Value {
        let key = format!("{}:{url}", if media { "media" } else { "link" });
        if let Some(hit) = self.peek(&key) {
            return hit;
        }
        if offline {
            return Value::Null;
        }
        let mut rx = {
            let mut inflight = self.unfurl.inflight.lock();
            if let Some(rx) = inflight.get(&key) {
                rx.clone()
            } else {
                if let Some(hit) = self.peek(&key) {
                    return hit;
                }
                let (tx, rx) = watch::channel(None);
                inflight.insert(key.clone(), rx.clone());
                let site = self.clone();
                let url = url.to_owned();
                self.spawn(async move {
                    let Ok(_permit) = site.unfurl.gate.acquire().await else {
                        return;
                    };
                    let limit = Duration::from_secs(if media { 12 } else { 8 });
                    let work = async {
                        if media {
                            site.page_media(&url).await
                        } else {
                            site.card(&url).await
                        }
                    };
                    let (value, persist) = match timeout(limit, work).await {
                        Ok(Ok(v)) => (v, true),
                        Ok(Err(e)) if media && e.kind == Kind::Missing => (json!([]), true),
                        _ => (Value::Null, false),
                    };
                    let seconds = if !persist {
                        600.
                    } else if !truth(&value) {
                        21600.
                    } else if media {
                        ttl(&value)
                    } else {
                        604800.
                    };
                    let expires = now() + seconds;
                    {
                        let mut memory = site.unfurl.memory.lock();
                        if memory.len() > 4000 {
                            let t = now();
                            memory.retain(|_, (end, _)| *end > t)
                        }
                        memory.insert(key.clone(), (expires, value.clone()));
                    }
                    if persist && let Err(e) = site.db.save_unfurl(&key, &value, expires) {
                        tracing::warn!("No se guardó la vista previa: {e}")
                    }
                    let _ = tx.send(Some(value));
                    site.unfurl.inflight.lock().remove(&key);
                });
                rx
            }
        };
        rx.wait_for(Option::is_some)
            .await
            .ok()
            .and_then(|r| r.clone())
            .unwrap_or_default()
    }
    async fn page_media(&self, url: &str) -> tagbot_core::Result<Value> {
        let reader = WebReader::new(Http(self));
        if GIF_PAGE.is_match(url) {
            return Ok(reader
                .gif_url(url)
                .await?
                .map_or_else(|| json!([]), |gif| json!([{"type":"image","url":gif}])));
        }
        let host = host_of(url);
        let parsed = Url::parse(url).map_err(|_| TagError::new("URL inválida."))?;
        if X_HOSTS.contains(&host.as_str()) {
            let parts: Vec<_> = parsed.path().split('/').filter(|p| !p.is_empty()).collect();
            if let [_, "status" | "statuses", id, ..] = parts.as_slice()
                && id.bytes().all(|b| b.is_ascii_digit())
            {
                let data = reader
                    .get_json(&format!("https://api.fxtwitter.com/status/{id}"))
                    .await?;
                return tweet(&data, url);
            }
        }
        let target = if host == "instagram.com" {
            format!("https://www.kkinstagram.com{}", parsed.path())
        } else {
            url.into()
        };
        let response = reader.get(&target, DISCORD, 1_500_000, true).await?;
        match response.status {
            404 | 410 => return Ok(json!([])),
            400.. => return Err(TagError::new(format!("HTTP {}", response.status))),
            _ => {}
        }
        if let Some(kind @ ("video" | "image" | "audio")) = response.content_type.split('/').next()
        {
            return Ok(json!([{"type":kind,"url":response.url}]));
        }
        self.tasks
            .spawn_blocking(move || parse_media(&response.text()))
            .await
            .map_err(|_| TagError::new("No se pudo leer la página."))?
    }
    async fn card(&self, url: &str) -> tagbot_core::Result<Value> {
        let page = WebReader::new(Http(self)).read(url).await?;
        let title = page.title.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut title = prefix(&title, 200);
        let mut text = page.text.trim();
        if text.starts_with("La web bloqueó la lectura automática")
            || CHALLENGE.is_match(prefix(text, 300))
        {
            text = ""
        }
        if JUNK.is_match(title) || CHALLENGE.is_match(title) {
            title = ""
        }
        if title.is_empty() && text.is_empty() {
            return Ok(Value::Null);
        }
        Ok(
            json!({"type":"link","url":url,"title":title,"text":short(text),"image":page.images.first()}),
        )
    }
}
fn parse_media(html: &str) -> tagbot_core::Result<Value> {
    let page = Reader::parse(html);
    if CHALLENGE.is_match(&page.title) {
        return Err(TagError::new(
            "La página pide comprobar que no eres un robot.",
        ));
    }
    let video = page.first(&[
        "og:video:secure_url",
        "og:video:url",
        "og:video",
        "twitter:player:stream",
    ]);
    if valid_url(&video) && !video.contains("youtube.com/embed") {
        let poster = page.first(&["og:image"]);
        return Ok(
            json!([{"type":"video","url":video,"poster":(!poster.is_empty()).then_some(poster)}]),
        );
    }
    let image = page.first(&["og:image:secure_url", "og:image", "twitter:image"]);
    if valid_url(&image) && page.first(&["twitter:card"]) == "summary_large_image" {
        return Ok(json!([{"type":"image","url":image}]));
    }
    Ok(json!([]))
}
fn tweet(data: &Value, url: &str) -> tagbot_core::Result<Value> {
    let tweet = &data["tweet"];
    if !tweet.is_object() {
        if matches!(data["code"].as_i64(), Some(401 | 404)) {
            return Ok(json!([]));
        }
        return Err(TagError::new("FxTwitter no devolvió el post."));
    }
    let mut found = vec![];
    for item in list(&tweet["media"]["all"]).iter().take(4) {
        let link = string(&item["url"]);
        if !valid_url(link) {
            continue;
        }
        match string(&item["type"]){
        "video"|"gif"=>found.push(json!({"type":"video","url":link,"poster":item["thumbnail_url"].as_str().filter(|s|!s.is_empty())})),
        "photo"=>found.push(json!({"type":"image","url":link})),
        _=>()
    }
    }
    if found.is_empty() {
        let title = tweet["author"]["screen_name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(|s| format!("@{s}"))
            .unwrap_or_default();
        found.push(json!({"type":"link","url":url,"title":title,"text":short(string(&tweet["text"])),"image":null}))
    }
    Ok(Value::Array(found))
}
