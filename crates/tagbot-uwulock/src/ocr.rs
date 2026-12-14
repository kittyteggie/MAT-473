//! uwumedia.py: lectura de fotografías, animaciones y vídeo.
use crate::{media::Person, space};
use chrono::{NaiveDate, Utc};
use fast_image_resize::{FilterType, ResizeAlg, ResizeOptions, Resizer};
use image::{Rgb, RgbImage, RgbaImage};
use indexmap::IndexMap;
use parking_lot::Mutex;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tagbot_app::App;
use tagbot_imaging::{
    SourceImage,
    images::DESCRIBE_COST,
    uwuframe::{fit, visit_frames},
};
use tokio::{task::spawn_blocking, time::timeout};

pub const READ_SIDE: u32 = 1536;
pub const FRAME_SIDE: u32 = 512;
pub const READ_FRAMES: usize = 12;
const READ_GROUP: usize = 6;
const READ_LIMIT: usize = 200;
const READ_PROMPT: &str = include_str!("read_prompt.txt");

#[derive(Clone, Debug)]
pub struct Line {
    pub text: String,
    pub area: [f64; 4],
}
#[derive(Clone, Debug)]
pub struct Reading {
    pub message: bool,
    pub frames: Vec<Vec<Line>>,
}
impl Reading {
    pub fn written(&self) -> bool {
        self.frames.iter().any(|f| !f.is_empty())
    }
    pub fn text(&self) -> String {
        let mut seen = Vec::new();
        let mut previous: &[Line] = &[];
        for frame in &self.frames {
            for line in frame {
                if !previous.iter().any(|v| v.text == line.text) {
                    seen.push(line.text.as_str())
                }
            }
            previous = frame;
        }
        seen.join("\n")
    }
}
pub fn parse_reading(answer: &str, count: usize) -> Option<Reading> {
    if count == 0 {
        return None;
    }
    let obj: Value =
        serde_json::from_str(answer.get(answer.find('{')?..=answer.rfind('}')?)?).ok()?;
    let mut frames = vec![Vec::new(); count];
    let message = obj["mensaje"].as_bool()?;
    let lines = obj["lineas"].as_array()?;
    if lines.len() >= 40 {
        return None;
    }
    for item in lines {
        let text = item["t"]
            .as_str()?
            .split(space)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let coords = item["c"].as_array()?;
        if coords.len() != 4 {
            return None;
        }
        let mut area = [0.; 4];
        for (n, c) in area.iter_mut().zip(coords) {
            let v = c.as_f64().or_else(|| c.as_str()?.parse().ok())?;
            if !v.is_finite() {
                return None;
            }
            *n = (v / 1000.).clamp(0., 1.);
        }
        if text.is_empty() {
            continue;
        }
        let [x1, y1, x2, y2] = area;
        if x2 <= x1 || y2 <= y1 {
            return None;
        }
        let index = (((y1 + y2) / 2. * count as f64) as usize).min(count - 1);
        area[1] = (y1 * count as f64 - index as f64).max(0.);
        area[3] = (y2 * count as f64 - index as f64).min(1.);
        frames[index].push(Line { text, area });
    }
    Some(Reading { message, frames })
}

pub fn resize(image: &RgbaImage, (w, h): (u32, u32), filter: FilterType) -> Option<RgbaImage> {
    let mut result = RgbaImage::new(w, h);
    Resizer::new()
        .resize(
            image,
            &mut result,
            &ResizeOptions::new().resize_alg(ResizeAlg::Convolution(filter)),
        )
        .ok()?;
    Some(result)
}
pub type Frames = Vec<Arc<RgbaImage>>;
pub fn frames_of(data: &[u8]) -> Option<(Frames, u32)> {
    let mut slow = 0;
    let mut size = 0;
    let mut frames = Vec::new();
    let mut picks = Vec::new();
    visit_frames(data, |i, count, image, ms| {
        if i == 0 {
            let wanted = count.min(READ_FRAMES);
            picks = (0..wanted)
                .map(|j| {
                    ((j * (count - 1)) as f64 / (wanted - 1).max(1) as f64).round_ties_even()
                        as usize
                })
                .collect();
            size = image.width().max(image.height());
        }
        if ms >= 250 {
            slow += 1
        }
        if slow > READ_FRAMES {
            return None;
        }
        if picks.contains(&i) {
            let dim = fit(
                image.dimensions(),
                if count == 1 { READ_SIDE } else { FRAME_SIDE },
            );
            let small = if dim == image.dimensions() {
                image.clone()
            } else {
                resize(image, dim, FilterType::Lanczos3)?
            };
            frames.push(Arc::new(small));
        }
        Some(())
    })?;
    (frames.len() == picks.len() && !frames.is_empty()).then_some((frames, size))
}
fn flat(im: &RgbaImage) -> RgbImage {
    let (mut sum, mut n) = (0u64, 0u64);
    for p in im.pixels().filter(|p| p[3] > 127) {
        sum += (299 * u64::from(p[0]) + 587 * u64::from(p[1]) + 114 * u64::from(p[2]) + 500) / 1000;
        n += 1;
    }
    let bg = if sum > 127 * n {
        [25u32, 25, 30]
    } else {
        [255; 3]
    };
    RgbImage::from_fn(im.width(), im.height(), |x, y| {
        let p = im.get_pixel(x, y);
        let a = u32::from(p[3]);
        Rgb(std::array::from_fn(|j| {
            ((u32::from(p[j]) * a + bg[j] * (255 - a) + 127) / 255) as u8
        }))
    })
}
pub fn column(frames: &[Arc<RgbaImage>]) -> Option<SourceImage> {
    let side = if frames.len() == 1 {
        READ_SIDE
    } else {
        FRAME_SIDE
    };
    let (w, h) = fit(frames.first()?.dimensions(), side);
    let height = h * frames.len() as u32;
    let mut result = RgbImage::new(w, height);
    for (index, frame) in frames.iter().enumerate() {
        let mut rgb = flat(frame);
        if rgb.dimensions() != (w, h) {
            rgb = image::imageops::resize(&rgb, w, h, image::imageops::FilterType::Lanczos3);
        }
        image::imageops::replace(&mut result, &rgb, 0, (index as u32 * h).into());
    }
    let mut data = vec![];
    let mut enc = jpeg_encoder::Encoder::new(&mut data, 90);
    enc.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_2);
    enc.encode(
        &result,
        w.try_into().ok()?,
        height.try_into().ok()?,
        jpeg_encoder::ColorType::Rgb,
    )
    .ok()?;
    Some(SourceImage {
        data: data.into(),
        mime: "image/jpeg".into(),
        name: "imagen.jpg".into(),
    })
}

type Cache = IndexMap<([u8; 32], usize), Arc<tokio::sync::OnceCell<Reading>>>;
#[derive(Default)]
pub struct Reader {
    used: Mutex<HashMap<u64, (NaiveDate, usize)>>,
    known: Mutex<Cache>,
}
impl Reader {
    fn reserve(&self, user: u64) -> bool {
        let today = Utc::now().date_naive();
        let mut used = self.used.lock();
        let entry = used.entry(user).or_insert((today, 0));
        if entry.0 != today {
            *entry = (today, 0)
        }
        if entry.1 >= READ_LIMIT {
            return false;
        }
        entry.1 += 1;
        true
    }
    async fn read_group(&self, app: &App, frames: &[Arc<RgbaImage>], p: Person) -> Option<Reading> {
        let n = frames.len();
        let group = frames.to_vec();
        let (source, key) = spawn_blocking(move || {
            let img = column(&group)?;
            // Una foto vertical y una columna idéntica no tienen las mismas cajas.
            let key = (<[u8; 32]>::from(Sha256::digest(&img.data)), n);
            Some((img, key))
        })
        .await
        .ok()??;
        // Dos copias de la misma imagen en vuelo comparten el gasto y la lectura.
        // Una lectura fallida no envenena la caché ni da permiso para reenviar.
        let cell = {
            let mut known = self.known.lock();
            let cell = known.shift_remove(&key).unwrap_or_default();
            known.insert(key, cell.clone());
            if known.len() > 300 {
                known.shift_remove_index(0);
            }
            cell
        };
        cell.get_or_try_init(|| async move {
            if !self.reserve(p.user) {
                return Err(());
            }
            let answer = timeout(
                Duration::from_secs(40),
                app.image_client.describe_with(source, READ_PROMPT, 8000),
            )
            .await
            .map_err(|_| ())?
            .map_err(|_| ())?;
            app.store
                .image_record(p.guild, p.user, 0, 0, DESCRIBE_COST)
                .map_err(|_| ())?;
            parse_reading(&answer, n).ok_or(())
        })
        .await
        .ok()
        .cloned()
    }
    pub async fn read(&self, app: &App, frames: &[Arc<RgbaImage>], p: Person) -> Option<Reading> {
        if !app.config.images.enabled() || !app.ai_allowed(p.guild) {
            return None;
        }
        let groups = futures::future::join_all(
            frames
                .chunks(READ_GROUP)
                .map(|f| self.read_group(app, f, p)),
        )
        .await;
        let Some(groups) = groups.into_iter().collect::<Option<Vec<_>>>() else {
            tracing::warn!("No se pudo leer una imagen con uwulock");
            return None;
        };
        let message = groups.iter().any(Reading::written)
            && groups.iter().filter(|g| g.written()).all(|g| g.message);
        Some(Reading {
            message,
            frames: groups.into_iter().flat_map(|r| r.frames).collect(),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quota_is_per_person() {
        let r = Reader::default();
        for _ in 0..200 {
            assert!(r.reserve(1))
        }
        assert!(!r.reserve(1));
        assert!(r.reserve(2));
        r.used.lock().get_mut(&1).unwrap().0 = NaiveDate::MIN;
        assert!(r.reserve(1));
    }
}
