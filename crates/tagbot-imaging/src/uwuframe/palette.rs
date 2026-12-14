//! Paleta común y escritura del GIF de tagbot/uwuframe.py.
use crate::codec::Size;
use gif::{DisposalMethod, Encoder, Frame, Repeat};
use image::{RgbImage, RgbaImage};
use quantette::{ImageBuf, PaletteSize, Pipeline};
use std::borrow::Cow;

struct Palette {
    colors: Vec<[u8; 3]>,
    cache: Vec<u16>,
}

impl Palette {
    fn new(samples: impl Iterator<Item = impl AsRef<[u8]>>, transparent: bool) -> Option<Self> {
        let mut rgb = Vec::new();
        for sample in samples {
            let pixels = sample.as_ref().as_chunks::<4>().0;
            rgb.reserve(pixels.len() * 3);
            for pixel in pixels {
                if !transparent || pixel[3] != 0 {
                    rgb.extend_from_slice(&pixel[..3]);
                }
            }
        }
        if rgb.is_empty() {
            rgb.extend_from_slice(&[0; 3]);
        }
        let samples =
            ImageBuf::try_from(RgbImage::from_raw((rgb.len() / 3) as u32, 1, rgb)?).ok()?;
        let size = if transparent {
            PaletteSize::from_u8_clamped(255)
        } else {
            PaletteSize::MAX
        };
        let palette = Pipeline::new()
            .palette_size(size)
            .input_image(samples.as_ref())
            .output_srgb8_palette()?;
        let mut colors = Vec::new();
        if transparent {
            colors.push([0, 0, 0]);
        }
        colors.extend(
            palette
                .into_vec()
                .into_iter()
                .map(|p| [p.red, p.green, p.blue]),
        );
        // Se comparte la búsqueda de color entre todos los píxeles de la misma celda RGB.
        Some(Self {
            colors,
            cache: vec![u16::MAX; 1 << 18],
        })
    }

    fn indices(&mut self, image: &RgbaImage, clear: bool) -> Vec<u8> {
        let mut out = Vec::with_capacity(image.len() / 4);
        for pixel in image.pixels() {
            let [r, g, b, a] = pixel.0;
            if clear && a == 0 {
                out.push(0);
                continue;
            }
            let key = ((r as usize >> 2) << 12) | ((g as usize >> 2) << 6) | (b as usize >> 2);
            let index = &mut self.cache[key];
            if *index == u16::MAX {
                let mut best = i32::MAX;
                for (i, &[x, y, z]) in self.colors.iter().enumerate().skip(usize::from(clear)) {
                    let diff = |v: u8, t: u8| (v as i32 - t as i32).pow(2);
                    let distance = diff(r, x) + diff(g, y) + diff(b, z);
                    if distance < best {
                        *index = i as u16;
                        best = distance;
                        if best == 0 {
                            break;
                        }
                    }
                }
            }
            out.push(*index as u8);
        }
        out
    }
}

fn write(
    encoder: &mut Encoder<&mut Vec<u8>>,
    size: Size,
    previous: &[u8],
    current: &[u8],
    ms: u32,
    palette: Option<Vec<u8>>,
    color_count: usize,
) -> Option<()> {
    let clear = palette.is_some();
    let (w, h) = (size.0 as usize, size.1 as usize);
    let (mut left, mut top, mut right, mut bottom) = (0, 0, w, h);
    // Para fondos opacos basta codificar el rectángulo que cambió desde el fotograma anterior.
    if !clear && !previous.is_empty() {
        (left, top, right, bottom) = (w, h, 0, 0);
        for (row, (a, b)) in previous
            .chunks_exact(w)
            .zip(current.chunks_exact(w))
            .enumerate()
        {
            if a == b {
                continue;
            }
            top = top.min(row);
            bottom = row + 1;
            left = left.min(a.iter().zip(b).position(|(a, b)| a != b)?);
            right = right.max(a.iter().zip(b).rposition(|(a, b)| a != b)? + 1);
        }
    }
    let mut buffer = if left == 0 && right == w {
        Cow::Borrowed(&current[top * w..bottom * w])
    } else {
        let mut crop = Vec::with_capacity((right - left) * (bottom - top));
        for row in current[top * w..bottom * w].chunks_exact(w) {
            crop.extend_from_slice(&row[left..right]);
        }
        Cow::Owned(crop)
    };
    let mut transparent = clear.then_some(0);
    if !clear && !previous.is_empty() {
        // Pillow también hace transparentes los píxeles sin cambios *dentro*
        // del rectángulo. Así LZW no vuelve a comprimir el encaje del marco.
        // Keep conserva el fondo. Nunca sacrificar un color del delta.
        let rows = || {
            previous[top * w..bottom * w]
                .chunks_exact(w)
                .map(|row| &row[left..right])
        };
        let mut used = [false; 256];
        let mut unchanged = false;
        let width = right - left;
        for (line, old) in buffer.chunks_exact(width).zip(rows()) {
            for (&new, &prev) in line.iter().zip(old) {
                if new == prev {
                    unchanged = true;
                } else {
                    used[usize::from(new)] = true;
                }
            }
        }
        if unchanged && let Some(index) = used[..color_count].iter().position(|&v| !v) {
            transparent = Some(index as u8);
            for (line, old) in buffer.to_mut().chunks_exact_mut(width).zip(rows()) {
                for (new, &prev) in line.iter_mut().zip(old) {
                    if *new == prev {
                        *new = index as u8;
                    }
                }
            }
        }
    }
    let frame = Frame {
        width: (right - left) as u16,
        height: (bottom - top) as u16,
        left: left as u16,
        top: top as u16,
        delay: (ms / 10).try_into().ok()?,
        dispose: if clear {
            DisposalMethod::Background
        } else {
            DisposalMethod::Keep
        },
        transparent,
        palette,
        buffer,
        ..Frame::default()
    };
    encoder.write_frame(&frame).ok()
}

pub(super) fn encode(frames: Vec<(RgbaImage, u32)>, size: Size) -> Option<Vec<u8>> {
    let clear = frames.iter().any(|(im, _)| im.pixels().any(|p| p[3] < 128));
    let mut common = if clear {
        None
    } else {
        let step = (frames.len() / 8).max(1);
        Some(Palette::new(
            frames.iter().step_by(step).map(|(im, _)| im.as_raw()),
            false,
        )?)
    };
    let global = common.as_ref().map_or(&[][..], |p| p.colors.as_flattened());
    let color_count = global.len() / 3;
    let mut output = Vec::new();
    let mut encoder = Encoder::new(&mut output, size.0 as u16, size.1 as u16, global).ok()?;
    encoder.set_repeat(Repeat::Infinite).ok()?;
    let mut previous = Vec::new();
    let mut pending = Vec::new();
    let mut delay = 0u32;
    let mut local = None;
    for (image, ms) in frames {
        let (indices, palette) = match common.as_mut() {
            Some(p) => (p.indices(&image, false), None),
            None => {
                let mut p = Palette::new(std::iter::once(image.as_raw()), true)?;
                (p.indices(&image, true), Some(p.colors.into_flattened()))
            }
        };
        if indices == pending && local == palette {
            delay = delay.checked_add(ms)?;
            continue;
        }
        if !pending.is_empty() {
            write(
                &mut encoder,
                size,
                &previous,
                &pending,
                delay,
                local,
                color_count,
            )?;
            previous = pending;
        }
        pending = indices;
        local = palette;
        delay = ms;
    }
    write(
        &mut encoder,
        size,
        &previous,
        &pending,
        delay,
        local,
        color_count,
    )?;
    encoder.into_inner().ok()?;
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{AnimationDecoder, Rgba, codecs::gif::GifDecoder};
    use std::io::Cursor;

    #[test]
    fn opaque_delta_preserves_pixels_inside_the_changed_rectangle() {
        // Dos cambios alejados: entre ellos hay un fondo que no se debe volver a codificar.
        let a = RgbaImage::from_fn(80, 60, |x, y| Rgba([((x * y % 4) * 64) as u8, 0, 0, 255]));
        let mut b = a.clone();
        b.put_pixel(2, 3, Rgba([0, 255, 0, 255]));
        b.put_pixel(77, 57, Rgba([0, 255, 0, 255]));
        let data = encode(
            vec![(a.clone(), 80), (b.clone(), 90), (a.clone(), 70)],
            a.dimensions(),
        )
        .unwrap();
        let mut decoder = gif::Decoder::new(&*data).unwrap();
        assert!(
            decoder
                .read_next_frame()
                .unwrap()
                .unwrap()
                .transparent
                .is_none()
        );
        let delta = decoder.read_next_frame().unwrap().unwrap();
        let index = delta.transparent.unwrap();
        assert_eq!(delta.buffer.iter().filter(|&&i| i != index).count(), 2);
        let frames = GifDecoder::new(Cursor::new(data))
            .unwrap()
            .into_frames()
            .collect_frames()
            .unwrap();
        assert_eq!(frames.len(), 3);
        for (frame, expected) in frames.iter().zip([&a, &b, &a]) {
            assert_eq!(frame.buffer(), expected);
        }
    }
}
