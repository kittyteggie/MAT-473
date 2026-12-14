//! Port de tagbot/chat/media.py. Imágenes y cuadrículas de fotogramas para el chat.
use crate::{
    codec::{self, Header, Size},
    images::{is_gif, sniff_image},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use bytes::Bytes;
use fast_image_resize::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat, Rgb, RgbImage, RgbaImage};
use jpeg_encoder::ColorType;

pub const API_LIMIT: usize = 5_000_000;
pub const MAX_SOURCE: usize = 20_000_000;
pub const MAX_SIDE: u32 = 2576;
pub const MAX_AREA: u64 = 4784 * 28 * 28;
pub const BIG_FILE: usize = 2_000_000;
pub const FRAME_SIDE: u32 = 512;
pub const MAX_PIXELS: u64 = 60_000_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    pub data_url: String,
    pub note: String,
}

pub fn sniff(data: &[u8]) -> Option<&'static str> {
    if is_gif(data) {
        Some("image/gif")
    } else {
        sniff_image(data)
    }
}

pub fn as_data_url(mime: &str, data: &[u8]) -> String {
    // Escribir directamente en la URL evita una copia completa de la cadena base64.
    let mut url = String::with_capacity(13 + mime.len() + 4 * data.len().div_ceil(3));
    url.push_str("data:");
    url.push_str(mime);
    url.push_str(";base64,");
    STANDARD.encode_string(data, &mut url);
    url
}

pub fn fit_size((w, h): Size) -> Size {
    let scale =
        (MAX_SIDE as f64 / w.max(h) as f64).min((MAX_AREA as f64 / (w as f64 * h as f64)).sqrt());
    if scale >= 1.0 {
        return (w, h);
    }
    let side = |n: u32| ((n as f64 * scale) as u32).max(1);
    codec::thumbnail((w, h), (side(w), side(h)))
}

/// Bloquea. Reducción en el sitio al tamaño aprovechable por el modelo.
pub fn fit(image: &mut DynamicImage) -> Option<()> {
    codec::resize(image, fit_size(image.dimensions()), false)
}

fn paste(sheet: &mut RgbImage, image: &RgbaImage, x: u32, y: u32) {
    for (col, row, pixel) in image.enumerate_pixels() {
        let [r, g, b, a] = pixel.0;
        let blend = |v| 255 - (((255 - u16::from(v)) * u16::from(a) + 127) / 255) as u8;
        sheet.put_pixel(x + col, y + row, Rgb([blend(r), blend(g), blend(b)]));
    }
}

fn jpeg(image: DynamicImage, qualities: &[u8]) -> Option<Vec<u8>> {
    let size = image.dimensions();
    let (pixels, color) = match image {
        DynamicImage::ImageRgb8(rgb) => (rgb.into_raw(), ColorType::Rgb),
        DynamicImage::ImageLuma8(gray) => (gray.into_raw(), ColorType::Luma),
        _ => {
            let mut rgb = RgbImage::new(size.0, size.1);
            paste(&mut rgb, &image.into_rgba8(), 0, 0);
            (rgb.into_raw(), ColorType::Rgb)
        }
    };
    let mut data = Vec::new();
    for &quality in qualities {
        data = codec::jpeg(&pixels, size, color, quality, true)?;
        if data.len() <= API_LIMIT {
            break;
        }
    }
    Some(data)
}

fn grid(header: &Header, data: &[u8], label: &str) -> Option<Picture> {
    let frames = header.count;
    let total = header.chat_ms(data)?;
    let wanted = frames.min(if frames <= 24 || total <= 3000 { 4 } else { 6 });
    let picks: Vec<_> = (0..wanted)
        .map(|i| ((i * (frames - 1)) as f64 / (wanted - 1) as f64).round_ties_even() as usize)
        .collect();
    let cols = if wanted <= 4 { 2 } else { 3 };
    let rows = (wanted as u32).div_ceil(cols);
    let size = codec::thumbnail(header.size, (FRAME_SIDE, FRAME_SIDE));
    let (w, h) = size;
    let mut sheet = RgbImage::from_pixel(cols * (w + 6) - 6, rows * (h + 6) - 6, Rgb([255; 3]));
    let mut n = 0;
    header.visit(data, &picks, |_, picture, _| {
        let small;
        let frame = if size != picture.dimensions() {
            small = codec::rgba_resize(picture, size, FilterType::CatmullRom)?;
            &small
        } else {
            picture
        };
        paste(
            &mut sheet,
            frame,
            (n % cols) * (w + 6),
            (n / cols) * (h + 6),
        );
        n += 1;
        Some(())
    })?;
    let kind = if header.format == ImageFormat::Gif {
        "GIF animado"
    } else {
        "Imagen animada"
    };
    let suffix = if label.is_empty() {
        String::new()
    } else {
        format!(" ({label})")
    };
    let seconds = total as f64 / 1000.0;
    let note = format!(
        "{kind}{suffix}: {frames} fotogramas, {seconds:.1} s. Se muestran {wanted} en orden, en una cuadrícula de {cols}×{rows} (de izquierda a derecha y de arriba abajo); es una sola animación, no imágenes distintas."
    );
    let bytes = jpeg(sheet.into(), &[85, 70, 55])?;
    Some(Picture {
        data_url: as_data_url("image/jpeg", &bytes),
        note,
    })
}

/// Bloquea. Devuelve None ante formatos desconocidos, archivos dañados o bombas de descompresión.
pub fn prepare(data: &[u8], label: &str) -> Option<Picture> {
    let mime = sniff(data)?;
    let header = Header::read(data)?;
    if header.count > 1 {
        if header.pixels() > MAX_PIXELS / header.count as u64 {
            return None;
        }
        return grid(&header, data, label);
    }
    if header.pixels() > MAX_PIXELS * 4 {
        return None;
    }
    let (w, h) = header.size;
    let data_url = if data.len() <= BIG_FILE
        && w.max(h) <= MAX_SIDE
        && header.pixels() <= MAX_AREA
        && mime != "image/gif"
    {
        as_data_url(mime, data)
    } else {
        // A diferencia de shrink, el chat no cambia la orientación EXIF.
        let mut image = codec::decode(data, false)?;
        codec::resize(&mut image, fit_size(header.size), codec::indexed(data))?;
        as_data_url("image/jpeg", &jpeg(image, &[90, 80, 70, 55])?)
    };
    Some(Picture {
        data_url,
        note: String::new(),
    })
}

/// Ejecuta prepare fuera del bucle de eventos.
pub async fn prepare_async(data: impl Into<Bytes>, label: impl Into<String>) -> Option<Picture> {
    let (data, label) = (data.into(), label.into());
    tokio::task::spawn_blocking(move || prepare(&data, &label))
        .await
        .ok()?
}
