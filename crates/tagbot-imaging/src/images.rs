//! Port de tagbot/images.py. Imágenes con IA al estilo de NotSoBot.
use crate::{codec, media, py};
use base64::{Engine, engine::general_purpose::STANDARD};
use bytes::Bytes;
use futures::future::join_all;
use image::GenericImageView;
use reqwest::{
    Client, RequestBuilder,
    multipart::{Form, Part},
};
use serde_json::{Value, json};
use std::time::Duration;
use tagbot_core::{
    Result, TagError,
    config::{ConfigError, Env, parse_float},
};
use tokio::task::spawn_blocking;

pub const MODERATION: &str = "low";
pub const AUTO_SIZE: &str = "auto";
pub const QUALITIES: [&str; 3] = ["low", "medium", "high"];
pub const MAX_INPUT_BYTES: usize = 20 * 1024 * 1024;
pub const UPLOAD_SIDE: u32 = 2048;
pub const UPLOAD_BYTES: usize = 4 * 1024 * 1024;
pub const UPLOAD_JPEG_QUALITY: u8 = 92;
pub const DESCRIBE_COST: f64 = 0.01;
pub const DESCRIBE_PROMPT: &str = "Describe esta imagen como un prompt detallado para un generador de imágenes: sujeto, estilo, composición, colores e iluminación. Una sola frase larga en español, sin introducción ni comillas, de 80 palabras como máximo.";
pub const EDIT_PROMPT: &str = "Edita la imagen según la petición del final. Cambia solo lo que pide y conserva el resto: la identidad y los rasgos de la persona o personaje, la pose, el encuadre, la luz y los textos. Si la petición es solo un estilo o un adjetivo («realista», «anime», «más viejo», «malvado»), aplícalo a todo lo que se ve, con el mismo sujeto, pose y composición: un dibujo pasa a ser una versión real de ese personaje, no una foto del papel o de la pantalla. Si hay varias imágenes, edita la primera y usa las demás como referencia, salvo que la petición diga otra cosa. Petición:";
pub const OCR_PROMPT: &str = "Transcribe todo el texto que se ve en esta imagen, tal cual está escrito y en el mismo orden de lectura, sin añadir comentarios. Si no hay texto, responde solo: (sin texto).";
pub const MASHUP_PROMPT: &str = "La imagen 1 y la imagen 2 son los dos ingredientes de un emoji nuevo, al estilo de Emoji Kitchen. Crea un único personaje u objeto que se reconozca como mezcla de los dos: la forma de uno con los rasgos, colores o accesorios del otro. Centrado, de contornos limpios, sobre fondo liso y sin texto.";

#[derive(Clone, PartialEq)]
pub struct ImageSettings {
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    pub vision_model: String,
    pub quality: String,
    pub user_daily_limit: u64,
    pub guild_daily_limit: u64,
    pub cooldown: f64,
}

impl Default for ImageSettings {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            base_url: "https://api.openai.com/v1".into(),
            model: "gpt-image-2.6-flare".into(),
            vision_model: "gpt-6.1-terra".into(),
            quality: "medium".into(),
            user_daily_limit: 100,
            guild_daily_limit: 1000,
            cooldown: 5.0,
        }
    }
}

impl ImageSettings {
    pub fn enabled(&self) -> bool {
        !self.api_key.is_empty()
    }
    pub fn from_env(env: &Env) -> Result<Self, ConfigError> {
        parse_settings(env)
    }
}

pub fn parse_settings(env: &Env) -> Result<ImageSettings, ConfigError> {
    let base = ImageSettings::default();
    let quality = env.text("IMAGE_QUALITY", &base.quality).to_lowercase();
    if !QUALITIES.contains(&quality.as_str()) {
        return Err(ConfigError::new(
            "IMAGE_QUALITY debe ser low, medium, high.",
        ));
    }
    let number = |name: &str, default: f64, integer: bool| {
        let Some(raw) = env.get(name).map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(default);
        };
        let invalid = || ConfigError::new(format!("{name} debe ser un número."));
        let text = py::number(raw).ok_or_else(invalid)?;
        if integer {
            let digits = text.strip_prefix(['+', '-']).unwrap_or(&text);
            if digits.len() > 4300
                || digits.is_empty()
                || !digits.bytes().all(|v| v.is_ascii_digit())
            {
                return Err(invalid());
            }
        }
        let value = parse_float(&text).ok_or_else(invalid)?;
        // El original compara con < y >, por lo que acepta NaN en el cooldown.
        if !value.is_nan() && !(0.0..=100_000.0).contains(&value) {
            return Err(ConfigError::new(format!(
                "{name} debe estar entre 0 y 100000."
            )));
        }
        Ok(value)
    };
    Ok(ImageSettings {
        api_key: env.text("OPENAI_API_KEY", ""),
        base_url: env.text("OPENAI_BASE_URL", &base.base_url),
        model: env.text("IMAGE_MODEL", &base.model),
        vision_model: env.text("IMAGE_VISION_MODEL", &base.vision_model),
        quality,
        user_daily_limit: number("IMAGE_USER_LIMIT", base.user_daily_limit as f64, true)? as u64,
        guild_daily_limit: number("IMAGE_GUILD_LIMIT", base.guild_daily_limit as f64, true)? as u64,
        cooldown: number("IMAGE_COOLDOWN", base.cooldown, false)?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceImage {
    pub data: Bytes,
    pub mime: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GeneratedImage {
    pub data: Bytes,
    pub model: String,
    pub cost: f64,
    pub revised_prompt: Option<String>,
}

pub fn sniff_image(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

pub fn is_gif(data: &[u8]) -> bool {
    matches!(data.get(..6), Some(b"GIF87a" | b"GIF89a"))
}

fn reduced(source: &SourceImage) -> Option<SourceImage> {
    // Para la mayoría basta la cabecera, sin reservar el mapa de píxeles.
    let size = codec::dimensions(&source.data, image::guess_format(&source.data).ok()?)?;
    if size.0.max(size.1) <= UPLOAD_SIDE && source.data.len() <= UPLOAD_BYTES {
        return None;
    }
    let mut picture = codec::decode(&source.data, true)?;
    let target = codec::thumbnail(picture.dimensions(), (UPLOAD_SIDE, UPLOAD_SIDE));
    let indexed = codec::indexed(&source.data);
    let alpha =
        picture.color().has_alpha() && (!is_gif(&source.data) || codec::gif_alpha(&source.data)?);
    codec::resize(&mut picture, target, indexed)?;
    let (data, mime, ext) = if alpha {
        (codec::png(&picture.into_rgba8(), 3)?, "image/png", "png")
    } else {
        (
            codec::jpeg(
                &picture.into_rgb8(),
                target,
                jpeg_encoder::ColorType::Rgb,
                UPLOAD_JPEG_QUALITY,
                false,
            )?,
            "image/jpeg",
            "jpg",
        )
    };
    if data.len() >= source.data.len() {
        return None;
    }
    let stem = source
        .name
        .rsplit_once('.')
        .map_or(source.name.as_str(), |(stem, _)| stem);
    Some(SourceImage {
        data: data.into(),
        mime: mime.into(),
        name: format!("{stem}.{ext}"),
    })
}

/// Bloquea. Conserva la original si ya cabe, si está dañada o si la conversión pesa más.
pub fn shrink(image: SourceImage) -> SourceImage {
    reduced(&image).unwrap_or(image)
}

/// Reduce las imágenes en paralelo, fuera del bucle de eventos, sin alterar su orden.
pub async fn for_upload(images: Vec<SourceImage>) -> Vec<SourceImage> {
    join_all(images.into_iter().map(|image| async move {
        let original = image.clone();
        spawn_blocking(move || shrink(image))
            .await
            .unwrap_or(original)
    }))
    .await
}

/// Estimación por exceso en dólares. Una calidad ajena a QUALITIES no tiene precio.
pub fn estimate_cost(quality: &str) -> Option<f64> {
    match quality {
        "low" => Some(0.016),
        "medium" => Some(0.063),
        "high" => Some(0.25),
        _ => None,
    }
}

#[derive(Clone)]
pub struct OpenAIImages {
    pub settings: ImageSettings,
    client: Client,
}

fn unavailable(_: impl std::fmt::Display) -> TagError {
    tracing::warn!("OpenAI no respondió");
    TagError::image("OpenAI no respondió a tiempo. Inténtalo de nuevo en un momento.")
}

impl OpenAIImages {
    /// Clonar comparte las conexiones. La última copia libera el cliente.
    pub fn new(settings: ImageSettings) -> reqwest::Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(240))
            .retry(reqwest::retry::never())
            .build()?;
        Ok(Self { settings, client })
    }

    fn post(&self, path: &str) -> RequestBuilder {
        self.client
            .post(format!(
                "{}{path}",
                self.settings.base_url.trim_end_matches('/')
            ))
            .bearer_auth(&self.settings.api_key)
    }

    async fn request(&self, request: RequestBuilder, model: &str) -> Result<Value> {
        let response = request.send().await.map_err(unavailable)?;
        let status = response.status().as_u16();
        let bytes = response.bytes().await.map_err(unavailable)?;
        let parse = move || {
            serde_json::from_slice::<Value>(&bytes)
                .ok()
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({}))
        };
        let data = spawn_blocking(parse).await.map_err(unavailable)?;
        if status != 200 {
            let error = Self::error_for(status, &data, model);
            if !self.settings.api_key.is_empty() && error.message.contains(&self.settings.api_key) {
                return Err(TagError::image(format!(
                    "OpenAI rechazó la petición: {status}"
                )));
            }
            return Err(error);
        }
        Ok(data)
    }

    pub fn error_for(status: u16, data: &Value, model: &str) -> TagError {
        let info = &data["error"];
        let code = info["code"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| info["type"].as_str())
            .unwrap_or_default();
        let message = info["message"].as_str().unwrap_or_default();
        let lowered = message.to_lowercase();
        if matches!(code, "moderation_blocked" | "content_policy_violation")
            || lowered.contains("safety system")
        {
            return TagError::image(
                "OpenAI rechazó la petición por sus normas de seguridad (el texto o la imagen). Prueba con otra descripción.",
            );
        }
        match status {
            401 => {
                TagError::image("La clave de OpenAI no es válida. Avisa a quien administra el bot.")
            }
            429 if code.contains("quota")
                || lowered.contains("quota")
                || lowered.contains("billing") =>
            {
                TagError::image("A OpenAI se le acabó el crédito. Avisa a quien administra el bot.")
            }
            429 => {
                TagError::image("OpenAI tiene demasiadas peticiones ahora mismo. Espera un minuto.")
            }
            _ if status == 403 || lowered.contains("must be verified") => TagError::image(format!(
                "Tu cuenta de OpenAI no tiene acceso al modelo «{model}» (algunos piden verificar la organización)."
            )),
            _ if status == 404 || code == "model_not_found" => TagError::image(format!(
                "El modelo «{model}» no existe o tu clave no puede usarlo."
            )),
            500.. => {
                TagError::image("OpenAI está fallando ahora mismo. Inténtalo de nuevo en un rato.")
            }
            _ => {
                let short: String = message.chars().take(300).collect();
                tracing::warn!("OpenAI devolvió {status}");
                let reason = if short.is_empty()
                    || [
                        "sk-",
                        "bearer ",
                        "authorization",
                        "api-key",
                        "api_key",
                        "token=",
                        "https://",
                        "http://",
                        "data:image/",
                    ]
                    .iter()
                    .any(|marker| lowered.contains(marker))
                {
                    status.to_string()
                } else {
                    short
                };
                TagError::image(format!("OpenAI rechazó la petición: {reason}"))
            }
        }
    }

    pub fn result(data: &Value, model: &str, quality: &str) -> Result<GeneratedImage> {
        let item = &data["data"][0];
        let encoded = item["b64_json"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| TagError::image("OpenAI no devolvió ninguna imagen."))?;
        let image = STANDARD
            .decode(encoded)
            .ok()
            .filter(|raw| sniff_image(raw).is_some())
            .ok_or_else(|| TagError::image("OpenAI devolvió una imagen ilegible."))?;
        Ok(GeneratedImage {
            data: image.into(),
            model: model.into(),
            cost: estimate_cost(quality)
                .ok_or_else(|| TagError::image("IMAGE_QUALITY debe ser low, medium, high."))?,
            revised_prompt: item["revised_prompt"].as_str().map(str::to_owned),
        })
    }

    async fn generated(
        &self,
        request: RequestBuilder,
        model: &str,
        quality: &str,
    ) -> Result<GeneratedImage> {
        let data = self.request(request, model).await?;
        let (model, quality) = (model.to_owned(), quality.to_owned());
        spawn_blocking(move || Self::result(&data, &model, &quality))
            .await
            .map_err(unavailable)?
    }

    pub async fn generate(
        &self,
        prompt: &str,
        model: &str,
        quality: &str,
    ) -> Result<GeneratedImage> {
        let request = self.post("/images/generations").json(&json!({
            "model":model, "prompt":prompt, "n":1, "size":AUTO_SIZE, "quality":quality, "moderation":MODERATION
        }));
        self.generated(request, model, quality).await
    }

    pub async fn edit(
        &self,
        images: Vec<SourceImage>,
        prompt: &str,
        model: &str,
        quality: &str,
    ) -> Result<GeneratedImage> {
        let mut form = Form::new()
            .text("model", model.to_owned())
            .text("prompt", prompt.to_owned())
            .text("n", "1")
            .text("size", AUTO_SIZE)
            .text("quality", quality.to_owned())
            .text("moderation", MODERATION);
        for image in for_upload(images).await {
            let part = Part::stream_with_length(image.data.clone(), image.data.len() as u64)
                .file_name(image.name)
                .mime_str(&image.mime)
                .map_err(unavailable)?;
            form = form.part("image[]", part);
        }
        self.generated(self.post("/images/edits").multipart(form), model, quality)
            .await
    }

    pub async fn describe(&self, image: SourceImage) -> Result<String> {
        self.describe_with(image, DESCRIBE_PROMPT, 1500).await
    }

    pub async fn describe_with(
        &self,
        image: SourceImage,
        instruction: &str,
        max_tokens: u32,
    ) -> Result<String> {
        let model = &self.settings.vision_model;
        let (name, instruction) = (model.clone(), instruction.to_owned());
        let request = self.post("/chat/completions");
        // La codificación y la serialización pueden mover varios megas.
        let request = spawn_blocking(move || {
            let image = shrink(image);
            let url = media::as_data_url(&image.mime, &image.data);
            request.json(&json!({
                "model": name, "max_completion_tokens": max_tokens,
                "messages": [{"role":"user","content":[
                    {"type":"text","text":instruction},
                    {"type":"image_url","image_url":{"url":url}}
                ]}]
            }))
        })
        .await
        .map_err(unavailable)?;
        let data = self.request(request, model).await?;
        data["choices"][0]["message"]["content"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| TagError::image("OpenAI no pudo describir la imagen."))
    }
}
