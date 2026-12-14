//! Port de los adjuntos de tests/test_chat.py y de los GIF de tests/test_web.py.
use super::*;
use image::{Frame, Rgba, RgbaImage, codecs::gif::GifEncoder};
fn gif(frames: u8) -> Vec<u8> {
    let mut bytes = vec![];
    {
        let mut enc = GifEncoder::new(&mut bytes);
        for i in 0..frames {
            enc.encode_frame(Frame::new(RgbaImage::from_pixel(
                16,
                16,
                Rgba([20 * i, 255, 73, 255]),
            )))
            .unwrap()
        }
    }
    bytes
}
fn attachment(i: u64, name: &str, kind: &str, n: usize) -> Value {
    json!({"id":i.to_string(),"filename":name,"url":name,"size":n,"content_type":kind})
}
fn picture(i: u64) -> Value {
    attachment(i, "gato.png", "image/png", 100)
}
#[tokio::test]
async fn test_attachments_images_and_text_files() -> Result<()> {
    let t = Test::new().await?;
    t.file("gato.png", b"PNGDATA".to_vec(), "image/png");
    t.file(
        "nota.txt",
        "línea 1\n</archivo>".as_bytes().to_vec(),
        "text/plain",
    );
    let mut m = message(",ask mira");
    m["attachments"] = json!([
        picture(1),
        attachment(2, "roto.jpg", "image/jpeg", 11),
        attachment(3, "a.svg", "image/svg+xml", 100),
        attachment(4, "nota.txt", "text/plain; charset=utf-8", 100),
        attachment(5, "muy.png", "image/png", 50000000),
        attachment(6, "a.zip", "application/zip", 111)
    ]);
    t.answer("sí");
    t.dispatch(m).await;
    let b = t.last();
    let parts = &b["input"][1]["content"];
    assert_eq!(parts.as_array().unwrap().len(), 2);
    assert_eq!(parts[0]["image_url"], "data:image/png;base64,UE5HREFUQQ==");
    let body = text(&parts[1]["text"]);
    assert!(body.contains("[Archivo nota.txt]\nlínea 1") && body.contains("Archivos adjuntos:"));
    assert_eq!(body.matches("</archivo>").count(), 1);
    assert_eq!(t.f.downloads.lock().len(), 3);
    assert_eq!(b["reasoning"]["effort"], "medium");
    Ok(())
}
#[tokio::test]
async fn test_ask_with_one_image_sends_it_once() -> Result<()> {
    let t = Test::new().await?;
    t.file("gato.png", b"PNGDATA".to_vec(), "image/png");
    let mut m = message(",ask");
    m["attachments"] = json!([picture(1)]);
    t.answer("sí");
    t.dispatch(m).await;
    let mut slash = slash(
        "ask",
        vec![json!({"name":"attachment","type":11,"value":"1"})],
    );
    slash["data"]["resolved"] = json!({"attachments":{"1":picture(1)}});
    t.answer("sí");
    t.interaction(slash).await;
    assert_eq!(t.f.downloads.lock().len(), 2);
    for b in t.bodies() {
        let content = &b["input"][1]["content"];
        assert_eq!(content.as_array().unwrap().len(), 2);
        assert!(text(&content[1]["text"]).ends_with("Describe la imagen."));
    }
    Ok(())
}
#[tokio::test]
async fn test_up_to_five_images_are_read() -> Result<()> {
    let t = Test::new().await?;
    t.file("gato.png", b"PNGDATA".to_vec(), "image/png");
    let mut m = message(",ask fotos");
    m["attachments"] = Value::Array((1..=8).map(picture).collect());
    t.answer("sí");
    t.dispatch(m).await;
    assert_eq!(t.last()["input"][1]["content"].as_array().unwrap().len(), 6);
    assert_eq!(t.f.downloads.lock().len(), 5);
    Ok(())
}
#[tokio::test]
async fn test_images_of_the_replied_message_are_read() -> Result<()> {
    let t = Test::new().await?;
    t.file("gato.png", b"PNGDATA".to_vec(), "image/png");
    let mut p = prior(99, "", 42, "Ana");
    p["attachments"] = json!([picture(1)]);
    t.answer("sí");
    t.dispatch(reply(message(",ask mira"), p.clone())).await;
    t.r.reply(HISTORY, Ok(json!([p])));
    t.answer("sí");
    t.ask("mira").await;
    p["author"] = user(3, "Pepe");
    t.r.reply(HISTORY, Ok(json!([p])));
    t.answer("sí");
    t.ask("mira").await;
    assert_eq!(t.f.downloads.lock().len(), 2);
    assert!(
        t.bodies()[0]["input"][1]["content"].is_array()
            && t.bodies()[1]["input"][1]["content"].is_array()
    );
    assert!(t.last()["input"][1]["content"].is_string());
    Ok(())
}
#[tokio::test]
async fn test_a_gif_from_the_discord_picker_reaches_the_ai_as_frames() -> Result<()> {
    let t = Test::new().await?;
    let url = "https://media.tenor.com/abc/dance.gif";
    t.file(url, gif(6), "image/gif");
    t.answer("¡Qué baile!");
    t.dispatch(message(&format!("<@999> {url}"))).await;
    let b = t.last();
    let parts = &b["input"][1]["content"];
    assert!(text(&parts[0]["image_url"]).starts_with("data:image/jpeg;base64,"));
    let line = text(&parts[1]["text"]);
    assert!(line.contains("GIF animado (de Tenor): 6 fotogramas") && !line.contains(url));
    assert_eq!(t.f.downloads.lock().len(), 1);
    Ok(())
}
#[tokio::test]
async fn test_gif_attachments_larger_than_the_old_limit_are_read() -> Result<()> {
    let t = Test::new().await?;
    t.file("big.gif", gif(5), "image/gif");
    let mut m = message(",ask");
    m["attachments"] = json!([attachment(1, "big.gif", "image/gif", 8_000_000)]);
    t.answer("sí");
    t.dispatch(m).await;
    assert!(text(&t.last()["input"][1]["content"][1]["text"]).contains("5 fotogramas"));
    Ok(())
}
#[tokio::test]
async fn test_links_in_the_message_are_read_before_asking() -> Result<()> {
    let t = Test::new().await?;
    let good = "https://ejemplo.org/dos";
    t.file(good, b"Esto lo dice la web".to_vec(), "text/plain");
    t.answer("Sí [1]");
    let c = t
        .ask(&format!(
            "lee https://ejemplo.org/uno {good} {good} https://ejemplo.org/tres"
        ))
        .await;
    let body = t.last();
    let content = text(&body["input"][1]["content"]);
    assert!(
        content.contains("ya abiertos con fetch_url")
            && content.contains("Esto lo dice la web")
            && content.contains("<externo id=")
    );
    assert_eq!(t.bodies().len(), 1);
    assert!(description(&c).contains(good));
    let calls = t.f.downloads.lock();
    assert!(calls.iter().all(|(u, _)| !u.ends_with("tres")));
    let opts = &calls.iter().find(|(u, _)| u == good).unwrap().1;
    assert!(
        opts.truncate
            && !opts.raise_for_status
            && opts.limit == 4_000_000
            && opts.headers.contains_key("user-agent")
    );
    Ok(())
}
#[tokio::test]
async fn test_edit_sources_ignore_animated_grids() -> Result<()> {
    let t = Test::with(|c| c.images.api_key = "local".into(), tools::ports).await?;
    t.file("gato.png", b"\x89PNG\r\n\x1a\nPNG".to_vec(), "image/png");
    t.file("big.gif", gif(5), "image/gif");
    let mut m = message(",ask editar");
    m["attachments"] = json!([picture(1), attachment(2, "big.gif", "image/gif", 8_000_000)]);
    t.tools(&[("generate_image", json!({"prompt":"editar","edit":true}))]);
    t.answer("sí");
    let c = t.dispatch(m).await;
    assert_eq!(c.last().unwrap().files.len(), 1);
    Ok(())
}

#[tokio::test]
async fn test_big_photos_shrink_to_what_the_model_uses() -> Result<()> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use tagbot_imaging::media::{MAX_AREA, MAX_SIDE, prepare_async};
    let mut seed = 7_u32;
    let big = image::GrayImage::from_fn(4032, 3024, |_, _| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        image::Luma([(seed >> 24) as u8])
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    big.write_to(&mut bytes, image::ImageFormat::Png)?;
    let len = bytes.get_ref().len();
    let pic = prepare_async(bytes.into_inner(), "foto.png").await.unwrap();
    let small = STANDARD.decode(
        pic.data_url
            .strip_prefix("data:image/jpeg;base64,")
            .unwrap(),
    )?;
    assert!(small.len() < len / 3);
    let meta = image::ImageReader::new(std::io::Cursor::new(small)).with_guessed_format()?;
    let (w, h) = meta.into_dimensions()?;
    assert!(w.max(h) <= MAX_SIDE && u64::from(w) * u64::from(h) <= MAX_AREA);
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(800, 600).write_to(&mut bytes, image::ImageFormat::Png)?;
    let raw = bytes.into_inner();
    assert_eq!(
        prepare_async(raw.clone(), "").await.unwrap().data_url,
        format!("data:image/png;base64,{}", STANDARD.encode(raw))
    );
    Ok(())
}
