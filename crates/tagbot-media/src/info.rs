//! Port de tagbot/media.py: análisis y reparación de los metadatos de entrada.
use crate::{
    FFPROBE, MAGICK, MAX_PIXELS, io_error, output::base, process::job, require_async, run,
};
use image::codecs::webp::WebPDecoder;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
};
use tagbot_core::{Result, TagError};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Info {
    pub path: PathBuf,
    pub kind: String,
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub fps: f64,
    pub frames: u64,
    pub has_audio: bool,
    pub sample_rate: u32,
    pub size: u64,
    pub container: String,
    pub demuxer: String,
    pub vcodec: String,
    pub acodec: String,
    pub pix_fmt: String,
    pub audio_kbps: u32,
}
impl Default for Info {
    fn default() -> Self {
        Self {
            path: PathBuf::new(),
            kind: String::new(),
            width: 0,
            height: 0,
            duration: 0.,
            fps: 0.,
            frames: 0,
            has_audio: false,
            sample_rate: 44100,
            size: 0,
            container: String::new(),
            demuxer: String::new(),
            vcodec: String::new(),
            acodec: String::new(),
            pix_fmt: String::new(),
            audio_kbps: 0,
        }
    }
}
impl Info {
    pub fn visual(&self) -> bool {
        matches!(self.kind.as_str(), "image" | "gif" | "video")
    }
    pub fn moving(&self) -> bool {
        matches!(self.kind.as_str(), "gif" | "video")
    }
}
pub fn rate(value: &str) -> f64 {
    let (n, d) = value.split_once('/').unwrap_or((value, "1"));
    let den = if d.is_empty() {
        1.
    } else {
        crate::py::float(d).unwrap_or_default()
    };
    if den == 0. {
        0.
    } else {
        crate::py::float(n).unwrap_or_default() / den
    }
}
pub fn clock(seconds: f64) -> String {
    let seconds = seconds.max(0.);
    let rest = seconds % 60.;
    let minutes = ((seconds - rest) / 60.).round() as u64;
    if minutes < 60 {
        format!("{minutes}:{rest:04.1}")
    } else {
        format!("{}:{:02}:{rest:04.1}", minutes / 60, minutes % 60)
    }
}
pub fn human_size(size: u64) -> String {
    human_size_float(size as f64)
}
pub fn human_size_float(mut size: f64) -> String {
    if size < 1024. {
        return format!("{size:.0} B");
    }
    for unit in ["KB", "MB", "GB"] {
        size /= 1024.;
        if size < 1024. || unit == "GB" {
            return format!("{size:.1} {unit}");
        }
    }
    String::new()
}
pub async fn animated_webp(path: &Path) -> bool {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        File::open(path)
            .ok()
            .and_then(|f| WebPDecoder::new(BufReader::new(f)).ok())
            .is_some_and(|decoder| decoder.has_animation())
    })
    .await
    .unwrap_or(false)
}
fn invalid() -> TagError {
    TagError::media("Eso no parece una imagen, un GIF, un vídeo ni un audio.")
}
fn string(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn integer(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| string(v).parse().ok())
}
fn accepted(name: &str) -> bool {
    // Ni listas ni SVG ni scripts de concatenación: podrían abrir otros archivos.
    matches!(
        name,
        "png_pipe"
            | "jpeg_pipe"
            | "webp_pipe"
            | "bmp_pipe"
            | "tiff_pipe"
            | "gif"
            | "gif_pipe"
            | "apng"
            | "image2"
            | "jpegxl_pipe"
            | "qoi_pipe"
            | "mov,mp4,m4a,3gp,3g2,mj2"
            | "matroska,webm"
            | "avi"
            | "flv"
            | "mpegts"
            | "mpeg"
            | "asf"
            | "mp3"
            | "wav"
            | "ogg"
            | "flac"
            | "aac"
            | "w64"
            | "aiff"
            | "caf"
    )
}
async fn repair_color(path: &Path, streams: &[Value]) -> Result<PathBuf> {
    // Algunos vídeos de X declaran un color reservado que ffmpeg 7 rechaza.
    let folder = path.parent().unwrap_or(Path::new("")).join("color");
    tokio::fs::create_dir_all(&folder).await.map_err(io_error)?;
    let target = folder.join(format!(
        "{}.mp4",
        path.file_stem().unwrap_or_default().to_string_lossy()
    ));
    let codec = streams
        .iter()
        .map(|s| string(&s["codec_name"]))
        .find(|c| matches!(*c, "h264" | "hevc"))
        .ok_or_else(invalid)?;
    let fix = "colour_primaries=1:transfer_characteristics=1:matrix_coefficients=1";
    let mut args = base();
    args.extend(arg_array![
        "-protocol_whitelist",
        "file",
        "-i",
        path.display(),
        "-map",
        "0:v:0",
        "-map",
        "0:a:0?",
        "-c",
        "copy",
        "-bsf:v",
        format!("{codec}_metadata={fix}"),
        "-movflags",
        "+faststart",
        target.display()
    ]);
    job(&args).await?;
    Ok(target)
}
pub async fn probe(path: impl AsRef<Path>) -> Result<Info> {
    require_async().await?;
    let mut path = path.as_ref().to_owned();
    // ffmpeg 7 no lee WebP animados.
    if animated_webp(&path).await {
        if MAGICK.is_empty() {
            return Err(TagError::media(
                "No puedo leer WebP animados en este servidor.",
            ));
        }
        let target = path.with_file_name(format!(
            "{}-webp.gif",
            path.file_stem().unwrap_or_default().to_string_lossy()
        ));
        job(&arg_array![
            *MAGICK,
            format!("webp:{}", path.display()),
            "-coalesce",
            format!("gif:{}", target.display())
        ])
        .await?;
        path = target;
    }
    loop {
        let raw = run(
            &arg_array![
                *FFPROBE,
                "-v",
                "error",
                "-print_format",
                "json",
                "-show_format",
                "-show_streams",
                "-protocol_whitelist",
                "file",
                path.display()
            ],
            30,
            None,
        )
        .await
        .map_err(|_| invalid())?;
        let data: Value = serde_json::from_str(&raw).map_err(|_| invalid())?;
        let streams = data["streams"].as_array().ok_or_else(invalid)?;
        if path
            .parent()
            .and_then(Path::file_name)
            .is_none_or(|p| p != "color")
            && streams.iter().any(|s| {
                matches!(string(&s["codec_name"]), "h264" | "hevc")
                    && ["color_space", "color_transfer", "color_primaries"]
                        .iter()
                        .any(|k| s[*k] == "reserved")
            })
        {
            path = repair_color(&path, streams).await?;
            continue;
        }
        let size = tokio::fs::metadata(&path).await.map_err(io_error)?.len();
        return analyze(path, size, &data["format"], streams);
    }
}
fn analyze(path: PathBuf, size: u64, fmt: &Value, streams: &[Value]) -> Result<Info> {
    let container = string(&fmt["format_name"]);
    if !accepted(container) {
        return Err(invalid());
    }
    let video = streams.iter().find(|s| {
        s["codec_type"] == "video"
            && integer(&s["disposition"]["attached_pic"]).unwrap_or_default() == 0
    });
    let audio = streams.iter().find(|s| s["codec_type"] == "audio");
    let first = video.or(audio).ok_or_else(invalid)?;
    let duration = if fmt["duration"].is_null() || fmt["duration"] == "" || fmt["duration"] == 0 {
        &first["duration"]
    } else {
        &fmt["duration"]
    };
    let duration = duration
        .as_f64()
        .or_else(|| string(duration).parse().ok())
        .unwrap_or_default();
    let mut info = Info {
        path,
        kind: "audio".into(),
        duration,
        size,
        container: container.into(),
        demuxer: container.split(',').next().unwrap_or_default().into(),
        has_audio: audio.is_some(),
        ..Info::default()
    };
    if let Some(a) = audio {
        info.acodec = string(&a["codec_name"]).into();
        info.sample_rate = integer(&a["sample_rate"]).unwrap_or(44100) as u32;
        info.audio_kbps =
            (integer(&a["bit_rate"]).unwrap_or_default() as f64 / 1000.).round_ties_even() as u32;
    }
    let Some(v) = video else { return Ok(info) };
    info.width = integer(&v["width"]).unwrap_or_default() as u32;
    info.height = integer(&v["height"]).unwrap_or_default() as u32;
    if info.width == 0 || info.height == 0 {
        return Err(TagError::media("No pude leer las dimensiones del archivo."));
    }
    if u64::from(info.width) * u64::from(info.height) > MAX_PIXELS {
        return Err(TagError::media(
            "La imagen es demasiado grande (más de 50 megapíxeles).",
        ));
    }
    info.vcodec = string(&v["codec_name"]).into();
    info.pix_fmt = string(&v["pix_fmt"]).into();
    info.fps = rate(string(&v["avg_frame_rate"]));
    if info.fps == 0. {
        info.fps = rate(string(&v["r_frame_rate"]))
    }
    info.frames = integer(&v["nb_frames"]).unwrap_or_default();
    if info.frames == 0 {
        info.frames = (duration * info.fps).round_ties_even() as u64
    }
    info.kind = if container.contains("gif")
        || container == "apng"
        || matches!(info.vcodec.as_str(), "gif" | "apng")
    {
        "gif"
    } else if matches!(
        info.vcodec.as_str(),
        "png" | "mjpeg" | "webp" | "bmp" | "tiff" | "jpegls" | "avif" | "heic"
    ) && !info.has_audio
        && info.frames <= 1
        && (container.contains("image2")
            || container.contains("_pipe")
            || matches!(container, "png" | "webp")
            || duration < 0.1)
    {
        "image"
    } else {
        "video"
    }
    .into();
    Ok(info)
}
