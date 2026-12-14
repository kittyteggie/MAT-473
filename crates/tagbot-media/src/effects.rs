//! Port de tagbot/media.py: parámetros y planes de efectos.
use crate::{
    GIF_WIDTH, Info, MAGICK_SIDE, MAX_DURATION, VIDEO_WIDTH, clock,
    py::{self, g, strip},
    text,
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};
use tagbot_core::{Result, TagError};
use tagbot_py::float_repr;

pub const IMAGE_FORMATS: &[&str] = &["png", "jpg", "webp", "bmp", "tiff"];
pub const ANIMATED_FORMATS: &[&str] = &["gif"];
pub const VIDEO_FORMATS: &[&str] = &["mp4", "webm", "mov", "mkv"];
pub const AUDIO_FORMATS: &[&str] = &["mp3", "wav", "ogg", "opus", "m4a", "flac"];
pub const FORMAT_ALIASES: &[(&str, &str)] = &[
    ("jpeg", "jpg"),
    ("tif", "tiff"),
    ("aac", "m4a"),
    ("video", "mp4"),
    ("audio", "mp3"),
];
pub const ALL_FORMATS: &[&str] = &[
    "bmp", "flac", "gif", "jpg", "m4a", "mkv", "mov", "mp3", "mp4", "ogg", "opus", "png", "tiff",
    "wav", "webm", "webp",
];

pub fn parse_time(text: &str) -> Result<f64> {
    let error = || TagError::media(format!("«{text}» no es un tiempo (usa 5, 1:23 o 1:02:03)."));
    let value = strip(text).to_lowercase();
    let mut total = 0.;
    for (i, part) in value
        .strip_suffix('s')
        .unwrap_or(&value)
        .split(':')
        .enumerate()
    {
        let part = py::float(part).ok_or_else(error)?;
        if i >= 3 || part < 0. {
            return Err(error());
        }
        total = total * 60. + part;
    }
    Ok(total)
}
fn numeric(text: &str) -> String {
    let s = strip(text).to_lowercase();
    s.strip_suffix('x').unwrap_or(&s).replace(',', ".")
}
pub fn number(text: &str, default: f64, low: f64, high: f64, what: &str) -> Result<f64> {
    let text = numeric(text);
    if text.is_empty() {
        return Ok(default);
    }
    py::float(&text)
        .filter(|v| v.is_finite() && (low..=high).contains(v))
        .ok_or_else(|| {
            TagError::media(format!(
                "{what} tiene que ser un número entre {} y {}.",
                g(low),
                g(high)
            ))
        })
}
// Los valores predeterminados de volumen y graves son enteros; al especificarlos son float.
fn gain(text: &str, default: i32, low: f64, high: f64, what: &str) -> Result<String> {
    if numeric(text).is_empty() {
        Ok(default.to_string())
    } else {
        number(text, default as f64, low, high, what).map(float_repr)
    }
}
pub fn output_format(text: &str) -> Result<&'static str> {
    let lower = strip(text).to_lowercase();
    let fmt = lower.trim_start_matches('.');
    FORMAT_ALIASES
        .iter()
        .find_map(|&(alias, value)| (fmt == alias).then_some(value))
        .or_else(|| ALL_FORMATS.iter().copied().find(|&s| s == fmt))
        .ok_or_else(|| {
            TagError::media(
                "Formatos: flac, gif, jpg, m4a, mkv, mov, mp3, mp4, ogg, png, wav, webm, webp.",
            )
        })
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Plan {
    pub video: Vec<String>,
    pub audio: Vec<String>,
    pub graph: String,
    pub inputs: Vec<PathBuf>,
    pub before: Vec<String>,
    pub mute: bool,
    pub output: Option<String>,
    pub magick: Option<Vec<String>>,
    pub jpeg: Option<u32>,
    pub max_duration: f64,
}
impl Default for Plan {
    fn default() -> Self {
        Self {
            video: vec![],
            audio: vec![],
            graph: String::new(),
            inputs: vec![],
            before: vec![],
            mute: false,
            output: None,
            magick: None,
            jpeg: None,
            max_duration: MAX_DURATION,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Effect {
    pub name: &'static str,
    pub kinds: &'static [&'static str],
    pub usage: &'static str,
}
const TIMED: &[&str] = &["gif", "video", "audio"];
const MOVING: &[&str] = &["gif", "video"];
const SOUND: &[&str] = &["video", "audio"];
const VISUAL: &[&str] = &["image", "gif", "video"];
const STILL: &[&str] = &["image", "gif"];
const fn effect(name: &'static str, kinds: &'static [&'static str], usage: &'static str) -> Effect {
    Effect { name, kinds, usage }
}
pub const EFFECTS: &[Effect] = &[
    effect("speed", TIMED, "0.25-4"),
    effect("reverse", TIMED, ""),
    effect("trim", TIMED, "inicio [fin]"),
    effect("loop", MOVING, "2-20"),
    effect("volume", SOUND, "0-10 o ±dB"),
    effect("bassboost", SOUND, "1-40"),
    effect("earrape", SOUND, ""),
    effect("nightcore", TIMED, ""),
    effect("slowed", TIMED, ""),
    effect("mute", &["video"], ""),
    effect("rotate", VISUAL, "grados"),
    effect("resize", VISUAL, "512 · 512x512 · 50% · 2x"),
    effect("deepfry", VISUAL, "0.5-3"),
    effect("caption", VISUAL, "texto"),
    effect("meme", VISUAL, "arriba | abajo"),
    effect("magik", STILL, "1-10"),
];
pub fn get_effect(name: &str) -> Option<&'static Effect> {
    EFFECTS.iter().find(|e| e.name == name)
}
pub fn atempo(mut factor: f64) -> Vec<String> {
    let mut filters = Vec::new();
    if factor <= 0. || !factor.is_finite() {
        return filters;
    }
    while factor > 2. {
        filters.push("atempo=2".into());
        factor /= 2.;
    }
    while factor < 0.5 {
        filters.push("atempo=0.5".into());
        factor /= 0.5;
    }
    filters.push(format!("atempo={factor:.6}"));
    filters
}
pub fn trim_plan(info: &Info, arg: &str) -> Result<Plan> {
    let text = arg.replace('-', " ");
    let mut parts = text.split(py::space).filter(|s| !s.is_empty());
    let start = parse_time(parts.next().ok_or_else(|| {
        TagError::media("Dime desde dónde y hasta dónde, por ejemplo «5 12» o «1:20 1:35».")
    })?)?;
    let end = parts.next().map(parse_time).transpose()?;
    if end.is_some_and(|end| end <= start) {
        return Err(TagError::media(
            "El final tiene que ir después del principio.",
        ));
    }
    if info.duration != 0. && start >= info.duration {
        return Err(TagError::media(format!(
            "Empieza después del final (dura {}).",
            clock(info.duration)
        )));
    }
    let millis = |t: f64| {
        if t.is_nan() {
            "nan".into()
        } else {
            format!("{t:.3}")
        }
    };
    let mut before = args!["-ss", millis(start)];
    if let Some(end) = end {
        before.extend(arg_array!["-to", millis(end)])
    }
    Ok(Plan {
        before,
        ..Plan::default()
    })
}
pub fn resize_plan(info: &Info, arg: &str) -> Result<Plan> {
    static DIMENSIONS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(\d{1,4})[x×*](\d{1,4})$").expect("regex de dimensiones"));
    static SCALE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(\d{1,4}(?:\.\d+)?)(%|x)?$").expect("regex de escala"));
    let text = strip(arg).to_lowercase().replace(' ', "");
    let text = py::digits(&text);
    let (width, height) = if let Some(m) = DIMENSIONS.captures(&text) {
        (m[1].parse().unwrap_or(0u32), m[2].parse().unwrap_or(0u32))
    } else if let Some(m) = SCALE.captures(&text) {
        let mut value = m[1].parse().unwrap_or(0.);
        if m.get(2).is_none() && value > 10. {
            let width = value as u32;
            (
                width,
                ((info.height as f64 * width as f64 / info.width as f64).round_ties_even() as u32)
                    .max(1),
            )
        } else {
            if m.get(2).is_some_and(|s| s.as_str() == "%") {
                value /= 100.
            }
            (
                (info.width as f64 * value).round_ties_even() as u32,
                (info.height as f64 * value).round_ties_even() as u32,
            )
        }
    } else {
        return Err(TagError::media(
            "Usa un tamaño como «512», «512x512», «50%» o «2x».",
        ));
    };
    if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
        return Err(TagError::media(
            "El tamaño tiene que estar entre 1 y 4096 píxeles por lado.",
        ));
    }
    Ok(Plan {
        video: vec![format!("scale={width}:{height}:flags=lanczos")],
        ..Plan::default()
    })
}
pub fn overlay_size(info: &Info) -> (u32, u32) {
    let cap = match info.kind.as_str() {
        "gif" => GIF_WIDTH,
        "video" => VIDEO_WIDTH,
        _ => 2048,
    };
    let width = info.width.min(cap);
    let height = (info.height as f64 * width as f64 / info.width as f64).round_ties_even() as u32;
    (even_up(width.max(2)), even_up(height.max(2)))
}
pub fn even_up(value: u32) -> u32 {
    value.saturating_add(value % 2)
}
pub fn split_two(arg: &str) -> (&str, &str) {
    let (a, b) = arg
        .split_once('|')
        .or_else(|| arg.split_once(';'))
        .unwrap_or((arg, ""));
    (strip(a), strip(b))
}
impl Effect {
    pub async fn build(&self, info: &Info, arg: &str, work: &Path) -> Result<Plan> {
        let mut plan = Plan::default();
        match self.name {
            "speed" => {
                let f = number(arg, 2., 0.25, 4., "La velocidad")?;
                if info.moving() {
                    plan.video.push(format!("setpts=PTS/{f:.6}"))
                }
                if info.has_audio {
                    plan.audio = atempo(f)
                }
                plan.max_duration = MAX_DURATION * f.min(1.);
            }
            "reverse" => {
                plan.max_duration = 60.;
                if info.moving() {
                    plan.video = args!["reverse"]
                }
                if info.has_audio {
                    plan.audio = args!["areverse"]
                }
            }
            "trim" => return trim_plan(info, arg),
            "loop" => {
                let n = number(arg, 3., 2., 20., "Las repeticiones")? as u32;
                if info.duration * n as f64 > 120. {
                    return Err(TagError::media("Quedaría de más de 2 minutos."));
                }
                plan.before = args!["-stream_loop", n - 1];
            }
            "volume" => {
                let v = strip(arg).to_lowercase();
                plan.audio.push(if let Some(db) = v.strip_suffix("db") {
                    format!("volume={}dB", gain(db, 0, -40., 40., "El volumen en dB")?)
                } else {
                    format!("volume={}", gain(&v, 2, 0., 10., "El volumen")?)
                });
            }
            "bassboost" => {
                let value = gain(arg, 15, 1., 40., "El refuerzo de graves")?;
                plan.audio = args![format!("bass=g={value}:f=110:w=0.6"), "alimiter=limit=0.95"];
            }
            "earrape" => {
                plan.audio = args![
                    "bass=g=20",
                    "volume=18dB",
                    "acrusher=bits=6:mix=0.6:mode=log:aa=1",
                    "alimiter=limit=0.97"
                ]
            }
            "nightcore" | "slowed" => {
                let echo = self.name == "slowed";
                let f = if echo { 0.82 } else { 1.25 };
                if info.moving() {
                    plan.video.push(format!("setpts=PTS/{f}"))
                }
                if info.has_audio {
                    let sr = info.sample_rate;
                    plan.audio = vec![
                        format!("asetrate={}", (sr as f64 * f).round_ties_even()),
                        format!("aresample={sr}"),
                    ];
                    if echo {
                        plan.audio.push("aecho=0.8:0.88:60|120:0.35|0.25".into())
                    }
                }
            }
            "mute" => plan.mute = true,
            "rotate" => {
                let degrees = number(arg, 90., -360., 360., "El ángulo")?.rem_euclid(360.);
                plan.video = match degrees {
                    90. => args!["transpose=1"],
                    180. => args!["hflip", "vflip"],
                    270. => args!["transpose=2"],
                    0. => vec![],
                    _ => {
                        let r = format!("{}*PI/180", float_repr(degrees));
                        args![
                            "format=rgba",
                            format!("rotate={r}:ow=rotw({r}):oh=roth({r}):c=none")
                        ]
                    }
                };
            }
            "resize" => return resize_plan(info, arg),
            "deepfry" => {
                let f = number(arg, 1., 0.5, 3., "La fuerza")?;
                plan.video = vec![
                    format!(
                        "eq=saturation={:.2}:contrast={:.2}:brightness=0.04",
                        1. + 2. * f,
                        1. + 0.8 * f
                    ),
                    format!("unsharp=7:7:{:.2}", 1.5 + f),
                    format!("noise=alls={}:allf=t", (12. * f) as u32),
                ];
                plan.jpeg = Some(((14. / f) as u32).max(2));
                if info.has_audio {
                    plan.audio = args![
                        format!("bass=g={:.0}", 8. * f),
                        format!("volume={:.1}", 1. + f),
                        "alimiter=limit=0.95"
                    ]
                }
            }
            "magik" => {
                let scale = number(arg, 2., 1., 10., "La fuerza")?;
                let percent = (100. - 8. * scale).round_ties_even().max(10.);
                let side = MAGICK_SIDE;
                plan.magick = Some(args![
                    "-resize",
                    format!("{side}x{side}>"),
                    "-liquid-rescale",
                    format!("{percent}x{percent}%!"),
                    "-resize",
                    format!("{}x{}!", info.width.min(side), info.height.min(side))
                ]);
            }
            "caption" | "meme" => {
                let caption = self.name == "caption";
                if caption && strip(arg).is_empty() {
                    return Err(TagError::media("Escribe el texto del caption."));
                }
                if !caption && split_two(arg) == ("", "") {
                    return Err(TagError::media("Escribe el texto: «arriba | abajo»."));
                }
                let (w, h) = overlay_size(info);
                let path = work.join(format!("overlay-{}.png", self.name));
                let arg = arg.to_owned();
                let (path, bar) = tokio::task::spawn_blocking(move || {
                    let image = if caption {
                        text::caption_bar(w, &arg)?
                    } else {
                        let (a, b) = split_two(&arg);
                        text::meme_overlay(w, h, a, b)?
                    };
                    text::save(&path, &image)?;
                    Ok::<_, TagError>((path, image.height()))
                })
                .await
                .map_err(crate::io_error)??;
                plan.inputs.push(path);
                let pad = if caption {
                    format!(
                        ",pad={w}:{}:0:{bar}:color=white",
                        u64::from(h) + u64::from(bar)
                    )
                } else {
                    String::new()
                };
                plan.graph =
                    format!("{{i}}scale={w}:{h}{pad}[base];[base][1:v]overlay=0:0:shortest=1{{o}}");
            }
            _ => return Err(crate::failed()),
        }
        Ok(plan)
    }
}
