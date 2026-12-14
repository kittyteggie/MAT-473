//! Port de tagbot/media.py: composición, medidas y dibujo de textos y emojis en Rust.
use crate::{MAX_PIXELS, even_up, failed, io_error, py};
use fast_image_resize::{
    PixelType, Resizer,
    images::{Image, ImageRef},
};
use image::{
    ImageEncoder, RgbaImage,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use parking_lot::Mutex;
use regex::Regex;
use rustybuzz::{
    Direction, Face, UnicodeBuffer,
    ttf_parser::{GlyphId, OutlineBuilder},
};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
};
use tagbot_core::{Result, TagError};
use tiny_skia::{
    Color, FillRule, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform,
};
use unicode_bidi::BidiInfo;

const DIRS: [&str; 3] = [
    "/usr/share/fonts/truetype",
    "/usr/share/fonts/opentype",
    "/usr/share/fonts",
];
const CAPTION: [&str; 4] = [
    "DejaVuSansCondensed-Bold.ttf",
    "LiberationSansNarrow-Bold.ttf",
    "NimbusSansNarrow-Bold.otf",
    "DejaVuSans-Bold.ttf",
];
const MEME: [&str; 4] = [
    "Anton-Regular.ttf",
    "Impact.ttf",
    "LiberationSansNarrow-Bold.ttf",
    "DejaVuSansCondensed-Bold.ttf",
];
fn search(dir: &Path, name: &str) -> Option<PathBuf> {
    let path = dir.join(name);
    if path.is_file() {
        return Some(path);
    }
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .find_map(|e| search(&e.path(), name))
}
fn lookup(names: &[&str]) -> Option<PathBuf> {
    names
        .iter()
        .find_map(|name| DIRS.iter().find_map(|d| search(Path::new(d), name)))
}
static CAPTION_PATH: LazyLock<Option<PathBuf>> = LazyLock::new(|| lookup(&CAPTION));
static MEME_PATH: LazyLock<Option<PathBuf>> = LazyLock::new(|| lookup(&MEME));
static EMOJI_PATH: LazyLock<Option<PathBuf>> = LazyLock::new(|| lookup(&["NotoColorEmoji.ttf"]));
pub fn font_path(style: &str) -> Option<&'static Path> {
    match style {
        "caption" => CAPTION_PATH.as_deref(),
        "meme" => MEME_PATH.as_deref(),
        _ => None,
    }
}
pub fn emoji_font_path() -> Option<&'static Path> {
    EMOJI_PATH.as_deref()
}

// Una lectura y un análisis de cada fuente por proceso. La de reserva es el subconjunto
// Aileron Regular de Pillow (Sora Sagano, «No Rights Reserved»).
struct FontData {
    bytes: LazyLock<Option<Vec<u8>>>,
    face: std::sync::OnceLock<Option<Face<'static>>>,
}
impl FontData {
    const fn new(read: fn() -> Option<Vec<u8>>) -> Self {
        Self {
            bytes: LazyLock::new(read),
            face: std::sync::OnceLock::new(),
        }
    }
    fn get(&'static self, fallback: bool) -> Option<&'static Face<'static>> {
        self.face
            .get_or_init(|| {
                let bytes = self.bytes.as_deref().or_else(|| {
                    fallback.then_some(include_bytes!("Aileron-Regular.ttf").as_slice())
                })?;
                Face::from_slice(bytes, 0)
            })
            .as_ref()
    }
}
static CAPTION_FONT: FontData = FontData::new(|| fs::read(font_path("caption")?).ok());
static MEME_FONT: FontData = FontData::new(|| fs::read(font_path("meme")?).ok());
static EMOJI_FONT: FontData = FontData::new(|| fs::read(emoji_font_path()?).ok());
static CUSTOM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"<a?(:[\p{L}\p{N}_]+:)\d+>").expect("regex de emoji personalizado")
});
static EMOJI: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
    r"[\x{1F1E6}-\x{1F1FF}]{2}|[#*0-9]\x{FE0F}?\x{20E3}",
    r"|\p{Extended_Pictographic}(?:\x{FE0F}|\p{Emoji_Modifier}|\x{200D}\p{Extended_Pictographic}\x{FE0F}?)*"
)).expect("regex de emojis")
});
pub fn clean_text(text: &str) -> String {
    py::strip(&CUSTOM.replace_all(text, "$1")).to_owned()
}
pub fn segments(text: &str) -> Vec<(bool, &str)> {
    let mut parts = Vec::new();
    let mut end = 0;
    for m in EMOJI.find_iter(text) {
        if m.start() > end {
            parts.push((false, &text[end..m.start()]))
        }
        parts.push((true, m.as_str()));
        end = m.end();
    }
    if end < text.len() {
        parts.push((false, &text[end..]))
    }
    parts
}
fn shape(face: &Face<'_>, text: &str, rtl: bool) -> rustybuzz::GlyphBuffer {
    let mut buf = UnicodeBuffer::new();
    buf.push_str(text);
    buf.set_direction(if rtl {
        Direction::RightToLeft
    } else {
        Direction::LeftToRight
    });
    buf.guess_segment_properties();
    rustybuzz::shape(face, &[], buf)
}
type EmojiCache = HashMap<(String, u32), Option<Arc<Pixmap>>>;
static CACHE: LazyLock<Mutex<EmojiCache>> = LazyLock::new(Default::default);
fn emoji_image(cluster: &str, size: u32) -> Option<Arc<Pixmap>> {
    let key = (cluster.to_owned(), size);
    if let Some(glyph) = CACHE.lock().get(&key) {
        return glyph.clone();
    }
    let image = decode_emoji(cluster, size).map(Arc::new);
    let mut cache = CACHE.lock();
    if cache.len() > 512 {
        cache.clear()
    }
    cache.insert(key, image.clone());
    image
}
fn decode_emoji(cluster: &str, size: u32) -> Option<Pixmap> {
    let face = EMOJI_FONT.get(false)?;
    let shaped = shape(face, cluster, false);
    let mut canvas = RgbaImage::new(109 * 3, 109 * 2);
    let mut x = 0.;
    for (glyph, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
        if let Some(bitmap) = face.glyph_raster_image(GlyphId(glyph.glyph_id as u16), 109) {
            let png = image::load_from_memory_with_format(bitmap.data, image::ImageFormat::Png)
                .ok()?
                .into_rgba8();
            image::imageops::overlay(
                &mut canvas,
                &png,
                x as i64 + bitmap.x as i64,
                101 - i64::from(bitmap.y) - i64::from(bitmap.height),
            );
        }
        x += pos.x_advance as f64 * 109. / face.units_per_em() as f64;
    }
    let (mut left, mut top, mut right, mut bottom) = (canvas.width(), canvas.height(), 0, 0);
    for (x, y, pixel) in canvas.enumerate_pixels() {
        if pixel[3] > 0 {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1)
        }
    }
    if right == 0 {
        return None;
    }
    let (w, h) = (right - left, bottom - top);
    let out_w = ((w as f64 * (size as f64 / h as f64)).round_ties_even() as u32).max(1);
    if out_w as u64 * size as u64 > MAX_PIXELS {
        return None;
    }
    let crop = image::imageops::crop_imm(&canvas, left, top, w, h).to_image();
    // Lanczos3 vectorizado con alfa, una sola vez por par emoji/tamaño.
    let src = ImageRef::new(w, h, crop.as_raw(), PixelType::U8x4).ok()?;
    let mut dst = Image::new(out_w, size, PixelType::U8x4);
    Resizer::new().resize(&src, &mut dst, None).ok()?;
    let mut pixmap = Pixmap::new(out_w, size)?;
    for (pixel, rgba) in pixmap
        .pixels_mut()
        .iter_mut()
        .zip(dst.buffer().as_chunks::<4>().0)
    {
        *pixel = tiny_skia::ColorU8::from_rgba(rgba[0], rgba[1], rgba[2], rgba[3]).premultiply();
    }
    Some(pixmap)
}
struct Outline<'a> {
    path: &'a mut PathBuilder,
    x: f32,
    y: f32,
    scale: f32,
}
impl OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path
            .move_to(self.x + x * self.scale, self.y - y * self.scale)
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path
            .line_to(self.x + x * self.scale, self.y - y * self.scale)
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        let s = self.scale;
        self.path.quad_to(
            self.x + a * s,
            self.y - b * s,
            self.x + x * s,
            self.y - y * s,
        )
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        let s = self.scale;
        self.path.cubic_to(
            self.x + a * s,
            self.y - b * s,
            self.x + c * s,
            self.y - d * s,
            self.x + x * s,
            self.y - y * s,
        )
    }
    fn close(&mut self) {
        self.path.close()
    }
}
struct Font {
    face: &'static Face<'static>,
    scale: f64,
    ascent: f64,
    line_height: u32,
    emoji_size: u32,
}
impl Font {
    fn new(style: &str, size: u32) -> Result<Self> {
        let face = match style {
            "caption" => CAPTION_FONT.get(true),
            "meme" => MEME_FONT.get(true),
            _ => None,
        }
        .ok_or_else(failed)?;
        let scale = size as f64 / face.units_per_em() as f64;
        let ascent = (face.ascender() as f64 * scale).ceil();
        let descent = (-f64::from(face.descender()) * scale).ceil();
        Ok(Self {
            face,
            scale,
            ascent,
            line_height: ((ascent + descent) * 1.08) as u32,
            emoji_size: ((size as f64 * 1.05).round_ties_even() as u32).max(8),
        })
    }
    fn layout(
        &self,
        text: &str,
        mut glyph: impl FnMut(GlyphId, f64, f64),
        mut emoji: impl FnMut(&Pixmap, f64),
    ) -> f64 {
        let mut x = 0.;
        for (is_emoji, part) in segments(text) {
            if is_emoji && let Some(image) = emoji_image(part, self.emoji_size) {
                emoji(&image, x);
                x += image.width() as f64 + self.emoji_size as f64 * 0.08;
                continue;
            }
            let mut run = |s: &str, rtl| {
                let shaped = shape(self.face, s, rtl);
                for (info, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
                    glyph(
                        GlyphId(info.glyph_id as u16),
                        x + pos.x_offset as f64 * self.scale,
                        pos.y_offset as f64 * self.scale,
                    );
                    // FreeType devuelve las medidas en unidades de 1/64 de píxel.
                    x += (pos.x_advance as f64 * self.scale * 64.).round() / 64.;
                }
            };
            if part.is_ascii() {
                run(part, false)
            } else {
                let bidi = BidiInfo::new(part, None);
                for para in &bidi.paragraphs {
                    let (levels, runs) = bidi.visual_runs(para, para.range.clone());
                    for range in runs {
                        let rtl = levels[range.start].is_rtl();
                        run(&part[range], rtl)
                    }
                }
            }
        }
        x
    }
    fn measure(&self, s: &str) -> f64 {
        self.layout(s, |_, _, _| {}, |_, _| {})
    }
    fn wrap(&self, text: &str, width: f64) -> Vec<String> {
        let mut lines = Vec::new();
        for paragraph in text.split('\n') {
            let mut current = String::new();
            for word in paragraph.split(py::space).filter(|w| !w.is_empty()) {
                let prev = current.len();
                if prev > 0 {
                    current.push(' ')
                }
                current.push_str(word);
                if self.measure(&current) <= width {
                    continue;
                }
                if prev > 0 {
                    current.truncate(prev);
                    lines.push(current);
                    current = word.into();
                }
                // Cortar por puntos de código. Evitar miles de composiciones para una URL larga.
                let mut rest = current.as_str();
                while rest.chars().nth(1).is_some() && self.measure(rest) > width {
                    let cuts: Vec<_> = rest.char_indices().skip(1).map(|(i, _)| i).collect();
                    let cut = if cuts.len() > 64 {
                        cuts[cuts
                            .partition_point(|&i| self.measure(&rest[..i]) <= width)
                            .saturating_sub(1)]
                    } else {
                        cuts.iter()
                            .rev()
                            .copied()
                            .find(|&i| self.measure(&rest[..i]) <= width)
                            .unwrap_or(cuts[0])
                    };
                    lines.push(rest[..cut].to_owned());
                    rest = &rest[cut..];
                }
                if rest.len() != current.len() {
                    current = rest.into()
                }
            }
            lines.push(current);
        }
        lines
    }
    fn draw_line(&self, image: &mut Pixmap, top: f64, text: &str, stroke: u32) {
        let start = image.width() as f64 / 2. - self.measure(text) / 2.;
        let baseline = top + self.ascent;
        let mut path = PathBuilder::new();
        self.layout(
            text,
            |id, x, y| {
                let mut outline = Outline {
                    path: &mut path,
                    x: (start + x) as f32,
                    y: (baseline - y) as f32,
                    scale: self.scale as f32,
                };
                self.face.outline_glyph(id, &mut outline);
            },
            |emoji, x| {
                let x = (start + x).round_ties_even().max(0.) as i32;
                let y = (baseline - emoji.height() as f64 * 0.88)
                    .round_ties_even()
                    .max(0.) as i32;
                image.draw_pixmap(
                    x,
                    y,
                    emoji.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            },
        );
        if let Some(path) = path.finish() {
            let mut paint = Paint::default();
            paint.set_color(Color::BLACK);
            if stroke > 0 {
                let border = Stroke {
                    width: 2. * stroke as f32,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                image.stroke_path(&path, &paint, &border, Transform::identity(), None);
                paint.set_color(Color::WHITE);
            }
            image.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
}
pub fn text_block(text: &str, style: &str, size: u32, width: f64) -> Result<(Vec<String>, u32)> {
    let font = Font::new(style, size)?;
    Ok((font.wrap(text, width), font.line_height))
}
pub fn measure(text: &str, style: &str, size: u32) -> Result<f64> {
    Ok(Font::new(style, size)?.measure(text))
}
fn canvas(w: u32, h: u32) -> Result<Pixmap> {
    if w as u64 * h as u64 > MAX_PIXELS {
        return Err(TagError::media(
            "La imagen es demasiado grande (más de 50 megapíxeles).",
        ));
    }
    Pixmap::new(w, h).ok_or_else(failed)
}
fn rgba(mut image: Pixmap) -> Result<RgbaImage> {
    // tiny-skia usa alfa premultiplicado; PNG requiere canales independientes.
    for pixel in image.data_mut().as_chunks_mut::<4>().0 {
        let alpha = pixel[3];
        if alpha != 0 && alpha != 255 {
            for value in &mut pixel[..3] {
                *value = ((*value as u32 * 255 + alpha as u32 / 2) / alpha as u32).min(255) as u8
            }
        }
    }
    RgbaImage::from_raw(image.width(), image.height(), image.take()).ok_or_else(failed)
}
pub fn caption_bar(width: u32, text: &str) -> Result<RgbaImage> {
    let size = (width / 10).max(14);
    let font = Font::new("caption", size)?;
    let lines = font.wrap(&clean_text(text), width as f64 * 0.92);
    let pad = size / 2;
    let height = even_up(
        font.line_height
            .saturating_mul(lines.len() as u32)
            .saturating_add(pad * 2)
            .max(2),
    );
    let mut image = canvas(width, height)?;
    image.fill(Color::WHITE);
    for (i, row) in lines.iter().enumerate() {
        font.draw_line(
            &mut image,
            pad as f64 + i as f64 * font.line_height as f64,
            row,
            0,
        )
    }
    rgba(image)
}
pub fn meme_overlay(width: u32, height: u32, top: &str, bottom: &str) -> Result<RgbaImage> {
    let mut image = canvas(width, height)?;
    for (s, at_top) in [(top, true), (bottom, false)] {
        let text = clean_text(s).to_uppercase();
        if text.is_empty() {
            continue;
        }
        let mut size = (width / 7).min(height / 5).max(14);
        let (font, lines) = loop {
            let font = Font::new("meme", size)?;
            let lines = font.wrap(&text, width as f64 * 0.94);
            if lines.len() as f64 * font.line_height as f64 <= height as f64 * 0.4 || size <= 12 {
                break (font, lines);
            }
            size = (size as f64 * 0.85) as u32;
        };
        let margin = (height / 40).max(4) as f64;
        let start = if at_top {
            margin
        } else {
            height as f64 - margin - font.line_height as f64 * lines.len() as f64
        };
        for (i, row) in lines.iter().enumerate() {
            font.draw_line(
                &mut image,
                start + i as f64 * font.line_height as f64,
                row,
                (size / 14).max(1),
            )
        }
    }
    rgba(image)
}
pub(crate) fn save(path: &Path, image: &RgbaImage) -> Result<()> {
    let mut file = BufWriter::new(File::create(path).map_err(io_error)?);
    // Intermedio: compresión rápida sin perder píxeles ni buscar el mejor filtro por fila.
    PngEncoder::new_with_quality(&mut file, CompressionType::Fast, FilterType::NoFilter)
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(io_error)?;
    file.flush().map_err(io_error)
}

/// Una sola línea centrada en una capa transparente para uwumedia.Painter.
pub fn caption_line(width: u32, height: u32, text: &str, size: u32) -> Result<RgbaImage> {
    let font = Font::new("caption", size)?;
    let mut layer = canvas(width, height)?;
    let top = (height as f64 - font.line_height as f64) / 2.;
    font.draw_line(&mut layer, top, text, (size / 16).max(1));
    rgba(layer)
}
