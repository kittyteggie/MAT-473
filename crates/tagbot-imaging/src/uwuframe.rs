//! Port de tagbot/uwuframe.py. Marco rosa con esquinas fijas y puntilla repetida.
use crate::codec::{self, Header, Size};
use fast_image_resize::FilterType::{CatmullRom, Lanczos3};
use image::{
    ImageFormat, RgbaImage,
    imageops::{crop_imm, flip_vertical, replace},
};
use parking_lot::Mutex;
use std::{
    collections::VecDeque,
    sync::{Arc, LazyLock},
};

mod palette;
const COLUMNS: (u32, u32) = (250, 467);
const ROWS: (u32, u32) = (210, 330);
const LACE: f64 = (COLUMNS.1 - COLUMNS.0) as f64 / 2.0;
pub const MAX_SIDE: u32 = 2560;
pub const MAX_PIXELS: u64 = 50_000_000;
pub const GIF_SIDE: u32 = 480;
pub const GIF_FRAMES: usize = 150;
pub const MAX_GIF_PIXELS: u64 = 400_000_000;

type Cache = VecDeque<(Size, Arc<RgbaImage>)>;
// El PNG es fijo. Se decodifica una vez y se conservan las ocho medidas más recientes.
static FRAME: LazyLock<Option<RgbaImage>> = LazyLock::new(|| {
    image::load_from_memory(include_bytes!("../assets/uwu-frame.png"))
        .ok()
        .map(|im| im.into_rgba8())
});
static CACHE: Mutex<Cache> = Mutex::new(VecDeque::new());

fn stretch(frame: &RgbaImage, extra: f64) -> Option<RgbaImage> {
    let (w, h) = frame.dimensions();
    let (start, end) = COLUMNS;
    let width = end - start;
    let times = (extra / LACE).round_ties_even() as u32;
    let extra = extra.round_ties_even() as u32;
    let mut strip = RgbaImage::new(width + (times as f64 * LACE).round_ties_even() as u32, h);
    let piece = crop_imm(frame, start, 0, width, h).to_image();
    for i in 0..times / 2 + 2 {
        replace(&mut strip, &piece, (i * width).into(), 0);
    }
    let middle = codec::rgba_resize(&strip, (width + extra, h), CatmullRom)?;
    let mut result = RgbaImage::new(w + extra, h);
    replace(&mut result, frame, 0, 0);
    replace(&mut result, &middle, start.into(), 0);
    replace(
        &mut result,
        &crop_imm(frame, end, 0, w - end, h).to_image(),
        (end + extra).into(),
        0,
    );
    Some(result)
}

fn lengthen(frame: &RgbaImage, extra: f64) -> Option<RgbaImage> {
    let (w, h) = frame.dimensions();
    let (start, end) = ROWS;
    let height = end - start;
    let pairs = (extra / (2 * height) as f64).round_ties_even() as u32;
    let extra = extra.round_ties_even() as u32;
    let piece = crop_imm(frame, 0, start, w, height).to_image();
    let flipped = flip_vertical(&piece);
    let mut strip = RgbaImage::new(w, height * (1 + 2 * pairs));
    for i in 0..=2 * pairs {
        replace(
            &mut strip,
            if i % 2 == 0 { &piece } else { &flipped },
            0,
            (i * height).into(),
        );
    }
    let middle = codec::rgba_resize(&strip, (w, height + extra), CatmullRom)?;
    let mut result = RgbaImage::new(w, h + extra);
    replace(&mut result, frame, 0, 0);
    replace(&mut result, &middle, 0, start.into());
    replace(
        &mut result,
        &crop_imm(frame, 0, end, w, h - end).to_image(),
        0,
        (end + extra).into(),
    );
    Some(result)
}

/// Bloquea. Devuelve una referencia compartida al marco de la medida indicada.
pub fn frame_for(width: u32, height: u32) -> Option<Arc<RgbaImage>> {
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_PIXELS {
        return None;
    }
    let size = (width, height);
    {
        let mut cache = CACHE.lock();
        if let Some(pos) = cache.iter().position(|(s, _)| *s == size) {
            let item = cache.remove(pos)?;
            let result = item.1.clone();
            cache.push_front(item);
            return Some(result);
        }
    }
    // No bloquear el resto de los tamaños mientras se construye este.
    let frame = FRAME.as_ref()?;
    let ratio = width as f64 / height as f64;
    let (w, h) = (frame.width() as f64, frame.height() as f64);
    // Más allá de 6:1 se deforma un poco para no crear un marco de miles de píxeles.
    let base = if ratio > w / h {
        stretch(frame, ratio.min(6.0) * h - w)?
    } else {
        lengthen(frame, w / ratio.max(1.0 / 6.0) - h)?
    };
    let result = Arc::new(codec::rgba_resize(&base, size, Lanczos3)?);
    let mut cache = CACHE.lock();
    cache.push_front((size, result.clone()));
    cache.truncate(8);
    Some(result)
}

pub fn fit((w, h): Size, side: u32) -> Size {
    let scale = (side as f64 / w.max(h) as f64).min(1.0);
    let edge = |v| ((v as f64 * scale).round_ties_even() as u32).max(1);
    (edge(w), edge(h))
}

/// El pintor puede tapar texto antes del marco y escribir encima para que se lea.
pub trait Paint {
    fn paint(&self, image: &mut RgbaImage, index: usize, count: usize);
    fn write(&self, _image: &mut RgbaImage, _index: usize, _count: usize) {}
}

impl<F: Fn(&mut RgbaImage, usize, usize)> Paint for F {
    fn paint(&self, image: &mut RgbaImage, index: usize, count: usize) {
        self(image, index, count)
    }
}

fn composite(image: &mut RgbaImage, frame: &RgbaImage) {
    // El centro del marco es transparente. Allí no hay que mezclar ningún canal.
    for (dst, src) in image.pixels_mut().zip(frame.pixels()) {
        let a = u32::from(src[3]);
        if a == 0 {
            continue;
        }
        if a == 255 || dst[3] == 0 {
            *dst = *src;
            continue;
        }
        let bg = u32::from(dst[3]) * (255 - a);
        let alpha = a * 255 + bg;
        for c in 0..3 {
            dst[c] =
                ((u32::from(src[c]) * a * 255 + u32::from(dst[c]) * bg + alpha / 2) / alpha) as u8;
        }
        dst[3] = ((alpha + 127) / 255) as u8;
    }
}

struct Render<'a> {
    limit: usize,
    paint: Option<&'a dyn Paint>,
    frame: bool,
}

pub type Output = (Vec<u8>, &'static str);

impl Render<'_> {
    fn framed(
        &self,
        image: &RgbaImage,
        size: Size,
        index: usize,
        count: usize,
    ) -> Option<RgbaImage> {
        let mut picture = if size == image.dimensions() {
            image.clone()
        } else {
            codec::rgba_resize(image, size, Lanczos3)?
        };
        if let Some(paint) = self.paint {
            paint.paint(&mut picture, index, count);
        }
        if picture.dimensions() != size {
            return None;
        }
        if self.frame {
            composite(&mut picture, frame_for(size.0, size.1)?.as_ref());
        }
        if let Some(paint) = self.paint {
            paint.write(&mut picture, index, count);
        }
        (picture.dimensions() == size).then_some(picture)
    }

    fn still(&self, data: &[u8], mut side: u32) -> Option<Output> {
        let image = codec::decode(data, true)?.into_rgba8();
        let clear = image.pixels().any(|p| p[3] < 255);
        for _ in 0..5 {
            let size = fit(image.dimensions(), side);
            let result = self.framed(&image, size, 0, 1)?;
            let (out, ext) = if clear {
                (codec::png(&result, 6)?, "png")
            } else {
                (
                    codec::jpeg(&result, size, jpeg_encoder::ColorType::Rgba, 92, false)?,
                    "jpg",
                )
            };
            if out.len() <= self.limit {
                return Some((out, ext));
            }
            side = size.0.max(size.1) * 2 / 3;
        }
        None
    }

    fn animation(&self, data: &[u8], header: &Header) -> Option<Output> {
        let count = header.count;
        let picks: Vec<_> = (0..count).step_by(count.div_ceil(GIF_FRAMES)).collect();
        let mut side = GIF_SIDE;
        for _ in 0..4 {
            let size = fit(header.size, side);
            let mut frames = Vec::with_capacity(picks.len());
            header.visit(data, &picks, |index, image, ms| {
                frames.push((self.framed(image, size, index, count)?, ms));
                Some(())
            })?;
            let out = palette::encode(frames, size)?;
            if out.len() <= self.limit {
                return Some((out, "gif"));
            }
            side = size.0.max(size.1) * 2 / 3;
        }
        None
    }
}

/// Bloquea. Añade el marco al tamaño habitual, conservando la animación cuando cabe.
pub fn add_frame(data: &[u8], limit: usize) -> Option<Output> {
    add_frame_with(data, limit, None, true, MAX_SIDE)
}

/// Bloquea. El límite de lado personalizado solo afecta a imágenes fijas.
pub fn add_frame_with(
    data: &[u8],
    limit: usize,
    paint: Option<&dyn Paint>,
    frame: bool,
    side: u32,
) -> Option<Output> {
    let header = Header::read(data)?;
    if header.pixels() > MAX_PIXELS {
        return None;
    }
    let render = Render {
        limit,
        paint,
        frame,
    };
    if header.count > 1
        && matches!(
            header.format,
            ImageFormat::Gif | ImageFormat::Png | ImageFormat::WebP
        )
        && header.pixels() <= MAX_GIF_PIXELS / header.count as u64
    {
        render.animation(data, &header)
    } else {
        render.still(data, side)
    }
}

/// Para el lector de uwumedia.py. Recorre también los cuadros no elegidos para
/// detectar diapositivas y errores de decodificación antes de devolver el original.
pub fn visit_frames(
    data: &[u8],
    mut visit: impl FnMut(usize, usize, &RgbaImage, u32) -> Option<()>,
) -> Option<()> {
    let h = Header::read(data)?;
    if h.pixels() > MAX_PIXELS || h.pixels() > MAX_GIF_PIXELS / h.count as u64 {
        return None;
    }
    if h.count == 1 {
        return visit(0, 1, &codec::decode(data, true)?.into_rgba8(), 100);
    }
    // Incluso un GIF diminuto podría pedir un vector de índices de varios GB.
    if h.count > 100_000 {
        return None;
    }
    let all = (0..h.count).collect::<Vec<_>>();
    h.visit(data, &all, |i, frame, ms| visit(i, h.count, frame, ms))
}
