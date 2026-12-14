//! Comparación con images.py, chat/media.py y uwuframe.py, incluidos los píxeles de muestra.
use base64::{Engine, engine::general_purpose::STANDARD};
use bytes::Bytes;
use image::{GenericImageView, ImageFormat};
use serde_json::{Value, json};
use std::sync::LazyLock;
use tagbot_imaging::{SourceImage, images, media, uwuframe};

static GOLDEN: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("golden/imaging.json")).unwrap());

fn bytes(value: &Value) -> Vec<u8> {
    STANDARD.decode(value.as_str().unwrap()).unwrap()
}

#[test]
fn headers_costs_and_dimensions() {
    for row in GOLDEN["headers"].as_array().unwrap() {
        let data = bytes(&row[0]);
        assert_eq!(json!(images::sniff_image(&data)), row[1]);
        assert_eq!(json!(images::is_gif(&data)), row[2]);
        assert_eq!(json!(media::sniff(&data)), row[3]);
    }
    for (quality, price) in GOLDEN["costs"].as_object().unwrap() {
        assert_eq!(images::estimate_cost(quality), price.as_f64());
    }
    for row in GOLDEN["sizes"].as_array().unwrap() {
        let size = serde_json::from_value(row[0].clone()).unwrap();
        assert_eq!(json!(media::fit_size(size)), row[1], "{size:?}");
        assert_eq!(json!(uwuframe::fit(size, 2560)), row[2], "{size:?}");
    }
}

fn compare(data: &[u8], meta: &Value, id: usize, path: &str) {
    let format = image::guess_format(data).unwrap();
    let image = image::load_from_memory(data).unwrap();
    assert_eq!(
        format!("{format:?}").to_uppercase(),
        meta["format"],
        "{id} {path}"
    );
    assert_eq!(json!(image.dimensions()), meta["size"], "{id} {path}");
    let mut alpha = image.color().has_alpha();
    let mode = match format {
        ImageFormat::Gif => {
            let mut gif = gif::Decoder::new(data).unwrap();
            let mut durations = Vec::new();
            let mut disposals = Vec::new();
            while let Some(frame) = gif.read_next_frame().unwrap() {
                if durations.is_empty() {
                    alpha = frame.transparent.is_some();
                }
                durations.push(u32::from(frame.delay) * 10);
                disposals.push(frame.dispose as u8);
            }
            assert_eq!(gif.repeat(), gif::Repeat::Infinite);
            assert_eq!(meta["loop"], 0);
            assert_eq!(meta["frames"], durations.len(), "{id} {path}");
            assert_eq!(meta["durations"], json!(durations), "{id} {path}");
            assert_eq!(meta["disposals"], json!(disposals), "{id} {path}");
            "P"
        }
        ImageFormat::Png if data[25] == 3 => "P",
        _ if image.color() == image::ColorType::L8 => "L",
        _ if alpha => "RGBA",
        _ => "RGB",
    };
    if format != ImageFormat::Gif {
        assert_eq!(meta["frames"], 1);
        if format == ImageFormat::WebP {
            assert_eq!(meta["loop"], 1);
        } else {
            assert!(meta["loop"].is_null());
        }
    }
    assert_eq!(mode, meta["mode"], "{id} {path}");
    assert_eq!(alpha, meta["alpha"], "{id} {path}");
    let bucket = [media::BIG_FILE, images::UPLOAD_BYTES, media::API_LIMIT]
        .iter()
        .filter(|&&n| data.len() > n)
        .count();
    assert_eq!(meta["bucket"], bucket, "{id} {path}");
    if meta["sample"].is_string() {
        let reference = bytes(&meta["sample"]);
        let mut error = 0u64;
        let mut iter = reference.as_chunks::<4>().0.iter();
        for y in 0..21 {
            for x in 0..21 {
                let p = image.get_pixel(
                    (2 * x + 1) * image.width() / 42,
                    (2 * y + 1) * image.height() / 42,
                );
                let q = iter.next().unwrap();
                // Comparamos colores visibles: el RGB oculto bajo alfa cero no está definido.
                for c in 0..3 {
                    let on_white =
                        |v: u8, a: u8| 255 - ((255 - u16::from(v)) * u16::from(a) + 127) / 255;
                    error += u64::from(on_white(p[c], p[3]).abs_diff(on_white(q[c], q[3])));
                }
                error += u64::from(p[3].abs_diff(q[3]));
            }
        }
        let mae = error as f64 / reference.len() as f64;
        assert!(mae < 8.0, "{id} {path}: diferencia media {mae}");
    }
}

#[test]
fn python_images() {
    for (id, case) in GOLDEN["images"].as_array().unwrap().iter().enumerate() {
        let mut raw = bytes(&case["data"]);
        raw.resize(raw.len().max(case["pad"].as_u64().unwrap() as usize), 0);
        let data = Bytes::from(raw);
        let chat = media::prepare(&data, "de Tenor 🎀");
        let expected = &case["chat"];
        assert_eq!(chat.is_some(), !expected.is_null(), "{id} chat");
        if let Some(chat) = chat {
            assert_eq!(chat.note, expected["note"], "{id} chat");
            let (prefix, b64) = chat.data_url.split_once(',').unwrap();
            assert_eq!(
                prefix,
                format!("data:{};base64", expected["mime"].as_str().unwrap())
            );
            let content = STANDARD.decode(b64).unwrap();
            assert_eq!(expected["same"], content == data, "{id} chat");
            compare(&content, &expected["meta"], id, "chat");
        }
        let source = SourceImage {
            data: data.clone(),
            mime: media::sniff(&data).unwrap().into(),
            name: "mi.foto.bin".into(),
        };
        let upload = images::shrink(source);
        let expected = &case["upload"];
        assert_eq!(upload.name, expected["name"], "{id} upload");
        assert_eq!(upload.mime, expected["mime"], "{id} upload");
        assert_eq!(expected["same"], upload.data == data, "{id} upload");
        if upload.data != data {
            compare(&upload.data, &expected["meta"], id, "upload");
        }
        let framed = uwuframe::add_frame_with(
            &data,
            case["limit"].as_u64().unwrap() as usize,
            None,
            true,
            case["side"].as_u64().unwrap() as u32,
        );
        let expected = &case["uwu"];
        assert_eq!(framed.is_some(), !expected.is_null(), "{id} uwu");
        if let Some((out, ext)) = framed {
            assert_eq!(ext, expected["ext"], "{id} uwu");
            compare(&out, &expected["meta"], id, "uwu");
        }
    }
}

#[test]
fn python_errors_and_settings() {
    for case in GOLDEN["errors"].as_array().unwrap() {
        let status = case[0].as_u64().unwrap() as u16;
        let error = images::OpenAIImages::error_for(status, &case[1], "modelo ñ");
        assert_eq!(error.message, case[2], "{case}");
    }
    for case in GOLDEN["settings"].as_array().unwrap() {
        let env = tagbot_core::config::Env::from_pairs([(
            case[0].as_str().unwrap(),
            case[1].as_str().unwrap(),
        )]);
        let actual = match images::parse_settings(&env) {
            Ok(parsed) => json!([
                parsed.quality,
                parsed.user_daily_limit,
                parsed.guild_daily_limit,
                parsed.cooldown
            ]),
            Err(error) => json!(error.0),
        };
        assert_eq!(actual, case[2], "{case}");
    }
}
