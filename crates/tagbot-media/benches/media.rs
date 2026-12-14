//! Micropruebas de los caminos de CPU de media.py y ytpick.py.
use criterion::{Criterion, criterion_group, criterion_main};
use image::{GrayImage, Luma};
use serde_json::Value;
use std::hint::black_box;
use tagbot_media::{find_bars, text, ytpick};

fn media(c: &mut Criterion) {
    let matrix: Vec<Value> =
        serde_json::from_str(include_str!("../tests/golden/ytpick.json")).unwrap();
    let formats = matrix[3][0].as_array().unwrap();
    c.bench_function("choose_youtube", |b| {
        b.iter(|| ytpick::choose(black_box(formats), 30., 10 << 20))
    });
    let frame = GrayImage::from_fn(1280, 720, |_, y| {
        Luma([if (100..620).contains(&y) { 180 } else { 0 }])
    });
    c.bench_function("find_bars_720p", |b| {
        b.iter(|| find_bars(black_box(&frame)))
    });
    c.bench_function("caption_640", |b| {
        b.iter(|| text::caption_bar(640, black_box("¡Qué tal! 😂 café")).unwrap())
    });
}
criterion_group!(benches, media);
criterion_main!(benches);
