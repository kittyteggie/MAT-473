//! web/server.py: recursos incrustados y archivos públicos de /m/.
use super::*;
use axum::{
    body::{Body, to_bytes},
    extract::Request,
    http::{HeaderMap, HeaderValue, header::*},
    response::{IntoResponse, Response},
};
use server::{Query, header};
use std::io::Write;
use std::path::{Path, PathBuf};
use tower_http::services::ServeFile;
const IMMUTABLE: &str = "public, max-age=31536000, immutable";
const MAX: usize = 25 * 1024 * 1024;
const LARGE: &str = "Máximo 25 MB por archivo.";
const TYPES: [(&str, &str); 9] = [
    ("image/png", "png"),
    ("image/jpeg", "jpg"),
    ("image/gif", "gif"),
    ("image/webp", "webp"),
    ("video/mp4", "mp4"),
    ("video/quicktime", "mov"),
    ("video/webm", "webm"),
    ("audio/mpeg", "mp3"),
    ("audio/ogg", "ogg"),
];
static MEDIA: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^[A-Za-z0-9_-]{16}\.(png|jpg|gif|webp|mp4|mov|webm|mp3|ogg)$"));
struct Asset {
    data: &'static [u8],
    gzip: Option<&'static [u8]>,
    deflate: Option<&'static [u8]>,
    mime: &'static str,
    etag: &'static str,
}
include!(concat!(env!("OUT_DIR"), "/assets.rs"));
fn missing() -> Response {
    (StatusCode::NOT_FOUND, "404: Not Found").into_response()
}
fn valid(data: &[u8], ext: &str) -> bool {
    match ext {
        "png" => data.starts_with(b"\x89PNG"),
        "jpg" => data.starts_with(b"\xff\xd8\xff"),
        "gif" => data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a"),
        "webp" => data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP"),
        "mp4" | "mov" => data.get(4..8) == Some(b"ftyp"),
        "webm" => data.starts_with(b"\x1a\x45\xdf\xa3"),
        "ogg" => data.starts_with(b"OggS"),
        "mp3" => data.starts_with(b"ID3") || matches!(data, [0xff, 0xfb | 0xf3 | 0xf2, ..]),
        _ => false,
    }
}
pub(super) fn page(
    path: &[&str],
    q: &Query,
    h: &HeaderMap,
    coding: Option<&'static str>,
) -> Response {
    let (file, cache, compress) = match path {
        ["static", f] if !f.is_empty() && !f.contains('/') => (
            *f,
            Some(if q.get("v") == VERSION || f.ends_with(".woff2") {
                IMMUTABLE
            } else {
                "public, max-age=300"
            }),
            true,
        ),
        ["static", _] => return missing(),
        ["manifest.webmanifest"] => ("manifest.webmanifest", Some("no-cache"), false),
        ["favicon.ico"] => ("icon.svg", None, false),
        ["sw.js"] => ("/sw.js", Some("no-cache"), true),
        _ => ("/index.html", Some("no-cache"), true),
    };
    let Some(asset) = asset(file) else {
        return missing();
    };
    let cached = header(h, "if-none-match")
        .split(',')
        .any(|s| matches!(s.trim(), "*") || s.trim() == asset.etag);
    let coding = coding.filter(|_| compress && asset.gzip.is_some());
    let bytes = match coding {
        Some("gzip") => asset.gzip,
        Some("deflate") => asset.deflate,
        _ => None,
    };
    let mut r = if cached {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        Response::new(Body::from(bytes.unwrap_or(asset.data)))
    };
    let h = r.headers_mut();
    h.insert(CONTENT_TYPE, HeaderValue::from_static(asset.mime));
    h.insert(ETAG, HeaderValue::from_static(asset.etag));
    if let Some(cache) = cache {
        h.insert(CACHE_CONTROL, HeaderValue::from_static(cache));
    }
    if compress && asset.gzip.is_some() {
        h.insert(VARY, HeaderValue::from_static("Accept-Encoding"));
    }
    if let Some(coding) = coding {
        h.insert(CONTENT_ENCODING, HeaderValue::from_static(coding));
    }
    r
}
impl Site {
    fn media_dir(&self) -> Option<PathBuf> {
        let db = &self.app.config.database_path;
        (db != ":memory:").then(|| {
            Path::new(db)
                .parent()
                .unwrap_or(Path::new("."))
                .join("web-media")
        })
    }
    pub(super) async fn media(&self, name: &str, request: Request) -> Response {
        let Some(dir) = self.media_dir().filter(|_| MEDIA.is_match(name)) else {
            return missing();
        };
        let Some((kind, _)) = TYPES.iter().find(|(_, ext)| name.ends_with(ext)) else {
            return missing();
        };
        // El directorio de datos pertenece al bot. Tampoco seguir un enlace
        // instalado por error en lugar del directorio web-media.
        if !tokio::fs::symlink_metadata(&dir)
            .await
            .is_ok_and(|m| m.is_dir())
        {
            return missing();
        }
        let path = dir.join(name);
        if !tokio::fs::symlink_metadata(&path)
            .await
            .is_ok_and(|m| m.is_file())
        {
            return missing();
        }
        let Ok(response) = ServeFile::new(path).try_call(request).await else {
            return missing();
        };
        let mut response = response.map(Body::new);
        let h = response.headers_mut();
        h.insert(CONTENT_TYPE, HeaderValue::from_static(kind));
        h.insert(CACHE_CONTROL, HeaderValue::from_static(IMMUTABLE));
        h.insert(
            CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; sandbox"),
        );
        response
    }
    pub(super) async fn upload(self: &Shared, uid: u64, kind: &str, body: Body) -> Result<Value> {
        self.unlocked(uid)?;
        let dir = self
            .media_dir()
            .ok_or_else(|| fail(503, "Las subidas no están disponibles."))?;
        let Some((_, ext)) = TYPES.iter().find(|(mime, _)| *mime == kind) else {
            return Err(fail(
                415,
                "Solo imágenes (PNG, JPG, GIF, WebP), vídeos (MP4, MOV, WebM) o audio.",
            ));
        };
        self.scan(move |s| s.check_upload_quota(uid)).await?;
        let data = to_bytes(body, MAX).await.map_err(|_| fail(413, LARGE))?;
        self.unlocked(uid)?;
        if data.is_empty() {
            return Err(fail(413, LARGE));
        }
        if !valid(&data, ext) {
            return Err(fail(415, "El archivo no es del tipo que dice ser."));
        }
        let name = format!("{}.{ext}", token::<12>()?);
        let media_type = kind.split('/').next().unwrap_or_default().to_owned();
        self.scan(move |s| {
            std::fs::create_dir_all(&dir).map_err(internal)?;
            if !std::fs::symlink_metadata(&dir).map_err(internal)?.is_dir() {
                return Err(fail(503, "Las subidas no están disponibles."));
            }
            // Un archivo parcial nunca tiene un nombre público. Publicarlo solo al final.
            let mut tmp = tempfile::NamedTempFile::new_in(&dir).map_err(internal)?;
            tmp.write_all(&data).map_err(internal)?;
            let path = dir.join(&name);
            s.publish(uid, || {
                s.check_upload_quota(uid)?;
                tmp.persist_noclobber(&path).map_err(internal)?;
                if let Err(error) = s.db.add_upload(&name, s.gid, uid, data.len() as i64) {
                    let _ = std::fs::remove_file(&path);
                    return Err(error.into());
                }
                Ok(json!({"url":s.link(&format!("/m/{name}")),"type":media_type}))
            })
        })
        .await
    }
    fn check_upload_quota(&self, uid: u64) -> Result<()> {
        let (n, used) = self.db.upload_usage(self.gid, uid)?;
        if n >= 40 || used >= 300 * 1024 * 1024 {
            return Err(fail(429, "Llegaste al máximo de subidas por hoy."));
        }
        Ok(())
    }
}
