//! Descargas, adjuntos, peticiones y traducción de tagbot/services.py.
use super::TagServices;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use futures::future::BoxFuture;
use reqwest::header::{HeaderName, HeaderValue};
use serde_json::{Value, json};
use std::sync::Arc;
use tagbot_core::{Result, TagError, errors::Kind};
use tagbot_discord::{Error, Method, Rest};
use tagbot_engine::{Engine, GENERATED_PREFIX, MAX_CONTENT};
use tagbot_net::{
    Download, FetchOptions, HTMLText, RefreshClient, discord_media_key, request_refresh,
    signature_expiry,
};
use url::Url;

pub struct Refresh<'a>(pub &'a Rest);
impl RefreshClient for Refresh<'_> {
    type Error = Error;
    async fn post(&self, path: &'static str, body: Value) -> tagbot_discord::Result<Value> {
        self.0
            .request(Method::Post, path.trim_start_matches('/'), body)
            .await
    }
}
/// Permite ensayar la red sin exponer excepciones al filtro de direcciones públicas.
pub trait TagHttp: Send + Sync {
    /// Por defecto el doble acepta el argumento sin consultar DNS, como un bot sin sesión HTTP.
    fn check_url<'a>(&'a self, url: &'a str) -> BoxFuture<'a, Result<String>> {
        Box::pin(async move { Ok(url.trim_matches(['<', '>']).to_owned()) })
    }
    fn fetch<'a>(&'a self, url: &'a str, options: FetchOptions) -> BoxFuture<'a, Result<Download>>;
}
const TOTAL: usize = 50 * 1024 * 1024;

fn count(engine: &mut Engine<'_>) -> Result<()> {
    engine.network_requests = engine.network_requests.saturating_add(1);
    if engine.network_requests > 15 {
        return Err(TagError::new("Máximo 15 solicitudes de red por ejecución."));
    }
    Ok(())
}
fn decode(name: &str) -> String {
    percent_encoding::percent_decode_str(name)
        .decode_utf8_lossy()
        .into_owned()
}
fn filename(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|u| Some(decode(u.path_segments()?.next_back()?)))
        .unwrap_or_default()
}
fn disposition(v: &str) -> Option<String> {
    static PATTERN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?i)(?:^|;)\s*(filename\*?|name)\s*=\s*(?:"([^"]*)"|([^;]*))"#)
            .expect("patrón fijo")
    });
    let mut fallback = None;
    for c in PATTERN.captures_iter(v) {
        let name = c.get(2).or_else(|| c.get(3))?.as_str().trim();
        if name.is_empty() {
            continue;
        }
        match c[1].to_ascii_lowercase().as_str() {
            "filename" => return Some(name.to_owned()),
            "filename*" => return Some(decode(name.splitn(3, '\'').nth(2).unwrap_or(name))),
            _ => fallback = Some(name.to_owned()),
        }
    }
    fallback
}
fn extension(mime: &str) -> &str {
    match mime {
        "image/jpeg" => "jpg",
        "text/plain" => "txt",
        "audio/mpeg" => "mp3",
        "video/mp4" => "mp4",
        "audio/ogg" => "oga",
        "application/octet-stream" => "bin",
        _ => mime_guess::get_mime_extensions_str(mime)
            .and_then(|v| v.first().copied())
            .unwrap_or("bin"),
    }
}
fn invalid() -> TagError {
    TagError::new(r#"Usa {request:{"method":"GET","url":"https://..."}}."#)
}
fn options(raw: &str) -> Result<(String, FetchOptions)> {
    let mut value: Value = serde_json::from_str(raw).map_err(|_| invalid())?;
    let url = value["url"].as_str().ok_or_else(invalid)?.to_owned();
    let method = match value.get("method") {
        None => "GET",
        Some(m) => m.as_str().ok_or_else(invalid)?,
    }
    .to_ascii_uppercase();
    if !matches!(
        method.as_str(),
        "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS"
    ) {
        return Err(invalid());
    }
    let mut opts = FetchOptions {
        limit: MAX_CONTENT * 4,
        method: method.parse().map_err(|_| invalid())?,
        raise_for_status: false,
        ..Default::default()
    };
    if let Some(headers) = value.get("headers") {
        for (k, v) in headers.as_object().ok_or_else(invalid)? {
            let key = HeaderName::from_bytes(k.as_bytes()).map_err(|_| invalid())?;
            let val = HeaderValue::from_bytes(v.as_str().ok_or_else(invalid)?.as_bytes())
                .map_err(|_| invalid())?;
            opts.headers.insert(key, val);
        }
    }
    if let Some(query) = value.get("query") {
        for (k, v) in query.as_object().ok_or_else(invalid)? {
            for item in v
                .as_array()
                .map_or_else(|| std::slice::from_ref(v), Vec::as_slice)
            {
                let val = match item {
                    Value::String(s) => s.clone(),
                    Value::Number(n) => n.to_string(),
                    _ => return Err(invalid()),
                };
                opts.query.push((k.clone(), val));
            }
        }
    }
    opts.data_json = value.get_mut("json").map(Value::take);
    Ok((url, opts))
}
fn language(s: &str) -> &str {
    match s.to_lowercase().as_str() {
        "english" | "inglés" => "en",
        "spanish" | "español" => "es",
        "russian" | "ruso" => "ru",
        "french" | "francés" => "fr",
        "german" | "alemán" => "de",
        "japanese" | "japonés" => "ja",
        "portuguese" | "portugués" => "pt",
        "italian" | "italiano" => "it",
        _ => s,
    }
}

impl TagServices {
    async fn fetch(&self, url: &str, opts: FetchOptions) -> Result<Download> {
        if let Some(mock) = &self.http {
            mock.fetch(url, opts).await
        } else {
            self.app.tag_http.fetch(url, opts).await
        }
    }
    pub async fn refresh_url(&self, url: &str, rejected: Option<&str>) -> String {
        let Some(key) = discord_media_key(url) else {
            return url.into();
        };
        let cache = &self.app.media_cache;
        if let Some(known) = cache.refreshed(&key)
            && Some(known.as_ref()) != rejected
            && known.as_ref() != url
        {
            return known.to_string();
        }
        if let Ok(fresh) = request_refresh(&Refresh(&self.rest), &[url.into()]).await
            && let Some(v) = fresh.get(url)
        {
            cache.remember_url(&key, v);
            return v.clone();
        }
        rejected.unwrap_or(url).into()
    }
    pub async fn download(
        &self,
        url: &str,
        engine: &mut Engine<'_>,
        limit: usize,
    ) -> Result<Arc<Download>> {
        if url.starts_with(GENERATED_PREFIX) {
            let data = engine
                .generated
                .get(url)
                .ok_or_else(|| TagError::new("Esa imagen generada no existe en este tag."))?;
            return Ok(Arc::new(Download::new(data.clone(), url, 200, "image/png")));
        }
        let key = (url.to_owned(), limit);
        if let Some(hit) = self.cache.lock().get(&key).cloned() {
            return Ok(hit);
        }
        let remaining = TOTAL.saturating_sub(engine.network_bytes);
        let limit = limit.min(remaining);
        let response = self.app.media_cache.get_or_download(url, limit, || async {
            count(engine)?;
            if remaining == 0 {
                return Err(TagError::new("Las descargas del tag superan 50 MiB en total."));
            }
            let cdn = discord_media_key(url).is_some();
            let target = if cdn && signature_expiry(url) <= chrono::Utc::now().timestamp() as f64 {
                self.refresh_url(url, None).await
            } else {
                url.to_owned()
            };
            let opts = FetchOptions { limit, ..Default::default() };
            match self.fetch(&target, opts.clone()).await {
                Err(e) if cdn && matches!(e.status, Some(403 | 404)) => {
                    let fresh = self.refresh_url(url, Some(&target)).await;
                    if fresh == target {
                        return Err(TagError::new(
                            "El archivo de Discord ya no está accesible o su URL caducó. Sustituye la URL por una vigente."
                        ));
                    }
                    self.fetch(&fresh, opts).await
                }
                other => other,
            }
        }).await?;
        engine.network_bytes += response.data.len();
        self.cache.lock().insert(key, response.clone());
        Ok(response)
    }
    pub(super) async fn http_external(
        &self,
        name: &str,
        parts: &[&str],
        engine: &mut Engine<'_>,
    ) -> Result<String> {
        match name {
            "attach" | "attachspoiler" => {
                if engine.result.files.len() + engine.result.file_links.len() >= 10 {
                    return Err(TagError::new("Máximo 10 archivos por mensaje."));
                }
                let limit = &engine.context["max_file_size"];
                let limit = limit
                    .as_u64()
                    .or_else(|| limit.as_str()?.parse().ok())
                    .unwrap_or(10 * 1024 * 1024) as usize;
                let url = parts.first().copied().unwrap_or_default().trim();
                let custom = parts.get(1).copied().filter(|s| !s.is_empty());
                let spoiler = name == "attachspoiler";
                let response = match self.download(url, engine, limit).await {
                    Err(e) if e.kind == Kind::DownloadTooLarge => {
                        let url = e.url.unwrap_or_else(|| url.into());
                        let spoiler = spoiler
                            || custom
                                .map(str::to_owned)
                                .unwrap_or_else(|| filename(&url))
                                .starts_with("SPOILER_");
                        engine.result.file_links.push((url, spoiler));
                        return Ok(String::new());
                    }
                    other => other?,
                };
                let mut file = custom
                    .map(str::to_owned)
                    .or_else(|| {
                        disposition(response.headers.get("content-disposition")?.to_str().ok()?)
                    })
                    .unwrap_or_else(|| filename(&response.url));
                if !file.contains('.') {
                    if file.is_empty() {
                        file.push_str("attachment")
                    }
                    file.push('.');
                    file.push_str(extension(&response.content_type));
                }
                engine.add_file(
                    response.data.to_vec(),
                    &file,
                    spoiler,
                    parts.get(2).map(|s| s.to_string()),
                )?;
                Ok(String::new())
            }
            "text" | "textfromhtml" => {
                let r = self
                    .download(&parts.join("|"), engine, MAX_CONTENT * 4)
                    .await?;
                Ok(if name == "textfromhtml" {
                    HTMLText::text(&r.text())
                } else {
                    r.text().into_owned()
                })
            }
            "request" => {
                let (url, opts) = options(&parts.join("|"))?;
                count(engine)?;
                let r = self.fetch(&url, opts).await?;
                let mime = &r.content_type;
                let binary =
                    !(mime.starts_with("text/") || mime.contains("json") || mime.contains("xml"));
                let data = if binary {
                    Value::String(STANDARD.encode(&r.data))
                } else {
                    let text = r.text();
                    serde_json::from_str(&text).unwrap_or_else(|_| Value::String(text.into_owned()))
                };
                let mut headers = serde_json::Map::new();
                for (key, value) in &r.headers {
                    headers.insert(
                        key.to_string(),
                        Value::String(String::from_utf8_lossy(value.as_bytes()).into_owned()),
                    );
                }
                Ok(json!({"status":r.status,"headers":headers,"data":data,"data_is_bytes":binary,"url":r.url,"cookies":r.cookies}).to_string())
            }
            _ => {
                let (lang, text) = match parts.split_last() {
                    Some((lang, rest)) if !rest.is_empty() => (language(lang), rest.join("|")),
                    _ => ("en", parts.join("|")),
                };
                count(engine)?;
                let opts = FetchOptions {
                    limit: MAX_CONTENT * 4,
                    query: [
                        ("client", "gtx"),
                        ("sl", "auto"),
                        ("tl", lang),
                        ("dt", "t"),
                        ("q", &text),
                    ]
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .into(),
                    ..Default::default()
                };
                let r = self
                    .fetch("https://translate.googleapis.com/translate_a/single", opts)
                    .await?;
                let failure =
                    || TagError::new("El servicio de traducción no devolvió un resultado válido.");
                let value: Value = serde_json::from_str(&r.text()).map_err(|_| failure())?;
                let mut result = String::new();
                for row in value[0].as_array().ok_or_else(failure)? {
                    let word = row.get(0).ok_or_else(failure)?;
                    if !word.is_null() {
                        result.push_str(word.as_str().ok_or_else(failure)?)
                    }
                }
                Ok(result)
            }
        }
    }
}
