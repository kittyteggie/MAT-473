//! Pruebas diferenciales de tagbot/media.py y tagbot/ytpick.py.
use super::*;
use image::{GrayImage, Luma};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
};
use tagbot_core::Result;

fn cases(name: &str) -> Vec<Value> {
    let path = format!("{}/tests/golden/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[derive(Default)]
struct Recorder {
    limit: u64,
    probe_data: Option<String>,
    calls: Vec<(Vec<String>, u64)>,
}
tokio::task_local! {static RECORD:RefCell<Recorder>;}
pub fn intercept(args: &[String], timeout: u64) -> Option<Result<String>> {
    RECORD
        .try_with(|cell| {
            let mut recorder = cell.borrow_mut();
            recorder.calls.push((args.to_owned(), timeout));
            if args[0] == *FFPROBE {
                return Ok(recorder.probe_data.clone().unwrap());
            }
            let last = args.last().unwrap().trim_start_matches("gif:");
            if let Some(path) = last.strip_prefix("pam:") {
                let mut buf = b"P7\nWIDTH 8\nHEIGHT 9\nDEPTH 3\nMAXVAL 255\nENDHDR\n".to_vec();
                buf.extend([0; 216]);
                std::fs::write(path, buf).unwrap();
            } else if last != "/dev/null" {
                std::fs::File::create(last)
                    .unwrap()
                    .set_len(recorder.limit + 1)
                    .unwrap();
            }
            Ok(String::new())
        })
        .ok()
}
fn check_calls(row: &Value) {
    let mut expected: Vec<(Vec<String>, u64)> =
        serde_json::from_value(row["calls"].clone()).unwrap();
    for (args, _) in &mut expected {
        if args[0] == "/usr/bin/ffmpeg" {
            args[0] = FFMPEG.clone()
        } else if args[0] == "/usr/bin/ffprobe" {
            args[0] = FFPROBE.clone()
        } else if args[0] == "/usr/bin/magick" {
            args[0] = MAGICK.clone()
        }
        if let Some(i) = args.iter().position(|s| s == "-threads") {
            args[i + 1] = match args[i + 1].as_str() {
                "6" => THREADS.to_string(),
                "10" => process::CPUS.saturating_sub(2).clamp(2, 10).to_string(),
                _ => panic!("hilos desconocidos"),
            };
        }
    }
    RECORD.with(|cell| assert_eq!(cell.borrow().calls, expected, "{row}"));
}
async fn planned(row: &Value, info: &Info, work: &Path, limit: u64) -> Result<PathBuf> {
    let name = row["name"].as_str().unwrap();
    let plan = if name.is_empty() {
        Plan::default()
    } else {
        get_effect(name)
            .unwrap()
            .build(info, row["arg"].as_str().unwrap(), work)
            .await?
    };
    assert_eq!(
        plan,
        serde_json::from_value::<Plan>(row["plan"].clone()).unwrap(),
        "{row}"
    );
    let fmt = row["fmt"].as_str();
    let out = fmt.unwrap_or_else(|| default_output(info, &plan));
    assert_eq!(out, row["out"]);
    let duration = output_duration(info, &plan);
    assert_eq!(duration, row["duration"].as_f64().unwrap());
    let expected: Vec<Attempt> = serde_json::from_value(row["attempts"].clone()).unwrap();
    assert_eq!(attempts(out, info, duration, limit), expected);
    render(info, plan, work, limit, fmt, "out").await
}
#[tokio::test]
async fn commands_and_passes() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path();
    for file in ["render", "fit"] {
        for row in cases(file) {
            let row: Value = serde_json::from_str(
                &row.to_string()
                    .replace("@WORK@", &work.display().to_string()),
            )
            .unwrap();
            let info: Info = serde_json::from_value(row["info"].clone()).unwrap();
            let limit = row["limit"].as_u64().unwrap();
            RECORD
                .scope(
                    RefCell::new(Recorder {
                        limit,
                        ..Recorder::default()
                    }),
                    async {
                        let result = match row["mode"].as_str() {
                            Some("fit") => fit(&info, work, limit, "out").await,
                            Some("compress") => {
                                compress(&info, &arg_array!["crop=80:80:2:4"], work, limit, "out")
                                    .await
                            }
                            _ => planned(&row, &info, work, limit).await,
                        };
                        match result {
                            Ok(path) => assert_eq!(path.to_str(), row["path"].as_str(), "{row}"),
                            Err(e) => assert_eq!(e.message, row["error"], "{row}"),
                        }
                        check_calls(&row);
                    },
                )
                .await;
        }
    }
}
#[test]
fn test_every_command_has_an_effect() {
    let rows = cases("effects");
    assert_eq!(rows.len(), EFFECTS.len());
    for r in rows {
        let e = get_effect(r[0].as_str().unwrap()).unwrap();
        let mut kinds = e.kinds.to_vec();
        kinds.sort();
        assert_eq!(json!(kinds), r[1]);
        assert_eq!(e.usage, r[2]);
    }
}
#[test]
fn helpers() {
    for r in cases("helpers") {
        let s = r[1].as_str().unwrap_or_default();
        let actual = match r[0].as_str().unwrap() {
            "parse_time" => parse_time(s)
                .map(|n| json!(n))
                .unwrap_or_else(|e| json!(e.message)),
            "output_format" => output_format(s)
                .map(|s| json!(s))
                .unwrap_or_else(|e| json!(e.message)),
            "clock" => json!(clock(r[1].as_f64().unwrap())),
            "human_size" => json!(human_size_float(r[1].as_f64().unwrap())),
            "ytdlp_message" => json!(ytdlp_message(s)),
            _ => panic!("{r}"),
        };
        assert_eq!(actual, r[2], "{r}");
    }
    for r in cases("budget") {
        let info: Info = serde_json::from_value(r[0].clone()).unwrap();
        assert_eq!(
            budget_size(&info, r[1].as_f64().unwrap()),
            serde_json::from_value::<(u32, f64)>(r[2].clone()).unwrap(),
            "{r}"
        );
        assert_eq!(crf_floor(&info), r[3].as_f64().unwrap(), "{r}");
    }
}
#[test]
fn bars() {
    for row in cases("bars") {
        let (w, h, shade, (x0, y0, x1, y1), dot, want): (u32, u32, u8, Crop, bool, Option<Crop>) =
            serde_json::from_value(row.clone()).unwrap();
        let frame = GrayImage::from_fn(w, h, |x, y| {
            Luma([if dot && x == w / 2 && y == 1 {
                255
            } else if (x0..=x1).contains(&x) && (y0..=y1).contains(&y) {
                200
            } else {
                shade
            }])
        });
        assert_eq!(find_bars(&frame), want, "{row}");
    }
}
#[test]
fn picks() {
    for row in cases("ytpick") {
        let picked = ytpick::choose(
            row[0].as_array().unwrap(),
            row[1].as_f64().unwrap(),
            row[2].as_u64().unwrap(),
        );
        assert_eq!(
            json!(picked.iter().map(|f| &f["format_id"]).collect::<Vec<_>>()),
            row[3],
            "{row}"
        );
    }
}
fn thumbnail(image: &image::RgbaImage) -> Vec<f64> {
    let (w, h) = image.dimensions();
    // Promediar las mismas celdas de BOX sobre gris neutro; resiste diferencias de antialias.
    let mut pixels = vec![];
    for y in 0..16 {
        for x in 0..32 {
            let mut sum = 0.;
            let mut count = 0;
            for j in (y * h + 8) / 16..((y + 1) * h + 8) / 16 {
                for i in (x * w + 16) / 32..((x + 1) * w + 16) / 32 {
                    let [r, g, b, a] = image.get_pixel(i, j).0.map(f64::from);
                    sum += (0.299 * r + 0.587 * g + 0.114 * b) * a / 255. + 128. * (1. - a / 255.);
                    count += 1;
                }
            }
            pixels.push(sum / count as f64);
        }
    }
    pixels
}
#[test]
fn pillow_layout_and_perceptual_difference() {
    // Las medidas se grabaron con estas dos fuentes (paquetes fonts-dejavu-extra y
    // fonts-liberation-sans-narrow). Con otras, el ajuste de líneas no es comparable.
    let recorded = [
        ("caption", "DejaVuSansCondensed-Bold.ttf"),
        ("meme", "LiberationSansNarrow-Bold.ttf"),
    ];
    for (style, file) in recorded {
        let found = text::font_path(style)
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str());
        if found != Some(file) {
            eprintln!("omitida: falta {file} (se encontró {found:?})");
            return;
        }
    }
    let mut max_mae = 0f64;
    let mut max_width = 0f64;
    let mut sum = 0f64;
    let rows = cases("text");
    for r in &rows {
        let w = r["w"].as_u64().unwrap() as u32;
        let h = r["h"].as_u64().unwrap() as u32;
        let size = r["size"].as_u64().unwrap() as u32;
        let s = r["text"].as_str().unwrap();
        let style = r["style"].as_str().unwrap();
        let caption = style == "caption";
        let mut content = text::clean_text(s);
        if !caption {
            content = content.to_uppercase()
        }
        let (lines, lh) = text::text_block(
            &content,
            style,
            size,
            w as f64 * if caption { 0.92 } else { 0.94 },
        )
        .unwrap();
        assert_eq!(json!(lines), r["lines"], "{style} {w} {s}");
        assert_eq!(lh, r["lh"], "{style} {w} {s}");
        for (line, expected) in lines.iter().zip(r["widths"].as_array().unwrap()) {
            let measured = text::measure(line, style, size).unwrap();
            let diff = (measured - expected.as_f64().unwrap()).abs();
            max_width = max_width.max(diff);
            assert!(diff <= 2., "{style} {w} {line} {measured} vs {expected}");
        }
        let image = if caption {
            text::caption_bar(w, s)
        } else {
            let (a, b) = split_two(s);
            text::meme_overlay(w, h, a, b)
        }
        .unwrap();
        assert_eq!(json!(image.dimensions()), r["dims"], "{style} {w} {s}");
        let mae = thumbnail(&image)
            .iter()
            .zip(r["thumb"].as_array().unwrap())
            .map(|(a, b)| (a - b.as_f64().unwrap()).abs())
            .sum::<f64>()
            / 512.;
        assert!(mae < 5., "{style} {w} {s} MAE {mae}");
        max_mae = max_mae.max(mae);
        sum += mae;
    }
    eprintln!(
        "Pillow: error máximo de ancho {max_width:.4} px, MAE medio {:.3}, máximo {max_mae:.3}",
        sum / rows.len() as f64
    );
}

#[tokio::test]
async fn probe_calls_and_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path();
    for row in cases("probe") {
        let row: Value = serde_json::from_str(
            &row.to_string()
                .replace("@WORK@", &work.display().to_string()),
        )
        .unwrap();
        let path = work.join("source.bin");
        std::fs::write(
            &path,
            serde_json::from_value::<Vec<u8>>(row["bytes"].clone()).unwrap(),
        )
        .unwrap();
        RECORD
            .scope(
                RefCell::new(Recorder {
                    probe_data: Some(row["data"].to_string()),
                    ..Recorder::default()
                }),
                async {
                    match probe(path).await {
                        Ok(info) => assert_eq!(json!(info), row["info"]),
                        Err(e) => assert_eq!(e.message, row["error"]),
                    }
                    check_calls(&row);
                },
            )
            .await;
    }
}
