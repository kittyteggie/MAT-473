//! Transporte de tagbot/bot.py, services.py y uwulock.py. Cliente compartido y dobles locales.
use crate::http::{Http, Scope, bounded};
use crate::{Error, Method, Result, Value, id, json, testkit::Recorder};
use std::sync::Arc;
use twilight_http::{
    Client,
    error::ErrorType,
    request::{Form, RequestBuilder},
};

const MAX_REQUEST: usize = 25 << 20;
/// Presupuesto para adjuntos. Reservar espacio para JSON, nombres y límites
/// multipart. El transporte comprueba además el cuerpo definitivo.
pub const MAX_UPLOAD_BYTES: usize = MAX_REQUEST - (256 << 10);

#[derive(Clone, Debug)]
pub struct File {
    pub filename: String,
    pub data: Arc<[u8]>,
    pub description: Option<String>,
}
impl File {
    pub fn new(filename: impl Into<String>, data: impl Into<Arc<[u8]>>) -> Self {
        Self {
            filename: filename.into(),
            data: data.into(),
            description: None,
        }
    }
    pub fn spoiler(mut self) -> Self {
        if !self.filename.starts_with("SPOILER_") {
            self.filename.insert_str(0, "SPOILER_")
        }
        self
    }
}
#[derive(Clone, Debug)]
pub struct Out {
    pub body: Value,
    pub files: Vec<File>,
    pub ephemeral: bool,
}
impl Default for Out {
    fn default() -> Self {
        Self::new(json!({}))
    }
}
impl From<&str> for Out {
    fn from(text: &str) -> Self {
        Self::new(json!({"content":text}))
    }
}
impl From<String> for Out {
    fn from(text: String) -> Self {
        Self::new(json!({"content":text}))
    }
}
impl Out {
    pub fn new(body: Value) -> Self {
        Self {
            body,
            files: vec![],
            ephemeral: false,
        }
    }
    pub fn embed(embed: Value) -> Self {
        Self::new(json!({"embeds":[embed]}))
    }
    pub fn ephemeral(mut self) -> Self {
        self.ephemeral = true;
        self
    }
    pub fn file(mut self, file: File) -> Self {
        self.files.push(file);
        self
    }
    pub fn components(mut self, rows: Vec<Value>) -> Self {
        if let Some(obj) = self.body.as_object_mut() {
            obj.insert("components".into(), Value::Array(rows));
        }
        self
    }
    pub(crate) fn prepare(mut self, interaction: bool) -> Result<Self> {
        let obj = self.body.as_object_mut().ok_or(Error::Input)?;
        obj.entry("allowed_mentions")
            .or_insert_with(|| json!({"parse":[],"replied_user":false}));
        if interaction && self.ephemeral {
            let flags = obj.get("flags").and_then(Value::as_u64).unwrap_or(0);
            obj.insert("flags".into(), json!(flags | 64));
        }
        if !self.files.is_empty() {
            let attachments = obj
                .entry("attachments")
                .or_insert_with(|| json!([]))
                .as_array_mut()
                .ok_or(Error::Input)?;
            for (i, f) in self.files.iter().enumerate() {
                if f.filename.contains(['\r', '\n', '"', '\0']) {
                    return Err(Error::Input);
                }
                let mut a = json!({"id":i,"filename":f.filename});
                if let Some(d) = &f.description {
                    a["description"] = json!(d)
                }
                attachments.push(a);
            }
        }
        Ok(self)
    }
}

#[derive(Clone)]
pub struct Rest(pub(crate) Backend);
#[derive(Clone)]
pub(crate) enum Backend {
    Discord(Arc<Http>),
    Twilight(Arc<Client>),
    Fake(Recorder),
}
fn http_error(err: twilight_http::Error) -> Error {
    // No registrar rutas con tokens de interacciones o webhooks.
    match err.kind() {
        ErrorType::Response { body, status, .. } => {
            let code = serde_json::from_slice::<Value>(body)
                .ok()
                .and_then(|v| v["code"].as_u64())
                .unwrap_or_default();
            Error::Http(status.get(), code)
        }
        ErrorType::Unauthorized => Error::Http(401, 0),
        _ => Error::Http(0, 0),
    }
}
impl Rest {
    pub(crate) fn discord(token: &str) -> Result<Self> {
        Ok(Self(Backend::Discord(Arc::new(Http::new(token)?))))
    }
    /// Para inyectar un cliente local. En producción se usa discord() para controlar los 429.
    pub fn with_client(client: Client) -> Self {
        Self(Backend::Twilight(Arc::new(client)))
    }
    pub(crate) async fn execute(
        &self,
        method: Method,
        path: String,
        body: Value,
        files: Vec<File>,
    ) -> Result<Value> {
        let scope = if path.starts_with("interactions/") {
            Scope::Interaction
        } else if path.starts_with("webhooks/") && path.split('/').count() >= 3 {
            Scope::Webhook
        } else {
            Scope::Bot
        };
        self.scoped(method, path, body, files, scope).await
    }
    pub(crate) async fn scoped(
        &self,
        method: Method,
        path: String,
        body: Value,
        files: Vec<File>,
        scope: Scope,
    ) -> Result<Value> {
        if !files.is_empty() {
            // Incluye holgura para el nonce añadido por HTTP, cabeceras y
            // delimitadores de ambas implementaciones de multipart.
            let mut bytes = serde_json::to_vec(&body).map_err(Error::internal)?.len() + 1024;
            for f in &files {
                bytes = bytes
                    .saturating_add(f.data.len())
                    .saturating_add(f.filename.len().saturating_mul(3))
                    .saturating_add(512);
            }
            if files.len() > 10 || bytes > MAX_REQUEST {
                return Err(Error::Http(413, 0));
            }
        }
        let auth = scope == Scope::Bot;
        let client = match &self.0 {
            Backend::Discord(c) => {
                return bounded(c.execute(method, &path, body, &files, scope)).await;
            }
            Backend::Twilight(c) => c,
            Backend::Fake(r) => {
                let delay = r.latency();
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                return r.respond(method, path, body, files, auth);
            }
        };
        bounded(async {
            let mut builder = RequestBuilder::raw(method, path).use_authorization_token(auth);
            if !files.is_empty() {
                let bytes = serde_json::to_vec(&body).map_err(Error::internal)?;
                let mut form = Form::new().json_part(b"payload_json", &bytes);
                for (i, f) in files.into_iter().enumerate() {
                    form = form.file_part(
                        format!("files[{i}]").as_bytes(),
                        f.filename.as_bytes(),
                        &f.data,
                    );
                }
                builder = builder.form(form);
            } else if !body.is_null() {
                builder = builder.json(&body)
            }
            let request = builder.build().map_err(http_error)?;
            let res = client.request::<Value>(request).await.map_err(http_error)?;
            let bytes = res.bytes().await.map_err(|_| Error::Http(0, 0))?;
            if bytes.is_empty() {
                Ok(Value::Null)
            } else {
                serde_json::from_slice(&bytes).map_err(Error::internal)
            }
        })
        .await
    }
    /// Ruta relativa a /api/v10, sin barra inicial. Para operaciones que no envían mensajes.
    pub async fn request(
        &self,
        method: Method,
        path: impl Into<String>,
        body: Value,
    ) -> Result<Value> {
        self.execute(method, path.into(), body, vec![]).await
    }
    pub async fn get(&self, path: impl Into<String>) -> Result<Value> {
        self.request(Method::Get, path, Value::Null).await
    }
    pub async fn delete(&self, path: impl Into<String>) -> Result {
        self.request(Method::Delete, path, Value::Null).await?;
        Ok(())
    }
    pub async fn message(&self, channel: u64, message: u64) -> Result<Value> {
        self.get(format!("channels/{channel}/messages/{message}"))
            .await
    }
    pub async fn history(
        &self,
        channel: u64,
        limit: u8,
        before: Option<u64>,
        after: Option<u64>,
    ) -> Result<Vec<Value>> {
        let mut path = format!("channels/{channel}/messages?limit={}", limit.clamp(1, 100));
        if let Some(b) = before {
            path.push_str(&format!("&before={b}"))
        }
        if let Some(a) = after {
            path.push_str(&format!("&after={a}"))
        }
        let v = self.get(path).await?;
        let Value::Array(mut rows) = v else {
            return Err(Error::Http(0, 0));
        };
        if after.is_some() {
            rows.reverse()
        }
        Ok(rows)
    }
    pub async fn react(
        &self,
        channel: u64,
        message: u64,
        emoji: &str,
        user: Option<u64>,
    ) -> Result {
        let emoji =
            percent_encoding::utf8_percent_encode(emoji, percent_encoding::NON_ALPHANUMERIC);
        let method = if user.is_some() {
            Method::Delete
        } else {
            Method::Put
        };
        let who = user.map(|i| i.to_string()).unwrap_or_else(|| "@me".into());
        self.request(
            method,
            format!("channels/{channel}/messages/{message}/reactions/{emoji}/{who}"),
            Value::Null,
        )
        .await?;
        Ok(())
    }
    pub async fn dm_channel(&self, user: u64) -> Result<u64> {
        let v = self
            .request(
                Method::Post,
                "users/@me/channels",
                json!({"recipient_id":user.to_string()}),
            )
            .await?;
        id(&v["id"]).ok_or(Error::Http(0, 0))
    }
    pub async fn webhooks(&self, channel: u64) -> Result<Value> {
        self.get(format!("channels/{channel}/webhooks")).await
    }
    pub async fn create_webhook(&self, channel: u64, name: &str) -> Result<Value> {
        self.request(
            Method::Post,
            format!("channels/{channel}/webhooks"),
            json!({"name":name}),
        )
        .await
    }
    pub async fn webhook(
        &self,
        hook: u64,
        token: &str,
        thread: Option<u64>,
        message: Option<u64>,
        out: Option<Out>,
    ) -> Result<Value> {
        let mut path = format!("webhooks/{hook}/{token}");
        let mut method = Method::Post;
        if let Some(m) = message {
            path.push_str(&format!("/messages/{m}"));
            method = Method::Patch
        }
        path.push_str("?wait=true");
        if let Some(t) = thread {
            path.push_str(&format!("&thread_id={t}"))
        }
        let Some(out) = out else {
            return self.get(path).await;
        };
        let out = out.prepare(false)?;
        self.execute(method, path, out.body, out.files).await
    }
}
