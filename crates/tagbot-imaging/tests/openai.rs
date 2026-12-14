//! Pruebas del cliente de tagbot/images.py contra un servidor local, sin Discord ni llamadas externas.
use axum::{
    Json, Router,
    body::to_bytes,
    extract::{DefaultBodyLimit, FromRequest, Multipart, Request, State},
    http::StatusCode,
    routing::post,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use bytes::Bytes;
use image::GenericImageView;
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{collections::VecDeque, sync::Arc};
use tagbot_core::errors::Kind;
use tagbot_imaging::images::*;
use tokio::{net::TcpListener, sync::mpsc};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfixture-image";
const GENERATED: &[u8] = b"\x89PNG\r\n\x1a\ngenerated";

struct Recorded {
    path: String,
    body: Value,
    files: Vec<(String, String, String, Bytes)>,
}
#[derive(Clone)]
struct Fake {
    tx: mpsc::UnboundedSender<Recorded>,
    responses: Arc<Mutex<VecDeque<(u16, Value)>>>,
}

async fn record(State(fake): State<Fake>, request: Request) -> (StatusCode, Json<Value>) {
    assert_eq!(request.headers()["authorization"], "Bearer sk-test");
    let path = request.uri().path().to_owned();
    let mut files = vec![];
    let body = if request.headers()["content-type"]
        .to_str()
        .unwrap()
        .starts_with("multipart/")
    {
        let mut form = Multipart::from_request(request, &()).await.unwrap();
        let mut fields = json!({});
        while let Some(field) = form.next_field().await.unwrap() {
            let name = field.name().unwrap().to_owned();
            if let Some(file) = field.file_name() {
                files.push((
                    name,
                    file.into(),
                    field.content_type().unwrap().into(),
                    field.bytes().await.unwrap(),
                ));
            } else {
                fields[name] = Value::String(field.text().await.unwrap());
            }
        }
        fields
    } else {
        let raw = to_bytes(request.into_body(), 64 * 1024 * 1024)
            .await
            .unwrap();
        serde_json::from_slice(&raw).unwrap()
    };
    fake.tx.send(Recorded { path, body, files }).unwrap();
    let (status, body) = fake
        .responses
        .lock()
        .pop_front()
        .unwrap_or_else(|| (200, picture()));
    (StatusCode::from_u16(status).unwrap(), Json(body))
}

async fn openai(replies: Vec<(u16, Value)>) -> (OpenAIImages, mpsc::UnboundedReceiver<Recorded>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let fake = Fake {
        tx,
        responses: Arc::new(Mutex::new(replies.into())),
    };
    let app = Router::new()
        .route("/v1/{*tail}", post(record))
        .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
        .with_state(fake);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let settings = ImageSettings {
        base_url: format!("http://{}/v1///", listener.local_addr().unwrap()),
        api_key: "sk-test".into(),
        ..Default::default()
    };
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (OpenAIImages::new(settings).unwrap(), rx)
}
fn picture() -> Value {
    json!({"data":[{"b64_json":STANDARD.encode(GENERATED)}]})
}
fn source() -> SourceImage {
    SourceImage {
        data: Bytes::from_static(PNG),
        name: "imagen1.png".into(),
        mime: "image/png".into(),
    }
}

#[tokio::test]
async fn test_imagine_generates_and_replies_with_an_embed_and_the_file() {
    let (api, mut rx) = openai(vec![]).await;
    let image = api
        .generate("un gato astronauta", &api.settings.model, "medium")
        .await
        .unwrap();
    let request = rx.recv().await.unwrap();
    assert_eq!(request.path, "/v1/images/generations");
    assert_eq!(
        request.body,
        json!({"model":"gpt-image-2.6-flare","prompt":"un gato astronauta","n":1,"size":"auto","quality":"medium","moderation":"low"})
    );
    assert_eq!(image.data, GENERATED);
    assert_eq!(image.cost, 0.063);
    assert_eq!(image.model, "gpt-image-2.6-flare");
    assert_eq!(image.revised_prompt, None);
}

#[tokio::test]
async fn test_imagine_shows_the_revised_prompt_and_has_no_options() {
    let mut reply = picture();
    reply["data"][0]["revised_prompt"] = json!("Un barco pirata al atardecer");
    let (api, mut rx) = openai(vec![(200, reply)]).await;
    let prompt = "un barco -size wide -use dall-e-3";
    let image = api
        .generate(prompt, &api.settings.model, "high")
        .await
        .unwrap();
    let request = rx.recv().await.unwrap();
    assert_eq!(request.body["prompt"], prompt);
    assert_eq!(request.body["size"], "auto");
    assert_eq!(
        image.revised_prompt.as_deref(),
        Some("Un barco pirata al atardecer")
    );
}

#[tokio::test]
async fn test_openai_errors_are_explained_and_the_reserved_image_is_returned() {
    let cases = [
        (
            400,
            json!({"error":{"code":"moderation_blocked","message":"x"}}),
            "normas de seguridad",
        ),
        (
            400,
            json!({"error":{"message":"Your request was rejected by the safety system."}}),
            "normas de seguridad",
        ),
        (
            400,
            json!({"error":{"type":"content_policy_violation"}}),
            "normas de seguridad",
        ),
        (
            401,
            json!({"error":{"message":"bad key"}}),
            "clave de OpenAI no es válida",
        ),
        (
            429,
            json!({"error":{"code":"insufficient_quota","message":"x"}}),
            "se le acabó el crédito",
        ),
        (
            429,
            json!({"error":{"message":"Billing limit"}}),
            "se le acabó el crédito",
        ),
        (
            429,
            json!({"error":{"code":"rate_limit_exceeded","message":"x"}}),
            "demasiadas peticiones",
        ),
        (
            403,
            json!({"error":{"message":"Your organization must be verified"}}),
            "no tiene acceso al modelo «mi modelo»",
        ),
        (
            404,
            json!({"error":{"code":"model_not_found"}}),
            "no existe o tu clave no puede usarlo",
        ),
        (
            503,
            json!({"error":{"message":"overloaded"}}),
            "OpenAI está fallando",
        ),
        (
            400,
            json!({"error":{"message":"Invalid size"}}),
            "OpenAI rechazó la petición: Invalid size",
        ),
        (422, json!([]), "OpenAI rechazó la petición: 422"),
        (200, json!({"data":[]}), "no devolvió ninguna imagen"),
        (200, json!({"data":[{"b64_json":"%%%"}]}), "imagen ilegible"),
        (
            200,
            json!({"data":[{"b64_json":"YWJj"}]}),
            "imagen ilegible",
        ),
    ];
    let (api, mut rx) = openai(cases.iter().map(|(s, d, _)| (*s, d.clone())).collect()).await;
    for (_, _, message) in cases {
        let error = api
            .generate("gato", "mi modelo", "medium")
            .await
            .unwrap_err();
        assert_eq!(error.kind, Kind::Image);
        assert!(error.message.contains(message), "{error}");
        assert!(rx.try_recv().is_ok());
        assert!(rx.try_recv().is_err());
    }
    let message = "🦊".repeat(301);
    let error = OpenAIImages::error_for(400, &json!({"error":{"message":message}}), "x");
    assert_eq!(
        error.message,
        format!("OpenAI rechazó la petición: {}", "🦊".repeat(300))
    );
}

#[tokio::test]
async fn test_edit_sends_up_to_three_images_with_the_prompt() {
    let (api, mut rx) = openai(vec![]).await;
    let prompt = format!("{EDIT_PROMPT} ponle un sombrero");
    let image = api
        .edit(vec![source(), source()], &prompt, "modelo", "medium")
        .await
        .unwrap();
    let request = rx.recv().await.unwrap();
    assert_eq!(image.data, GENERATED);
    assert_eq!(request.path, "/v1/images/edits");
    assert_eq!(
        request.body,
        json!({"model":"modelo","quality":"medium","size":"auto","moderation":"low","prompt":prompt,"n":"1"})
    );
    assert_eq!(
        request.files,
        vec![
            (
                "image[]".into(),
                "imagen1.png".into(),
                "image/png".into(),
                Bytes::from_static(PNG)
            );
            2
        ]
    );
}

#[tokio::test]
async fn test_edit_uploads_big_images_reduced() {
    let (api, mut rx) = openai(vec![]).await;
    let mut pixels = vec![0; 4000 * 3000];
    let mut state = 99u32;
    for p in &mut pixels {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        *p = (state >> 24) as u8;
    }
    let mut data = vec![];
    jpeg_encoder::Encoder::new(&mut data, 90)
        .encode(&pixels, 4000, 3000, jpeg_encoder::ColorType::Luma)
        .unwrap();
    let big = SourceImage {
        data: data.into(),
        mime: "image/jpeg".into(),
        ..source()
    };
    api.edit(vec![big, source()], "algo", "modelo", "medium")
        .await
        .unwrap();
    let files = rx.recv().await.unwrap().files;
    assert_eq!(files[0].1, "imagen1.jpg");
    assert_eq!(files[0].2, "image/jpeg");
    assert_eq!(
        image::load_from_memory(&files[0].3).unwrap().dimensions(),
        (2048, 1536)
    );
    assert_eq!(files[1].3, PNG);
}

#[tokio::test]
async fn test_interrogate_describes_an_image_and_alias_identify_exists() {
    let msg = "Un gato naranja durmiendo sobre un teclado";
    let (api, mut rx) = openai(vec![
        (
            200,
            json!({"choices":[{"message":{"content":format!(" {msg} ")}}]}),
        ),
        (200, json!({"choices":[{"message":{"content":" "}}]})),
    ])
    .await;
    assert_eq!(api.describe(source()).await.unwrap(), msg);
    let request = rx.recv().await.unwrap();
    assert_eq!(request.path, "/v1/chat/completions");
    assert_eq!(
        request.body,
        json!({"model":"gpt-6.1-terra","max_completion_tokens":1500,"messages":[{"role":"user","content":[
        {"type":"text","text":DESCRIBE_PROMPT},{"type":"image_url","image_url":{"url":format!("data:image/png;base64,{}",STANDARD.encode(PNG))}}]}]})
    );
    assert_eq!(
        api.describe(source()).await.unwrap_err().message,
        "OpenAI no pudo describir la imagen."
    );
}

#[tokio::test]
async fn test_interrogate_identify_and_ocr_return_text() {
    let (api, mut rx) = openai(vec![(
        200,
        json!({"choices":[{"message":{"content":"HOLA MUNDO"}}]}),
    )])
    .await;
    assert_eq!(
        api.describe_with(source(), OCR_PROMPT, 3000).await.unwrap(),
        "HOLA MUNDO"
    );
    let body = rx.recv().await.unwrap().body;
    assert_eq!(body["messages"][0]["content"][0]["text"], OCR_PROMPT);
    assert_eq!(body["max_completion_tokens"], 3000);
}

#[tokio::test]
async fn connection_error() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let settings = ImageSettings {
        base_url: format!("http://{}", listener.local_addr().unwrap()),
        ..Default::default()
    };
    drop(listener);
    let result = OpenAIImages::new(settings)
        .unwrap()
        .generate("x", "m", "low")
        .await;
    assert_eq!(
        result.unwrap_err().message,
        "OpenAI no respondió a tiempo. Inténtalo de nuevo en un momento."
    );
}

#[test]
fn rejected_image_detail_does_not_expose_credentials_or_download_links() {
    for detail in [
        "Authorization: Bearer abc",
        "https://cdn.example/file?sig=private",
        "sk-test",
    ] {
        let error = OpenAIImages::error_for(400, &json!({"error":{"message":detail}}), "x");
        assert!(!error.message.contains(detail));
    }
}
