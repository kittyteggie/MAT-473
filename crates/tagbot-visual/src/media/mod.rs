//! Port de tagbot/mediacmds.py. Los efectos comparten espera y dos plazas de trabajo.
mod fetch;
mod sources;
#[cfg(test)]
mod tests;

use crate::input::text;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tagbot_app::{App, EarlyTyping};
use tagbot_core::TagError;
use tagbot_discord::{
    Buckets, Builder, Command, Context, Error, File, Out, Result,
    messages::{code, upload_limit},
};
use tagbot_media::{self as media, Effect, Plan, human_size};
use tagbot_net::HTTPClient;
use tokio::{sync::Semaphore, task::spawn_blocking};

const LIMIT_MARGIN: u64 = 256 * 1024;
const JOBS: usize = 2;
const COOLDOWN: f64 = 4.;
struct Media {
    http: HTTPClient,
    downloader: media::Downloader,
    slots: Semaphore,
    cooldowns: Buckets,
}

fn ytdlp_cache(database: &str) -> Option<PathBuf> {
    if database.is_empty() || database == ":memory:" || database.starts_with("file:") {
        return None;
    }
    let db = std::path::absolute(database).ok()?;
    Some(db.parent()?.join("yt-dlp-cache"))
}

pub fn install(b: &mut Builder, state: &App) -> Result {
    install_with(
        b,
        media::Downloader::new(ytdlp_cache(&state.config.database_path)),
    )
}
fn install_with(b: &mut Builder, downloader: media::Downloader) -> Result {
    let media = Media {
        http: HTTPClient::with_timeout(Duration::from_secs(90)).map_err(Error::internal)?,
        downloader,
        slots: Semaphore::new(JOBS),
        cooldowns: Buckets::default(),
    };
    b.state(media);
    for name in media::EFFECTS
        .iter()
        .map(|effect| effect.name)
        .chain(["download", "convert"])
    {
        // Cada comando conserva la firma de texto libre y sus propios alias en el catálogo.
        b.command(Command::port(name, move |ctx| async move {
            let media = ctx.bot.state::<Media>()?;
            let stop = ctx.bot.cancellation();
            tokio::select! {
                biased;
                _ = stop.cancelled() => Ok(()),
                r = media.job(&ctx,name) => r,
            }
        })?);
    }
    Ok(())
}

fn safe_name(input: &str) -> String {
    let name: String = input
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-' | ' '))
        .collect();
    let name = name.trim();
    if name.is_empty() {
        "video".into()
    } else {
        name.chars()
            .take(70)
            .map(|c| if c == ' ' { '_' } else { c })
            .collect()
    }
}

fn kinds_text(effect: &Effect) -> String {
    let mut names: Vec<_> = [
        ("image", "imágenes"),
        ("gif", "GIF"),
        ("video", "vídeos"),
        ("audio", "audios"),
    ]
    .into_iter()
    .filter_map(|(kind, label)| effect.kinds.contains(&kind).then_some(label))
    .collect();
    let last = names.pop().unwrap_or_default();
    if names.is_empty() {
        format!("solo funciona con {last}")
    } else {
        format!("solo funciona con {} y {last}", names.join(", "))
    }
}

fn limit(ctx: &Context) -> u64 {
    let bytes = ctx
        .guild_id()
        .and_then(|g| ctx.bot.cache().guild(g))
        .map_or(10 << 20, |g| upload_limit(&g.info()));
    (bytes as u64).saturating_sub(LIMIT_MARGIN).max(1 << 20)
}

fn drawing_text(name: &str, arg: &str, mode: &str) -> String {
    if name == "meme" {
        let (top, bottom) = media::split_two(arg);
        format!(
            "{}|{}",
            tagbot_uwu::seal_short(top, mode),
            tagbot_uwu::seal_short(bottom, mode)
        )
    } else {
        tagbot_uwu::seal_short(arg, mode)
    }
}

// meme_overlay convierte a mayúsculas y deshace el sello de mock. Usar
// las líneas de caption, que sí conservan la caja, sobre una capa transparente.
async fn mock_meme(info: &media::Info, arg: String, folder: &Path) -> tagbot_core::Result<Plan> {
    use media::text::{caption_line, clean_text, meme_overlay, text_block};
    if media::split_two(&arg) == ("", "") {
        return Err(TagError::media("Escribe el texto: «arriba | abajo»."));
    }
    let (w, h) = media::overlay_size(info);
    let path = folder.join("overlay-meme.png");
    let fail = || TagError::media("No pude procesar el archivo.");
    let path = spawn_blocking(move || {
        let mut layer = meme_overlay(w, h, "", "")?;
        let (top, bottom) = media::split_two(&arg);
        let margin = i64::from((h / 40).max(4));
        for (input, above) in [(top, true), (bottom, false)] {
            let text = clean_text(input);
            if text.is_empty() {
                continue;
            }
            let mut size = (w / 7).min(h / 5).max(14);
            let (lines, step) = loop {
                let (lines, step) = text_block(&text, "caption", size, f64::from(w) * 0.94)?;
                if lines.len() as f64 * f64::from(step) <= f64::from(h) * 0.4 || size <= 12 {
                    break (lines, step);
                }
                size = (f64::from(size) * 0.85) as u32;
            };
            let mut y = if above {
                margin
            } else {
                i64::from(h) - margin - i64::from(step) * lines.len() as i64
            };
            for row in lines {
                if y < i64::from(h) && y + i64::from(step) > 0 {
                    let line = caption_line(w, step + 4, &row, size)?;
                    image::imageops::overlay(&mut layer, &line, 0, y - 2);
                }
                y += i64::from(step);
            }
        }
        layer.save(&path).map_err(|_| fail())?;
        Ok::<_, TagError>(path)
    })
    .await
    .map_err(|_| fail())??;
    Ok(Plan {
        inputs: vec![path],
        graph: format!("{{i}}scale={w}:{h}[base];[base][1:v]overlay=0:0:shortest=1{{o}}"),
        ..Default::default()
    })
}

enum Job {
    Download(bool),
    Convert(&'static str),
    Effect(&'static Effect, String, bool),
}

fn check_size(size: u64, limit: u64) -> Result {
    if size > limit + LIMIT_MARGIN {
        return Err(TagError::media(format!(
            "El resultado pesa {} y el límite de este servidor es {}.",
            human_size(size),
            human_size(limit + LIMIT_MARGIN)
        ))
        .into());
    }
    Ok(())
}

async fn read_file(path: PathBuf, filename: String, limit: u64) -> Result<File> {
    spawn_blocking(move || {
        check_size(
            std::fs::metadata(&path).map_err(Error::internal)?.len(),
            limit,
        )?;
        Ok(File::new(
            filename,
            std::fs::read(path).map_err(Error::internal)?,
        ))
    })
    .await
    .map_err(Error::internal)?
}

impl Media {
    async fn job(&self, ctx: &Context, name: &str) -> Result {
        let started = Instant::now();
        let draws = matches!(name, "caption" | "meme");
        let mode = || tagbot_app::app(ctx).map(|a| crate::drawing_mode(a, ctx));
        let mut sealed = if draws { mode()? } else { None };
        let input = text(&ctx.args["text"]);
        let conversion = (name == "convert")
            .then(|| sources::convert(ctx, input))
            .transpose()?;
        let mut typing = EarlyTyping::start(ctx).await?;
        let result = async {
            // Dar paso al primer aviso sin esperar a la red, incluso en una búsqueda de historial.
            tokio::task::yield_now().await;
            let (url, job) = if name == "download" {
                let (url, audio) = sources::download_url(ctx, input).await?;
                (url, Job::Download(audio))
            } else if let Some((fmt, rest)) = conversion {
                let (url, _) = sources::find_source(ctx, &rest, false).await?;
                (url, Job::Convert(fmt))
            } else {
                let effect = media::get_effect(name).ok_or(Error::Input)?;
                let (url, mut arg) = sources::find_source(ctx, input, draws).await?;
                if draws {
                    sealed = sealed.or(mode()?);
                    if let Some(mode) = sealed {
                        arg = drawing_text(name, &arg, mode);
                    }
                }
                (
                    url,
                    Job::Effect(effect, arg, name == "meme" && sealed == Some("mock")),
                )
            };
            media::require_async().await?;
            self.cooldowns.take(ctx.user_id(), 1, COOLDOWN)?;
            let limit = limit(ctx);
            let permit = self.slots.acquire().await.map_err(Error::internal)?;
            let folder =
                spawn_blocking(|| tempfile::Builder::new().prefix("tagbot-media-").tempdir())
                    .await
                    .map_err(Error::internal)?
                    .map_err(Error::internal)?;
            let result = self.work(ctx, &url, job, folder.path(), limit).await;
            drop(permit);
            let (path, filename) = match result {
                Ok(result) => result,
                Err(e) => {
                    // Un argumento incorrecto o enlace roto no gasta la espera.
                    self.cooldowns.reset(ctx.user_id());
                    let _ = spawn_blocking(move || drop(folder)).await;
                    return Err(e.into());
                }
            };
            let (file, ()) = tokio::join!(read_file(path, filename, limit), typing.ready());
            // Retirar la carpeta en paralelo con la subida. Si se cancela antes,
            // TempDir y el guardia del grupo de procesos siguen en la misma tarea.
            let cleanup = spawn_blocking(move || drop(folder));
            let file = file?;
            let size = file.data.len();
            // Si adquirió un lock mientras renderizábamos, el PNG ya contiene
            // texto sin sellar. El OCR posterior no garantiza detectarlo.
            if draws && sealed.is_none() && mode()?.is_some() {
                cleanup.await?;
                return Err(TagError::new(tagbot_app::LOCKED).into());
            }
            let out = Out::default().file(file);
            let (sent, _) = tokio::join!(ctx.reply(out), cleanup);
            match sent {
                Err(Error::Http(413, _)) => {
                    return Err(
                        TagError::media("Discord dice que el archivo pesa demasiado.").into(),
                    );
                }
                other => {
                    other?;
                }
            }
            tracing::info!(
                "medios servidor={} persona={} comando={name} {:.1}s {}",
                ctx.guild_id().unwrap_or_default(),
                ctx.user_id(),
                started.elapsed().as_secs_f64(),
                human_size(size as u64)
            );
            Ok(())
        }
        .await;
        typing.finish().await;
        result
    }

    async fn work(
        &self,
        ctx: &Context,
        url: &str,
        job: Job,
        folder: &Path,
        limit: u64,
    ) -> tagbot_core::Result<(PathBuf, String)> {
        let download = if let Job::Download(audio) = job {
            Some(media::FetchOptions {
                audio,
                ..media::FetchOptions::new(limit)
            })
        } else {
            None
        };
        let input = self.fetch(ctx, url, folder, download).await?;
        // Siempre pasar por la lista de contenedores de probe antes de leer con ffmpeg.
        let info = media::probe(&input).await?;
        let path = match job {
            Job::Effect(effect, argument, preserve_case) => {
                if !effect.kinds.contains(&info.kind.as_str()) {
                    let command = code(&format!("{}{}", ctx.bot.prefix(), effect.name));
                    return Err(TagError::media(format!(
                        "{command} {}.",
                        kinds_text(effect)
                    )));
                }
                let plan = if preserve_case {
                    mock_meme(&info, argument, folder).await?
                } else {
                    effect.build(&info, &argument, folder).await?
                };
                media::render(&info, plan, folder, limit, None, effect.name).await?
            }
            Job::Convert(fmt) => {
                media::render(
                    &info,
                    Plan::default(),
                    folder,
                    limit,
                    Some(fmt),
                    "convertido",
                )
                .await?
            }
            Job::Download(audio) => {
                let codec = if info.vcodec.is_empty() {
                    &info.acodec
                } else {
                    &info.vcodec
                };
                tracing::info!(
                    "Descargado: {}x{} {codec} {} fps {}",
                    info.width,
                    info.height,
                    info.fps,
                    human_size(info.size)
                );
                let stem = input
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default();
                let stem = stem.rsplit_once(" [").map_or(stem, |(title, _)| title);
                let title = safe_name(stem.rsplit_once("_[").map_or(stem, |(title, _)| title));
                let path = if audio && info.kind != "audio" {
                    media::render(&info, Plan::default(), folder, limit, Some("mp3"), &title)
                        .await?
                } else {
                    media::fit(&info, folder, limit, &title).await?
                };
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or_default();
                let filename = format!("{}.{ext}", safe_name(&title));
                return Ok((path, filename));
            }
        };
        let filename = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        Ok((path, filename))
    }
}
