//! mediacmds.py: límites, limpieza de procesos y extracción local de un vídeo.
use super::*;
use axum::{Json, Router, routing::get};
use futures::future::BoxFuture;
use std::{fs, os::unix::fs::PermissionsExt, sync::Arc};
use tagbot_app::{Config, services::TagHttp};
use tagbot_discord::{Bot, json, testkit::*};
use tagbot_net::{Download, FetchOptions};
use tokio::time::{sleep, timeout};

struct Loopback;
impl TagHttp for Loopback {
    fn fetch<'a>(
        &'a self,
        _: &'a str,
        _: FetchOptions,
    ) -> BoxFuture<'a, tagbot_core::Result<Download>> {
        Box::pin(async { panic!("la página se descarga con yt-dlp") })
    }
}

fn with_script(dir: &Path, script: &str) -> anyhow::Result<(Bot, Recorder)> {
    let exe = dir.join("yt-dlp");
    fs::write(
        &exe,
        format!(
            "#!/bin/bash\nset -eu\ncd \"$(dirname \"$0\")\"\nprintf '%s\\n' \"$@\" >> calls\n{script}\n"
        ),
    )?;
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o700))?;
    let mut downloader = media::Downloader::default();
    downloader.executable = Some(exe);
    let state = App::memory(Config::default())?;
    let mut builder = state.builder();
    builder.state::<Arc<dyn TagHttp>>(Arc::new(Loopback));
    install_with(&mut builder, downloader)?;
    Ok(builder.test()?)
}

#[test]
fn test_ytdlp_keeps_a_cache_next_to_the_database_and_fetches_fragments_in_parallel() {
    assert_eq!(ytdlp_cache(":memory:"), None);
    assert_eq!(ytdlp_cache("file:abc"), None);
    assert_eq!(
        ytdlp_cache("/tmp/data/tags.sqlite3"),
        Some("/tmp/data/yt-dlp-cache".into())
    );
}

#[tokio::test]
async fn guild_file_limit_and_margin() -> anyhow::Result<()> {
    let (bot, _) = Builder::default().test()?;
    let ctx = bot.context("MESSAGE_CREATE", message(""));
    assert_eq!(limit(&ctx), (10 << 20) - LIMIT_MARGIN);
    for (tier, mb) in [(0, 10), (2, 50), (3, 100)] {
        let mut g = guild(200);
        g["premium_tier"] = json!(tier);
        bot.dispatch("GUILD_CREATE", g).await;
        assert_eq!(limit(&ctx), (mb << 20) - LIMIT_MARGIN);
        check_size(mb << 20, limit(&ctx))?;
        let error = check_size((mb + 1) << 20, limit(&ctx)).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!(
                "El resultado pesa {}.0 MB y el límite de este servidor es {mb}.0 MB.",
                mb + 1
            )
        );
    }
    Ok(())
}

#[tokio::test]
async fn cancel_process_tree_and_tempdir() -> anyhow::Result<()> {
    for shutdown in [true, false] {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let (bot, rest) = with_script(
            dir,
            r#"
while [[ $1 != -o ]]; do shift; done
dirname "$(dirname "$2")" > work
(touch started; sleep 0.5; touch escaped) & wait
"#,
        )?;
        let command = ",dl http://127.0.0.1/watch";
        let task = if shutdown {
            bot.submit("MESSAGE_CREATE", message(command));
            None
        } else {
            let mut ctx = bot.context("MESSAGE_CREATE", message(command));
            ctx.args = json!({"text":"http://127.0.0.1/watch"});
            Some(tokio::spawn(async move {
                ctx.bot.state::<Media>()?.job(&ctx, "download").await
            }))
        };
        timeout(Duration::from_secs(5), async {
            while !dir.join("started").exists() {
                sleep(Duration::from_millis(10)).await
            }
        })
        .await?;
        let work = PathBuf::from(fs::read_to_string(dir.join("work"))?.trim());
        assert!(work.is_dir());
        if let Some(task) = task {
            task.abort();
            assert!(task.await.unwrap_err().is_cancelled());
        } else {
            bot.shutdown().await;
        }
        sleep(Duration::from_millis(650)).await;
        assert!(!work.exists() && !dir.join("escaped").exists());
        assert!(rest.take().iter().all(|c| c.files.is_empty()));
    }
    Ok(())
}

#[tokio::test]
async fn download_with_local_extractor() -> anyhow::Result<()> {
    // Solo con un yt-dlp real indicado en YTDLP (ver CONTRIBUTING.md).
    let Some(installed) = std::env::var_os("YTDLP")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_file())
    else {
        eprintln!("omitida: define YTDLP con la ruta de yt-dlp");
        return Ok(());
    };
    let installed = installed.as_path();
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let plugin = dir.join("plugins/fixture/yt_dlp_plugins/extractor");
    fs::create_dir_all(&plugin)?;
    // Solo se sustituye el sitio. yt-dlp descarga la ficha y el vídeo por HTTP
    // local, con los mismos dos procesos, selector y opciones que en producción.
    fs::write(
        plugin.join("local.py"),
        r#"
from yt_dlp.extractor.common import InfoExtractor
class VisualFixtureIE(InfoExtractor):
    _VALID_URL = r'http://127\.0\.0\.1:\d+/watch/(?P<id>\d+)'
    def _real_extract(self, url):
        return self._download_json(url, self._match_id(url))
"#,
    )?;
    let path = dir.join("clip.mp4");
    media::run(
        &[
            "ffmpeg",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=160x120:r=10:d=1",
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:d=1",
            "-c:v",
            "libx264",
            "-threads",
            "2",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            path.to_str().unwrap(),
        ]
        .map(str::to_owned),
        30,
        None,
    )
    .await?;
    let video = fs::read(path)?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    let info = json!({"id":"123","title":"demo","duration":1,"formats":[
        {"format_id":"original","url":format!("{url}/clip.mp4"),"width":160,"height":120,"vcodec":"avc1","acodec":"aac","ext":"mp4","filesize":video.len()},
        {"format_id":"marca","url":format!("{url}/marca.mp4"),"width":320,"height":240,"format_note":"watermarked","vcodec":"avc1","acodec":"aac","ext":"mp4","filesize":video.len()*3}
    ]});
    let body = video.clone();
    let router = Router::new()
        .route("/watch/123", get(move || async move { Json(info) }))
        .route("/clip.mp4", get(move || async move { body }));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let (bot, rest) = with_script(
        dir,
        &format!(
            r#"exec '{}' --no-plugin-dirs --plugin-dirs "$PWD/plugins" --proxy '' "$@" 2>>errors"#,
            installed.display()
        ),
    )?;
    let start = Instant::now();
    bot.dispatch("MESSAGE_CREATE", message(&format!(",dl {url}/watch/123")))
        .await;
    let calls = rest.take();
    let args = fs::read_to_string(dir.join("calls"))?;
    let errors = fs::read_to_string(dir.join("errors"))?;
    let file = calls
        .iter()
        .find_map(|c| c.files.first())
        .unwrap_or_else(|| panic!("{calls:?} {errors} {args}"));
    assert_eq!(file.filename, "demo.mp4");
    assert_eq!(&*file.data, video);
    for flag in [
        "--use-extractors\ndefault,-generic",
        "--load-info-json",
        "-J\n--simulate",
        "-f\noriginal",
        "--concurrent-fragments\n4",
    ] {
        assert!(args.contains(flag), "{args}");
    }
    eprintln!(
        "Descarga con yt-dlp y servidor local: {:?}",
        start.elapsed()
    );
    Ok(())
}

#[test]
fn drawing_seals_caption_and_both_meme_lines_before_rasterising() {
    for mode in ["uwu", "mock"] {
        let top = tagbot_uwu::seal_short("perroverde", mode);
        let bottom = tagbot_uwu::seal_short("libre", mode);
        assert_ne!(top, "perroverde");
        assert_ne!(bottom, "libre");
        assert_eq!(drawing_text("caption", "perroverde", mode), top);
        for arg in ["perroverde | libre", "perroverde; libre"] {
            let rendered = drawing_text("meme", arg, mode);
            assert_eq!(media::split_two(&rendered), (top.as_str(), bottom.as_str()));
        }
        assert_eq!(
            media::split_two(&drawing_text("meme", " | ", mode)),
            ("", "")
        );
    }
}

#[tokio::test]
async fn mock_meme_keeps_mixed_case_in_both_halves_of_the_overlay() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let info = media::Info {
        kind: "image".into(),
        width: 320,
        height: 240,
        ..Default::default()
    };
    let mixed = drawing_text("meme", "hola | rey", "mock");
    let plan = mock_meme(&info, mixed.clone(), dir.path()).await?;
    let first = image::open(&plan.inputs[0])?.into_rgba8();
    let plan = mock_meme(&info, mixed.to_uppercase(), dir.path()).await?;
    let second = image::open(&plan.inputs[0])?.into_rgba8();
    for y in [0, 120] {
        let half =
            |img: &image::RgbaImage| image::imageops::crop_imm(img, 0, y, 320, 120).to_image();
        assert!(half(&first) != half(&second));
    }
    Ok(())
}
