//! services.py — firmas, claves de adjuntos y renovación por lotes.
use crate::{MediaCache, py};
use hashlink::LinkedHashMap;
use serde_json::{Value, json};
use std::{borrow::Cow, fmt::Display, time::Duration};
use url::form_urlencoded;

pub const DISCORD_CDN: [&str; 2] = ["cdn.discordapp.com", "media.discordapp.net"];
pub const REFRESH_BATCH: usize = 50;
pub const REFRESH_PAUSE: Duration = Duration::from_secs(1);

pub fn discord_media_key(url: &str) -> Option<Cow<'_, str>> {
    // La URL firmada típica ya contiene la clave como subcadena. No se reserva memoria.
    match py::clean_url(url) {
        Cow::Borrowed(s) => media_key(s),
        Cow::Owned(s) => Some(Cow::Owned(media_key(&s)?.into_owned())),
    }
}

fn media_key(url: &str) -> Option<Cow<'_, str>> {
    let rest = py::authority(url)?.split('#').next()?;
    let (file, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (authority, path) = file.split_once('/')?;
    if !path.starts_with("attachments/") {
        return None;
    }
    let hostname = authority.rsplit('@').next()?.split(':').next()?;
    let host = DISCORD_CDN
        .into_iter()
        .find(|h| h.eq_ignore_ascii_case(hostname))?;
    let mut extra = Vec::new();
    for field in query.split('&') {
        let Some((name, value)) = field.split_once('=') else {
            continue;
        };
        if value.is_empty() || matches!(name, "ex" | "is" | "hm") {
            continue;
        }
        if let Some((key, value)) = form_urlencoded::parse(field.as_bytes()).next()
            && !matches!(key.as_ref(), "ex" | "is" | "hm")
        {
            extra.push((key, value));
        }
    }
    if extra.is_empty() && authority == host && rest.len() > file.len() {
        return Some(Cow::Borrowed(&rest[..=file.len()]));
    }
    let mut key = String::with_capacity(file.len() + 1);
    key.push_str(host);
    key.push('/');
    key.push_str(path);
    key.push('?');
    extra.sort_unstable();
    for (i, (name, value)) in extra.into_iter().enumerate() {
        if i != 0 {
            key.push('&');
        }
        py::quote_plus(&mut key, &name);
        key.push('=');
        py::quote_plus(&mut key, &value);
    }
    Some(Cow::Owned(key))
}

pub fn signature_expiry(url: &str) -> f64 {
    let url = py::clean_url(url);
    let Some((base, query)) = url.split('#').next().and_then(|s| s.split_once('?')) else {
        return 0.0;
    };
    if let Some(netloc) = py::authority(base).and_then(|s| s.split('/').next())
        && netloc.contains(['[', ']'])
        && url::Url::parse(&format!("https://{netloc}")).is_err()
    {
        return 0.0;
    }
    form_urlencoded::parse(query.as_bytes())
        .find(|(name, value)| name == "ex" && !value.is_empty())
        .and_then(|(_, value)| py::hex_float(&value))
        .unwrap_or(0.0)
}

/// El adaptador REST del bot aporta autenticación y límites de Discord.
pub trait RefreshClient: Sync {
    type Error: Display + Send;
    fn post(
        &self,
        path: &'static str,
        body: Value,
    ) -> impl Future<Output = Result<Value, Self::Error>> + Send;
}

pub async fn request_refresh<C: RefreshClient>(
    client: &C,
    urls: &[String],
) -> Result<LinkedHashMap<String, String>, C::Error> {
    let response = client
        .post(
            "/attachments/refresh-urls",
            json!({"attachment_urls": urls}),
        )
        .await?;
    let mut refreshed = LinkedHashMap::new();
    if let Some(items) = response["refreshed_urls"].as_array() {
        for item in items {
            if let (Some(original), Some(fresh)) =
                (item["original"].as_str(), item["refreshed"].as_str())
                && !original.is_empty()
                && !fresh.is_empty()
            {
                refreshed.replace(original.to_owned(), fresh.to_owned());
            }
        }
    }
    Ok(refreshed)
}

pub async fn refresh_urls<C: RefreshClient>(
    client: &C,
    cache: &MediaCache,
    urls: &[String],
    pause: Duration,
) -> usize {
    let mut renewed = 0;
    for (i, batch) in urls.chunks(REFRESH_BATCH).enumerate() {
        if i != 0 {
            tokio::time::sleep(pause).await;
        }
        match request_refresh(client, batch).await {
            Ok(refreshed) => {
                for (original, fresh) in refreshed {
                    if let Some(key) = discord_media_key(&original) {
                        cache.remember_url(&key, &fresh);
                        renewed += 1;
                    }
                }
            }
            Err(error) => tracing::warn!("Discord no renovó un lote de URLs: {error}"),
        }
    }
    renewed
}
