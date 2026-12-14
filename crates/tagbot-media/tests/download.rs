//! Pruebas de media.py y ytpick.py: CLI, medición local y cancelación.
use serde_json::json;
use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tagbot_media::*;
use tempfile::tempdir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::sleep,
};

fn script(dir: &Path, body: &str) -> Downloader {
    let executable = dir.join("yt-dlp");
    std::fs::write(&executable,format!("#!/bin/bash\nset -eu\ncd \"$(dirname \"$0\")\"\nprintf '%s\\n' \"$@\" >> calls\n{body}\n")).unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut downloader = Downloader::default();
    downloader.executable = Some(executable);
    downloader
}
#[tokio::test]
async fn test_ytdlp_keeps_a_cache_next_to_the_database_and_fetches_fragments_in_parallel() {
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    let mut downloader = script(d, "exit 0");
    let cache = d.join("data/yt-dlp-cache");
    downloader.cache_dir = Some(cache.clone());
    for cached in [true, false] {
        let err = downloader
            .fetch("https://youtu.be/x", d, FetchOptions::new(10 << 20))
            .await
            .unwrap_err();
        assert!(err.message.contains("No encontré nada"));
        let args = std::fs::read_to_string(d.join("calls")).unwrap();
        assert_eq!(args.contains("--no-cache-dir"), !cached);
        assert!(cache.is_dir());
        if cached {
            assert!(args.contains(&format!("--cache-dir\n{}\n", cache.display())))
        }
        for option in [
            "--concurrent-fragments\n4",
            "--use-extractors\ndefault,-generic",
            "--trim-filenames\n80",
            "--match-filter\n!is_live & duration <=? 10800",
            "--max-filesize\n300M",
            "--merge-output-format\nmp4",
            "--no-playlist",
            "--ignore-config",
            "-J\n--simulate",
        ] {
            assert!(args.contains(option), "{option}")
        }
        downloader.cache_dir = None;
        std::fs::remove_file(d.join("calls")).unwrap();
    }
    std::fs::write(d.join("file"), "x").unwrap();
    downloader.cache_dir = Some(d.join("file/dir"));
    assert_eq!(downloader.cache_args().await, ["--no-cache-dir"]);
}
#[tokio::test]
async fn test_tiktok_random_block_is_retried() {
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    let downloader = script(
        d,
        r#"
if [[ $(grep -c '^--ignore-config$' calls) -lt 3 ]]; then
  echo 'ERROR: [TikTok] 1: Your IP address is blocked from accessing this post' >&2
  exit 1
fi
echo x > dl/v.mp4
"#,
    );
    let path = downloader
        .fetch("https://tiktok.com/x", d, FetchOptions::new(10 << 20))
        .await
        .unwrap();
    assert_eq!(path, d.join("dl/v.mp4"));
    assert_eq!(
        std::fs::read_to_string(d.join("calls"))
            .unwrap()
            .matches("--ignore-config")
            .count(),
        3
    );
}
#[tokio::test]
async fn audio_and_error_detail() {
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    let downloader = script(
        d,
        r#"echo 123456789 > dl/larger; echo x > dl/song.mp3; echo "$PWD/dl/song.mp3""#,
    );
    let opts = FetchOptions {
        audio: true,
        limit: MAX_INPUT_BYTES,
        max_duration: MAX_DURATION,
        max_size: "100M",
    };
    assert_eq!(
        downloader.fetch("fake", d, opts).await.unwrap(),
        d.join("dl/song.mp3")
    );
    let args = std::fs::read_to_string(d.join("calls")).unwrap();
    assert!(args.contains("-f\nba/b\n-x\n--audio-format\nmp3\n--audio-quality\n160K\n--\nfake"));
    assert!(
        !args.contains("-J")
            && args.contains("--max-filesize\n100M")
            && args.contains("duration <=? 600")
    );
    let failed = script(d, "echo 'ERROR: Please sign in' >&2; exit 1");
    assert_eq!(
        failed.fetch("fake", d, opts).await.unwrap_err().message,
        "Ese contenido es privado o pide iniciar sesión."
    );
}
async fn server(body: Vec<u8>) -> (String, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let heads = Arc::new(AtomicUsize::new(0));
    let gets = Arc::new(AtomicUsize::new(0));
    let counts = (heads.clone(), gets.clone());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = [0u8; 16384];
            let mut len = 0;
            while len < buf.len() && !buf[..len].windows(4).any(|s| s == b"\r\n\r\n") {
                let Ok(n) = socket.read(&mut buf[len..]).await else {
                    break;
                };
                if n == 0 {
                    break;
                }
                len += n;
            }
            let request = String::from_utf8_lossy(&buf[..len]);
            let head = request.starts_with("HEAD ");
            if head {
                counts.0.fetch_add(1, Ordering::Relaxed);
            } else {
                counts.1.fetch_add(1, Ordering::Relaxed);
            }
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: video/mp4\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = socket.write_all(reply.as_bytes()).await;
            if !head {
                let _ = socket.write_all(&body).await;
            }
        }
    });
    (url, heads, gets)
}
async fn clip(d: &Path) -> Vec<u8> {
    let path = d.join("source.mp4");
    let args = [
        "ffmpeg",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=160x120:r=10:d=1",
        "-c:v",
        "libx264",
        "-movflags",
        "+faststart",
        path.to_str().unwrap(),
    ];
    run(&args.map(str::to_owned), 30, None).await.unwrap();
    std::fs::read(path).unwrap()
}
#[tokio::test]
async fn measure_limits_head_and_coalesces_blind_formats() {
    let tmp = tempdir().unwrap();
    let body = clip(tmp.path()).await;
    let size = body.len();
    let (url, heads, gets) = server(body).await;
    let mut formats:Vec<_>=(0..14).map(|i|json!({"format_id":i.to_string(),"url":format!("{url}/{i}"),"protocol":"http","http_headers":{"X-Test":"hola"}})).collect();
    for f in &mut formats[..2] {
        f["width"] = json!(20)
    }
    let duration = ytpick::measure(&mut formats, 0.).await;
    assert_eq!(heads.load(Ordering::Relaxed), 12);
    assert_eq!(gets.load(Ordering::Relaxed), 1);
    assert_eq!(duration, 1.);
    assert!(formats[1]["filesize"].is_null());
    for f in &formats[2..] {
        assert_eq!(f["filesize"], size)
    }
    assert!(formats[12]["width"].is_null());
    let f = &formats[13];
    assert_eq!(f["width"], 160);
    assert_eq!(f["height"], 120);
    assert_eq!(f["vcodec"], "h264");
    assert_eq!(f["fps"], 10.);
    assert_eq!(f["acodec"], "none");
}
#[tokio::test]
async fn real_ytdlp_dump_measure_select_and_load_offline() {
    // Solo con un yt-dlp real indicado en YTDLP (ver CONTRIBUTING.md).
    let Some(installed) = std::env::var_os("YTDLP")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    else {
        eprintln!("omitida: define YTDLP con la ruta de yt-dlp");
        return;
    };
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    let body = clip(d).await;
    let (url, heads, gets) = server(body.clone()).await;
    let formats:Vec<_>=[("lo",80,60),("hi",160,120)].into_iter().map(|(id,w,h)|json!({
        "format_id":id,"format_note":if id=="hi"{"watermarked"}else{"clean"},"url":format!("{url}/{id}.mp4"),"width":w,"height":h,"vcodec":"avc1","acodec":"none","ext":"mp4","protocol":"http"
    })).collect();
    let info = json!({"id":"123","title":"demo","duration":1,"formats":formats,"extractor":"test","extractor_key":"Test","webpage_url":format!("{url}/watch")});
    std::fs::write(d.join("fixture.json"), info.to_string()).unwrap();
    // El extractor de prueba es un JSON local. Ambas etapas pasan por el CLI instalado.
    let downloader = script(
        d,
        &format!(
            r#"
args=("$@")
if [[ "${{args[-2]}}" == -- ]]; then
  args=("${{args[@]:0:$#-2}}" --load-info-json fixture.json)
fi
exec '{}' "${{args[@]}}"
"#,
            installed.display()
        ),
    );
    let out = downloader
        .fetch(&url, d, FetchOptions::new(10 << 20))
        .await
        .unwrap();
    let calls = std::fs::read_to_string(d.join("calls")).unwrap();
    assert!(
        calls.contains("--load-info-json") && calls.contains("-f\nlo\n"),
        "{calls}"
    );
    assert_eq!(heads.load(Ordering::Relaxed), 2);
    assert_eq!(gets.load(Ordering::Relaxed), 1);
    assert_eq!(std::fs::read(out).unwrap(), body);
    assert!(!d.join("yt-info.json").exists());
}
#[tokio::test]
async fn timeout_and_cancellation_kill_descendants() {
    let tmp = tempdir().unwrap();
    let d = tmp.path();
    let timeout = run(
        &[
            "sh".into(),
            "-c".into(),
            "(sleep 1.5; touch escaped) & wait".into(),
        ],
        1,
        Some(d),
    )
    .await
    .unwrap_err();
    assert_eq!(
        timeout.message,
        "Tardaba demasiado y lo he parado. Prueba con algo más corto."
    );
    let cwd = d.to_owned();
    let task = tokio::spawn(async move {
        run(
            &[
                "sh".into(),
                "-c".into(),
                "(touch started; sleep 0.5; touch escaped2) & wait".into(),
            ],
            10,
            Some(&cwd),
        )
        .await
    });
    tokio::time::timeout(Duration::from_secs(3), async {
        while !d.join("started").exists() {
            sleep(Duration::from_millis(10)).await
        }
    })
    .await
    .unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    sleep(Duration::from_millis(800)).await;
    assert!(!d.join("escaped").exists() && !d.join("escaped2").exists());
}

#[test]
fn fetch_future_is_send() {
    fn check_send<T: Send>(_: T) {}
    let downloader = Downloader::default();
    check_send(downloader.fetch("fake", Path::new("."), FetchOptions::new(1)));
}

#[tokio::test]
async fn selector_without_formats_and_with_split_audio() {
    let mut direct = json!({"format_id":"0","url":"https://example.invalid/audio","vcodec":"none","acodec":"aac"});
    assert_eq!(ytpick::select(&mut direct, 10 << 20).await, "0");
    let mut split = json!({"formats":[
        {"format_id":"140","vcodec":"none","acodec":"aac","filesize":960000,"tbr":128},
        {"format_id":"137","vcodec":"h264","acodec":"none","width":1920,"height":1080,"filesize":8000000}
    ]});
    assert_eq!(ytpick::select(&mut split, 10 << 20).await, "137+140");
    assert_eq!(
        ytpick::select(&mut json!({"formats":[]}), 10 << 20).await,
        "bv*+ba/b"
    );
}
