//! services.py — cliente HTTP compartido y descargas con límite.
use crate::{PublicResolver, py, resolver::NETWORK_ERROR};
use async_compression::tokio::bufread::{BrotliDecoder, DeflateDecoder, GzipDecoder, ZlibDecoder};
use bytes::Bytes;
use encoding_rs::Encoding;
use futures::TryStreamExt;
use reqwest::{
    Client, Method, Response,
    header::{self, HeaderMap, HeaderValue},
};
use serde_json::Value;
use std::{borrow::Cow, collections::HashMap, io, time::Duration};
use tagbot_core::{Result, TagError};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt};
use tokio_util::io::StreamReader;
use url::{Host, Url};

#[cfg(test)]
mod tests;

const INVALID_URL: &str = "Se necesita una URL HTTP o HTTPS válida.";
const RESERVED: &str = "La solicitud contiene cabeceras HTTP reservadas.";

#[derive(Debug, Clone)]
pub struct Download {
    pub data: Bytes,
    pub url: String,
    pub status: u16,
    pub headers: HeaderMap,
    pub content_type: String,
    pub charset: String,
    pub cookies: HashMap<String, String>,
}

impl Download {
    pub fn new(
        data: impl Into<Bytes>,
        url: impl Into<String>,
        status: u16,
        content_type: impl Into<String>,
    ) -> Self {
        Self {
            data: data.into(),
            url: url.into(),
            status,
            headers: HeaderMap::new(),
            content_type: content_type.into(),
            charset: "utf-8".into(),
            cookies: HashMap::new(),
        }
    }

    pub fn text(&self) -> Cow<'_, str> {
        let data = self.data.as_ref();
        if self.charset.eq_ignore_ascii_case("utf-8") {
            return String::from_utf8_lossy(data);
        }
        let label = self.charset.trim().to_ascii_lowercase().replace('_', "-");
        match label.as_str() {
            "latin1" | "latin-1" | "iso-8859-1" | "iso8859-1" | "l1" => data
                .iter()
                .copied()
                .map(char::from)
                .collect::<String>()
                .into(),
            "ascii" | "us-ascii" => data
                .iter()
                .map(|&b| if b.is_ascii() { b as char } else { '\u{fffd}' })
                .collect::<String>()
                .into(),
            "utf-8-sig" => {
                String::from_utf8_lossy(data.strip_prefix(&[239, 187, 191]).unwrap_or(data))
            }
            "cp1252" | "windows-1252" | "1252" => {
                let (decoded, _) = encoding_rs::WINDOWS_1252.decode_without_bom_handling(data);
                // En CPython los cinco bytes sin asignar se sustituyen por U+FFFD.
                decoded
                    .replace(['\u{81}', '\u{8d}', '\u{8f}', '\u{90}', '\u{9d}'], "�")
                    .into()
            }
            "utf-32" | "utf32" | "utf-32-le" | "utf-32le" | "utf-32-be" | "utf-32be" => {
                let (be, bytes) = match label.as_str() {
                    "utf-32-be" | "utf-32be" => (true, data),
                    "utf-32-le" | "utf-32le" => (false, data),
                    _ => match data {
                        [0, 0, 254, 255, tail @ ..] => (true, tail),
                        [255, 254, 0, 0, tail @ ..] => (false, tail),
                        _ => (false, data),
                    },
                };
                bytes
                    .chunks(4)
                    .map(|chunk| {
                        let Ok(unit) = chunk.try_into() else {
                            return char::REPLACEMENT_CHARACTER;
                        };
                        char::from_u32(if be {
                            u32::from_be_bytes(unit)
                        } else {
                            u32::from_le_bytes(unit)
                        })
                        .unwrap_or(char::REPLACEMENT_CHARACTER)
                    })
                    .collect::<String>()
                    .into()
            }
            "utf-16-le" | "utf-16le" => encoding_rs::UTF_16LE.decode_without_bom_handling(data).0,
            "utf-16-be" | "utf-16be" => encoding_rs::UTF_16BE.decode_without_bom_handling(data).0,
            "utf-16" | "utf16" => {
                let (decoder, skip) = Encoding::for_bom(data)
                    .filter(|(_, len)| *len == 2)
                    .unwrap_or((encoding_rs::UTF_16LE, 0));
                decoder.decode_without_bom_handling(&data[skip..]).0
            }
            _ => {
                Encoding::for_label_no_replacement(label.as_bytes())
                    .unwrap_or(encoding_rs::UTF_8)
                    .decode_without_bom_handling(data)
                    .0
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct FetchOptions {
    pub limit: usize,
    pub method: Method,
    pub headers: HeaderMap,
    pub query: Vec<(String, String)>,
    pub data_json: Option<Value>,
    pub raise_for_status: bool,
    pub truncate: bool,
}

impl Default for FetchOptions {
    fn default() -> Self {
        Self {
            limit: 10 * 1024 * 1024,
            method: Method::GET,
            headers: HeaderMap::new(),
            query: Vec::new(),
            data_json: None,
            raise_for_status: true,
            truncate: false,
        }
    }
}

#[derive(Clone)]
pub struct HTTPClient {
    client: Client,
    resolver: PublicResolver,
    timeout: Duration,
}

fn network_error<E>(_: E) -> TagError {
    TagError::new(NETWORK_ERROR)
}

fn authority(s: &str) -> Option<&str> {
    py::authority(s)?.split(['/', '?', '#']).next()
}

fn parse_url(s: &str) -> Result<Url> {
    // Url elimina el usuario vacío y normaliza direcciones IPv4 octales y hexadecimales.
    // Se comprueban tanto la autoridad original como el destino interpretado por reqwest.
    let cleaned = py::clean_url(s);
    let raw = authority(&cleaned).unwrap_or_default();
    if raw.is_empty() || raw.contains(['@', '\\']) {
        return Err(TagError::new(INVALID_URL));
    }
    let url = Url::parse(&cleaned).map_err(|_| TagError::new(INVALID_URL))?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(TagError::new(INVALID_URL));
    }
    Ok(url)
}

impl HTTPClient {
    pub fn new() -> reqwest::Result<Self> {
        Self::with_timeout(Duration::from_secs(15))
    }

    pub fn with_timeout(timeout: Duration) -> reqwest::Result<Self> {
        Self::build(timeout, PublicResolver::default())
    }

    fn build(timeout: Duration, resolver: PublicResolver) -> reqwest::Result<Self> {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::ACCEPT_ENCODING,
            HeaderValue::from_static("gzip, deflate, br"),
        );
        let client = Client::builder()
            .user_agent("Discord-TagBot/1.1")
            .default_headers(headers)
            .pool_idle_timeout(Duration::from_secs(90))
            .redirect(reqwest::redirect::Policy::none())
            // Un proxy podría volver a resolver el nombre y conectarse a una IP sin validar.
            .no_proxy()
            .dns_resolver(resolver.clone())
            // Conservar las cabeceras originales y limitar también el tamaño descomprimido.
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .no_zstd()
            .timeout(timeout)
            .build()?;
        Ok(Self {
            client,
            resolver,
            timeout,
        })
    }

    async fn validate(&self, url: &Url) -> Result<()> {
        match url.host() {
            Some(Host::Ipv4(ip)) => self.resolver.validate(ip.into()),
            Some(Host::Ipv6(ip)) => self.resolver.validate(ip.into()),
            Some(Host::Domain(host)) => {
                tokio::time::timeout(self.timeout, self.resolver.records(host))
                    .await
                    .map_err(network_error)??;
                Ok(())
            }
            None => Err(TagError::new(INVALID_URL)),
        }
    }

    pub async fn check_url<'a>(&self, value: &'a str) -> Result<&'a str> {
        let value = value.trim_matches(py::whitespace).trim_matches(['<', '>']);
        self.validate(&parse_url(value)?).await?;
        Ok(value)
    }

    pub async fn fetch(&self, value: &str, mut opts: FetchOptions) -> Result<Download> {
        if [
            header::HOST,
            header::CONTENT_LENGTH,
            header::TRANSFER_ENCODING,
            header::PROXY_AUTHORIZATION,
            header::CONNECTION,
        ]
        .iter()
        .any(|h| opts.headers.contains_key(h))
        {
            return Err(TagError::new(RESERVED));
        }
        let value = value.trim_matches(py::whitespace).trim_matches(['<', '>']);
        let mut url = parse_url(value)?;
        if !opts.query.is_empty() {
            url.query_pairs_mut().extend_pairs(&opts.query);
        }
        // Los códigos 307 y 308 reutilizan el cuerpo sin volver a serializarlo.
        let mut payload = opts
            .data_json
            .as_ref()
            .filter(|json| !json.is_null())
            .map(py::dumps)
            .transpose()
            .map_err(network_error)?;
        for _ in 0..6 {
            self.validate(&url).await?;
            let mut request = self
                .client
                .request(opts.method.clone(), url.clone())
                .headers(opts.headers.clone());
            if let Some(data) = &payload {
                request = request.body(data.clone());
                if !opts.headers.contains_key(header::CONTENT_TYPE) {
                    request = request.header(header::CONTENT_TYPE, "application/json");
                }
            } else if matches!(
                opts.method,
                Method::POST | Method::PUT | Method::PATCH | Method::DELETE
            ) {
                request = request.header(header::CONTENT_LENGTH, 0);
                if opts.method != Method::DELETE && !opts.headers.contains_key(header::CONTENT_TYPE)
                {
                    request = request.header(header::CONTENT_TYPE, "application/octet-stream");
                }
            }
            let response = request.send().await.map_err(network_error)?;
            let status = response.status().as_u16();
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                let location = response
                    .headers()
                    .get(header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| TagError::new("La redirección HTTP no tiene destino."))?;
                let raw = py::clean_url(location);
                if authority(&raw).is_some_and(|host| host.contains(['@', '\\']))
                    || raw.contains('\\')
                {
                    return Err(TagError::new(INVALID_URL));
                }
                let target = response
                    .url()
                    .join(&raw)
                    .map_err(|_| TagError::new(INVALID_URL))?;
                if !matches!(target.scheme(), "http" | "https")
                    || !target.username().is_empty()
                    || target.password().is_some()
                {
                    return Err(TagError::new(INVALID_URL));
                }
                // El origen incluye también el esquema, incluso con puerto explícito.
                if !same_origin(&url, &target) {
                    opts.headers.remove(header::AUTHORIZATION);
                    opts.headers.remove(header::COOKIE);
                }
                if status == 303 || (matches!(status, 301 | 302) && opts.method == Method::POST) {
                    opts.method = Method::GET;
                    payload = None;
                }
                url = target;
                continue;
            }
            if status >= 400 && opts.raise_for_status {
                let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
                return Err(TagError {
                    status: Some(status),
                    ..TagError::new(format!("La descarga devolvió HTTP {status} ({host})."))
                });
            }
            return download(response, opts.limit, opts.truncate).await;
        }
        Err(TagError::new("La URL supera cinco redirecciones."))
    }
}

fn same_origin(from: &Url, to: &Url) -> bool {
    from.scheme() == to.scheme()
        && from.host_str() == to.host_str()
        && from.port_or_known_default() == to.port_or_known_default()
}

async fn download(mut response: Response, limit: usize, truncate: bool) -> Result<Download> {
    let url = response.url().to_string();
    let status = response.status().as_u16();
    let headers = std::mem::take(response.headers_mut());
    let length = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok());
    if !truncate && length.is_some_and(|n| n > limit as u64) {
        return Err(TagError::download_too_large(url));
    }
    let (content_type, charset) = content_type(&headers);
    let cookies = headers
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| cookie(v.to_str().ok()?))
        .take(50)
        .collect();
    let encoding = headers
        .get(header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut body = StreamReader::new(response.bytes_stream().map_err(io::Error::other));
    // Con truncate basta el prefijo. Sin él se necesita un byte de prueba para detectar el exceso.
    let max = limit.saturating_add(usize::from(!truncate));
    let data = if max == 0 {
        Vec::new()
    } else {
        match encoding.as_str() {
            "gzip" | "deflate" | "br" => {
                let first = body
                    .fill_buf()
                    .await
                    .map_err(network_error)?
                    .first()
                    .copied();
                match (encoding.as_str(), first) {
                    (_, None) => Ok(Vec::new()),
                    ("gzip", _) => read_limited(GzipDecoder::new(body), max).await,
                    ("br", _) => read_limited(BrotliDecoder::new(body), max).await,
                    (_, Some(byte)) if byte & 15 == 8 => {
                        read_limited(ZlibDecoder::new(body), max).await
                    }
                    _ => read_limited(DeflateDecoder::new(body), max).await,
                }
            }
            _ => read_limited(body, max).await,
        }
        .map_err(network_error)?
    };
    if data.len() > limit {
        return Err(TagError::download_too_large(url));
    }
    Ok(Download {
        // No retener en la caché la capacidad sobrante del búfer de lectura.
        data: data.into_boxed_slice().into(),
        url,
        status,
        headers,
        content_type,
        charset,
        cookies,
    })
}

async fn read_limited<R: AsyncRead + Unpin>(mut body: R, max: usize) -> io::Result<Vec<u8>> {
    let mut data = Vec::with_capacity(max.min(8192));
    while data.len() < max {
        let size = (max - data.len()).min(64 * 1024);
        if (&mut body).take(size as u64).read_buf(&mut data).await? == 0 {
            break;
        }
        tokio::task::consume_budget().await;
    }
    Ok(data)
}

fn content_type(headers: &HeaderMap) -> (String, String) {
    let raw = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    // Un parámetro entre comillas puede contener punto y coma.
    let (mut quoted, mut escaped) = (false, false);
    let mut fields = raw.split(|c| {
        if escaped {
            escaped = false;
        } else if quoted && c == '\\' {
            escaped = true;
        } else if c == '"' {
            quoted = !quoted;
        } else if !quoted && c == ';' {
            return true;
        }
        false
    });
    let kind = fields.next().unwrap_or_default().trim();
    let content_type = if kind.matches('/').count() == 1 {
        kind.to_ascii_lowercase()
    } else {
        "application/octet-stream".into()
    };
    let charset = fields
        .filter_map(|s| s.split_once('='))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("charset"))
        .map(|(_, s)| s.trim().trim_matches('"'))
        .filter(|s| !s.is_empty())
        .unwrap_or("utf-8");
    (content_type, charset.to_owned())
}

fn cookie(s: &str) -> Option<(String, String)> {
    let (name, value) = s.split_once('=')?;
    let name = name.trim();
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_graphic() && !b"\",;\\".contains(&b))
    {
        return None;
    }
    let value = value.trim_start();
    let value = if let Some(quoted) = value.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = quoted.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => out.push(chars.next()?),
                _ => out.push(c),
            }
        }
        out
    } else {
        value.split(';').next()?.trim().to_owned()
    };
    if name.len() + value.len() > 4096 || value.contains(char::is_control) {
        return None;
    }
    Some((name.to_owned(), value))
}
