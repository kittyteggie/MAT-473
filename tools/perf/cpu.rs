//! Rutas locales de chat/media.py, uwu.py, engine.py y el evento de replay.rs.
mod timing;
use image::{DynamicImage, Rgb, RgbImage};
use std::{hint::black_box, time::Instant};
use timing::{measure, stats};

#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> anyhow::Result<()> {
    let text: String = include_str!("../../crates/tagbot-uwu/benches/chat.txt")
        .repeat(16)
        .chars()
        .take(200)
        .collect();
    let inputs: serde_json::Value = serde_json::from_str(include_str!(
        "../../crates/tagbot-engine/benches/inputs.json"
    ))?;
    let source = inputs["typical"].as_str().unwrap();
    measure("Value parse + drop", 30000, || {
        black_box(
            serde_json::from_str::<serde_json::Value>(black_box(include_str!("message.json")))
                .unwrap(),
        );
    });
    measure("uwuify 200", 5000, || {
        black_box(tagbot_uwu::uwuify(black_box(&text), None, false, &[]));
    });
    measure("engine typical", 30000, || {
        black_box(
            tagbot_engine::Engine::default()
                .into_result(black_box(source))
                .unwrap(),
        );
    });
    let mut rng = 1u32;
    let image = DynamicImage::ImageRgb8(RgbImage::from_fn(4000, 3000, |x, y| {
        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = (rng >> 27) as u8;
        Rgb([
            (x / 20) as u8 + noise,
            (y / 15) as u8 + noise,
            ((x + y) / 35) as u8 + noise,
        ])
    }));
    let mut times = Vec::new();
    let mut jpeg = Vec::new();
    for _ in 0..21 {
        let mut im = image.clone();
        let t = Instant::now();
        tagbot_imaging::media::fit(&mut im).unwrap();
        times.push(t.elapsed());
        black_box(im);
    }
    stats("fit 4000x3000", times);
    jpeg_encoder::Encoder::new(&mut jpeg, 92).encode(
        image.as_bytes(),
        4000,
        3000,
        jpeg_encoder::ColorType::Rgb,
    )?;
    measure("decode + fit + JPEG", 21, || {
        black_box(tagbot_imaging::media::prepare(black_box(&jpeg), "").unwrap());
    });
    Ok(())
}
