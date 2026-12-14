//! Rendimiento de images.py, chat/media.py y uwuframe.py. El script imaging_bench.py mide los mismos archivos.
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use std::{borrow::Cow, env, fs, io::Cursor, path::PathBuf, time::Duration};
use tagbot_imaging::{SourceImage, images, media, uwuframe};

fn animated() -> Vec<u8> {
    let mut out = Vec::new();
    let (w, h) = (320, 240);
    let colors: Vec<_> = (0..=255u8)
        .flat_map(|i| [i, i.wrapping_mul(13), 255 - i])
        .collect();
    let mut gif = gif::Encoder::new(&mut out, w, h, &colors).unwrap();
    let mut buffer = vec![0u8; w as usize * h as usize];
    for n in 0..60 {
        for (i, p) in buffer.iter_mut().enumerate() {
            let x = i % w as usize;
            let y = i / w as usize;
            *p = if x.abs_diff(40 + n * 4) < 32 && y.abs_diff(120) < 32 {
                240
            } else {
                ((x / 8 + y / 6) % 64) as u8
            };
        }
        gif.write_frame(&gif::Frame {
            width: w,
            height: h,
            delay: 7,
            buffer: Cow::Borrowed(&buffer),
            ..Default::default()
        })
        .unwrap();
    }
    gif.into_inner().unwrap();
    out
}

fn bench(c: &mut Criterion) {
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
    let mut jpg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpg, 92)
        .encode(image.as_bytes(), 4000, 3000, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).unwrap();
    let png = png.into_inner();
    let gif = animated();
    if let Some(dir) = env::var_os("CARGO_TARGET_DIR") {
        let dir = PathBuf::from(dir);
        for (name, data) in [
            ("bench.jpg", &jpg),
            ("bench.png", &png),
            ("bench.gif", &gif),
        ] {
            fs::write(dir.join(name), data).unwrap();
        }
    }
    let source = SourceImage {
        data: png.into(),
        name: "foto.png".into(),
        mime: "image/png".into(),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let decoded = image::load_from_memory(&jpg).unwrap();
    let mut group = c.benchmark_group("imaging");
    group
        .sample_size(10)
        .warm_up_time(Duration::from_secs(1))
        .measurement_time(Duration::from_secs(5));
    group.bench_function("fit_4000x3000", |b| {
        b.iter_batched_ref(
            || decoded.clone(),
            |im| media::fit(im).unwrap(),
            BatchSize::PerIteration,
        )
    });
    group.bench_function("prepare_4000x3000_jpeg", |b| {
        b.iter(|| media::prepare(&jpg, "").unwrap())
    });
    group.bench_function("for_upload_4000x3000_png", |b| {
        b.to_async(&runtime)
            .iter(|| images::for_upload(vec![source.clone()]))
    });
    group.bench_function("add_frame_60_gif", |b| {
        b.iter(|| uwuframe::add_frame(&gif, 10_000_000).unwrap())
    });
    group.finish();
}
criterion_group!(benches, bench);
criterion_main!(benches);
