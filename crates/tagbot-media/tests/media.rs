//! Port de las pruebas directas de media.py de tests/test_media.py.
use std::path::{Path, PathBuf};
use tagbot_media::*;
use tempfile::tempdir;
use tokio::sync::Semaphore;

const LIMIT: u64 = 8 << 20;
// Dos trabajos simultáneos, también cuando libtest usa todos los núcleos.
static JOBS: Semaphore = Semaphore::const_new(2);
async fn make(dir: &Path, name: &str, options: &[&str]) -> PathBuf {
    let path = dir.join(name);
    let mut args: Vec<String> = ["ffmpeg", "-loglevel", "error", "-y"]
        .into_iter()
        .chain(options.iter().copied())
        .map(str::to_owned)
        .collect();
    args.push(path.display().to_string());
    run(&args, 60, None).await.unwrap();
    path
}
async fn sample(dir: &Path, kind: &str) -> Info {
    let path = match kind {
        "image" => {
            make(
                dir,
                "a.png",
                &[
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=s=320x180:d=1",
                    "-frames:v",
                    "1",
                ],
            )
            .await
        }
        "gif" => {
            make(
                dir,
                "a.gif",
                &["-f", "lavfi", "-i", "testsrc2=s=160x120:r=10:d=1"],
            )
            .await
        }
        "video" => {
            make(
                dir,
                "a.mp4",
                &[
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=s=320x240:r=15:d=2",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=f=440:d=2",
                    "-shortest",
                    "-c:v",
                    "libx264",
                    "-pix_fmt",
                    "yuv420p",
                    "-c:a",
                    "aac",
                ],
            )
            .await
        }
        "audio" => make(dir, "a.mp3", &["-f", "lavfi", "-i", "sine=f=300:d=2"]).await,
        _ => panic!("tipo desconocido"),
    };
    probe(path).await.unwrap()
}
#[test]
fn test_times_numbers_and_formats() {
    for (text, want) in [("5", 5.), ("1:23", 83.), ("1:02:03", 3723.), ("1.5s", 1.5)] {
        assert_eq!(parse_time(text).unwrap(), want)
    }
    assert!(parse_time("ayer").is_err());
    let speed = |s| number(s, 2., 0.25, 4., "La velocidad");
    assert_eq!(speed("").unwrap(), 2.);
    assert_eq!(speed("1,5x").unwrap(), 1.5);
    assert!(speed("9").is_err() && speed("nan").is_err());
    assert_eq!(output_format(".JPEG").unwrap(), "jpg");
    assert_eq!(output_format("audio").unwrap(), "mp3");
    assert!(output_format("exe").is_err());
}
#[test]
fn test_atempo_is_chained_inside_its_range() {
    assert_eq!(atempo(4.), ["atempo=2", "atempo=2.000000"]);
    assert_eq!(atempo(0.25), ["atempo=0.5", "atempo=0.500000"]);
}
#[test]
fn test_resize_and_trim_plans() {
    let info = Info {
        path: "x".into(),
        kind: "video".into(),
        width: 640,
        height: 360,
        duration: 30.,
        ..Info::default()
    };
    for s in ["50%", "320"] {
        assert_eq!(
            resize_plan(&info, s).unwrap().video,
            ["scale=320:180:flags=lanczos"]
        )
    }
    assert_eq!(
        resize_plan(&info, "100x100").unwrap().video,
        ["scale=100:100:flags=lanczos"]
    );
    assert!(resize_plan(&info, "99999x1").is_err());
    assert_eq!(
        resize_plan(&info, "0%").unwrap_err().message,
        "El tamaño tiene que estar entre 1 y 4096 píxeles por lado."
    );
    assert!(trim_plan(&info, "40").is_err() && trim_plan(&info, "10 5").is_err());
    assert_eq!(
        trim_plan(&info, "5 12").unwrap().before,
        ["-ss", "5.000", "-to", "12.000"]
    );
}
#[tokio::test]
async fn test_probe_tells_kinds_apart() {
    let _permit = JOBS.acquire().await.unwrap();
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    for kind in ["image", "gif", "video", "audio"] {
        let info = sample(d, kind).await;
        assert_eq!(info.kind, kind);
        if kind == "video" {
            assert!(info.has_audio && info.width == 320)
        }
    }
    let junk = d.join("junk.bin");
    std::fs::write(&junk, b"hola").unwrap();
    assert!(probe(junk).await.is_err());
    let webp = make(
        d,
        "anim.webp",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=160x120:r=10:d=1",
            "-c:v",
            "libwebp_anim",
        ],
    )
    .await;
    assert!(animated_webp(&webp).await);
    let info = probe(webp).await.unwrap();
    assert_eq!(info.kind, "gif");
    assert_eq!(info.frames, 10);
    assert_eq!(info.path, d.join("anim-webp.gif"));
}
#[tokio::test]
async fn test_every_effect_renders() {
    let _permit = JOBS.acquire().await.unwrap();
    let tmp = tempdir().unwrap();
    for kind in ["image", "gif", "video", "audio"] {
        let info = sample(tmp.path(), kind).await;
        for effect in EFFECTS.iter().filter(|e| e.kinds.contains(&kind)) {
            let name = effect.name;
            let arg = match name {
                "caption" => "hola",
                "meme" => "a | b",
                "trim" => "0.5 1.5",
                "resize" => "50%",
                _ => "",
            };
            let work = tmp.path().join(format!("{name}-{kind}"));
            std::fs::create_dir(&work).unwrap();
            let plan = effect.build(&info, arg, &work).await.unwrap();
            let fmt = default_output(&info, &plan).to_owned();
            let mut duration = output_duration(&info, &plan);
            if kind == "audio" && matches!(name, "speed" | "nightcore" | "slowed") {
                duration /= match name {
                    "speed" => 2.,
                    "nightcore" => 1.25,
                    _ => 0.82,
                }
            }
            let out = render(&info, plan, &work, LIMIT, None, name)
                .await
                .unwrap_or_else(|e| panic!("{name} {kind}: {e}"));
            assert_eq!(out.extension().unwrap().to_str().unwrap(), fmt);
            let result = probe(out).await.unwrap();
            assert!((1..=LIMIT).contains(&result.size));
            assert_eq!(result.kind, kind, "{name}");
            assert_eq!(result.has_audio, info.has_audio && name != "mute", "{name}");
            if kind != "image" {
                assert!(
                    (result.duration - duration).abs() < 0.35,
                    "{name} {kind} {} vs {duration}",
                    result.duration
                )
            }
            if info.visual() {
                let (w, h) = (info.width, info.height);
                let expected = match name {
                    "rotate" => (h, w),
                    "resize" => (w / 2, h / 2),
                    "caption" => (w, h + text::caption_bar(w, arg).unwrap().height()),
                    _ => (w, h),
                };
                assert_eq!((result.width, result.height), expected, "{name} {kind}");
            }
        }
    }
}
#[tokio::test]
async fn test_convert_and_refusals() {
    let _permit = JOBS.acquire().await.unwrap();
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    let video = sample(d, "video").await;
    for (fmt, kind) in [("gif", "gif"), ("mp3", "audio")] {
        let out = render(&video, Plan::default(), d, LIMIT, Some(fmt), "out")
            .await
            .unwrap();
        assert_eq!(probe(out).await.unwrap().kind, kind);
    }
    for (kind, fmt, reason) in [("gif", "mp3", "no tiene sonido"), ("audio", "gif", "audio")] {
        let info = sample(d, kind).await;
        let err = render(&info, Plan::default(), d, LIMIT, Some(fmt), "out")
            .await
            .unwrap_err();
        assert!(err.message.contains(reason));
    }
}
#[tokio::test]
async fn test_output_is_shrunk_to_fit_the_limit() {
    let _permit = JOBS.acquire().await.unwrap();
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    let noisy = make(
        d,
        "noise.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "nullsrc=s=640x480:r=30:d=6,geq=random(1)*255:128:128",
            "-c:v",
            "libx264",
            "-crf",
            "10",
            "-pix_fmt",
            "yuv420p",
        ],
    )
    .await;
    let info = probe(noisy).await.unwrap();
    assert!(info.size > 1_000_000);
    let out = render(&info, Plan::default(), d, 900_000, Some("mp4"), "out")
        .await
        .unwrap();
    assert!(out.metadata().unwrap().len() <= 900_000);
}
#[tokio::test]
async fn test_download_crops_only_real_black_bars() {
    let _permit = JOBS.acquire().await.unwrap();
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    let cases = [
        ("pad=320:568:0:194", true),
        ("pad=320:400:0:60", true),
        ("pad=640:180:160:0", true),
        ("pad=640:480:160:150", true),
        ("null", false),
        (
            "pad=320:568:0:194,drawbox=100:40:60:10:white:fill,drawbox=100:500:60:10:white:fill",
            false,
        ),
        (
            "pad=320:568:0:194,drawbox=c=white:t=fill:enable='gt(t,2)'",
            false,
        ),
        (
            "scale=320:320,format=gray,geq='255*exp(-(pow(X-160,2)+pow(Y-160,2))/2500)'",
            false,
        ),
        ("drawbox=c=black:t=fill", false),
    ];
    for (filters, crop) in cases {
        let source = make(
            d,
            "bars.mp4",
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=320x180:r=15:d=3",
                "-f",
                "lavfi",
                "-i",
                "sine=f=440:d=3",
                "-vf",
                filters,
                "-c:v",
                "libx264",
                "-crf",
                "30",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
            ],
        )
        .await;
        let info = probe(&source).await.unwrap();
        let out = fit(&info, d, 10 << 20, "bars").await.unwrap();
        assert_eq!(out != source, crop, "{filters}");
        if crop {
            let result = probe(out).await.unwrap();
            assert!(result.has_audio && (result.duration - 3.).abs() < 0.2);
            assert!((312..=320).contains(&result.width) && (172..=180).contains(&result.height));
            assert!(fit(&info, d, info.size, "again").await.unwrap().exists());
        }
    }
}
#[test]
fn test_ytdlp_errors_are_explained() {
    assert_eq!(
        ytdlp_message("ERROR: No suitable extractor found for URL x"),
        "No sé descargar de esa página."
    );
    assert!(ytdlp_message("ERROR: Sign in to confirm your age").contains("privado"));
    assert_eq!(ytdlp_message(""), "No pude descargarlo.");
}
#[tokio::test]
async fn test_files_that_could_read_the_server_are_refused() {
    let _permit = JOBS.acquire().await.unwrap();
    let tmp = tempdir().unwrap();
    for (name, content) in [
        (
            "evil.png",
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="200" height="200"><image xlink:href="text:/etc/passwd" width="200" height="200"/></svg>"#,
        ),
        (
            "evil.mp4",
            "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:10.0,\nconcat:file:///etc/passwd\n#EXT-X-ENDLIST\n",
        ),
        ("evil.bin", "ffconcat version 1.0\nfile '/etc/passwd'\n"),
        (
            "evil.gif",
            "push graphic-context\nviewbox 0 0 640 480\nimage over 0,0 0,0 0 'text:/etc/passwd'\n",
        ),
    ] {
        let path = tmp.path().join(name);
        std::fs::write(&path, content).unwrap();
        assert!(probe(path).await.is_err(), "{name}");
    }
}
#[tokio::test]
async fn test_inputs_are_read_only_as_their_probed_format() {
    let _permit = JOBS.acquire().await.unwrap();
    let tmp = tempdir().unwrap();
    let info = sample(tmp.path(), "video").await;
    assert_eq!(
        input_args(&info, &info.path)[..4],
        ["-protocol_whitelist", "file", "-f", "mov"]
    );
}
#[test]
fn test_emoji_are_drawn_in_color() {
    assert_eq!(
        text::segments("hola 😂 que 👍🏽!"),
        [
            (false, "hola "),
            (true, "😂"),
            (false, " que "),
            (true, "👍🏽"),
            (false, "!")
        ]
    );
    if text::emoji_font_path().is_some() {
        let bar = text::caption_bar(400, "😂😂😂").unwrap();
        assert!(bar.pixels().any(|p| {
            p[0].abs_diff(p[1])
                .max(p[0].abs_diff(p[2]))
                .max(p[1].abs_diff(p[2]))
                > 60
        }));
    }
}
#[test]
fn test_long_videos_that_cannot_fit_skip_the_fixed_quality_try() {
    let phone = Info {
        path: "x.mp4".into(),
        kind: "video".into(),
        width: 1080,
        height: 1920,
        duration: 95.,
        fps: 30.,
        size: 108_000_000,
        vcodec: "h264".into(),
        has_audio: true,
        ..Info::default()
    };
    let tries = |info: &Info| attempts("mp4", info, info.duration, 10 << 20);
    assert_eq!(tries(&phone).len(), 2);
    assert!(tries(&phone)[0].video_bitrate.is_some());
    for info in [
        Info {
            duration: 15.,
            size: 17_000_000,
            ..phone.clone()
        },
        Info {
            kind: "gif".into(),
            vcodec: "gif".into(),
            ..phone.clone()
        },
        Info {
            vcodec: "mjpeg".into(),
            ..phone
        },
    ] {
        assert!(tries(&info)[0].video_bitrate.is_none());
    }
}
fn swirl() -> Plan {
    Plan {
        magick: Some(vec!["-swirl".into(), "180".into()]),
        ..Plan::default()
    }
}
#[tokio::test]
async fn test_magick_and_jpeg_steps_do_not_probe_their_own_files() {
    let _permit = JOBS.acquire().await.unwrap();
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    let gif = sample(d, "gif").await;
    let video = sample(d, "video").await;
    let out = render(&gif, swirl(), d, LIMIT, None, "out").await.unwrap();
    assert!(!d.join("magick-in.pam").exists());
    let plan = get_effect("deepfry")
        .unwrap()
        .build(&video, "", d)
        .await
        .unwrap();
    let fried = render(&video, plan, d, LIMIT, None, "fried").await.unwrap();
    let result = probe(out).await.unwrap();
    assert_eq!(result.kind, "gif");
    assert_eq!(result.frames, gif.frames);
    assert!((result.duration - gif.duration).abs() < 0.15);
    let fried = probe(fried).await.unwrap();
    assert!(
        fried.kind == "video" && fried.has_audio && (fried.duration - video.duration).abs() < 0.2
    );
}
#[tokio::test]
async fn test_magick_on_a_still_image_matches_the_png_route() {
    let _permit = JOBS.acquire().await.unwrap();
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    let info = sample(d, "image").await;
    let out = render(&info, swirl(), d, LIMIT, None, "out").await.unwrap();
    let png = make(d, "ref-in.png", &["-i", info.path.to_str().unwrap()]).await;
    let reference = d.join("ref.png");
    run(
        &[
            MAGICK.clone(),
            format!("png:{}", png.display()),
            "-swirl".into(),
            "180".into(),
            format!("png:{}", reference.display()),
        ],
        60,
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        image::open(out).unwrap().into_rgb8(),
        image::open(reference).unwrap().into_rgb8()
    );
}
#[test]
fn test_ffmpeg_uses_half_the_cores_per_job() {
    let info = Info {
        path: "x.png".into(),
        kind: "image".into(),
        width: 10,
        height: 10,
        demuxer: "png_pipe".into(),
        ..Info::default()
    };
    let args = ffmpeg_command(
        &info.path,
        &info,
        &Plan::default(),
        "png",
        Path::new("y.png"),
        &Attempt::default(),
    );
    assert_eq!(
        args[args.iter().position(|s| s == "-threads").unwrap() + 1],
        THREADS.to_string()
    );
    let cpus = nix::unistd::sysconf(nix::unistd::SysconfVar::_NPROCESSORS_ONLN)
        .unwrap()
        .unwrap();
    assert_eq!(*THREADS, (cpus as usize / 2).clamp(2, 8));
}
#[tokio::test]
async fn test_download_that_does_not_fit_uses_the_whole_limit() {
    let _permit = JOBS.acquire().await.unwrap();
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    let source = make(
        d,
        "big.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=1280x720:r=60:d=8",
            "-f",
            "lavfi",
            "-i",
            "sine=d=8",
            "-vf",
            "noise=alls=25:allf=t",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "20",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "96k",
        ],
    )
    .await;
    let info = probe(source).await.unwrap();
    let limit = 1_500_000;
    assert!(info.size > limit * 2);
    let result = probe(fit(&info, d, limit, "big").await.unwrap())
        .await
        .unwrap();
    assert!(limit * 3 / 4 < result.size && result.size <= limit);
    assert!(result.has_audio && (result.duration - 8.).abs() < 0.2);
    assert_eq!(result.vcodec, "h264");
    assert_eq!(result.pix_fmt, "yuv420p");
}
#[tokio::test]
async fn test_hevc_and_ten_bits_are_sent_as_plain_h264_at_full_size() {
    let _permit = JOBS.acquire().await.unwrap();
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    for (name, codec, pixels) in [
        ("hevc", "libx265", "yuv420p"),
        ("ten", "libx264", "yuv420p10le"),
    ] {
        let source = make(
            d,
            &format!("{name}.mp4"),
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=1080x1920:r=30:d=1",
                "-c:v",
                codec,
                "-preset",
                "ultrafast",
                "-pix_fmt",
                pixels,
            ],
        )
        .await;
        let info = probe(&source).await.unwrap();
        let out = fit(&info, d, 20 << 20, name).await.unwrap();
        assert_ne!(out, source);
        let result = probe(out).await.unwrap();
        assert_eq!(result.vcodec, "h264");
        assert_eq!(result.pix_fmt, "yuv420p");
        assert_eq!((result.width, result.height), (1080, 1920));
    }
}
#[tokio::test]
async fn test_reserved_color_is_repaired() {
    let _permit = JOBS.acquire().await.unwrap();
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    let reserved =
        "h264_metadata=colour_primaries=3:transfer_characteristics=3:matrix_coefficients=3";
    let plain = make(
        d,
        "a.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x180:d=1",
            "-c:v",
            "libx264",
        ],
    )
    .await;
    let source = make(
        d,
        "b.mp4",
        &[
            "-i",
            plain.to_str().unwrap(),
            "-c",
            "copy",
            "-bsf:v",
            reserved,
        ],
    )
    .await;
    let info = probe(source).await.unwrap();
    let out = render(&info, Plan::default(), d, 5 << 20, Some("mp4"), "out")
        .await
        .unwrap();
    assert_eq!(probe(out).await.unwrap().kind, "video");
}
