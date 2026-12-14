//! Port de tagbot/media.py: grafos de ffmpeg, pasos intermedios e intentos de salida.
use crate::{process::job, py::g, *};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tagbot_core::{Result, TagError};
use tokio::{fs, io::AsyncReadExt};

pub fn default_output<'a>(info: &Info, plan: &'a Plan) -> &'a str {
    plan.output
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(match info.kind.as_str() {
            "image" if plan.jpeg.is_some() => "jpg",
            "image" => "png",
            "gif" => "gif",
            "video" => "mp4",
            _ => "mp3",
        })
}
pub fn check_output(info: &Info, fmt: &str) -> Result<()> {
    if AUDIO_FORMATS.contains(&fmt) && !info.has_audio {
        return Err(TagError::media("Eso no tiene sonido."));
    }
    if (IMAGE_FORMATS.contains(&fmt) || fmt == "gif" || VIDEO_FORMATS.contains(&fmt))
        && !info.visual()
    {
        return Err(TagError::media(
            "Un audio solo se puede convertir a otro formato de audio.",
        ));
    }
    if VIDEO_FORMATS.contains(&fmt) && info.kind == "image" {
        return Err(TagError::media(
            "Una imagen sola no se puede pasar a vídeo; prueba con un GIF.",
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Attempt {
    pub crf: u32,
    pub video_bitrate: Option<u64>,
    pub audio_bitrate: u32,
    pub max_width: Option<u32>,
    pub gif_fps: Option<f64>,
    pub jpeg_q: u32,
}
impl Default for Attempt {
    fn default() -> Self {
        Self {
            crf: 26,
            video_bitrate: None,
            audio_bitrate: 128,
            max_width: None,
            gif_fps: None,
            jpeg_q: 3,
        }
    }
}

pub fn encoder_args(fmt: &str, a: &Attempt, has_audio: bool) -> Vec<String> {
    let audio = |codec: &str, bitrate: u32| args!["-c:a", codec, "-b:a", format!("{bitrate}k")];
    let opus = || audio("libopus", a.audio_bitrate.min(128));
    let aac = || audio("aac", a.audio_bitrate);
    let rate = a.video_bitrate.filter(|&n| n > 0);
    let mut video = match fmt {
        "png" => return args!["-frames:v", "1", "-update", "1", "-c:v", "png"],
        "jpg" => return args!["-frames:v", "1", "-update", "1", "-q:v", a.jpeg_q],
        "webp" | "bmp" | "tiff" => return args!["-frames:v", "1", "-update", "1"],
        "pam" => return args!["-c:v", "pam", "-f", "image2pipe"],
        "gif" => return args!["-loop", "0"],
        _ if AUDIO_FORMATS.contains(&fmt) => {
            let mut args = args!["-vn"];
            args.extend(match fmt {
                "mp3" => audio("libmp3lame", a.audio_bitrate),
                "wav" => args!["-c:a", "pcm_s16le"],
                "ogg" | "opus" => opus(),
                "m4a" => aac(),
                _ => args!["-c:a", "flac"],
            });
            return args;
        }
        "webm" => {
            let mut video = args![
                "-c:v",
                "libvpx-vp9",
                "-deadline",
                "realtime",
                "-cpu-used",
                "8",
                "-row-mt",
                "1"
            ];
            video.extend(if let Some(k) = rate {
                args!["-b:v", format!("{k}k")]
            } else {
                args!["-b:v", "0", "-crf", a.crf.saturating_add(8)]
            });
            video
        }
        _ => {
            let mut video = args![
                "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p"
            ];
            video.extend(if let Some(k) = rate {
                args![
                    "-b:v",
                    format!("{k}k"),
                    "-maxrate",
                    format!("{k}k"),
                    "-bufsize",
                    format!("{}k", k.saturating_mul(2))
                ]
            } else {
                args!["-crf", a.crf]
            });
            if fmt == "mp4" {
                video.extend(arg_array!["-movflags", "+faststart"])
            }
            video
        }
    };
    if has_audio {
        video.extend(if fmt == "webm" { opus() } else { aac() })
    }
    video
}
pub fn gif_fps(info: &Info, a: &Attempt) -> String {
    g(a.gif_fps.filter(|&f| f != 0.).unwrap_or(if info.fps != 0. {
        info.fps.min(30.)
    } else {
        25.
    }))
}
fn chain(steps: &[String], fallback: &str) -> String {
    if steps.is_empty() {
        fallback.into()
    } else {
        steps.join(",")
    }
}
pub fn final_filters(fmt: &str, info: &Info, a: &Attempt) -> String {
    let animated = fmt == "gif" || fmt == "pam" && info.moving();
    let video = VIDEO_FORMATS.contains(&fmt);
    let cap = a.max_width.filter(|&w| w > 0).or(if animated {
        Some(GIF_WIDTH)
    } else if video {
        Some(VIDEO_WIDTH)
    } else {
        None
    });
    let mut steps = Vec::new();
    if let Some(cap) = cap {
        steps.push(format!(
            "scale='min({cap},iw)':-{}",
            if video { 2 } else { 1 }
        ))
    }
    if animated {
        steps.push(format!("fps={}", gif_fps(info, a)))
    }
    if fmt == "gif" {
        return format!(
            "{},split[p1][p2];[p1]palettegen=stats_mode=diff:max_colors=255[pal];[p2][pal]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle",
            steps.join(",")
        );
    }
    if video {
        steps.push("scale=trunc(iw/2)*2:trunc(ih/2)*2".into());
        if fmt != "webm" {
            steps.push("format=yuv420p".into())
        }
    }
    if fmt == "jpg" {
        steps.push("format=yuvj444p".into())
    }
    chain(&steps, "null")
}
pub(crate) fn base() -> Vec<String> {
    args![
        *FFMPEG,
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-y"
    ]
}
pub fn input_args(info: &Info, source: &Path) -> Vec<String> {
    // Solo el formato verificado por ffprobe y sin protocolos de red.
    let mut args = args!["-protocol_whitelist", "file"];
    if !info.demuxer.is_empty() {
        args.extend(arg_array!["-f", info.demuxer])
    }
    args.extend(arg_array!["-i", source.display()]);
    args
}
fn inputs(source: &Path, info: &Info, plan: &Plan) -> Vec<String> {
    let mut args = base();
    args.extend_from_slice(&plan.before);
    args.extend(input_args(info, source));
    for extra in &plan.inputs {
        args.extend(arg_array![
            "-loop",
            "1",
            "-protocol_whitelist",
            "file",
            "-f",
            "png_pipe",
            "-i",
            extra.display()
        ])
    }
    args
}
fn video_graph(plan: &Plan) -> String {
    if plan.graph.is_empty() {
        format!("[0:v]{}[fx]", chain(&plan.video, "null"))
    } else {
        plan.graph.replace("{i}", "[0:v]").replace("{o}", "[fx]")
    }
}
pub fn ffmpeg_command(
    source: &Path,
    info: &Info,
    plan: &Plan,
    fmt: &str,
    target: &Path,
    a: &Attempt,
) -> Vec<String> {
    let mut args = inputs(source, info, plan);
    let mut graph = Vec::with_capacity(3);
    let video = !AUDIO_FORMATS.contains(&fmt) && info.visual();
    let audio = info.has_audio && !plan.mute && !IMAGE_FORMATS.contains(&fmt) && fmt != "gif";
    if video {
        graph.push(video_graph(plan));
        graph.push(format!("[fx]{}[vout]", final_filters(fmt, info, a)));
    }
    if audio {
        graph.push(format!("[0:a]{}[aout]", chain(&plan.audio, "anull")))
    }
    if !graph.is_empty() {
        args.extend(arg_array!["-filter_complex", graph.join(";")])
    }
    if video {
        args.extend(arg_array!["-map", "[vout]"])
    }
    if audio {
        args.extend(arg_array!["-map", "[aout]"])
    }
    if info.moving() || info.kind == "audio" {
        args.extend(arg_array!["-t", g(plan.max_duration * 4.)])
    }
    if fmt == "pam" && !info.moving() {
        args.extend(arg_array!["-frames:v", "1"])
    }
    args.extend(arg_array!["-threads", *THREADS]);
    args.extend(encoder_args(fmt, a, audio));
    args.extend(arg_array!["-map_metadata", "-1", target.display()]);
    args
}
/// Estimación conservadora: salvo grabaciones casi estáticas, CRF 26 supera 0,026 bits/píxel.
pub fn crf_floor(info: &Info) -> f64 {
    if info.kind != "video"
        || !matches!(
            info.vcodec.as_str(),
            "h264" | "hevc" | "vp8" | "vp9" | "av1" | "mpeg4"
        )
        || !(info.duration > 0.
            && info.fps > 0.
            && info.width > 0
            && info.height > 0
            && info.size > 0)
    {
        return 0.;
    }
    let source =
        info.size as f64 * 8. / 1000. / info.duration - if info.has_audio { 128. } else { 0. };
    let width = info.width.min(VIDEO_WIDTH) as f64;
    let pixels = width * (info.height as f64 * width / info.width as f64).round_ties_even();
    let scaled = source * (pixels / (info.width as f64 * info.height as f64)).min(1.);
    (scaled * 0.4).min(pixels * info.fps.min(60.) * 0.02 / 1000.)
}
pub fn attempts(fmt: &str, info: &Info, duration: f64, limit: u64) -> Vec<Attempt> {
    let mut tries = vec![Attempt::default()];
    let seconds = duration.max(1.);
    let total = limit as f64 * 8. / 1000.;
    match fmt {
        _ if VIDEO_FORMATS.contains(&fmt) => {
            let budget = total * 0.9 / seconds;
            let audio = if budget > 400. { 96 } else { 64 };
            let video = (budget - if info.has_audio { audio as f64 } else { 0. }) as u64;
            if video < 80 {
                return tries;
            }
            if crf_floor(info) > video as f64 * 1.5 {
                // A calidad fija no cabría ni de lejos: ahorrar una codificación entera.
                tracing::info!("Sin intento a calidad fija: hace falta {video} kbps de vídeo");
                tries.clear();
            }
            tries.push(Attempt {
                video_bitrate: Some(video),
                audio_bitrate: audio,
                max_width: (video < 1500).then_some(854),
                ..Attempt::default()
            });
            tries.push(Attempt {
                video_bitrate: Some((video as f64 * 0.8) as u64),
                audio_bitrate: audio,
                max_width: Some(640),
                ..Attempt::default()
            });
        }
        "gif" => {
            for (width, fps) in [(400, 15.), (280, 10.)] {
                tries.push(Attempt {
                    max_width: Some(width),
                    gif_fps: Some(fps),
                    ..Attempt::default()
                })
            }
        }
        "mp3" | "m4a" | "ogg" | "opus" => {
            let kbps = (total * 0.95 / seconds) as u32;
            if kbps >= 32 {
                tries.push(Attempt {
                    audio_bitrate: kbps.min(96),
                    ..Attempt::default()
                })
            }
        }
        "jpg" => {
            tries.push(Attempt {
                jpeg_q: 8,
                ..Attempt::default()
            });
            tries.push(Attempt {
                jpeg_q: 20,
                max_width: Some(1600),
                ..Attempt::default()
            });
        }
        "png" | "webp" | "bmp" | "tiff" => {
            for width in [1600, 1000] {
                tries.push(Attempt {
                    max_width: Some(width),
                    ..Attempt::default()
                })
            }
        }
        _ => {}
    }
    tries
}
pub fn output_duration(info: &Info, plan: &Plan) -> f64 {
    let mut d = info.duration;
    let option = |flag: &str| {
        plan.before
            .windows(2)
            .find(|a| a[0] == flag)
            .and_then(|a| a[1].parse::<f64>().ok())
    };
    if option("-ss").is_some() || option("-to").is_some() {
        let end = option("-to").unwrap_or(d);
        d = ((if d == 0. { end } else { end.min(d) }) - option("-ss").unwrap_or(0.)).max(0.1);
    }
    if let Some(n) = option("-stream_loop") {
        d *= n + 1.
    }
    if let Some(speed) = plan.video.iter().find_map(|s| {
        s.strip_prefix("setpts=PTS/")
            .and_then(|f| f.parse::<f64>().ok())
    }) {
        d /= speed
    }
    if plan.graph.contains("concat") {
        d *= 2.
    }
    d.min(plan.max_duration)
}
pub async fn pam_layout(path: &Path) -> Result<(u32, u32, u64)> {
    let file = fs::File::open(path).await.map_err(io_error)?;
    let size = file.metadata().await.map_err(io_error)?.len();
    let mut buf = Vec::with_capacity(512);
    file.take(512)
        .read_to_end(&mut buf)
        .await
        .map_err(io_error)?;
    let end = buf
        .windows(7)
        .position(|w| w == b"ENDHDR\n")
        .ok_or_else(failed)?;
    let header = String::from_utf8_lossy(&buf[..end]);
    let field = |key: &str| {
        header
            .lines()
            .find_map(|line| {
                let mut parts = line.split_ascii_whitespace();
                if parts.next()? != key {
                    return None;
                }
                parts.next()?.parse::<u32>().ok()
            })
            .ok_or_else(failed)
    };
    let (w, h, channels, maxval) = (
        field("WIDTH")?,
        field("HEIGHT")?,
        field("DEPTH")?,
        field("MAXVAL")?,
    );
    if w == 0 || h == 0 {
        return Err(failed());
    }
    let frame = (w as u64 * h as u64)
        .checked_mul(channels as u64)
        .and_then(|n| n.checked_mul(if maxval > 255 { 2 } else { 1 }))
        .and_then(|n| n.checked_add(end as u64 + 7))
        .ok_or_else(failed)?;
    Ok((w, h, (size / frame).max(1)))
}
async fn magick_pass(info: &Info, filters: &[String], work: &Path) -> Result<Info> {
    if MAGICK.is_empty() {
        return Err(TagError::media("Falta ImageMagick en el servidor del bot."));
    }
    if info.kind == "gif" && info.frames > MAGICK_FRAMES {
        return Err(TagError::media(format!(
            "Ese GIF tiene demasiados fotogramas (máximo {MAGICK_FRAMES})."
        )));
    }
    // PAM evita cuantizar un GIF intermedio. ImageMagick solo recibe datos de ffmpeg.
    let clean = work.join("magick-in.pam");
    job(&ffmpeg_command(
        &info.path,
        info,
        &Plan::default(),
        "pam",
        &clean,
        &Attempt::default(),
    ))
    .await?;
    let target = work.join("magick.pam");
    let mut args = args![*MAGICK, format!("pam:{}", clean.display())];
    args.extend_from_slice(filters);
    args.extend(arg_array![
        "-depth",
        "8",
        format!("pam:{}", target.display())
    ]);
    job(&args).await?;
    let _ = fs::remove_file(clean).await;
    let (width, height, frames) = pam_layout(&target).await?;
    let size = fs::metadata(&target).await.map_err(io_error)?.len();
    let mut result = Info {
        path: target,
        kind: info.kind.clone(),
        width,
        height,
        frames,
        size,
        container: "pam_pipe".into(),
        demuxer: "pam_pipe".into(),
        vcodec: "pam".into(),
        ..Info::default()
    };
    if info.moving() {
        result.fps = gif_fps(info, &Attempt::default())
            .parse()
            .map_err(io_error)?;
        result.duration = frames as f64 / result.fps
    }
    Ok(result)
}
fn jpeg_q(quality: u32) -> u32 {
    (31. - quality as f64 * 29. / 100.).round_ties_even() as u32
}
async fn jpeg_pass(info: &Info, quality: u32, work: &Path, plan: &Plan) -> Result<Info> {
    let target = work.join("jpeg.mkv");
    let mut args = inputs(&info.path, info, plan);
    let mut graph = video_graph(plan) + ";[fx]format=yuvj420p[v]";
    let keep = info.has_audio && !plan.mute;
    if keep {
        graph.push_str(&format!(";[0:a]{}[a]", chain(&plan.audio, "anull")))
    }
    args.extend(arg_array!["-filter_complex", graph, "-map", "[v]"]);
    if keep {
        args.extend(arg_array!["-map", "[a]"])
    }
    if !info.moving() {
        args.extend(arg_array!["-frames:v", "1"])
    }
    args.extend(arg_array![
        "-c:v",
        "mjpeg",
        "-q:v",
        jpeg_q(quality).clamp(2, 31),
        "-c:a",
        "pcm_s16le",
        target.display()
    ]);
    job(&args).await?;
    // Sabemos qué acaba de escribir ffmpeg; no hace falta otro proceso de ffprobe.
    let size = fs::metadata(&target).await.map_err(io_error)?.len();
    Ok(Info {
        path: target,
        size,
        container: "matroska,webm".into(),
        demuxer: "matroska".into(),
        vcodec: "mjpeg".into(),
        has_audio: keep,
        acodec: if keep { "pcm_s16le" } else { "" }.into(),
        duration: if info.moving() {
            output_duration(info, plan)
        } else {
            info.duration
        },
        ..info.clone()
    })
}
pub async fn render(
    info: &Info,
    mut plan: Plan,
    work: &Path,
    limit: u64,
    fmt: Option<&str>,
    name: &str,
) -> Result<PathBuf> {
    require_async().await?;
    let mut fmt = fmt
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default_output(info, &plan))
        .to_owned();
    check_output(info, &fmt)?;
    if info.moving() || info.kind == "audio" {
        if info.duration > MAX_DURATION && plan.before.is_empty() {
            return Err(TagError::media(
                "Es demasiado largo: el máximo son 10 minutos (recórtalo antes con ,trim).",
            ));
        }
        if info.duration > plan.max_duration && !plan.before.iter().any(|s| s == "-to") {
            return Err(TagError::media(format!(
                "Para esto el máximo son {}.",
                clock(plan.max_duration)
            )));
        }
    }
    let mut current = std::borrow::Cow::Borrowed(info);
    if let Some(filters) = plan.magick.as_deref().filter(|v| !v.is_empty()) {
        current = std::borrow::Cow::Owned(magick_pass(info, filters, work).await?);
        let before = if current.moving() {
            args!["-framerate", g(current.fps)]
        } else {
            vec![]
        };
        plan = Plan {
            before,
            output: plan.output,
            ..Plan::default()
        };
    }
    if let Some(quality) = plan.jpeg {
        if info.visual() && (info.moving() || fmt != "jpg") {
            current = std::borrow::Cow::Owned(jpeg_pass(&current, quality, work, &plan).await?);
            plan = Plan {
                output: plan.output,
                max_duration: plan.max_duration,
                ..Plan::default()
            };
        } else {
            fmt = "jpg".into()
        }
    }
    let duration = output_duration(&current, &plan);
    let target = work.join(format!("{name}.{fmt}"));
    for (n, mut attempt) in attempts(&fmt, &current, duration, limit)
        .into_iter()
        .enumerate()
    {
        if let Some(q) = plan.jpeg.filter(|_| fmt == "jpg") {
            attempt.jpeg_q = attempt.jpeg_q.max(jpeg_q(q))
        }
        job(&ffmpeg_command(
            &current.path,
            &current,
            &plan,
            &fmt,
            &target,
            &attempt,
        ))
        .await?;
        let size = fs::metadata(&target)
            .await
            .map(|m| m.len())
            .unwrap_or_default();
        if size == 0 {
            return Err(TagError::media("El resultado salió vacío."));
        }
        if size <= limit {
            return Ok(target);
        }
        tracing::info!(
            "Resultado de {fmt} en el intento {}: {} (límite {})",
            n + 1,
            human_size(size),
            human_size(limit)
        );
    }
    let hint = if fmt == "gif" {
        " o pásalo a mp4."
    } else {
        "."
    };
    Err(TagError::media(format!(
        "El resultado no cabe en el límite de {} de Discord. Prueba a recortarlo con ,trim{hint}",
        human_size(limit)
    )))
}
