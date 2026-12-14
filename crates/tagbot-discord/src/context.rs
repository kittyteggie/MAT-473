//! Contexto compartido de tagbot/bot.py, messages.py y uwulock.LockedContext.
use crate::{
    Bot, Command, Error, Method, Out, Permissions, Result, Value, id, json, list, messages, string,
};
use std::{sync::Arc, time::Duration};
use tokio::sync::Mutex;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Delivery {
    Send,
    Update,
    EditOriginal,
    Channel(u64),
    Edit(u64, u64),
}

#[derive(Default, PartialEq, Eq)]
enum Ack {
    #[default]
    Pending,
    PublicDefer,
    Sent,
}

#[derive(Clone)]
pub struct Context {
    pub bot: Bot,
    pub raw: Arc<Value>,
    pub before: Option<Arc<Value>>,
    pub command: Option<Arc<Command>>,
    pub invoked_with: String,
    pub args: Value,
    pub event: Arc<str>,
    pub(crate) received: tokio::time::Instant,
    ack: Arc<Mutex<Ack>>,
    tag: Arc<parking_lot::Mutex<Option<String>>>,
}
impl Context {
    pub(crate) fn new(bot: Bot, event: &str, raw: Arc<Value>, before: Option<Arc<Value>>) -> Self {
        Self {
            bot,
            event: event.into(),
            raw,
            before,
            command: None,
            invoked_with: String::new(),
            args: Value::Null,
            received: tokio::time::Instant::now(),
            ack: Arc::default(),
            tag: Arc::default(),
        }
    }
    pub fn author(&self) -> &Value {
        if self.raw["author"].is_object() {
            &self.raw["author"]
        } else if self.raw["member"]["user"].is_object() {
            &self.raw["member"]["user"]
        } else {
            &self.raw["user"]
        }
    }
    pub fn user_id(&self) -> u64 {
        id(&self.author()["id"])
            .or_else(|| id(&self.raw["user_id"]))
            .unwrap_or_default()
    }
    pub fn guild_id(&self) -> Option<u64> {
        id(&self.raw["guild_id"])
    }
    /// Límite por archivo: la interacción puede anunciar un cupo menor.
    pub fn attachment_limit(&self) -> usize {
        let guild = self
            .guild_id()
            .and_then(|g| self.bot.cache().guild(g))
            .map_or(10 << 20, |g| messages::upload_limit(&g.info()));
        if self.is_interaction() {
            self.raw["attachment_size_limit"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .map_or(guild, |n| n.min(guild))
        } else {
            guild
        }
    }
    pub fn channel_id(&self) -> u64 {
        id(&self.raw["channel_id"])
            .or_else(|| id(&self.raw["channel"]["id"]))
            .unwrap_or_default()
    }
    pub fn message_id(&self) -> Option<u64> {
        if self.is_interaction() {
            id(&self.raw["message"]["id"])
        } else {
            id(&self.raw["message_id"]).or_else(|| id(&self.raw["id"]))
        }
    }
    /// discord.py sintetiza un mensaje para los híbridos sin mensaje de origen.
    pub fn message(&self) -> std::borrow::Cow<'_, Value> {
        if !self.is_interaction() {
            return std::borrow::Cow::Borrowed(&self.raw);
        }
        if self.raw["message"].is_object() {
            return std::borrow::Cow::Borrowed(&self.raw["message"]);
        }
        let files: Vec<_> = self.raw["data"]["resolved"]["attachments"]
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
            .collect();
        std::borrow::Cow::Owned(
            json!({"id":self.raw["id"],"channel_id":self.raw["channel_id"],
            "guild_id":self.raw["guild_id"],"author":self.author(),"member":self.raw["member"],
            "reactions":[],"embeds":[],"mention_everyone":false,"tts":false,"pinned":false,"edited_timestamp":null,
            "type":if self.raw["data"]["type"]==3{23}else{20},"flags":64,"content":"","mentions":[],"mention_roles":[],"attachments":files}),
        )
    }
    pub fn custom_id(&self) -> &str {
        string(&self.raw["data"]["custom_id"])
    }
    pub fn values(&self) -> &[Value] {
        list(&self.raw["data"]["values"])
    }
    pub fn input(&self, name: &str) -> Option<&str> {
        for row in list(&self.raw["data"]["components"]) {
            for item in list(&row["components"]).iter().chain(row.get("component")) {
                if item["custom_id"] == name {
                    return item["value"].as_str();
                }
            }
        }
        None
    }
    pub fn focused(&self) -> Option<&Value> {
        let mut opts = list(&self.raw["data"]["options"]);
        while let Some(group) = opts
            .iter()
            .find(|o| matches!(o["type"].as_u64(), Some(1 | 2)))
        {
            opts = list(&group["options"])
        }
        opts.iter().find(|o| o["focused"] == true)
    }
    pub fn guild_permissions(&self) -> Permissions {
        let Some(g) = self.guild_id().and_then(|g| self.bot.cache().guild(g)) else {
            return Permissions::empty();
        };
        g.permissions(self.user_id(), &self.raw["member"], None)
    }
    pub fn remember_tag(&self, name: impl Into<String>) {
        *self.tag.lock() = Some(name.into())
    }
    pub fn is_interaction(&self) -> bool {
        self.event.as_ref() == "INTERACTION_CREATE"
    }
    pub fn interaction_type(&self) -> Option<u64> {
        self.is_interaction()
            .then(|| self.raw["type"].as_u64())
            .flatten()
    }
    pub async fn responded(&self) -> bool {
        *self.ack.lock().await != Ack::Pending
    }
    pub fn reference(&self) -> Option<Value> {
        if self.is_interaction() {
            return None;
        }
        let original = self.message_id()?;
        let target = self.bot.repost(original).unwrap_or(original);
        let mut v = json!({"message_id":target.to_string(),"channel_id":self.channel_id().to_string(),"fail_if_not_exists":false});
        if let Some(g) = self.guild_id() {
            v["guild_id"] = json!(g.to_string())
        }
        Some(v)
    }
    pub async fn reply(&self, out: impl Into<Out>) -> Result<Value> {
        let mut out = out.into();
        if let Some(r) = self.reference() {
            let obj = out.body.as_object_mut().ok_or(Error::Input)?;
            obj.insert("message_reference".into(), r);
        }
        self.send(out).await
    }
    pub async fn send(&self, out: impl Into<Out>) -> Result<Value> {
        self.deliver(Delivery::Send, out.into()).await
    }
    pub async fn update(&self, out: impl Into<Out>) -> Result<Value> {
        self.deliver(Delivery::Update, out.into()).await
    }
    pub async fn edit_original(&self, out: impl Into<Out>) -> Result<Value> {
        self.deliver(Delivery::EditOriginal, out.into()).await
    }
    pub async fn edit(&self, c: u64, m: u64, out: impl Into<Out>) -> Result<Value> {
        self.deliver(Delivery::Edit(c, m), out.into()).await
    }
    pub async fn channel_send(&self, c: u64, out: impl Into<Out>) -> Result<Value> {
        self.deliver(Delivery::Channel(c), out.into()).await
    }
    pub async fn dm(&self, user: u64, out: impl Into<Out>) -> Result<Value> {
        self.channel_send(self.bot.rest().dm_channel(user).await?, out)
            .await
    }
    pub async fn send_ephemeral(&self, embed: Value) {
        if self.send(Out::embed(embed).ephemeral()).await.is_err() {
            tracing::debug!("No se pudo enviar un aviso efímero")
        }
    }
    async fn deliver(&self, delivery: Delivery, out: Out) -> Result<Value> {
        if let Some(hook) = &self.bot.0.hook {
            let ephemeral = out.ephemeral;
            let mut chunks = hook(self.clone(), delivery, out).await?;
            if ephemeral {
                for chunk in &mut chunks {
                    chunk.ephemeral = true;
                }
            }
            let last = chunks.pop().ok_or(Error::Check)?;
            for chunk in chunks {
                self.transmit(
                    match delivery {
                        Delivery::Channel(c) => Delivery::Channel(c),
                        _ => Delivery::Send,
                    },
                    chunk,
                )
                .await?;
            }
            self.transmit(delivery, last).await
        } else {
            self.transmit(delivery, out).await
        }
    }
    fn webhook_path(&self) -> Result<String> {
        let app = id(&self.raw["application_id"]).ok_or(Error::Input)?;
        let token = self.raw["token"].as_str().ok_or(Error::Input)?;
        Ok(format!("webhooks/{app}/{token}"))
    }
    async fn callback(&self, kind: u8, out: Out) -> Result<Value> {
        let mut ack = self.ack.lock().await;
        if *ack != Ack::Pending {
            return Err(Error::Responded);
        }
        self.confirm(&mut ack, kind, out).await
    }
    async fn confirm(&self, ack: &mut Ack, kind: u8, out: Out) -> Result<Value> {
        let interaction = id(&self.raw["id"]).ok_or(Error::Input)?;
        let token = self.raw["token"].as_str().ok_or(Error::Input)?;
        let path = format!("interactions/{interaction}/{token}/callback?with_response=true");
        let public_defer = kind == 5 && out.body["flags"].as_u64().unwrap_or_default() & 64 == 0;
        let body = if out.body.is_null() {
            json!({"type":kind})
        } else {
            json!({"type":kind,"data":out.body})
        };
        let deadline = self.received + Duration::from_secs(3);
        if tokio::time::Instant::now() >= deadline {
            return Err(Error::Timeout);
        }
        let mut response = tokio::time::timeout_at(
            deadline,
            self.bot.rest().execute(Method::Post, path, body, out.files),
        )
        .await
        .map_err(|_| Error::Timeout)??;
        *ack = if public_defer {
            Ack::PublicDefer
        } else {
            Ack::Sent
        };
        if response["resource"]["message"].is_object() {
            return Ok(response["resource"]["message"].take());
        }
        Ok(response)
    }
    async fn transmit(&self, delivery: Delivery, out: Out) -> Result<Value> {
        let interaction = self.is_interaction() && delivery == Delivery::Send;
        let out = out.prepare(interaction)?;
        let (method, path) = match delivery {
            Delivery::Channel(c) => (Method::Post, format!("channels/{c}/messages")),
            Delivery::Edit(c, m) => (Method::Patch, format!("channels/{c}/messages/{m}")),
            Delivery::Send if !interaction => (
                Method::Post,
                format!("channels/{}/messages", self.channel_id()),
            ),
            _ => {
                let mut ack = self.ack.lock().await;
                // El envío de archivos puede durar más de tres segundos. Confirmar
                // antes de subirlos sin cambiar la visibilidad de la respuesta.
                if *ack == Ack::Pending
                    && delivery != Delivery::EditOriginal
                    && !out.files.is_empty()
                {
                    if delivery == Delivery::Update {
                        self.confirm(&mut ack, 6, Out::new(Value::Null)).await?;
                    } else {
                        let flags = out.body["flags"].as_u64().unwrap_or_default() & 64;
                        self.confirm(&mut ack, 5, Out::new(json!({"flags":flags})))
                            .await?;
                    }
                }
                if *ack == Ack::Pending && delivery != Delivery::EditOriginal {
                    let kind = if delivery == Delivery::Update { 7 } else { 4 };
                    return self.confirm(&mut ack, kind, out).await;
                }
                let path = self.webhook_path()?;
                let deadline = self.received + Duration::from_secs(15 * 60);
                if tokio::time::Instant::now() >= deadline {
                    return Err(Error::Timeout);
                }
                // El primer followup de tipo 5 hereda la visibilidad del original.
                // Retirar primero el aviso público si el resultado es privado.
                // Mantener el turno solo mientras se resuelve ese primer envío.
                let mut first = (*ack == Ack::PublicDefer).then_some(ack);
                if first.is_some() && out.body["flags"].as_u64().unwrap_or_default() & 64 != 0 {
                    if delivery != Delivery::Send {
                        return Err(Error::Check);
                    }
                    tokio::time::timeout_at(
                        deadline,
                        self.bot.rest().scoped(
                            Method::Delete,
                            format!("{path}/messages/@original"),
                            Value::Null,
                            vec![],
                            crate::http::Scope::Interaction,
                        ),
                    )
                    .await
                    .map_err(|_| Error::Timeout)??;
                    if let Some(mut ack) = first.take() {
                        *ack = Ack::Sent;
                    }
                }
                let (method, path) = if delivery == Delivery::Send {
                    (Method::Post, format!("{path}?wait=true"))
                } else {
                    (Method::Patch, format!("{path}/messages/@original"))
                };
                let result = tokio::time::timeout_at(
                    deadline,
                    self.bot.rest().scoped(
                        method,
                        path,
                        out.body,
                        out.files,
                        crate::http::Scope::Interaction,
                    ),
                )
                .await
                .map_err(|_| Error::Timeout)??;
                if let Some(mut ack) = first {
                    *ack = Ack::Sent;
                }
                return Ok(result);
            }
        };
        self.bot
            .rest()
            .execute(method, path, out.body, out.files)
            .await
    }
    pub async fn defer(&self, ephemeral: bool) -> Result {
        if !self.is_interaction() {
            return Ok(());
        }
        let update = (self.interaction_type() == Some(3)
            || (self.interaction_type() == Some(5) && self.message_id().is_some()))
            && !ephemeral;
        let data = if update {
            Value::Null
        } else if ephemeral {
            json!({"flags":64})
        } else {
            json!({})
        };
        match self
            .callback(if update { 6 } else { 5 }, Out::new(data))
            .await
        {
            Ok(_) | Err(Error::Responded) => Ok(()),
            Err(e) => Err(e),
        }
    }
    pub async fn modal(&self, body: Value) -> Result {
        self.callback(9, Out::new(body)).await?;
        Ok(())
    }
    pub async fn choices(&self, mut choices: Vec<Value>) -> Result {
        choices.truncate(25);
        self.callback(8, Out::new(json!({"choices":choices})))
            .await?;
        Ok(())
    }
    pub async fn typing(&self) -> Result<Typing> {
        if self.is_interaction() {
            self.defer(false).await?;
            return Ok(Typing(None));
        }
        let rest = self.bot.rest().clone();
        let path = format!("channels/{}/typing", self.channel_id());
        rest.request(Method::Post, path.clone(), Value::Null)
            .await?;
        Ok(Typing(Some(tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(5)).await;
                if rest
                    .request(Method::Post, path.clone(), Value::Null)
                    .await
                    .is_err()
                {
                    break;
                }
            }
        }))))
    }
    pub(crate) async fn report(&self, error: Error) {
        let prefix = self.bot.prefix();
        let (usage, topic) = self
            .command
            .as_ref()
            .map(|c| {
                (
                    format!("{prefix}{} {}", c.meta.name, c.meta.signature),
                    c.meta.topic.as_str(),
                )
            })
            .unwrap_or_default();
        let text = messages::error_text(&error, prefix, usage.trim(), topic);
        let embed = messages::failure(&text, self.tag.lock().as_deref());
        if self.reply(Out::embed(embed).ephemeral()).await.is_err() {
            tracing::warn!("No se pudo enviar el error al canal {}", self.channel_id())
        }
    }
}
pub struct Typing(Option<tokio::task::JoinHandle<()>>);
impl Drop for Typing {
    fn drop(&mut self) {
        if let Some(task) = self.0.take() {
            task.abort()
        }
    }
}
