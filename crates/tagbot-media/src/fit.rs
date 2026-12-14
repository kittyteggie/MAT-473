//! Port de tagbot/media.py: barras negras y compresión de las descargas.
use crate::{output::base, process::CPUS, py::g, *};
use image::GrayImage;
use std::path::{Path, PathBuf};
use tagbot_core::{Result, TagError};
use tokio::fs;

/// (x, y, ancho, alto) sin las barras.
pub type Crop = (u32, u32, u32, u32);

fn bar_size(width: u32, height: u32, pixel: impl Fn(u32, u32) -> u8) -> u32 {
    // BOX de Pillow usa coeficientes de punto fijo con 22 bits de precisión.
    let weight = ((1u64 << 22) as f64 / width as f64).round() as u64;
    let mut dirty = None;
    for y in 0..height {
        let mut count = 0u64;
        let mut bright = false;
        for x in 0..width {
            let v = pixel(x, y);
            count += u64::from(v > 32);
            bright |= v > 48;
        }
        let filled = (count * 255 * weight + (1 << 21)) >> 22;
        if filled >= 153 {
            let clean = y.saturating_sub(4.max(height / 80));
            if y < 8.max(height / 50) || dirty.is_some_and(|first| first < clean) {
                return 0;
            }
            return y + 2;
        }
        // Un texto dentro de la barra o un degradado invalidan el borde.
        if (bright || filled > 12) && dirty.is_none() {
            dirty = Some(y)
        }
    }
    0
}

pub fn find_bars(image: &GrayImage) -> Option<Crop> {
    let (width, height) = image.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (width, height, 0, 0);
    // Solo medimos a lo largo del contenido, por si hay barras en los cuatro lados.
    if width == 0 || height == 0 {
        return None;
    }
    for (y, row) in image.as_raw().chunks_exact(width as usize).enumerate() {
        if let Some(first) = row.iter().position(|&v| v > 48) {
            x0 = x0.min(first as u32);
            x1 = x1.max(row.iter().rposition(|&v| v > 48)? as u32 + 1);
            y0 = y0.min(y as u32);
            y1 = y as u32 + 1;
        }
    }
    if x1 == 0 {
        return None;
    }
    let p = |x, y| image.get_pixel(x, y)[0];
    let top = bar_size(x1 - x0, height, |x, y| p(x + x0, y));
    let bottom = bar_size(x1 - x0, height, |x, y| p(x + x0, height - 1 - y));
    let left = bar_size(y1 - y0, width, |y, x| p(x, y + y0));
    let right = bar_size(y1 - y0, width, |y, x| p(width - 1 - x, y + y0));
    if (left | right | top | bottom) == 0 {
        return None;
    }
    let (x, y) = (even_up(left), even_up(top));
    let w = width.checked_sub(x)?.checked_sub(right)? / 2 * 2;
    let h = height.checked_sub(y)?.checked_sub(bottom)? / 2 * 2;
    if (w as f64) < width as f64 * 0.2 || (h as f64) < height as f64 * 0.2 {
        return None;
    }
    Some((x, y, w, h))
}
pub async fn detect_bars(info: &Info, work: &Path) -> Option<Crop> {
    crate::process::warm_paths().await.ok()?;
    let target = work.join("bars.pgm");
    let short = info.duration <= 180.;
    let mut args = base();
    // En los largos bastan los fotogramas clave; lagfun retiene el máximo de cada píxel.
    if !short {
        args.extend(arg_array!["-skip_frame", "nokey"])
    }
    args.extend(input_args(info, &info.path));
    let fps = if short { "fps=4," } else { "" };
    args.extend(arg_array![
        "-map",
        "0:v:0",
        "-vf",
        format!("{fps}format=gray,lagfun=decay=1"),
        "-fps_mode",
        "passthrough",
        "-threads",
        *THREADS,
        "-c:v",
        "pgm",
        "-f",
        "image2",
        "-update",
        "1",
        target.display()
    ]);
    let read = async {
        run(&args, 60, None).await?;
        let path = target.clone();
        tokio::task::spawn_blocking(move || {
            let frame = image::open(path).map_err(io_error)?.into_luma8();
            Ok::<_, TagError>(find_bars(&frame))
        })
        .await
        .map_err(io_error)?
    }
    .await;
    let _ = fs::remove_file(target).await;
    read.unwrap_or_else(|e| {
        tracing::info!("No se pudieron buscar barras negras: {e}");
        None
    })
}
pub fn cropped(info: &Info, (x, y, width, height): Crop) -> (Info, Vec<String>) {
    tracing::info!(
        "Barras negras: {}x{} → {width}x{height}",
        info.width,
        info.height
    );
    (
        Info {
            width,
            height,
            ..info.clone()
        },
        vec![format!("crop={width}:{height}:{x}:{y}")],
    )
}
pub async fn crop_ready(
    info: &Info,
    crop: Crop,
    work: &Path,
    limit: u64,
    name: &str,
) -> Result<PathBuf> {
    let (info, video) = cropped(info, crop);
    compress(&info, &video, work, limit, name).await
}
pub async fn fit(info: &Info, work: &Path, limit: u64, name: &str) -> Result<PathBuf> {
    // Discord no reproduce HEVC en todos los aparatos, ni H.264 de 10 bits en casi ninguno.
    let playable = info.container.starts_with("mov,mp4")
        && info.vcodec == "h264"
        && matches!(info.pix_fmt.as_str(), "yuv420p" | "yuvj420p")
        || matches!(info.kind.as_str(), "image" | "gif")
        || info.kind == "audio"
            && info.path.extension().is_some_and(|ext| {
                matches!(
                    ext.to_ascii_lowercase().to_str(),
                    Some("mp3" | "m4a" | "ogg" | "opus")
                )
            });
    let ready = info.size <= limit && playable;
    let crop = if info.kind == "video" && info.duration <= if ready { MAX_DURATION } else { 1800. }
    {
        detect_bars(info, work).await
    } else {
        None
    };
    if ready {
        if let Some(crop) = crop {
            match crop_ready(info, crop, work, limit, name).await {
                Ok(path) => return Ok(path),
                Err(error) => tracing::info!("Se envía con las barras negras: {error}"),
            }
        }
        return Ok(info.path.clone());
    }
    let mut plan = Plan {
        max_duration: MAX_DOWNLOAD_DURATION,
        ..Plan::default()
    };
    let changed;
    let info = if let Some(crop) = crop {
        (changed, plan.video) = cropped(info, crop);
        &changed
    } else {
        info
    };
    let fmt = default_output(info, &plan);
    let hint = "Prueba con «audio» al final para bajar solo el sonido.";
    if info.duration > MAX_DURATION
        && VIDEO_FORMATS.contains(&fmt)
        && limit as f64 * 8. / 1000. * 0.9 / info.duration < 150.
    {
        return Err(TagError::media(format!(
            "El vídeo dura {} y no cabe en {}. {hint}",
            clock(info.duration),
            human_size(limit)
        )));
    }
    if info.duration > 1800. {
        return Err(TagError::media(format!(
            "Pesa {} y es demasiado largo para recomprimirlo. {hint}",
            human_size(info.size)
        )));
    }
    if fmt == "mp4" && info.kind == "video" {
        compress(info, &plan.video, work, limit, name).await
    } else {
        render_unchecked(info, &plan, work, limit, fmt, name).await
    }
}
const SHORT_SIDES: [u32; 10] = [1080, 900, 720, 600, 540, 480, 420, 360, 300, 240];
fn fps_of(info: &Info) -> f64 {
    if info.fps == 0. { 30. } else { info.fps }
}
pub fn budget_size(info: &Info, kbps: f64) -> (u32, f64) {
    let side = info.width.min(info.height);
    let long = info.width.max(info.height);
    let mut fps = fps_of(info);
    let top = side.min(SHORT_SIDES[0]);
    let best = |fps| {
        let pixels = ytpick::clean_pixels(kbps, fps);
        std::iter::once(top)
            .chain(SHORT_SIDES.into_iter().filter(|&s| s < top))
            .find(|&s| s as f64 * s as f64 * long as f64 / side as f64 <= pixels)
            .unwrap_or(top.min(240))
    };
    let mut chosen = best(fps);
    // Sin margen, los 60 fps salen demasiado caros.
    if fps > 40. && chosen < top.min(540) {
        fps /= 2.;
        chosen = best(fps)
    }
    (chosen, fps)
}
fn target_path(info: &Info, work: &Path, name: &str, fmt: &str) -> PathBuf {
    let target = work.join(format!("{name}.{fmt}"));
    if target == info.path {
        work.join(format!("{name}-2.{fmt}"))
    } else {
        target
    }
}
fn too_large(limit: u64) -> TagError {
    TagError::media(format!(
        "No consigo que quepa en el límite de {} de Discord.",
        human_size(limit)
    ))
}
async fn fits(target: &Path, limit: u64) -> bool {
    fs::metadata(target)
        .await
        .is_ok_and(|m| (1..=limit).contains(&m.len()))
}

pub async fn compress(
    info: &Info,
    video: &[String],
    work: &Path,
    limit: u64,
    name: &str,
) -> Result<PathBuf> {
    crate::process::warm_paths().await?;
    let target = target_path(info, work, name, "mp4");
    let seconds = info.duration.max(1.);
    let total = limit as f64 * 0.97 / 125. / seconds;
    let copy = info.acodec == "aac"
        && info.audio_kbps > 0
        && info.audio_kbps as f64 <= (total * 0.15).max(72.);
    let sound = if copy {
        info.audio_kbps
    } else if total > 900. {
        128
    } else if total > 400. {
        96
    } else {
        64
    };
    let kbps = (total - if info.has_audio { sound as f64 } else { 0. }) as u64;
    if kbps < 80 {
        return Err(too_large(limit));
    }
    let mut audio = args!["-map", "0:a:0?", "-c:a"];
    audio.extend(if copy {
        args!["copy"]
    } else {
        args!["aac", "-b:a", format!("{sound}k")]
    });
    let threads = CPUS.saturating_sub(2).clamp(2, 10);
    let short = info.width.min(info.height);
    let command = |side: u32, fps: f64, quality: &[String], rest: &[String]| {
        let mut filters = video.to_owned();
        if fps < fps_of(info) - 1. {
            filters.push(format!("fps={}", g(fps)))
        }
        // Por el lado corto: ffmpeg ya ha girado los vídeos de móvil.
        if side < short {
            let s = side / 2 * 2;
            filters.push(format!(
                "scale='if(gt(iw,ih),-2,{s})':'if(gt(iw,ih),{s},-2)':flags=lanczos"
            ));
        }
        filters.extend(arg_array![
            "scale=trunc(iw/2)*2:trunc(ih/2)*2",
            "format=yuv420p"
        ]);
        let load = info.width as f64
            * info.height as f64
            * (side as f64 / short as f64).min(1.).powi(2)
            * (fps * seconds / 1e9);
        let preset = if load < 6. { "medium" } else { "faster" };
        let mut args = base();
        args.extend(input_args(info, &info.path));
        args.extend(arg_array![
            "-map",
            "0:v:0",
            "-vf",
            filters.join(","),
            "-c:v",
            "libx264",
            "-preset",
            preset,
            "-threads",
            threads
        ]);
        args.extend_from_slice(quality);
        args.extend(arg_array!["-map_metadata", "-1"]);
        args.extend_from_slice(rest);
        args
    };
    let final_args = args!["-movflags", "+faststart", target.display()];
    let side = short.min(SHORT_SIDES[0]);
    let audio_rate = if info.audio_kbps > 0 {
        info.audio_kbps
    } else {
        128 * u32::from(info.has_audio)
    };
    let mut source = (info.size as f64 / 125. / seconds - audio_rate as f64).max(0.);
    source *= ytpick::efficiency(&info.vcodec).unwrap_or(1.) * (side as f64 / short as f64).powi(2);
    if source < kbps as f64 * 0.7 {
        // Cortar en cuanto se pase evita terminar un archivo que no servirá.
        let mut rest = audio.clone();
        rest.extend(arg_array!["-fs", limit.saturating_add(1024 * 1024)]);
        rest.extend_from_slice(&final_args);
        run(
            &command(side, fps_of(info), &arg_array!["-crf", "18"], &rest),
            600,
            None,
        )
        .await?;
        if fits(&target, limit).await {
            return Ok(target);
        }
    }
    audio.extend(final_args);
    for share in [1., 0.9] {
        let rate = (kbps as f64 * share) as u64;
        let (side, fps) = budget_size(info, rate as f64);
        tracing::info!("Dos pasadas: {rate} kbps, lado corto {side}, {fps} fps");
        let quality = |pass: u8| {
            args![
                "-b:v",
                format!("{rate}k"),
                "-passlogfile",
                work.join("x264").display(),
                "-pass",
                pass
            ]
        };
        run(
            &command(
                side,
                fps,
                &quality(1),
                &arg_array!["-an", "-f", "null", "/dev/null"],
            ),
            600,
            None,
        )
        .await?;
        run(&command(side, fps, &quality(2), &audio), 600, None).await?;
        if fits(&target, limit).await {
            return Ok(target);
        }
    }
    Err(too_large(limit))
}
pub async fn render_unchecked(
    info: &Info,
    plan: &Plan,
    work: &Path,
    limit: u64,
    fmt: &str,
    name: &str,
) -> Result<PathBuf> {
    crate::process::warm_paths().await?;
    let target = target_path(info, work, name, fmt);
    for attempt in attempts(fmt, info, info.duration, limit) {
        run(
            &ffmpeg_command(&info.path, info, plan, fmt, &target, &attempt),
            600,
            None,
        )
        .await?;
        if fits(&target, limit).await {
            return Ok(target);
        }
    }
    Err(too_large(limit))
}
