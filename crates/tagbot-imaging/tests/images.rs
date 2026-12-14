//! Pruebas directas de tagbot/images.py, tagbot/chat/media.py y tagbot/uwuframe.py.
use base64::{Engine, engine::general_purpose::STANDARD};
use bytes::Bytes;
use image::{DynamicImage, GenericImageView, ImageFormat, Rgba, RgbaImage};
use std::{borrow::Cow, io::Cursor};
use tagbot_core::config::Env;
use tagbot_imaging::{images::*, media, uwuframe};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfixture-image";

#[test]
fn test_image_helpers() {
    assert_eq!(sniff_image(PNG), Some("image/png"));
    assert_eq!(sniff_image(b"\xff\xd8\xffabc"), Some("image/jpeg"));
    assert_eq!(sniff_image(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
    assert_eq!(sniff_image(b"GIF89a...."), None);
    assert!(is_gif(b"GIF89a....") && !is_gif(PNG));
    assert_eq!(sniff_image(b"<html>"), None);
    assert_eq!(
        QUALITIES.map(estimate_cost),
        [Some(0.016), Some(0.063), Some(0.25)]
    );
}

#[test]
fn test_settings_come_from_the_environment() {
    let defaults = parse_settings(&Env::new()).unwrap();
    assert!(!defaults.enabled());
    assert_eq!(defaults.model, "gpt-image-2.6-flare");
    assert_eq!(defaults.vision_model, "gpt-6.1-terra");
    assert_eq!(
        (
            defaults.user_daily_limit,
            defaults.guild_daily_limit,
            defaults.cooldown
        ),
        (100, 1000, 5.0)
    );
    let custom = parse_settings(&Env::from_pairs([
        ("OPENAI_API_KEY", " sk-x "),
        ("OPENAI_BASE_URL", " http://localhost/ "),
        ("IMAGE_MODEL", "gpt-image-2"),
        ("IMAGE_QUALITY", " HIGH "),
        ("IMAGE_USER_LIMIT", "0"),
        ("IMAGE_GUILD_LIMIT", "500"),
        ("IMAGE_COOLDOWN", "2.5"),
        ("IMAGE_VISION_MODEL", "gpt-4.1"),
    ]))
    .unwrap();
    assert!(custom.enabled());
    assert_eq!(custom.api_key, "sk-x");
    assert_eq!(custom.base_url, "http://localhost/");
    assert_eq!(custom.model, "gpt-image-2");
    assert_eq!(custom.vision_model, "gpt-4.1");
    assert_eq!(custom.quality, "high");
    assert_eq!(
        (
            custom.user_daily_limit,
            custom.guild_daily_limit,
            custom.cooldown
        ),
        (0, 500, 2.5)
    );
    for (key, value, reason) in [
        ("IMAGE_QUALITY", "ultra", "debe ser low, medium, high."),
        ("IMAGE_USER_LIMIT", "x", "debe ser un número."),
        ("IMAGE_GUILD_LIMIT", "-1", "debe estar entre 0 y 100000."),
        ("IMAGE_USER_LIMIT", "100001", "debe estar entre 0 y 100000."),
        ("IMAGE_GUILD_LIMIT", "42.0", "debe ser un número."),
        ("IMAGE_COOLDOWN", "2,5", "debe ser un número."),
        ("IMAGE_COOLDOWN", "2_.5", "debe ser un número."),
        ("IMAGE_COOLDOWN", "inf", "debe estar entre 0 y 100000."),
    ] {
        let error = parse_settings(&Env::from_pairs([(key, value)]))
            .err()
            .unwrap();
        assert_eq!(error.0, format!("{key} {reason}"));
    }
}

#[test]
fn test_values_are_read_and_cleaned() {
    let settings = ImageSettings::from_env(&Env::from_pairs([
        ("OPENAI_API_KEY", " sk-x "),
        ("IMAGE_USER_LIMIT", "5"),
        ("IMAGE_GUILD_LIMIT", "+١٠٠_٠٠٠"),
        ("IMAGE_COOLDOWN", " "),
    ]))
    .unwrap();
    assert_eq!(settings.user_daily_limit, 5);
    assert_eq!(settings.api_key, "sk-x");
    assert_eq!(settings.guild_daily_limit, 100000);
    assert_eq!(settings.cooldown, 5.0);
}

fn png(w: u32, h: u32, alpha: bool) -> Bytes {
    let mut state = 13u32;
    let picture = RgbaImage::from_fn(w, h, |_, y| {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        let c = (state >> 24) as u8;
        Rgba([c, c, c, if alpha { (y * 255 / h) as u8 } else { 255 }])
    });
    let picture = if alpha {
        DynamicImage::ImageRgba8(picture)
    } else {
        DynamicImage::ImageRgb8(DynamicImage::from(picture).into_rgb8())
    };
    let mut output = Cursor::new(Vec::new());
    picture.write_to(&mut output, ImageFormat::Png).unwrap();
    output.into_inner().into()
}

fn animated(w: u16, h: u16, n: u8, delay: u16, low_contrast: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = gif::Encoder::new(&mut out, w, h, &[]).unwrap();
    let data = vec![0; w as usize * h as usize];
    for i in 0..n {
        let color = if low_contrast {
            [0, i, 0]
        } else {
            [i * 30, 0, 0]
        };
        let frame = gif::Frame {
            width: w,
            height: h,
            delay,
            buffer: Cow::Borrowed(&data),
            palette: Some(color.to_vec()),
            ..Default::default()
        };
        encoder.write_frame(&frame).unwrap();
    }
    encoder.into_inner().unwrap();
    out
}

#[test]
fn test_big_images_are_reduced_before_uploading_and_small_ones_are_not() {
    let source = |data: Bytes, name: &str| SourceImage {
        data,
        name: name.into(),
        mime: "image/png".into(),
    };
    let big = source(png(3000, 1500, false), "imagen1.png");
    let reduced = shrink(big.clone());
    assert_eq!(reduced.name, "imagen1.jpg");
    assert_eq!(reduced.mime, "image/jpeg");
    assert!(reduced.data.len() < big.data.len());
    assert_eq!(
        image::load_from_memory(&reduced.data).unwrap().dimensions(),
        (UPLOAD_SIDE, UPLOAD_SIDE / 2)
    );
    let reduced = shrink(source(png(2600, 1300, true), "imagen2.png"));
    assert_eq!(reduced.mime, "image/png");
    let image = image::load_from_memory(&reduced.data).unwrap();
    assert_eq!(image.color(), image::ColorType::Rgba8);
    assert_eq!(image.width().max(image.height()), UPLOAD_SIDE);
    for data in [png(800, 600, false), Bytes::from_static(PNG)] {
        let small = source(data, "imagen3.png");
        assert_eq!(shrink(small.clone()).data.as_ptr(), small.data.as_ptr());
    }
}

#[test]
fn test_animated_gif_becomes_a_frame_grid_with_an_explanation() {
    let picture = media::prepare(&animated(40, 30, 8, 10, false), "de Tenor").unwrap();
    assert!(picture.data_url.starts_with("data:image/jpeg;base64,"));
    assert!(
        picture
            .note
            .contains("GIF animado (de Tenor): 8 fotogramas")
    );
    assert!(picture.note.contains("cuadrícula de 2×2"));
    let data = STANDARD
        .decode(picture.data_url.split_once(',').unwrap().1)
        .unwrap();
    assert_eq!(
        image::load_from_memory(&data).unwrap().dimensions(),
        (86, 66)
    );
}

#[tokio::test]
async fn test_static_images_pass_unchanged_and_garbage_is_ignored() {
    let data = png(10, 10, false);
    let picture = media::prepare_async(data.clone(), "").await.unwrap();
    assert_eq!(
        picture.data_url,
        format!("data:image/png;base64,{}", STANDARD.encode(data))
    );
    assert_eq!(picture.note, "");
    for raw in [
        &b"no es una imagen"[..],
        PNG,
        b"GIF89a",
        b"\xff\xd8\xff",
        b"RIFF....WEBP",
    ] {
        assert!(media::prepare(raw, "").is_none());
    }
}

#[test]
fn test_frame_handles_gifs_odd_shapes_and_bad_files() {
    let (data, ext) = uwuframe::add_frame(&animated(300, 200, 5, 7, true), 10_000_000).unwrap();
    assert_eq!(ext, "gif");
    let mut decoder = gif::Decoder::new(data.as_slice()).unwrap();
    let mut delays = Vec::new();
    while let Some(f) = decoder.read_next_frame().unwrap() {
        delays.push(f.delay);
    }
    assert_eq!(delays, [7; 5]);
    for (w, h) in [(3000, 100), (100, 3000), (1, 1), (723, 736)] {
        let (data, _) = uwuframe::add_frame(&png(w, h, false), 10_000_000).unwrap();
        let (w, h) = image::load_from_memory(&data).unwrap().dimensions();
        assert!(w.max(h) <= 2560);
    }
    assert!(uwuframe::add_frame(b"no es una imagen", 10_000_000).is_none());
}

#[test]
fn paint_before_and_write_after() {
    struct Painter;
    impl uwuframe::Paint for Painter {
        fn paint(&self, image: &mut RgbaImage, i: usize, n: usize) {
            assert_eq!((i, n), (0, 1));
            image.pixels_mut().for_each(|p| *p = Rgba([0, 0, 0, 0]));
        }
        fn write(&self, image: &mut RgbaImage, _: usize, _: usize) {
            assert!(image.pixels().any(|p| p[3] != 0));
            image.put_pixel(0, 0, Rgba([1, 2, 3, 255]));
        }
    }
    let (out, ext) =
        uwuframe::add_frame_with(&png(200, 100, true), 10_000_000, Some(&Painter), true, 80)
            .unwrap();
    assert_eq!(ext, "png");
    let im = image::load_from_memory(&out).unwrap();
    assert_eq!(im.dimensions(), (80, 40));
    assert_eq!(im.get_pixel(0, 0), Rgba([1, 2, 3, 255]));
}
