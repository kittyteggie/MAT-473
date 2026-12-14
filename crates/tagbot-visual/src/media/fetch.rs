//! mediacmds.py: descargas directas, reintentos del CDN y páginas con yt-dlp.
use super::{
    Media,
    sources::{direct_media, extension},
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tagbot_app::{TagServices, app, services::TagHttp};
use tagbot_core::{Result, TagError, errors::Kind};
use tagbot_discord::Context;
use tagbot_media::{self as media, MAX_DURATION, MAX_INPUT_BYTES, human_size};
use tagbot_net::{Download, FetchOptions, discord_media_key};
use url::Url;

fn failed(e: impl std::fmt::Display) -> TagError {
    tracing::warn!("Descarga fallida: {e}");
    TagError::media("No pude descargar el archivo.")
}

impl Media {
    async fn get(&self, ctx: &Context, url: &str) -> Result<Download> {
        let opts = FetchOptions {
            limit: MAX_INPUT_BYTES as usize,
            ..Default::default()
        };
        if let Some(fake) = ctx.bot.try_state::<Arc<dyn TagHttp>>() {
            fake.fetch(url, opts).await
        } else {
            self.http.fetch(url, opts).await
        }
    }

    async fn fetch_direct(&self, ctx: &Context, url: &str) -> Result<Download> {
        let error = match self.get(ctx, url).await {
            Ok(d) => return Ok(d),
            Err(e) => e,
        };
        if error.kind == Kind::DownloadTooLarge
            || discord_media_key(url).is_none()
            || !matches!(
                error.status,
                None | Some(403 | 404 | 408 | 500 | 502 | 503 | 504)
            )
        {
            return Err(error);
        }
        // Un adjunto recién subido puede tardar en estar disponible en el CDN.
        tracing::info!("Reintentando adjunto de Discord ({:?})", error.status);
        let fresh;
        let url = if matches!(error.status, Some(403 | 404)) {
            fresh = TagServices::new(ctx)
                .map_err(failed)?
                .refresh_url(url, Some(url))
                .await;
            &fresh
        } else {
            url
        };
        tokio::time::sleep(Duration::from_millis(500)).await;
        match self.get(ctx, url).await {
            Err(e) if e.kind != Kind::DownloadTooLarge && e.status != Some(429) => {
                let Ok(mut proxy) = Url::parse(url) else {
                    return Err(e);
                };
                if proxy.host_str() != Some("cdn.discordapp.com") {
                    return Err(e);
                }
                proxy
                    .set_host(Some("media.discordapp.net"))
                    .map_err(|_| failed("URL inválida"))?;
                let _ = proxy.set_port(None);
                self.get(ctx, proxy.as_str()).await
            }
            result => result,
        }
    }

    pub(super) async fn fetch(
        &self,
        ctx: &Context,
        url: &str,
        work: &Path,
        download: Option<media::FetchOptions<'_>>,
    ) -> Result<PathBuf> {
        // También se valida antes de yt-dlp. El descargador desactiva el extractor
        // genérico; una página no admitida solo puede pasar al cliente de red seguro.
        let checked = if let Some(fake) = ctx.bot.try_state::<Arc<dyn TagHttp>>() {
            fake.check_url(url).await
        } else {
            self.http.check_url(url).await.map(str::to_owned)
        }
        .map_err(|_| TagError::media("Ese enlace no es válido."))?;
        if !direct_media(&checked) {
            let opts = download.unwrap_or(media::FetchOptions {
                audio: false,
                limit: MAX_INPUT_BYTES,
                max_duration: MAX_DURATION,
                max_size: "100M",
            });
            match self.downloader.fetch(&checked, work, opts).await {
                Err(e) if download.is_none() && e.message == "No sé descargar de esa página." => {
                    // Un enlace sin extensión puede apuntar al archivo directamente.
                }
                Ok(path) => {
                    let path = tokio::fs::canonicalize(path).await.map_err(failed)?;
                    let root = tokio::fs::canonicalize(work.join("dl"))
                        .await
                        .map_err(failed)?;
                    if !path.starts_with(root)
                        || !tokio::fs::metadata(&path).await.map_err(failed)?.is_file()
                    {
                        return Err(failed("Ruta de descarga inválida"));
                    }
                    return Ok(path);
                }
                Err(e) => return Err(e),
            }
        }
        // TagServices limita a 50 MiB la suma de un tag. Media tiene su propio
        // presupuesto de 100 MiB y comparte la caché, incluidos los trabajos en curso.
        let response = app(ctx)
            .map_err(failed)?
            .media_cache
            .get_or_download(&checked, MAX_INPUT_BYTES as usize, || {
                self.fetch_direct(ctx, &checked)
            })
            .await
            .map_err(|e| {
                if e.kind == Kind::DownloadTooLarge {
                    TagError::media(format!(
                        "El archivo pesa más de {}.",
                        human_size(MAX_INPUT_BYTES)
                    ))
                } else {
                    failed(format_args!(
                        "{} ({:?})",
                        Url::parse(&checked)
                            .ok()
                            .and_then(|u| u.host_str().map(str::to_owned))
                            .unwrap_or_default(),
                        e.status
                    ))
                }
            })?;
        if !matches!(
            response.content_type.split('/').next(),
            Some("image" | "video" | "audio")
        ) && !direct_media(&response.url)
        {
            return Err(TagError::media(
                "Ese enlace no es una imagen, un vídeo ni un audio.",
            ));
        }
        let path = work.join(format!("input.{}", extension(&response.url)));
        let dest = path.clone();
        // fs::write de Tokio copiaría hasta 100 MiB antes de ceder el control.
        tokio::task::spawn_blocking(move || std::fs::write(dest, &response.data))
            .await
            .map_err(failed)?
            .map_err(failed)?;
        Ok(path)
    }
}
