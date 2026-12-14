//! test_uwulock.py: OCR real contra un servidor local, repintado y enlaces.
use super::*;
use axum::{Json, Router, routing::post};
use image::{
    AnimationDecoder, Frame, Rgba, RgbaImage,
    codecs::gif::{GifDecoder, GifEncoder},
};
use std::io::Cursor;
pub const NOTHING: &str = r#"{"mensaje":false,"lineas":[]}"#;
pub const WRITTEN: &str =
    r#"{"mensaje":true,"lineas":[{"t":"Desuwulokeen bruh","c":[100,400,900,600]}]}"#;
pub const CAPTION: &str =
    r#"{"mensaje":false,"lineas":[{"t":"HOLA PERRO","c":[100,400,900,600]}]}"#;
const CDN: &str = "https://cdn.discordapp.com/attachments/1/2/logo_55.png";
pub async fn vision(answer: &str) -> (Config, Arc<AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut c = config();
    c.images.base_url = format!("http://{}", listener.local_addr().unwrap());
    c.images.api_key = "local".into();
    let hits = Arc::new(AtomicUsize::new(0));
    let count = hits.clone();
    let answer = answer.to_owned();
    let router = Router::new().route(
        "/chat/completions",
        post(move |Json(v): Json<Value>| async move {
            assert_eq!(v["max_completion_tokens"], 8000);
            assert_eq!(
                v["messages"][0]["content"][0]["text"],
                include_str!("../../src/read_prompt.txt")
            );
            assert!(
                v["messages"][0]["content"][1]["image_url"]["url"]
                    .as_str()
                    .unwrap()
                    .starts_with("data:image/jpeg;")
            );
            count.fetch_add(1, Ordering::SeqCst);
            Json(json!({"choices":[{"message":{"content":answer}}]}))
        }),
    );
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (c, hits)
}
pub async fn reads(answer: &str) -> (Rig, Arc<AtomicUsize>) {
    let (c, count) = vision(answer).await;
    (Rig::with(c, |_| {}).await, count)
}
fn png(im: RgbaImage) -> Vec<u8> {
    let mut data = Cursor::new(vec![]);
    im.write_to(&mut data, image::ImageFormat::Png).unwrap();
    data.into_inner()
}
fn picture(w: u32) -> Vec<u8> {
    png(RgbaImage::from_pixel(w, 200, Rgba([0, 0, 0, 255])))
}
fn gif(count: u32, ms: u32) -> Vec<u8> {
    let mut data = vec![];
    let mut enc = GifEncoder::new(&mut data);
    for i in 0..count {
        enc.encode_frame(Frame::from_parts(
            RgbaImage::from_pixel(300, 200, Rgba([i as u8 * 5, 0, 0, 255])),
            0,
            0,
            image::Delay::from_numer_denom_ms(ms, 1),
        ))
        .unwrap();
    }
    drop(enc);
    data
}
fn file(calls: &[Call]) -> &File {
    &posts(calls).last().unwrap().files[0]
}
#[tokio::test]
async fn test_images_get_the_frame() {
    let r = Rig::new().await;
    let calls = r
        .attached(
            1,
            "",
            vec![r.attachment("foto.png", picture(300), "image/png")],
        )
        .await;
    assert_eq!(file(&calls).filename, "fwoto.jpg");
    let im = image::load_from_memory(&file(&calls).data)
        .unwrap()
        .into_rgb8();
    assert_eq!(im.dimensions(), (300, 200));
    assert!(im.get_pixel(150, 2).0.iter().all(|&c| c > 150));
    assert!(im.get_pixel(150, 100).0.iter().all(|&c| c < 20));
}
#[tokio::test]
async fn test_a_picture_of_text_becomes_text() {
    let (r, hits) = reads(WRITTEN).await;
    for (i, mode) in [(1, "uwu"), (2, "mock")] {
        r.mode(mode);
        let calls = r
            .attached(
                i,
                "xd no",
                vec![
                    r.attachment("foto.png", picture(300), "image/png"),
                    r.attachment("SPOILER_foto.png", picture(301), "image/png"),
                ],
            )
            .await;
        let text = seal("Desuwulokeen bruh", mode, &[]);
        assert_eq!(
            body(&calls)["content"],
            format!("{}\n{text}\n||{text}||", seal("xd no", mode, &[]))
        );
        assert!(posts(&calls)[0].files.is_empty());
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        let usage = r.app.store.image_today(200, USER).unwrap();
        assert_eq!(usage.describes, 0);
        assert!((usage.cost - 0.02).abs() < 1e-6);
    }
}
#[tokio::test]
async fn test_text_over_a_picture_is_repainted() {
    let (r, _) = reads(CAPTION).await;
    let img = png(RgbaImage::from_fn(600, 400, |x, y| {
        if (60..540).contains(&x) && (160..240).contains(&y) {
            Rgba([255; 4])
        } else {
            Rgba([30, 90, 30, 255])
        }
    }));
    for (i, mode, name) in [(1, "uwu", "fwoto.jpg"), (2, "mock", "fOtO.jpg")] {
        r.mode(mode);
        let calls = r
            .attached(
                i,
                "",
                vec![r.attachment("foto.png", img.clone(), "image/png")],
            )
            .await;
        assert_eq!(file(&calls).filename, name);
        let mut im = image::load_from_memory(&file(&calls).data)
            .unwrap()
            .into_rgb8();
        assert!(im.get_pixel(300, 300)[1] > 70);
        let white = image::imageops::crop(&mut im, 60, 160, 480, 80)
            .to_image()
            .pixels()
            .filter(|p| p.0.iter().all(|&c| c > 200))
            .count();
        assert!((768..19200).contains(&white), "{white}");
    }
}
#[tokio::test]
async fn test_what_cannot_be_read_is_pixelated() {
    let too_many = json!({"mensaje":false,"lineas":vec![json!({"t":"hola","c":[0,10,800,90]});40]})
        .to_string();
    for answer in [
        "no",
        &too_many,
        r#"{"mensaje":false,"lineas":[{"t":"a","c":[0,0,0,0]}]}"#,
    ] {
        let (r, _) = reads(answer).await;
        r.mode("mock");
        let img = png(RgbaImage::from_fn(600, 400, |x, y| {
            Rgba([(x * y) as u8, x as u8, y as u8, 255])
        }));
        let calls = r
            .attached(1, "", vec![r.attachment("a.png", img, "image/png")])
            .await;
        let mut im = image::load_from_memory(&file(&calls).data)
            .unwrap()
            .into_rgb8();
        let colors: std::collections::HashSet<_> = image::imageops::crop(&mut im, 100, 100, 20, 20)
            .to_image()
            .pixels()
            .copied()
            .collect();
        assert!(colors.len() < 60)
    }
}
#[tokio::test]
async fn test_pictures_without_text_only_get_the_frame() {
    let (r, _) = reads(NOTHING).await;
    let a = r.attachment("foto.png", picture(300), "image/png");
    let calls = r.attached(1, "", vec![a.clone()]).await;
    assert_eq!(file(&calls).filename, "fwoto.jpg");
    r.mode("mock");
    let calls = r.attached(2, "", vec![a]).await;
    assert_eq!(&*file(&calls).data, picture(300));
}
#[tokio::test]
async fn test_pictures_are_not_read_without_need() {
    let (mut c, hits) = vision(NOTHING).await;
    c.ai_guilds.insert(201);
    let r = Rig::with(c, |_| {}).await;
    let a = r.attachment("foto.png", picture(300), "image/png");
    r.attached(1, "", vec![a.clone()]).await;
    let mut m = message("");
    m["attachments"] = json!([a]);
    assert!(r.send(m).await.is_empty());
    r.bot.dispatch("GUILD_CREATE", guild(200)).await;
    assert!(r.attached(2, "", vec![a]).await.is_empty());
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn test_moving_pictures_are_repainted_too() {
    let answer = json!({"mensaje":false,"lineas":(0..6).map(|i|json!({"t":"HOLA","c":[100,i*166+60,900,i*166+110]})).collect::<Vec<_>>()});
    let (r, hits) = reads(&answer.to_string()).await;
    r.mode("mock");
    let calls = r
        .attached(
            1,
            "",
            vec![r.attachment("foto.gif", gif(9, 70), "image/gif")],
        )
        .await;
    let frames = GifDecoder::new(Cursor::new(&file(&calls).data))
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap();
    assert_eq!(frames.len(), 9);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    for i in [0, 4, 8] {
        assert!(frames[i].buffer().pixels().any(|p| p[1] > 200))
    }
    let calls = r
        .attached(
            2,
            "",
            vec![r.attachment("slides.gif", gif(20, 900), "image/gif")],
        )
        .await;
    assert_eq!(body(&calls)["content"], REMOVED);
}
#[tokio::test]
async fn test_text_files_names_and_oversized_files() {
    let r = Rig::new().await;
    let mut huge = r.attachment("foto.png", vec![0], "image/png");
    huge["size"] = json!(1000000000);
    let calls = r
        .attached(
            1,
            "",
            vec![
                r.attachment("carta libre.txt", b"hola perro".to_vec(), "text/plain"),
                r.attachment("libre.pdf", b"%PDF".to_vec(), "application/pdf"),
                huge,
            ],
        )
        .await;
    assert_eq!(body(&calls)["content"], format!("{REMOVED}\n{REMOVED}"));
    assert_eq!(file(&calls).filename, "cawta_wibwe.txt");
    assert_eq!(
        &*file(&calls).data,
        seal("hola perro", "uwu", &[]).as_bytes()
    );
    assert_eq!(r.web.hits.lock().len(), 2);
}
#[tokio::test]
async fn test_an_error_while_changing_a_file_removes_it() {
    let r = Rig::new().await;
    let calls = r
        .attached(
            1,
            "hola rey",
            vec![r.attachment("x.png", b"roto".to_vec(), "image/png")],
        )
        .await;
    assert_eq!(
        body(&calls)["content"],
        format!("{}\n{REMOVED}", seal("hola rey", "uwu", &[]))
    );
    assert!(posts(&calls)[0].files.is_empty());
}
#[tokio::test]
async fn test_an_unexpected_error_does_not_let_the_file_through() {
    let (r, _) = reads("ilegible").await;
    r.web.put(CDN, picture(300), "image/png");
    let calls = r
        .attached(
            1,
            &format!("hola rey {CDN}"),
            vec![r.attachment("foto.png", picture(301), "image/png")],
        )
        .await;
    assert_eq!(body(&calls)["content"], seal("hola rey", "uwu", &[]));
    assert_eq!(posts(&calls)[0].files.len(), 2);
}
#[tokio::test]
async fn test_forwarded_messages() {
    let (r, _) = reads(NOTHING).await;
    let mut m = msg(1, "");
    m["message_snapshots"] = json!([{"message":{"content":"hola perro","attachments":[r.attachment("a.png",picture(300),"image/png")],"embeds":[{"type":"rich","title":"soy libre"}],"components":[{"components":[{"content":"y ahora"}]}]}}]);
    let calls = r.send(m).await;
    assert_eq!(
        body(&calls)["content"],
        format!(
            "-# ↪ reenviado\n{}",
            seal("hola perro\nsoy libre\ny ahora", "uwu", &[])
        )
    );
    assert_eq!(posts(&calls)[0].files.len(), 1);
}
#[tokio::test]
async fn test_stickers() {
    let (r, _) = reads(WRITTEN).await;
    r.web.put(
        "https://cdn.discordapp.com/stickers/7.png",
        picture(300),
        "image/png",
    );
    let mut m = msg(1, "");
    m["sticker_items"] = json!([{"id":7,"format_type":1}]);
    assert_eq!(
        body(&r.send(m).await)["content"],
        seal("Desuwulokeen bruh", "uwu", &[])
    );
    let mut m = msg(2, "");
    m["sticker_items"] = json!([{"id":8,"format_type":3}]);
    assert!(r.send(m).await.is_empty());
}

#[tokio::test]
async fn test_a_link_to_a_picture_of_text_becomes_text() {
    let (r, hits) = reads(WRITTEN).await;
    let fresh = format!("{CDN}?ex=1&");
    r.web.put(&fresh, picture(300), "image/png");
    r.web.put(
        "https://imgur.com/a",
        br#"<meta property="og:image" content="https://i.imgur.com/a.png">"#.to_vec(),
        "text/html",
    );
    r.web
        .put("https://i.imgur.com/a.png", picture(300), "image/png");
    for (i, mode) in [(1, "uwu"), (2, "mock")] {
        r.mode(mode);
        r.rest.reply(
            "attachments/refresh-urls",
            Ok(json!({"refreshed_urls":[{"original":CDN,"refreshed":fresh}]})),
        );
        let calls = r
            .send(msg(
                i,
                &format!("oye [mira]({CDN}) ||https://imgur.com/a||"),
            ))
            .await;
        assert_eq!(
            body(&calls)["content"],
            seal(
                "oye mira Desuwulokeen bruh ||Desuwulokeen bruh||",
                mode,
                &[]
            )
        );
    }
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}
#[tokio::test]
async fn test_a_gif_the_bot_cannot_download_is_checked_once_posted() {
    let url = "https://klipy.com/gifs/a";
    let proxy = "https://media.discordapp.net/gif.gif";
    for answer in [NOTHING, WRITTEN, ""] {
        let (r, _) = reads(answer).await;
        r.web.put(proxy, picture(300), "image/png");
        let preview = if answer.is_empty() {
            json!([])
        } else {
            json!([{"type":"gifv","url":url,"video":{"proxy_url":proxy},"thumbnail":{"proxy_url":"otra"}}])
        };
        let path = "webhooks/900/t/messages/10001?wait=true";
        r.rest.reply(path, Ok(json!({"embeds":preview})));
        let delete = "webhooks/900/t/messages/10001";
        if answer.is_empty() {
            r.rest.reply(delete, Err(Error::Http(404, 10015)));
        }
        let calls = r.send(msg(1, &format!("mira {url}"))).await;
        assert_eq!(posts(&calls)[0].data()["content"], format!("[gif]({url})"));
        assert_eq!(
            calls
                .iter()
                .any(|c| c.method == Method::Delete && c.path == delete),
            answer != NOTHING
        );
        assert_eq!(deleted(&calls, 10001), answer.is_empty());
        assert_eq!(
            calls
                .iter()
                .any(|c| c.method == Method::Patch && c.body["content"] == url),
            answer == NOTHING
        );
        assert!(!body(&calls)["content"].as_str().unwrap().contains("https"));
        assert!(!r.web.hits.lock().iter().any(|v| v == "otra"));
    }
}
#[tokio::test]
async fn test_other_links() {
    let (r, hits) = reads(NOTHING).await;
    r.mode("mock");
    let url = "https://a.com/foto.png";
    r.web.put(url, picture(300), "image/png");
    r.web.put(
        "https://a.com/",
        br#"<meta property="og:image" content="https://a.com/foto.png">"#.to_vec(),
        "text/html",
    );
    let calls = r.send(msg(1, url)).await;
    assert_eq!(&*file(&calls).data, picture(300));
    assert_eq!(body(&calls)["content"], "");
    for (i, url) in [
        "https://a.com/",
        "https://a.com/404",
        "https://youtu.be/hola-soy-libre",
    ]
    .iter()
    .enumerate()
    {
        let calls = r.send(msg(2 + i as u64, &format!("mira {url}"))).await;
        assert!(!body(&calls)["content"].as_str().unwrap().contains("http"));
        assert!(posts(&calls)[0].files.is_empty());
    }
    let prev = r.web.hits.lock().len();
    let calls = r.send(msg(8, &"https://a.com/otra.png ".repeat(8))).await;
    assert_eq!(r.web.hits.lock().len() - prev, 5);
    assert!(!body(&calls)["content"].as_str().unwrap().contains("https"));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}
#[tokio::test]
async fn test_a_link_to_a_picture_with_text_is_uploaded() {
    let (r, _) = reads(CAPTION).await;
    r.web
        .put("https://a.com/foto.png", picture(300), "image/png");
    let calls = r.send(msg(1, "mira https://a.com/foto.png")).await;
    assert_eq!(body(&calls)["content"], seal("mira", "uwu", &[]));
    assert_eq!(file(&calls).filename, "fwoto.jpg");
}
#[tokio::test]
async fn test_the_bot_does_not_speak_for_them() {
    let (r, _) = reads(WRITTEN).await;
    let mut ctx = r.bot.context(CREATE, msg(5, ""));
    r.app.remove_lock(200, USER).unwrap();
    ctx.send("hola perro").await.unwrap();
    assert_eq!(r.rest.take()[0].data()["content"], "hola perro");
    r.mode("uwu");
    let out=Out::new(json!({"content":"hola perro","embeds":[{"title":"soy libre","description":"hola rey","image":{"url":"attachment://imagine.png"}}]})).file(File::new("imagine.png",picture(300)));
    ctx.reply(out).await.unwrap();
    let calls = r.rest.take();
    assert_eq!(
        calls[0].body["content"],
        format!(
            "{}\n{}",
            seal("hola perro", "uwu", &[]),
            seal("Desuwulokeen bruh", "uwu", &[])
        )
    );
    assert_eq!(calls[0].body["embeds"][0]["title"], "swoy wibwe");
    assert!(calls[0].body["embeds"][0]["image"].is_null() && calls[0].files.is_empty());
    ctx.command = Some(Arc::new(
        Command::port("uwulocks", |_| async { Ok(()) }).unwrap(),
    ));
    let text = "hola perro https://mika.onl/a";
    ctx.send(Out::from(text).file(File::new("ranking.png", vec![99])))
        .await
        .unwrap();
    let calls = r.rest.take();
    assert_eq!(
        calls[0].body["content"],
        seal(text, "uwu", &["https://mika.onl/a"])
    );
    assert_eq!(calls[0].files[0].filename, "ranking.png");
}
#[tokio::test]
async fn test_contexts_are_the_locked_kind() {
    let r = Rig::new().await;
    let mut raw = slash("tag", vec![]);
    raw["member"]["user"] = user(USER, "Pepe");
    let ctx = r.bot.context("INTERACTION_CREATE", raw);
    ctx.send(
        Out::from("hola perro ".repeat(400))
            .ephemeral()
            .file(File::new("foto.png", picture(300)))
            .components(vec![json!({"type":1,"components":[{"custom_id":"igual"}]})]),
    )
    .await
    .unwrap();
    let calls = r.rest.take();
    assert_eq!(calls[0].body["type"], 5);
    assert!(calls.len() > 2 && calls.iter().all(Call::ephemeral));
    for c in &calls[1..] {
        assert!(c.data()["content"].as_str().unwrap().encode_utf16().count() <= 2000)
    }
    assert_eq!(
        calls.last().unwrap().data()["components"][0]["components"][0]["custom_id"],
        "igual"
    );
    ctx.edit_original("hola").await.unwrap();
    assert_eq!(r.rest.take()[0].body["content"], seal("hola", "uwu", &[]));
}

#[tokio::test(start_paused = true)]
async fn review_edit_during_delete_keeps_only_unchanged_attachment_bytes() {
    let r = Rig::new().await;
    let mut keep = r.attachment("nota.txt", b"hola perro".to_vec(), "text/plain");
    keep["id"] = json!("800");
    let mut m = msg(495, "primero");
    m["attachments"] = json!([
        keep,
        r.attachment("viejo.txt", b"viejo".to_vec(), "text/plain")
    ]);
    r.rest
        .reply("channels/300/messages/495", Err(Error::Http(500, 0)));
    r.bot.submit(CREATE, m);
    tokio::task::yield_now().await;
    assert!(deleted(&r.rest.calls(), 495));
    keep["description"] = json!("soy libre");
    r.bot.submit(
        UPDATE,
        json!({"id":495,"guild_id":200,"channel_id":300,"content":"último",
        "attachments":[r.attachment("otro.txt",b"otro".to_vec(),"text/plain"),keep]}),
    );
    r.bot.idle().await;
    let calls = r.rest.take();
    assert_eq!(
        body(&calls)["content"],
        format!("{}\n{REMOVED}", seal("último", "uwu", &[]))
    );
    assert_eq!(posts(&calls)[0].files.len(), 1);
    assert_eq!(file(&calls).description.as_deref(), Some("swoy wibwe"));
    assert_eq!(
        &*file(&calls).data,
        seal("hola perro", "uwu", &[]).as_bytes()
    );
}

#[tokio::test]
async fn review_link_filename_cannot_cancel_whole_repost() {
    let (r, _) = reads(NOTHING).await;
    let url = "https://a.com/mi%22foto.png";
    r.web.put(url, picture(300), "image/png");
    let calls = r.send(msg(496, &format!("hola perro {url}"))).await;
    assert!(deleted(&calls, 496));
    assert_eq!(body(&calls)["content"], seal("hola perro", "uwu", &[]));
    assert!(!file(&calls).filename.contains('"'));
}

#[tokio::test(start_paused = true)]
async fn review_timeouts_remove_unread_files_and_staged_previews() {
    let r = Rig::new().await;
    let item = r.attachment("nota.png", picture(300), "image/png");
    let proxy = "https://media.discordapp.net/movie.gif";
    r.web
        .stalled
        .lock()
        .extend([item["url"].as_str().unwrap().into(), proxy.into()]);
    let calls = r.attached(510, "hola", vec![item]).await;
    assert!(deleted(&calls, 510));
    assert!(body(&calls)["content"].as_str().unwrap().ends_with(REMOVED));
    assert!(posts(&calls)[0].files.is_empty());
    let url = "https://klipy.com/gifs/b";
    r.rest.reply(HOOK, Ok(json!({"id":"550"})));
    r.rest.reply(
        "webhooks/900/t/messages/550?wait=true",
        Ok(json!({"embeds":[{"type":"gifv","url":url,"video":{"proxy_url":proxy}}]})),
    );
    let calls = r.send(msg(511, url)).await;
    assert!(
        calls
            .iter()
            .any(|c| c.method == Method::Delete && c.path == "webhooks/900/t/messages/550")
    );
    assert!(!body(&calls)["content"].as_str().unwrap().contains("http"));
    assert!(posts(&calls).last().unwrap().files.is_empty());
}
