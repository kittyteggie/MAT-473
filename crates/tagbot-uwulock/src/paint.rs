//! uwumedia.py: tapar el texto antes del marco y escribir encima después.
use crate::ocr::{Reading, resize};
use fast_image_resize::FilterType;
use image::{
    RgbaImage,
    imageops::{self, crop_imm, overlay, replace},
};
use tagbot_imaging::uwuframe::Paint;
use tagbot_media::text::{caption_line, measure};
use tagbot_uwu::seal_short;

pub struct Pixelated;
impl Paint for Pixelated {
    fn paint(&self, im: &mut RgbaImage, _: usize, _: usize) {
        let (w, h) = im.dimensions();
        let scale = 14. / w.max(h) as f64;
        let side = |v| ((v as f64 * scale).round_ties_even() as u32).max(1);
        if let Some(small) = resize(im, (side(w), side(h)), FilterType::Box) {
            *im = imageops::resize(&small, w, h, imageops::FilterType::Nearest)
        } else {
            im.fill(0)
        }
    }
}

type Rect = (u32, u32, u32, u32);
fn pixels(area: [f64; 4], (width, height): (u32, u32)) -> Rect {
    let [x1, y1, x2, y2] = area;
    let h = height as f64;
    let w = width as f64;
    let tall = (y2 - y1) * h;
    let left = ((x1 * w - tall * 0.3 - 2.) as u32).min(width - 1);
    let top = ((y1 * h - tall * 0.22 - 2.) as u32).min(height - 1);
    let right = ((x2 * w + tall * 0.3 + 2.).ceil() as u32).clamp(left + 1, width);
    let bottom = ((y2 * h + tall * 0.22 + 2.).ceil() as u32).clamp(top + 1, height);
    (left, top, right - left, bottom - top)
}
fn cover(im: &mut RgbaImage, (x, y, w, h): Rect) {
    let edges = RgbaImage::from_fn(w, 2, |i, j| {
        *im.get_pixel(x + i, if j == 0 { y } else { y + h - 1 })
    });
    let fill = resize(&edges, ((w / 24).clamp(1, 6), 2), FilterType::Box)
        .and_then(|soft| resize(&soft, (w, h), FilterType::CatmullRom))
        .unwrap_or_else(|| RgbaImage::new(w, h));
    replace(im, &fill, x.into(), y.into());
}
fn write(im: &mut RgbaImage, (x, y, w, h): Rect, text: &str) {
    let mut size = ((h as f64 * 0.72).round_ties_even() as u32).max(8);
    if let Ok(width) = measure(text, "caption", size)
        && width > w as f64 * 0.96
    {
        size = ((size as f64 * w as f64 * 0.96 / width) as u32).max(7);
    }
    let Ok(mut line) = caption_line(w, h, text, size) else {
        return;
    };
    let (mut lum, mut alpha) = (0u64, 0u64);
    for j in y..y + h {
        for i in x..x + w {
            let p = im.get_pixel(i, j);
            lum += 299 * u64::from(p[0]) + 587 * u64::from(p[1]) + 114 * u64::from(p[2]);
            alpha += u64::from(p[3]);
        }
    }
    let n = u64::from(w) * u64::from(h);
    if alpha > 200 * n && lum > 140_000 * n {
        for p in line.pixels_mut() {
            if p[0] == p[1] && p[1] == p[2] {
                for k in 0..3 {
                    p[k] = 255 - ((u16::from(p[k]) * if k == 2 { 230 } else { 235 }) / 255) as u8;
                }
            }
        }
    }
    overlay(im, &line, x.into(), y.into());
}

pub struct Painter(Reading);
impl Painter {
    pub fn new(mut reading: Reading, mode: &str) -> Self {
        for frame in &mut reading.frames {
            for line in &mut *frame {
                line.text = seal_short(&line.text, mode);
            }
            if mode != "mock"
                && let Some(last) = frame.last_mut()
            {
                last.text.push_str(" uwu")
            }
        }
        Self(reading)
    }
    fn spot(&self, i: usize, count: usize) -> f64 {
        i as f64 / count.saturating_sub(1).max(1) as f64
            * self.0.frames.len().saturating_sub(1) as f64
    }
    fn cover(&self, im: &mut RgbaImage, first: usize, last: usize) -> Vec<Rect> {
        let mut boxes = Vec::new();
        for index in first..=last {
            if let Some(frame) = self.0.frames.get(index) {
                for line in frame {
                    let rect = pixels(line.area, im.dimensions());
                    cover(im, rect);
                    boxes.push(rect);
                }
            }
        }
        boxes
    }
    fn put(&self, im: &mut RgbaImage, index: usize) {
        if let Some(frame) = self.0.frames.get(index) {
            for line in frame {
                write(im, pixels(line.area, im.dimensions()), &line.text)
            }
        }
    }
    pub fn layer(&self, mut im: RgbaImage, index: usize) -> RgbaImage {
        let boxes = self.cover(&mut im, index.saturating_sub(1), index + 1);
        self.put(&mut im, index);
        let mut layer = RgbaImage::new(im.width(), im.height());
        for (x, y, w, h) in boxes {
            let patch = crop_imm(&im, x, y, w, h);
            replace(&mut layer, &*patch, x.into(), y.into());
        }
        layer
    }
}
impl Paint for Painter {
    fn paint(&self, im: &mut RgbaImage, index: usize, count: usize) {
        // Entre muestras no sabemos cuándo cambia el texto. Tapar ambas.
        let spot = self.spot(index, count);
        self.cover(im, spot.floor() as usize, spot.ceil() as usize);
    }
    fn write(&self, im: &mut RgbaImage, index: usize, count: usize) {
        self.put(im, self.spot(index, count).round_ties_even() as usize)
    }
}
