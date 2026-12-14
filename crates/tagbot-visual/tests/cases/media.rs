//! mediacmds.py a través del analizador real con ffmpeg y transporte de Discord simulado.
use super::*;
use std::time::Instant;
use tagbot_discord::COMMANDS;
use tagbot_media::{EFFECTS, MAX_INPUT_BYTES};

async fn fixture() -> (Bot, Recorder, Arc<Http>) {
    let state = App::memory(Config::default()).unwrap();
    let http = Arc::new(Http::default());
    let (bot, rest) = setup(&state, Some(http.clone())).await.unwrap();
    (bot, rest, http)
}
async fn sample(ext: &str) -> Download {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(format!("a.{ext}"));
    let mut args = vec![
        "ffmpeg",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=160x120:r=10:d=1",
    ];
    let mime = match ext {
        "png" => {
            args.extend(["-frames:v", "1"]);
            "image/png"
        }
        "gif" => "image/gif",
        "mp4" => {
            args.extend([
                "-f",
                "lavfi",
                "-i",
                "sine=f=440:d=1",
                "-shortest",
                "-c:v",
                "libx264",
                "-threads",
                "2",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
            ]);
            "video/mp4"
        }
        _ => panic!(),
    };
    args.push(path.to_str().unwrap());
    tagbot_media::run(
        &args.into_iter().map(str::to_owned).collect::<Vec<_>>(),
        30,
        None,
    )
    .await
    .unwrap();
    Download::new(
        std::fs::read(path).unwrap(),
        format!("https://example.org/a.{ext}"),
        200,
        mime,
    )
}
fn file(call: &Call) -> &tagbot_discord::File {
    call.files
        .first()
        .unwrap_or_else(|| panic!("{:?}", call.data()))
}

#[tokio::test]
async fn test_every_command_has_an_effect() {
    let (bot, _, _) = fixture().await;
    let mut reference: Vec<_> = COMMANDS
        .iter()
        .filter(|m| m.cog == "Media" && !matches!(m.name.as_str(), "download" | "convert"))
        .map(|m| m.name.as_str())
        .collect();
    reference.sort();
    let mut actual: Vec<_> = EFFECTS.iter().map(|e| e.name).collect();
    actual.sort();
    assert_eq!(actual, reference);
    for name in actual {
        assert!(bot.get_command(name).is_some())
    }
}

#[tokio::test]
async fn test_commands_and_help_page() {
    let (bot, rest, _) = fixture().await;
    for name in [
        "dl", "download", "convert", "togif", "tomp3", "reverse", "caption", "magik",
    ] {
        assert_eq!(bot.get_command(name).unwrap().meta.topic, "media");
        let mut dm = message(&format!(",{name}"));
        dm["guild_id"] = Value::Null;
        contains(&dispatch(&bot, &rest, dm).await, "dentro de un servidor");
    }
}
#[tokio::test]
async fn test_every_command_takes_only_free_text() {
    let (bot, rest, http) = fixture().await;
    for meta in COMMANDS.iter().filter(|m| m.cog == "Media") {
        let params = &bot.get_command(&meta.name).unwrap().meta.params;
        assert_eq!(params.len(), 1);
        assert!(params[0].rest && params[0].optional && params[0].name == "text");
        // Comprobar también los alias y el argumento vacío con el analizador de Discord.
        for name in std::iter::once(&meta.name).chain(&meta.aliases) {
            let call = dispatch(&bot, &rest, message(&format!(",{name}"))).await;
            let reason = match name.as_str() {
                "dl" | "download" | "ytdl" | "descargar" => "Pon el enlace",
                "convert" => "Dime a qué formato",
                _ => "No encontré ningún archivo",
            };
            contains(&call, reason);
            http.enqueue(Err(TagError::new("desconectado")));
            let call = dispatch(&bot, &rest, message(&format!(",{name} {URL} gif"))).await;
            contains(&call, "No pude descargar el archivo");
        }
    }
}

#[tokio::test]
async fn test_effect_through_the_real_command_parser() {
    let (bot, rest, http) = fixture().await;
    let png = sample("png").await;
    let mp4 = sample("mp4").await;
    let start = Instant::now();
    for (i, effect) in EFFECTS.iter().enumerate() {
        let input = if effect.kinds.contains(&"image") {
            &png
        } else {
            &mp4
        };
        let arg = match effect.name {
            "caption" => "hola que tal",
            "meme" => "a | b",
            "trim" => "0.1 0.8",
            "resize" => "50%",
            "speed" => "2",
            _ => "",
        };
        http.enqueue(Ok(input.clone()));
        let mut msg = attached(
            &format!(",{} {arg}", effect.name),
            &input.url,
            &input.content_type,
        );
        msg["author"] = user(90 + i as u64, "Eva");
        let call = dispatch(&bot, &rest, msg).await;
        assert!(!call.files.is_empty(), "{} {:?}", effect.name, call.data());
        assert!(file(&call).filename.starts_with(effect.name));
        assert!(!file(&call).data.is_empty());
        if effect.name == "caption" {
            assert_eq!(file(&call).filename, "caption.png");
        }
    }
    eprintln!("{} efectos: {:?}", EFFECTS.len(), start.elapsed());
}

#[tokio::test]
async fn test_effect_from_attachment_end_to_end() {
    let (bot, rest, http) = fixture().await;
    http.enqueue(Ok(sample("gif").await));
    let call = dispatch(&bot, &rest, attached(",reverse", URL, "image/gif")).await;
    assert_eq!(file(&call).filename, "reverse.gif");
    assert!(file(&call).data.starts_with(b"GIF8"));
    contains(
        &dispatch(&bot, &rest, attached(",speed 2", URL, "image/gif")).await,
        "Espera",
    );
    assert_eq!(http.urls().len(), 1);
}
#[tokio::test]
async fn test_no_file_is_explained() {
    let (bot, rest, _) = fixture().await;
    contains(
        &dispatch(&bot, &rest, message(",reverse")).await,
        "No encontré ningún archivo",
    );
}
#[tokio::test]
async fn test_typing_starts_before_looking_for_the_file() {
    let (bot, rest, _) = fixture().await;
    bot.dispatch(EVENT, message(",caption hola")).await;
    let calls = rest.take();
    assert_eq!(calls[0].path, "channels/300/typing");
    assert_eq!(calls[1].path, "channels/300/messages?limit=15&before=100");
    contains(&calls[2], "No encontré");
}
#[tokio::test]
async fn test_private_addresses_are_refused() {
    let state = App::memory(Config::default()).unwrap();
    let (bot, rest) = setup(&state, None).await.unwrap();
    for command in [
        ",dl http://127.0.0.1:8740/x",
        ",reverse http://[::1]/a.gif",
        ",togif http://127.0.0.1/x.mp4",
    ] {
        contains(
            &dispatch(&bot, &rest, message(command)).await,
            "Ese enlace no es válido.",
        );
    }
}
#[tokio::test]
async fn test_effect_refuses_the_wrong_kind() {
    let (bot, rest, http) = fixture().await;
    http.enqueue(Ok(sample("png").await));
    contains(
        &dispatch(&bot, &rest, attached(",reverse", URL, "image/png")).await,
        "solo funciona con GIF, vídeos y audios.",
    );
}
#[tokio::test]
async fn test_failed_command_does_not_spend_the_cooldown() {
    let (bot, rest, http) = fixture().await;
    let input = sample("png").await;
    http.enqueue(Ok(input.clone()));
    http.enqueue(Ok(input));
    assert!(
        dispatch(&bot, &rest, attached(",resize nada", URL, "image/png"))
            .await
            .files
            .is_empty()
    );
    let call = dispatch(&bot, &rest, attached(",resize 50%", URL, "image/png")).await;
    assert_eq!(file(&call).filename, "resize.png");
}

#[tokio::test]
async fn test_caption_recovers_discord_gif() {
    let gif = sample("gif").await;
    for pasted in [true, false] {
        let (bot, rest, http) = fixture().await;
        let base = "https://cdn.discordapp.com/attachments/1/2/video.gif";
        let url = if pasted {
            base.into()
        } else {
            format!("{base}?hm=old")
        };
        let fresh = format!("{base}?hm=new");
        let proxy = fresh.replace("cdn.discordapp.com", "media.discordapp.net");
        rest.reply(
            "attachments/refresh-urls",
            Ok(json!({"refreshed_urls":[{"original":url,"refreshed":fresh}]})),
        );
        let mut err = TagError::new("rechazado");
        err.status = Some(if pasted { 404 } else { 403 });
        http.enqueue(Err(err));
        if !pasted {
            http.enqueue(Err(TagError::new("timeout")))
        }
        http.enqueue(Ok(Download::new(
            gif.data.clone(),
            &proxy,
            200,
            "image/gif",
        )));
        let msg = if pasted {
            message(&format!(",caption hola {url}"))
        } else {
            attached(",caption hola", &url, "image/gif")
        };
        let call = dispatch(&bot, &rest, msg).await;
        assert_eq!(file(&call).filename, "caption.gif");
        assert!(file(&call).data.starts_with(b"GIF89a"));
        let mut expected = vec![url, fresh];
        if !pasted {
            expected.push(proxy);
        }
        assert_eq!(http.urls(), expected);
        assert!(
            http.calls
                .lock()
                .unwrap()
                .iter()
                .all(|c| c.1 == MAX_INPUT_BYTES as usize)
        );
    }
}
#[tokio::test]
async fn test_no_retry_for_permanent_errors_or_external_links() {
    let (bot, rest, http) = fixture().await;
    for (i, kind) in ["oversize", "external", "rate_limit"]
        .into_iter()
        .enumerate()
    {
        let host = if kind == "external" {
            "example.org"
        } else {
            "cdn.discordapp.com"
        };
        let url = format!("https://{host}/attachments/1/2/video.gif");
        let mut err = if kind == "oversize" {
            TagError::download_too_large(&url)
        } else {
            TagError::new("rechazado")
        };
        if kind == "rate_limit" {
            err.status = Some(429);
        }
        http.enqueue(Err(err));
        let call = dispatch(&bot, &rest, message(&format!(",dl {url}"))).await;
        contains(
            &call,
            if kind == "oversize" {
                "pesa más de 100.0 MB"
            } else {
                "No pude descargar el archivo."
            },
        );
        assert_eq!(http.urls().len(), i + 1);
    }
}
#[tokio::test]
async fn test_convert_and_download_with_audio() {
    let (bot, rest, http) = fixture().await;
    let input = sample("mp4").await;
    for (i, (cmd, name)) in [
        (",convert .GIF", "convertido.gif"),
        (",togif", "convertido.gif"),
        (",tomp3", "convertido.mp3"),
        (",dl", "input.mp4"),
        (",descargar --audio", "input.mp3"),
    ]
    .into_iter()
    .enumerate()
    {
        http.enqueue(Ok(input.clone()));
        let mut msg = if cmd.starts_with(",d") {
            reply(cmd, attached("", &input.url, "video/mp4"))
        } else {
            attached(cmd, &input.url, "video/mp4")
        };
        msg["author"] = user(200 + i as u64, "Ana");
        let call = dispatch(&bot, &rest, msg).await;
        assert_eq!(file(&call).filename, name);
    }
}

#[tokio::test]
async fn cdn_hit_and_discord_rejection() {
    let (bot, rest, http) = fixture().await;
    let url = "https://cdn.discordapp.com/attachments/1/2/x.png?hm=old";
    let png = sample("png").await;
    http.enqueue(Ok(Download::new(png.data, url, 200, "image/png")));
    let msg = attached(",rotate", url, "image/png");
    assert!(!dispatch(&bot, &rest, msg).await.files.is_empty());
    let mut second = message(",rotate https://cdn.discordapp.com/attachments/1/2/x.png?hm=new");
    second["author"] = user(77, "Sofi");
    rest.reply("channels/300/messages", Err(Error::Http(413, 0)));
    contains(
        &dispatch(&bot, &rest, second).await,
        "Discord dice que el archivo pesa demasiado.",
    );
    assert_eq!(http.urls(), [url]);
}

#[tokio::test]
async fn test_files_that_could_read_the_server_are_refused() {
    let (bot, rest, http) = fixture().await;
    for payload in [
        "#EXTM3U\n#EXTINF:1,\nmissing.ts\n",
        "ffconcat version 1.0\nfile missing.wav\n",
        "<svg/>",
    ] {
        http.enqueue(Ok(Download::new(payload, URL, 200, "image/png")));
        let call = dispatch(&bot, &rest, attached(",rotate", URL, "image/png")).await;
        assert!(call.files.is_empty());
        assert!(matches!(
            embed(&call)["description"].as_str(),
            Some(
                "Eso no parece una imagen, un GIF, un vídeo ni un audio."
                    | "No pude leer las dimensiones del archivo."
            )
        ));
    }
}
