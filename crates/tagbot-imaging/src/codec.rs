//! Lectura, tamaños y codificación de images.py, chat/media.py y uwuframe.py.
use fast_image_resize::{FilterType, ResizeAlg, ResizeOptions, Resizer};
use gif::{DecodeOptions, DisposalMethod, streaming_decoder::FrameDecoder};
use image::{
    AnimationDecoder, DynamicImage, GenericImageView, ImageDecoder, ImageFormat, ImageReader, Rgba,
    RgbaImage,
    codecs::{png::PngDecoder, webp::WebPDecoder},
};
use std::io::Cursor;

pub type Size = (u32, u32);

/// Pillow elige el entero que menos cambia la proporción, con preferencia por el inferior.
pub fn thumbnail((w, h): Size, (x, y): Size) -> Size {
    if x >= w && y >= h {
        return (w, h);
    }
    fn nearest(n: f64, key: impl Fn(f64) -> f64) -> u32 {
        let (low, high) = (n.floor(), n.ceil());
        let chosen = if key(low) <= key(high) { low } else { high };
        (chosen as u32).max(1)
    }
    let aspect = w as f64 / h as f64;
    if x as f64 / y as f64 >= aspect {
        (
            nearest(y as f64 * aspect, |n| (aspect - n / y as f64).abs()),
            y,
        )
    } else {
        (
            x,
            nearest(x as f64 / aspect, |n| {
                if n == 0.0 {
                    0.0
                } else {
                    (aspect - x as f64 / n).abs()
                }
            }),
        )
    }
}

/// Evita copiar el JPEG completo en ImageReader cuando solo necesitamos su tamaño.
pub fn dimensions(data: &[u8], format: ImageFormat) -> Option<Size> {
    if format == ImageFormat::Jpeg {
        let options = zune_core::options::DecoderOptions::default()
            .set_strict_mode(false)
            .set_max_width(u16::MAX as usize)
            .set_max_height(u16::MAX as usize);
        let mut decoder = zune_jpeg::JpegDecoder::new_with_options(
            zune_core::bytestream::ZCursor::new(data),
            options,
        );
        decoder.decode_headers().ok()?;
        let (w, h) = decoder.dimensions()?;
        Some((w as u32, h as u32))
    } else {
        ImageReader::with_format(Cursor::new(data), format)
            .into_dimensions()
            .ok()
    }
}

pub fn indexed(data: &[u8]) -> bool {
    crate::images::is_gif(data)
        || (data.starts_with(b"\x89PNG")
            && (data.get(25) == Some(&3) || data.get(24..26) == Some(&[1, 0])))
}

pub fn gif_alpha(data: &[u8]) -> Option<bool> {
    Some(
        gif::Decoder::new(data)
            .ok()?
            .next_frame_info()
            .ok()??
            .transparent
            .is_some(),
    )
}

// SIMD con alfa premultiplicado. Pillow fuerza vecino más cercano en los modos P y 1.
pub fn resize(image: &mut DynamicImage, size: Size, indexed: bool) -> Option<()> {
    if image.dimensions() != size {
        let mut result = DynamicImage::new(size.0, size.1, image.color());
        let algorithm = if indexed {
            ResizeAlg::Nearest
        } else {
            ResizeAlg::Convolution(FilterType::Lanczos3)
        };
        Resizer::new()
            .resize(
                image,
                &mut result,
                &ResizeOptions::new().resize_alg(algorithm),
            )
            .ok()?;
        *image = result;
    }
    Some(())
}

pub fn rgba_resize(image: &RgbaImage, size: Size, filter: FilterType) -> Option<RgbaImage> {
    let mut result = RgbaImage::new(size.0, size.1);
    Resizer::new()
        .resize(
            image,
            &mut result,
            &ResizeOptions::new().resize_alg(ResizeAlg::Convolution(filter)),
        )
        .ok()?;
    Some(result)
}

pub fn decode(data: &[u8], transpose: bool) -> Option<DynamicImage> {
    let mut decoder = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    // Pillow rechaza por defecto las imágenes de más de 2 × MAX_IMAGE_PIXELS.
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 178_956_970 {
        return None;
    }
    if crate::images::is_gif(data) {
        // Un primer fotograma parcial sin transparencia deja visible el color 0 de su paleta.
        // Reutilizar el compositor evita que el decodificador genérico lo convierta en alfa cero.
        let canvas = visit_gif(data, (w, h), &[0], true, &[0], |_, _, _| Some(()))?;
        return Some(DynamicImage::ImageRgba8(canvas));
    }
    let orientation = transpose.then(|| decoder.orientation().ok()).flatten();
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(orientation) = orientation {
        picture.apply_orientation(orientation);
    }
    Some(picture)
}

pub fn png(image: &RgbaImage, level: u8) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, image.width(), image.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_deflate_compression(png::DeflateCompression::Level(level));
    encoder.write_header().ok()?.write_image_data(image).ok()?;
    Some(out)
}

pub fn jpeg(
    pixels: &[u8],
    (w, h): Size,
    color: jpeg_encoder::ColorType,
    quality: u8,
    optimize: bool,
) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut out, quality);
    encoder.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_2);
    encoder.set_optimized_huffman_tables(optimize);
    // Las tablas óptimas producen barridos separados. En modo secuencial zune-jpeg solo lee el primero.
    if optimize && matches!(color, jpeg_encoder::ColorType::Rgb) {
        encoder.set_progressive_scans(2);
    }
    encoder
        .encode(pixels, w.try_into().ok()?, h.try_into().ok()?, color)
        .ok()?;
    Some(out)
}

pub struct Header {
    pub size: Size,
    pub count: usize,
    pub format: ImageFormat,
    poster: bool,
    // Solo los GIF necesitan consultar todos los descriptores antes de poder elegir los fotogramas.
    delays: Vec<u16>,
    independent: bool,
}

fn duration(ms: u32) -> u32 {
    if ms == 0 { 100 } else { ms }
}

fn gif_reader(data: &[u8]) -> Option<gif::Decoder<&[u8]>> {
    let mut options = DecodeOptions::new();
    options.skip_frame_decoding(true);
    options.check_frame_consistency(true);
    options.read_info(data).ok()
}

impl Header {
    pub fn read(data: &[u8]) -> Option<Self> {
        let format = image::guess_format(data).ok()?;
        let mut count = 1;
        let mut poster = false;
        let mut delays = Vec::new();
        let mut independent = true;
        let size = match format {
            ImageFormat::Gif => {
                let mut reader = gif_reader(data)?;
                count = 0;
                let full = (reader.width(), reader.height());
                while let Some(frame) = reader.next_frame_info().ok()? {
                    count += 1;
                    independent &=
                        frame.transparent.is_none() && (frame.width, frame.height) == full;
                    delays.push(frame.delay);
                }
                (reader.width().into(), reader.height().into())
            }
            ImageFormat::Png => {
                let reader = png::Decoder::new(Cursor::new(data)).read_info().ok()?;
                let info = reader.info();
                if let Some(animation) = info.animation_control {
                    // La portada de un APNG cuenta en Pillow, pero image la omite del iterador.
                    poster = info.frame_control.is_none();
                    count = animation.num_frames as usize + usize::from(poster);
                }
                (info.width, info.height)
            }
            ImageFormat::WebP => {
                let decoder = image_webp::WebPDecoder::new(Cursor::new(data)).ok()?;
                count = decoder.num_frames().max(1) as usize;
                decoder.dimensions()
            }
            _ => dimensions(data, format)?,
        };
        if count == 0 || size.0 == 0 || size.1 == 0 {
            return None;
        }
        Some(Self {
            size,
            count,
            format,
            poster,
            delays,
            independent,
        })
    }

    pub fn pixels(&self) -> u64 {
        u64::from(self.size.0) * u64::from(self.size.1)
    }

    pub fn chat_ms(&self, data: &[u8]) -> Option<u64> {
        match self.format {
            ImageFormat::Gif => Some(
                self.delays
                    .iter()
                    .map(|&d| u64::from(duration(u32::from(d) * 10).max(20)))
                    .sum(),
            ),
            // WebP no da la duración hasta load(). El chat la consulta antes, al elegir la muestra.
            ImageFormat::WebP => Some(self.count as u64 * 100),
            ImageFormat::Png => {
                let mut chunks = data.get(8..)?;
                let mut total = if self.poster { 100 } else { 0 };
                while !chunks.is_empty() {
                    let len = u32::from_be_bytes(chunks.get(..4)?.try_into().ok()?) as usize;
                    match chunks.get(4..8)? {
                        b"fcTL" => {
                            let numerator =
                                u16::from_be_bytes(chunks.get(28..30)?.try_into().ok()?);
                            let denominator =
                                u16::from_be_bytes(chunks.get(30..32)?.try_into().ok()?);
                            let ms = 1000 * u32::from(numerator) / duration(denominator.into());
                            total += u64::from(duration(ms).max(20));
                        }
                        b"IEND" => break,
                        _ => {}
                    }
                    chunks = chunks.get(12 + len..)?;
                }
                Some(total)
            }
            _ => None,
        }
    }

    /// Visita solo la muestra, sin guardar la animación entera en memoria.
    pub fn visit(
        &self,
        data: &[u8],
        picks: &[usize],
        mut visit: impl FnMut(usize, &RgbaImage, u32) -> Option<()>,
    ) -> Option<()> {
        if self.format == ImageFormat::Gif {
            return visit_gif(
                data,
                self.size,
                &self.delays,
                self.independent,
                picks,
                visit,
            )
            .map(drop);
        }
        let mut index = 0;
        let mut ms = 0u32;
        let mut selected = None;
        if self.poster {
            selected = Some((0, decode(data, false)?.into_rgba8()));
            ms = 100;
            index += 1;
        }
        let frames = match self.format {
            ImageFormat::Png => PngDecoder::new(Cursor::new(data))
                .ok()?
                .apng()
                .ok()?
                .into_frames(),
            ImageFormat::WebP => WebPDecoder::new(Cursor::new(data)).ok()?.into_frames(),
            _ => return None,
        };
        for frame in frames {
            let frame = frame.ok()?;
            let (num, den) = frame.delay().numer_denom_ms();
            if picks.binary_search(&index).is_ok() {
                if let Some((i, picture)) = selected.take() {
                    visit(i, &picture, ms)?;
                }
                selected = Some((index, frame.into_buffer()));
                ms = 0;
            }
            ms = ms.checked_add(duration(num / den))?;
            index += 1;
        }
        if let Some((i, picture)) = selected {
            visit(i, &picture, ms)?;
        }
        (index == self.count).then_some(())
    }
}

fn visit_gif(
    data: &[u8],
    (w, h): Size,
    delays: &[u16],
    independent: bool,
    picks: &[usize],
    mut visit: impl FnMut(usize, &RgbaImage, u32) -> Option<()>,
) -> Option<RgbaImage> {
    let mut reader = gif_reader(data)?;
    let bg = reader.bg_color().unwrap_or(0);
    let global = reader.global_palette().map(<[u8]>::to_vec);
    let mut decoder = FrameDecoder::new(DecodeOptions::new());
    let mut canvas = RgbaImage::new(w, h);
    let mut pixels = Vec::new();
    let mut selected = picks.iter().copied().peekable();
    let mut transparent = false;
    for i in 0..delays.len() {
        let frame = reader.read_next_frame().ok()??;
        let picked = selected.next_if_eq(&i).is_some();
        let (x, y, fw, fh) = (
            frame.left as u32,
            frame.top as u32,
            frame.width as u32,
            frame.height as u32,
        );
        if fw == 0 || fh == 0 || x + fw > w || y + fh > h {
            return None;
        }
        let palette = frame.palette.as_deref().or(global.as_deref())?;
        let color = |idx: usize| {
            let rgb = palette.get(3 * idx..3 * idx + 3).unwrap_or(&[0, 0, 0]);
            Rgba([rgb[0], rgb[1], rgb[2], 255])
        };
        if i == 0 {
            transparent = frame.transparent.is_some();
            if !transparent && (fw, fh) != (w, h) {
                canvas.pixels_mut().for_each(|p| *p = color(0));
            }
        }
        let restore = frame.dispose == DisposalMethod::Previous && (i > 0 || transparent);
        let clear = frame.dispose == DisposalMethod::Background;
        // Los fotogramas descartados con disposición 2 o 3 no aportan píxeles al siguiente.
        if picked || (!independent && !restore && !clear && selected.peek().is_some()) {
            let previous = (restore && selected.peek().is_some()).then(|| canvas.clone());
            pixels.resize((fw * fh) as usize, 0);
            decoder
                .decode_lzw_encoded_frame_into_buffer(frame, &mut pixels)
                .ok()?;
            for (row, src) in pixels.chunks_exact(fw as usize).enumerate() {
                let start = ((y + row as u32) * w + x) as usize * 4;
                let dst = &mut canvas.as_mut()[start..start + fw as usize * 4];
                for (p, &idx) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src) {
                    if Some(idx) != frame.transparent {
                        p.copy_from_slice(&color(idx.into()).0);
                    }
                }
            }
            if picked {
                // Sumar los descartados aquí evita clonar el lienzo a la espera de sus duraciones.
                let end = selected.peek().copied().unwrap_or(delays.len());
                let ms = delays[i..end]
                    .iter()
                    .try_fold(0u32, |sum, &d| sum.checked_add(duration(u32::from(d) * 10)))?;
                visit(i, &canvas, ms)?;
                if selected.peek().is_none() {
                    return Some(canvas);
                }
            }
            if let Some(previous) = previous {
                canvas = previous;
            }
        }
        if clear && !independent {
            let fill = if transparent || frame.transparent.is_some() {
                Rgba([0; 4])
            } else {
                color(bg)
            };
            for row in y..y + fh {
                for col in x..x + fw {
                    canvas.put_pixel(col, row, fill);
                }
            }
        }
    }
    None
}
