//! Port de tagbot/ytpick.py. Se compara lo que se vería en Discord, tras recomprimir si hace falta.
use crate::{process::execute, rate};
use futures::{StreamExt, stream};
use reqwest::Client;
use serde_json::{Value, json};
use std::sync::LazyLock;

pub const MAX_SOURCE_BYTES: f64 = 300. * 1024. * 1024.;
pub const MAX_SIDE: f64 = 1080.;
pub const MAX_RECODE_SECONDS: f64 = 1800.;
const RECODE_LOSS: f64 = 0.75;
const CLEAN_BPP: f64 = 0.04;
const RICH_BPP: f64 = 0.1;
const MEASURED: usize = 12;

pub fn family(codec: &str) -> &'static str {
    let codec = codec.to_lowercase();
    let starts = |keys: &[&str]| keys.iter().any(|k| codec.starts_with(k));
    if starts(&["avc", "h264", "x264"]) {
        "h264"
    } else if starts(&["hev", "hvc", "h265", "hevc", "bytevc1"]) {
        "hevc"
    } else if starts(&["vp9", "vp09"]) {
        "vp9"
    } else if starts(&["av01", "av1"]) {
        "av1"
    } else if codec.is_empty() || codec == "unknown" {
        ""
    } else {
        "other"
    }
}
pub(crate) fn efficiency(codec: &str) -> Option<f64> {
    match codec {
        "h264" => Some(1.),
        "vp9" => Some(1.4),
        "hevc" => Some(1.5),
        "av1" => Some(1.8),
        _ => None,
    }
}
pub fn clean_pixels(kbps: f64, fps: f64) -> f64 {
    // Doblar los fps no pide el doble de bits: los fotogramas se parecen entre sí.
    let fps = if fps == 0. { 30. } else { fps.clamp(10., 60.) };
    kbps * 1000. / (CLEAN_BPP * 30. * (fps / 30.).sqrt())
}
pub fn detail(pixels: f64, kbps: f64, fps: f64) -> f64 {
    let rich = clean_pixels(kbps, fps) * CLEAN_BPP / RICH_BPP;
    pixels * (rich / pixels).min(1.).sqrt()
}
fn truth(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}
fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}
fn number(v: &Value, key: &str, default: f64) -> f64 {
    v[key].as_f64().filter(|&n| n != 0.).unwrap_or(default)
}
fn n(v: &Value, key: &str) -> f64 {
    number(v, key, 0.)
}
pub fn has(fmt: &Value, stream: &str) -> bool {
    fmt[stream] != "none"
}
pub fn size_of(f: &Value, duration: f64) -> f64 {
    number(
        f,
        "filesize",
        number(f, "filesize_approx", n(f, "tbr") * 125. * duration),
    )
}
fn language(f: &Value) -> f64 {
    number(f, "language_preference", -1.)
}
pub fn best_audio(formats: &[Value]) -> Option<&Value> {
    let key = |f: &Value| {
        let codec = text(f, "acodec").to_ascii_lowercase();
        (
            language(f),
            !text(f, "format_id").contains("drc"),
            number(f, "audio_channels", 2.) <= 2.,
            codec.starts_with("mp4a") || codec.starts_with("aac") || f["ext"] == "m4a",
            number(f, "abr", n(f, "tbr")),
        )
    };
    // En empate max_by conserva el último: yt-dlp los ordena de peor a mejor.
    formats
        .iter()
        .filter(|f| !has(f, "vcodec") && has(f, "acodec"))
        .map(|f| (key(f), f))
        .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(_, f)| f)
}
pub fn hls(f: &Value) -> bool {
    text(f, "protocol").contains("m3u8")
}
pub fn short_side(f: &Value) -> f64 {
    let h = n(f, "height");
    let min = n(f, "width").min(h);
    if min == 0. { h } else { min }
}
fn prefer(videos: &mut Vec<&Value>, test: impl Fn(&Value) -> bool) {
    if videos.iter().any(|f| test(f)) {
        videos.retain(|f| test(f))
    }
}
pub fn usable(formats: &[Value]) -> Vec<&Value> {
    let mut videos: Vec<_> = formats
        .iter()
        .filter(|f| {
            has(f, "vcodec")
                && !truth(&f["has_drm"])
                && f["ext"] != "mhtml"
                && f["protocol"] != "mhtml"
        })
        .collect();
    prefer(&mut videos, |f| {
        let note = text(f, "format_note").to_lowercase();
        !note.contains("watermark") && !note.contains("damaged") && n(f, "preference") >= -1.
    });
    prefer(&mut videos, |f| {
        !truth(&f["dynamic_range"]) || f["dynamic_range"] == "SDR"
    });
    if let Some(top) = videos
        .iter()
        .filter(|f| has(f, "acodec"))
        .map(|f| language(f))
        .reduce(f64::max)
    {
        prefer(&mut videos, |f| !has(f, "acodec") || language(f) == top);
    }
    let tallest = videos
        .iter()
        .filter(|f| !hls(f))
        .map(|f| short_side(f))
        .fold(0., f64::max);
    videos.retain(|f| !hls(f) || tallest == 0. || short_side(f) > tallest);
    videos
}
struct Pick<'a> {
    video: &'a Value,
    quality: f64,
    direct: bool,
    size: f64,
}
pub fn choose(formats: &[Value], duration: f64, limit: u64) -> Vec<&Value> {
    let limit = limit as f64;
    let audio = best_audio(formats);
    let videos = usable(formats);
    if videos.is_empty() {
        return audio.into_iter().collect();
    }
    let audio_size = audio.map_or(0., |f| size_of(f, duration));
    let parts = |video| {
        let mut result = vec![video];
        if !has(video, "acodec") {
            result.extend(audio)
        }
        result
    };
    let mut picks = Vec::with_capacity(videos.len());
    for &f in &videos {
        let codec = match family(text(f, "vcodec")) {
            "" => "h264",
            c => c,
        };
        let size = size_of(f, duration);
        let total = size + if has(f, "acodec") { 0. } else { audio_size };
        let side = short_side(f);
        let pixels = number(f, "width", side * 16. / 9.) * number(f, "height", side);
        let pixels = if pixels == 0. { 1. } else { pixels };
        let fps = number(f, "fps", 30.);
        let sound = if has(f, "acodec") { 128. } else { 0. };
        let mut source = pixels;
        if size != 0. && duration != 0. {
            let kbps = (size / 125. / duration - sound).max(1.);
            source = detail(pixels, kbps * efficiency(codec).unwrap_or(0.7), fps);
        }
        let worthy = duration <= MAX_RECODE_SECONDS || side >= 360.;
        if codec == "h264" && total <= limit && worthy {
            picks.push(Pick {
                video: f,
                quality: source,
                direct: true,
                size: total,
            });
            continue;
        }
        if size > MAX_SOURCE_BYTES || duration > MAX_RECODE_SECONDS {
            continue;
        }
        let mut fitted = if side == 0. {
            pixels
        } else {
            pixels * (MAX_SIDE / side).min(1.).powi(2)
        };
        let mut seen = source.min(fitted);
        if duration != 0. {
            let budget = (limit * 0.96 / 125. / duration - 128.).max(1.);
            fitted = fitted.min(clean_pixels(budget, fps));
            seen = seen.min(detail(fitted, budget, fps));
        }
        picks.push(Pick {
            video: f,
            quality: seen * RECODE_LOSS,
            direct: false,
            size: total,
        });
    }
    let Some(best) = picks.iter().max_by(|a, b| {
        a.quality
            .round_ties_even()
            .total_cmp(&b.quality.round_ties_even())
            .then(a.direct.cmp(&b.direct))
    }) else {
        // Lo más pequeño; fit se encargará de explicar por qué no cabe.
        let size = |f: &Value| match size_of(f, duration) {
            0. => f64::INFINITY,
            s => s,
        };
        return videos
            .into_iter()
            .min_by(|a, b| size(a).total_cmp(&size(b)))
            .map(parts)
            .unwrap_or_default();
    };
    let mut close: Vec<_> = picks
        .iter()
        .filter(|p| p.quality >= best.quality * 0.98 && p.direct == best.direct)
        .collect();
    if !best.direct {
        if close.iter().any(|p| short_side(p.video) <= MAX_SIDE) {
            close.retain(|p| short_side(p.video) <= MAX_SIDE)
        }
        if !close.iter().any(|p| p.size <= limit * 4.) {
            return parts(
                close
                    .into_iter()
                    .min_by(|a, b| a.size.total_cmp(&b.size))
                    .unwrap_or(best)
                    .video,
            );
        }
        close.retain(|p| p.size <= limit * 4.);
    }
    parts(
        close
            .into_iter()
            .max_by(|a, b| a.size.total_cmp(&b.size))
            .unwrap_or(best)
            .video,
    )
}

// Compartir conexiones entre trabajos; un HEAD no necesita descomprimir el cuerpo.
static CLIENT: LazyLock<Option<Client>> =
    LazyLock::new(|| Client::builder().no_gzip().no_brotli().build().ok());
async fn weigh(f: &Value) -> Option<u64> {
    let mut request = CLIENT
        .as_ref()?
        .head(text(f, "url"))
        .timeout(std::time::Duration::from_secs(5));
    if let Some(headers) = f["http_headers"].as_object() {
        for (k, v) in headers {
            request = request.header(k, v.as_str()?)
        }
    }
    let response = request.send().await.ok()?.error_for_status().ok()?;
    response
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)?
        .to_str()
        .ok()?
        .parse()
        .ok()
}
async fn inspect(f: &Value) -> Option<Value> {
    let mut headers = String::new();
    if let Some(map) = f["http_headers"].as_object() {
        use std::fmt::Write;
        for (k, v) in map {
            write!(headers, "{k}: {}\r\n", v.as_str()?).ok()?
        }
    }
    let args = args![
        "ffprobe",
        "-v",
        "error",
        "-protocol_whitelist",
        "http,https,tls,tcp,crypto",
        "-headers",
        headers,
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
        text(f, "url")
    ];
    let raw = execute(&args, 12, None, false).await.ok()?;
    serde_json::from_str(&raw).ok()
}
fn update(f: &mut Value, data: &Value) -> f64 {
    let Some(streams) = data["streams"].as_array() else {
        return 0.;
    };
    for s in streams.iter().filter(|s| s["codec_type"] == "video") {
        let fps = rate(text(s, "avg_frame_rate"));
        f["width"] = s["width"].clone();
        f["height"] = s["height"].clone();
        f["vcodec"] = s["codec_name"].clone();
        f["fps"] = if fps != 0. { json!(fps) } else { Value::Null };
    }
    f["acodec"] = if streams.iter().any(|s| s["codec_type"] == "audio") {
        "aac"
    } else {
        "none"
    }
    .into();
    text(&data["format"], "duration")
        .parse()
        .unwrap_or_default()
}
pub async fn measure(formats: &mut [Value], duration: f64) -> f64 {
    let direct: Vec<_> = formats
        .iter()
        .enumerate()
        .filter(|(_, f)| {
            matches!(text(f, "protocol"), "http" | "https") && truth(&f["url"]) && has(f, "vcodec")
        })
        .map(|(i, _)| i)
        .collect();
    if direct.len() < 2 {
        return duration;
    }
    // Como el grupo de seis hilos de ytpick, pero sin bloquear el ejecutor de Tokio.
    let pending: Vec<_> = direct
        .iter()
        .rev()
        .copied()
        .filter(|&i| !truth(&formats[i]["filesize"]))
        .take(MEASURED)
        .collect();
    let sizes: Vec<_> = stream::iter(pending.into_iter().rev())
        .map(|i| {
            let f = &formats[i];
            async move { (i, weigh(f).await) }
        })
        .buffer_unordered(6)
        .collect()
        .await;
    for (i, size) in sizes {
        if let Some(size) = size {
            formats[i]["filesize"] = if size > 0 { json!(size) } else { Value::Null }
        }
    }
    // Instagram repite un archivo hasta tres veces. El último conserva el lugar del primero.
    let mut blind = Vec::new();
    let mut slots = std::collections::HashMap::new();
    for i in direct {
        let f = &formats[i];
        if truth(&f["width"]) || truth(&f["height"]) || truth(&f["has_drm"]) {
            continue;
        }
        let key = if truth(&f["filesize"]) {
            &f["filesize"]
        } else {
            &f["url"]
        };
        let slot = *slots.entry(key).or_insert_with(|| {
            blind.push(i);
            blind.len() - 1
        });
        blind[slot] = i;
    }
    let found: Vec<_> = stream::iter(blind.into_iter().rev().take(4))
        .map(|i| {
            let f = &formats[i];
            async move { (i, inspect(f).await) }
        })
        .buffer_unordered(4)
        .collect()
        .await;
    let mut longest: f64 = 0.;
    for (i, data) in found {
        if let Some(data) = data {
            longest = longest.max(update(&mut formats[i], &data))
        }
    }
    if duration != 0. { duration } else { longest }
}
pub async fn select(info: &mut Value, limit: u64) -> String {
    let mut duration = n(info, "duration");
    let Some(formats) = info.get_mut("formats").and_then(Value::as_array_mut) else {
        // En entradas sin lista, _get_formats de yt-dlp usa el propio objeto como formato.
        return if truth(&info["url"]) && truth(&info["format_id"]) {
            format_id(info)
        } else {
            "bv*+ba/b".into()
        };
    };
    formats.retain(|f| truth(&f["format_id"]));
    duration = measure(formats, duration).await;
    if duration == 0. {
        duration = formats
            .iter()
            .find(|f| truth(&f["filesize"]) && truth(&f["tbr"]))
            .map_or(0., |f| n(f, "filesize") / 125. / n(f, "tbr"));
    }
    let parts = choose(formats, duration, limit);
    if parts.is_empty() {
        return "bv*+ba/b".into();
    }
    parts
        .into_iter()
        .map(format_id)
        .collect::<Vec<_>>()
        .join("+")
}
fn format_id(f: &Value) -> String {
    f["format_id"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| f["format_id"].to_string())
}
