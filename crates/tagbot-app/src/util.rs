//! Utilidades de tagbot/aiadmin.py, discordutil.py e imagecmds.py.
use regex::Regex;
use std::{collections::HashSet, sync::LazyLock, time::Duration};
use tagbot_discord::{Context, Error, Kind, Out, Result, Typing, Value, messages};
use tokio::task::JoinHandle;

pub(crate) fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
pub(crate) fn string(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

pub async fn find_person(ctx: &Context, target: &str, command: &str) -> Result<Option<Value>> {
    let text = if target.is_empty() {
        format!(
            "Uso: {}",
            messages::code(&format!("{}{command} @persona", ctx.bot.prefix()))
        )
    } else {
        match ctx.convert(Kind::User, target).await {
            Ok(user) => return Ok(Some(user)),
            Err(Error::Input) => format!(
                "No encuentro a {}. Usa su @mención o su ID.",
                messages::code(target)
            ),
            Err(e) => return Err(e),
        }
    };
    ctx.reply(Out::embed(messages::notice(&text))).await?;
    Ok(None)
}

pub fn avatar_url(user: &Value, member: &Value, guild: Option<u64>) -> String {
    let data = messages::user_data(user, member, guild);
    let mut url = string(&data["avatar"]).replace(".gif?", ".png?");
    if !url.contains('?') {
        url.push_str("?size=1024")
    }
    url
}

pub fn message_image_urls(message: &Value) -> Vec<String> {
    static IMAGE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)https?://\S+?\.(?:png|jpe?g|webp)(?:\?\S*)?").expect("patrón fijo")
    });
    let mut urls = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |s: &str| {
        if !s.is_empty() && seen.insert(s.to_owned()) {
            urls.push(s.to_owned())
        }
    };
    for item in list(&message["attachments"]) {
        let kind = string(&item["content_type"]);
        let name = string(&item["filename"]);
        if (kind.is_empty()
            && name.rsplit_once('.').is_some_and(|(_, ext)| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "png" | "jpg" | "jpeg" | "webp"
                )
            }))
            || (kind.starts_with("image/") && kind != "image/gif")
        {
            add(string(&item["url"]));
        }
    }
    for embed in list(&message["embeds"]) {
        for part in ["image", "thumbnail"] {
            add(string(&embed[part]["url"]))
        }
        if embed["type"] == "image" {
            add(string(&embed["url"]))
        }
    }
    for found in IMAGE.find_iter(string(&message["content"])) {
        add(found.as_str())
    }
    urls
}

/// El primer aviso de prefijo se solapa con el trabajo. Al cancelar, Drop detiene
/// también la tarea si todavía no se ha recibido el primer acuse.
#[must_use]
pub struct EarlyTyping {
    starting: Option<JoinHandle<Result<Typing>>>,
    active: Option<Typing>,
}
impl EarlyTyping {
    pub async fn start(ctx: &Context) -> Result<Self> {
        if ctx.is_interaction() {
            ctx.defer(false).await?;
            return Ok(Self {
                starting: None,
                active: None,
            });
        }
        let ctx = ctx.clone();
        Ok(Self {
            starting: Some(tokio::spawn(async move { ctx.typing().await })),
            active: None,
        })
    }
    /// Media puede esperar al primer aviso antes de subir el archivo, sin dejar
    /// de escribir mientras dura la subida.
    pub async fn ready(&mut self) {
        let Some(task) = self.starting.as_mut() else {
            return;
        };
        match tokio::time::timeout(Duration::from_secs(3), task).await {
            Ok(Ok(Ok(typing))) => self.active = Some(typing),
            Ok(_) => tracing::debug!("No se pudo mostrar el aviso de escritura"),
            Err(_) => return,
        }
        self.starting = None;
    }
    pub async fn finish(mut self) {
        self.ready().await;
    }
    pub async fn run<T>(ctx: &Context, work: impl Future<Output = Result<T>>) -> Result<T> {
        let typing = Self::start(ctx).await?;
        let result = work.await;
        typing.finish().await;
        result
    }
}
impl Drop for EarlyTyping {
    fn drop(&mut self) {
        if let Some(task) = &self.starting {
            task.abort()
        }
    }
}

pub static MENTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<@!?(\d+)>").expect("patrón fijo"));
pub static CUSTOM_EMOJI: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<a?:\w+:(\d+)>").expect("patrón fijo"));
pub static UNICODE_EMOJI: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\p{Extended_Pictographic}(?:️|‍\p{Extended_Pictographic}|\p{Emoji_Modifier})*")
        .expect("patrón fijo")
});
pub fn twemoji_url(emoji: &str) -> String {
    let joined = emoji.contains('\u{200d}');
    let points = emoji
        .chars()
        .filter(|c| joined || *c != '\u{fe0f}')
        .map(|c| format!("{:x}", c as u32))
        .collect::<Vec<_>>()
        .join("-");
    format!("https://cdn.jsdelivr.net/gh/jdecked/twemoji@latest/assets/72x72/{points}.png")
}
