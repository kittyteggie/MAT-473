//! Port de tagbot/chat/web.py.
use regex::Regex;
use std::sync::LazyLock;
pub const BROWSER: Headers = &[
    (
        "User-Agent",
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36",
    ),
    (
        "Accept",
        "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
    ),
    ("Accept-Language", "es-ES,es;q=0.9,en;q=0.8"),
];
pub const FACEBOOK: Headers = &[(
    "User-Agent",
    "facebookexternalhit/1.1 (+http://www.facebook.com/externalhit_uatext.php)",
)];
pub const DISCORD: Headers = &[(
    "User-Agent",
    "Mozilla/5.0 (compatible; Discordbot/2.0; +https://discordapp.com)",
)];
pub const API: Headers = &[
    (
        "User-Agent",
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36",
    ),
    ("Accept", "application/json"),
];
pub const IMAGE: Headers = &[
    (
        "User-Agent",
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36",
    ),
    ("Accept", "image/avif,image/webp,image/*,*/*;q=0.8"),
];
pub const IMAGE_LIMIT: usize = 20000000;
pub const PAGE_LIMIT: usize = 4000000;
pub const TEXT_TYPES: [&str; 4] = [
    "text/",
    "application/json",
    "application/xml",
    "application/xhtml",
];
pub const BLOCKED: [u16; 7] = [401, 403, 405, 406, 429, 451, 503];
pub static CHALLENGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?i)just a moment|attention required|are you a robot|verify you are human|captcha|enable javascript|access denied|request blocked|unusual traffic|bot detection"##).expect("patrón fijo")
});
pub const X_HOSTS: [&str; 8] = [
    "fixupx.com",
    "fixvx.com",
    "fxtwitter.com",
    "mobile.twitter.com",
    "nitter.net",
    "twitter.com",
    "vxtwitter.com",
    "x.com",
];
pub const REDDIT_HOSTS: [&str; 5] = [
    "new.reddit.com",
    "np.reddit.com",
    "old.reddit.com",
    "redd.it",
    "reddit.com",
];
pub const PREVIEW_HOSTS: [&str; 8] = [
    "facebook.com",
    "fb.watch",
    "imdb.com",
    "instagram.com",
    "linkedin.com",
    "pinterest.com",
    "threads.com",
    "threads.net",
];
pub static GIF_PAGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"^https?://(?:www\.)?(?:tenor\.com/(?:[a-z]{2}(?:-[A-Z]{2})?/)?view/|giphy\.com/gifs/|tenor\.com/[A-Za-z0-9]+\.gif)\S*"##).expect("patrón fijo")
});
pub static IMAGE_LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"^(?:(?i)https?://[^\s<>\"']+?\.(?:gif|png|jpe?g|webp)(?:\?[^\s<>\"']*)?)$"##)
        .expect("patrón fijo")
});
pub static CRAWLER_NOTICE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?s)Your user agent .{0,120}? has been identified as a social crawler\..{0,200}?bug report"##).expect("patrón fijo")
});
pub static URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r##"https?://[^\s<>\"']+"##).expect("patrón fijo"));
pub type Headers = &'static [(&'static str, &'static str)];

use crate::{py::*, text::trim};
use html5gum::{State, Token, Tokenizer};
use serde_json::Value;
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    time::Duration,
};
use tagbot_core::{Result, TagError, errors::Kind};
use url::Url;

pub const IDENTITY_WAIT: Duration = Duration::from_secs(7);
#[derive(Clone, Debug, Default)]
pub struct Download {
    pub url: String,
    pub data: Vec<u8>,
    pub status: u16,
    pub content_type: String,
    pub charset: String,
}
impl Download {
    pub fn text(&self) -> Cow<'_, str> {
        if matches!(
            self.charset.to_ascii_lowercase().as_str(),
            "iso-8859-1" | "latin-1" | "latin1"
        ) {
            return Cow::Owned(self.data.iter().copied().map(char::from).collect());
        }
        encoding_rs::Encoding::for_label(self.charset.as_bytes())
            .unwrap_or(encoding_rs::UTF_8)
            .decode_without_bom_handling(&self.data)
            .0
    }
}
#[derive(Debug, Clone, Copy)]
pub struct FetchOptions {
    pub headers: Headers,
    pub limit: usize,
    pub truncate: bool,
    pub raise_for_status: bool,
}
/// El adaptador de tagbot-net debe validar la URL y cada redirección, también para imágenes.
pub trait Fetch: Sync {
    fn fetch(
        &self,
        url: &str,
        options: FetchOptions,
    ) -> impl Future<Output = Result<Download>> + Send;
}
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Page {
    pub url: String,
    pub title: String,
    pub text: String,
    pub images: Vec<String>,
    pub image_data: Option<Vec<u8>>,
}
impl Page {
    fn new(url: &str, title: &str, text: String) -> Self {
        Self {
            url: url.into(),
            title: title.into(),
            text,
            ..Default::default()
        }
    }
    pub fn render(&self, limit: usize) -> String {
        static EMPTY: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?m)^## *$").expect("patrón fijo"));
        static BREAK: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\n\s*\n+").expect("patrón fijo"));
        static SPACE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"[ \t]+").expect("patrón fijo"));
        let head = if self.title.is_empty() {
            String::new()
        } else {
            format!("Título: {}\n", self.title)
        };
        let body = EMPTY.replace_all(&self.text, "");
        let body = BREAK.replace_all(&body, "\n\n");
        let body = SPACE.replace_all(&body, " ");
        let out = head + &trim(body.trim_matches(space), limit);
        or(out.trim_matches(space), "La página no tiene texto legible.").into()
    }
}
#[derive(Default)]
pub struct Reader {
    pub output: String,
    pub meta: HashMap<String, String>,
    pub title: String,
    pub ld: Vec<String>,
    pub main: String,
    pub prose: String,
    hidden: usize,
    in_title: bool,
    in_ld: bool,
    in_main: usize,
    in_prose: usize,
}
fn hidden(tag: &str) -> bool {
    matches!(tag, "script" | "style" | "noscript" | "svg" | "template")
}
fn prose(tag: &str) -> bool {
    matches!(tag, "p" | "h1" | "h2" | "h3" | "blockquote" | "pre")
}
fn words(t: &str) -> usize {
    t.split(space).filter(|s| !s.is_empty()).count()
}
impl Reader {
    pub fn parse(html: &str) -> Self {
        let mut reader = Self::default();
        reader.feed(html);
        reader
    }
    pub fn feed(&mut self, html: &str) {
        // Eventos de etiquetas sin DOM: no se inventan cierres ni se reordena el texto.
        let mut tokens = Tokenizer::new(html);
        while let Some(Ok(token)) = tokens.next() {
            match token {
                Token::StartTag(t) => {
                    let tag = String::from_utf8_lossy(&t.name);
                    let attr = |name: &str| {
                        t.attributes
                            .get(name.as_bytes())
                            .and_then(|v| std::str::from_utf8(&v.value).ok())
                            .unwrap_or_default()
                    };
                    match tag.as_ref() {
                        "meta" => {
                            let key = or(attr("property"), attr("name"));
                            let value = attr("content");
                            if !key.is_empty() && !value.is_empty() {
                                self.meta
                                    .entry(key.to_lowercase())
                                    .or_insert_with(|| value.trim_matches(space).to_owned());
                            }
                        }
                        "title" => self.in_title = true,
                        "script" if attr("type") == "application/ld+json" => {
                            self.in_ld = true;
                            self.ld.push(String::new())
                        }
                        _ => (),
                    }
                    if matches!(tag.as_ref(), "main" | "article") || attr("role") == "main" {
                        self.in_main += 1
                    }
                    if prose(&tag) {
                        self.in_prose += 1;
                        self.prose.push_str(if tag.starts_with('h') {
                            "\n\n## "
                        } else {
                            "\n\n"
                        })
                    }
                    if hidden(&tag) {
                        self.hidden += 1
                    } else if matches!(
                        tag.as_ref(),
                        "p" | "div"
                            | "br"
                            | "li"
                            | "h1"
                            | "h2"
                            | "h3"
                            | "h4"
                            | "tr"
                            | "article"
                            | "section"
                    ) {
                        self.output.push('\n');
                        if self.in_main > 0 {
                            self.main.push('\n')
                        }
                    }
                    if t.self_closing {
                        self.end(&tag)
                    } else if matches!(tag.as_ref(), "script" | "style") {
                        tokens.set_state(State::RawText)
                    }
                }
                Token::EndTag(t) => self.end(&String::from_utf8_lossy(&t.name)),
                Token::String(t) => {
                    let data = String::from_utf8_lossy(&t.value);
                    if self.in_title && self.title.is_empty() {
                        self.title = join_words(&data)
                    } else if self.in_ld
                        && let Some(ld) = self.ld.last_mut()
                    {
                        ld.push_str(&data)
                    } else if self.hidden == 0 {
                        self.output.push_str(&data);
                        if self.in_main > 0 {
                            self.main.push_str(&data)
                        }
                        if self.in_prose > 0 {
                            self.prose.push_str(&data)
                        }
                    }
                }
                _ => (),
            }
        }
    }
    fn end(&mut self, tag: &str) {
        match tag {
            "title" => self.in_title = false,
            "script" => self.in_ld = false,
            "main" | "article" => self.in_main = self.in_main.saturating_sub(1),
            _ => (),
        }
        if prose(tag) {
            self.in_prose = self.in_prose.saturating_sub(1)
        }
        if hidden(tag) {
            self.hidden = self.hidden.saturating_sub(1)
        }
    }
    pub fn text(&self) -> &str {
        if words(&self.prose) >= 250 {
            &self.prose
        } else if words(&self.main) >= 150 {
            &self.main
        } else {
            &self.output
        }
    }
    pub fn first(&self, keys: &[&str]) -> String {
        keys.iter()
            .find_map(|k| self.meta.get(*k).filter(|v| !v.is_empty()))
            .map(|v| join_words(v))
            .unwrap_or_default()
    }
}
pub fn host_of(url: &str) -> String {
    let Some(host) = Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_lowercase))
    else {
        return String::new();
    };
    host.strip_prefix("www.")
        .unwrap_or(&host)
        .trim_matches(['[', ']'])
        .into()
}
fn path_of(url: &str) -> &str {
    url.split_once("://")
        .and_then(|(_, t)| t.split(['?', '#']).next())
        .and_then(|t| t.find('/').map(|i| &t[i..]))
        .unwrap_or_default()
}
fn quote(value: &str, colon: bool) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) || colon && b == b':' {
            out.push(b as char)
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}
pub fn number(v: &Value) -> String {
    let Some(n) = integer(v) else {
        return "?".into();
    };
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    if n < 0 {
        out.push('-')
    }
    for (i, c) in digits.char_indices() {
        if i != 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.')
        }
        out.push(c)
    }
    out
}
pub fn summary(r: &Reader) -> (String, String) {
    let title = or(&r.first(&["og:title", "twitter:title"]), &r.title).to_owned();
    let mut lines = Vec::new();
    let desc = r.first(&["og:description", "twitter:description", "description"]);
    let plain = r.first(&["description"]);
    for (label, value) in [
        ("Descripción", desc.clone()),
        ("Resumen", if plain != desc { plain } else { String::new() }),
        ("Sitio", r.first(&["og:site_name"])),
        ("Autor", r.first(&["author", "article:author"])),
        (
            "Fecha",
            r.first(&["article:published_time", "og:updated_time"]),
        ),
    ] {
        if !value.is_empty() {
            lines.push(format!("{label}: {value}"))
        }
    }
    (title, lines.join("\n"))
}
fn unescape(t: String) -> String {
    if !t.contains('&') {
        return t;
    }
    let mut out = String::new();
    for token in Tokenizer::new(t.replace('<', "&lt;").as_str()).flatten() {
        if let Token::String(t) = token {
            out.push_str(&String::from_utf8_lossy(&t.value))
        }
    }
    out
}
pub fn preview_image(r: &Reader) -> Vec<String> {
    let image = r.first(&["og:image", "twitter:image", "twitter:image:src"]);
    if image.starts_with("http") {
        vec![unescape(image)]
    } else {
        vec![]
    }
}
pub fn parse(response: &Download) -> (Page, i32) {
    if !response.content_type.contains("html") {
        return (
            Page::new(&response.url, "", response.text().into_owned()),
            if response.status < 400 { 3 } else { 0 },
        );
    }
    let reader = Reader::parse(&response.text());
    let (title, head) = summary(&reader);
    let body = CRAWLER_NOTICE.replace_all(reader.text(), "");
    let count = words(&body);
    let mut score = 0;
    if response.status < 400 && response.status != 202 {
        score = 1 + i32::from(!head.is_empty()) + 2 * i32::from(count > 150)
    }
    if CHALLENGE.is_match(&title) || count < 400 && CHALLENGE.is_match(first(&body, 3000)) {
        score = 0
    }
    let mut page = Page::new(
        &response.url,
        &title,
        if head.is_empty() {
            body.into_owned()
        } else {
            format!("{head}\n\n{body}")
        },
    );
    page.images = preview_image(&reader);
    (page, score)
}
pub fn media_links(text: &str) -> Vec<String> {
    static MEDIA: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^media\d*\.(?:tenor|giphy)\.com$").expect("patrón fijo"));
    let mut seen = HashSet::new();
    URL.find_iter(text)
        .filter_map(|m| {
            let link = m.as_str().trim_end_matches([')', '.', ',', '>']);
            let host = host_of(link);
            let wanted = GIF_PAGE.is_match(link)
                || IMAGE_LINK.is_match(link)
                || matches!(
                    host.as_str(),
                    "media.tenor.com" | "i.giphy.com" | "i.imgur.com"
                )
                || MEDIA.is_match(&host);
            (wanted && seen.insert(link)).then(|| link.to_owned())
        })
        .collect()
}
fn missing(msg: impl Into<String>) -> TagError {
    TagError::of(Kind::Missing, msg)
}
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| TagError::new("No se pudo leer la página."))
}
pub struct WebReader<F> {
    pub http: F,
}
impl<F: Fetch> WebReader<F> {
    pub fn new(http: F) -> Self {
        Self { http }
    }
    pub async fn get(
        &self,
        url: &str,
        headers: Headers,
        limit: usize,
        ok_errors: bool,
    ) -> Result<Download> {
        let response = self
            .http
            .fetch(
                url,
                FetchOptions {
                    headers,
                    limit,
                    truncate: true,
                    raise_for_status: false,
                },
            )
            .await?;
        if !ok_errors && matches!(response.status, 404 | 410) {
            return Err(missing(format!(
                "Eso no existe o no es público ({}).",
                host_of(url)
            )));
        }
        if !ok_errors && response.status >= 400 {
            return Err(TagError {
                status: Some(response.status),
                ..TagError::new(format!(
                    "La página devolvió HTTP {} ({}).",
                    response.status,
                    host_of(url)
                ))
            });
        }
        Ok(response)
    }
    pub async fn get_json(&self, url: &str) -> Result<Value> {
        let response = self.get(url, API, 2_000_000, false).await?;
        blocking(move || {
            serde_json::from_str(&response.text())
                .map_err(|_| TagError::new("La API no devolvió JSON válido."))
        })
        .await?
    }
    pub async fn read(&self, url: &str) -> Result<Page> {
        let url = url.trim_matches(space).trim_matches(['<', '>']);
        let host = host_of(url);
        let result = match host.as_str() {
            h if X_HOSTS.contains(&h) => self.x(url).await,
            "bsky.app" => self.bluesky(url).await,
            "youtube.com" | "m.youtube.com" | "youtu.be" | "music.youtube.com" => {
                self.youtube(url).await
            }
            h if h.ends_with("tiktok.com") => {
                self.oembed(url, "https://www.tiktok.com/oembed", FACEBOOK)
                    .await
            }
            h if REDDIT_HOSTS.contains(&h) || h.ends_with(".reddit.com") => {
                self.html(url, &[DISCORD, FACEBOOK, BROWSER]).await
            }
            h if PREVIEW_HOSTS
                .iter()
                .any(|p| h == *p || h.strip_suffix(p).is_some_and(|s| s.ends_with('.'))) =>
            {
                self.html(url, &[FACEBOOK, DISCORD, BROWSER]).await
            }
            h if h == "tenor.com" || h == "giphy.com" && path_of(url).starts_with("/gifs/") => {
                match self.gif_url(url).await {
                    Ok(Some(gif)) => self.image(&gif).await,
                    Ok(None) => return self.generic(url).await,
                    Err(e) => Err(e),
                }
            }
            _ => return self.generic(url).await,
        };
        match result {
            Err(e) if !e.is(Kind::Missing) && !e.message.contains("públicas") => {
                self.generic(url).await
            }
            other => other,
        }
    }
    async fn generic(&self, url: &str) -> Result<Page> {
        self.html(url, &[BROWSER, FACEBOOK, DISCORD]).await
    }
    pub async fn html(&self, url: &str, identities: &[Headers]) -> Result<Page> {
        let mut best = None;
        let mut best_score = -1;
        let mut last = TagError::new("No se pudo leer la página.");
        for &headers in identities {
            let response =
                match tokio::time::timeout(IDENTITY_WAIT, self.get(url, headers, PAGE_LIMIT, true))
                    .await
                {
                    Err(_) => {
                        last = TagError::new("La página tardó demasiado en responder.");
                        continue;
                    }
                    Ok(Err(e)) => {
                        last = e;
                        continue;
                    }
                    Ok(Ok(response)) => response,
                };
            let kind = response.content_type.as_str();
            if kind.starts_with("image/") {
                return self.image(url).await;
            }
            if !(TEXT_TYPES.iter().any(|k| kind.starts_with(k))
                || kind.contains("json")
                || kind.contains("xml"))
            {
                let page = Page::new(
                    &response.url,
                    "",
                    format!(
                        "La URL devuelve un archivo ({}), no una página.",
                        or(kind, "desconocido")
                    ),
                );
                if !matches!(kind, "application/octet-stream" | "")
                    && response.status < 400
                    && !response.data.is_empty()
                {
                    return Ok(page);
                }
                best.get_or_insert(page);
                continue;
            }
            // YouTube y otros sitios pasan de 1 MB. El análisis no debe frenar el bot.
            let (page, score) = blocking(move || parse(&response)).await?;
            if score > best_score {
                best = Some(page);
                best_score = score
            }
            if score >= 2 {
                break;
            }
        }
        let mut page = best.ok_or(last)?;
        if best_score <= 0 {
            page.text.insert_str(0,"La web bloqueó la lectura automática o solo devolvió una página vacía. Usa la búsqueda web para obtener el contenido.\n\n")
        }
        Ok(page)
    }
    pub async fn image(&self, url: &str) -> Result<Page> {
        let r = self
            .http
            .fetch(
                url,
                FetchOptions {
                    headers: IMAGE,
                    limit: IMAGE_LIMIT,
                    truncate: false,
                    raise_for_status: true,
                },
            )
            .await?;
        Ok(Page {
            url: r.url,
            title: "Imagen".into(),
            image_data: Some(r.data),
            ..Default::default()
        })
    }
    pub async fn oembed(&self, url: &str, endpoint: &str, fallback: Headers) -> Result<Page> {
        let api = format!("{endpoint}?url={}&format=json", quote(url, false));
        let (data, extra) = tokio::try_join!(self.get_json(&api), async {
            Ok(self.html(url, &[fallback]).await.ok())
        })?;
        let mut lines = Vec::new();
        for (k, label) in [("author_name", "Autor"), ("provider_name", "Sitio")] {
            if truth(&data[k]) {
                lines.push(format!("{label}: {}", str_value(&data[k])))
            }
        }
        let mut page = Page::new(url, s(&data["title"]), lines.join("\n"));
        if let Some(img) = data["thumbnail_url"]
            .as_str()
            .filter(|x| x.starts_with("http"))
        {
            page.images.push(img.into())
        }
        if let Some(extra) = extra
            && let Some(desc) = extra.text.lines().find(|l| l.starts_with("Descripción:"))
            && !page
                .title
                .contains(&desc.chars().skip(13).collect::<String>())
        {
            page.text.push('\n');
            page.text.push_str(desc)
        }
        Ok(page)
    }

    pub async fn x(&self, url: &str) -> Result<Page> {
        let parts = path_of(url)
            .split('/')
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>();
        if let [_, "status" | "statuses", id, ..] = parts.as_slice()
            && id.bytes().all(|b| b.is_ascii_digit())
        {
            let data = self.get_json(&format!("https://api.fxtwitter.com/status/{id}"))
                .await.map_err(|e| {
                    if e.message.contains("públicas") { e }
                    else { missing(concat!(
                        "No se pudo leer ese post de X: no existe, es privado, fue borrado o el ",
                        "lector de X no responde. Prueba con la búsqueda web."
                    )) }
                })?;
            let t = &data["tweet"];
            if !truth(t) {
                return Err(missing(
                    "Ese post de X no existe, es privado o fue borrado.",
                ));
            }
            let mut page = Page::new(
                url,
                &format!("Post de X de @{}", s(&t["author"]["screen_name"])),
                String::new(),
            );
            page.text = tweet_text(t, &mut page, 0);
            return Ok(page);
        }
        let Some(name) = parts
            .first()
            .filter(|p| !matches!(**p, "home" | "explore" | "search" | "i" | "hashtag"))
        else {
            return Err(missing(
                "Esa página de X necesita sesión; pásame el enlace de un post o perfil.",
            ));
        };
        let data = self
            .get_json(&format!("https://api.fxtwitter.com/{}", quote(name, false)))
            .await?;
        let u = &data["user"];
        if !truth(u) {
            return Err(missing("Esa cuenta de X no existe o está suspendida."));
        }
        let mut lines = vec![
            format!("Biografía: {}", or(s(&u["description"]), "—")),
            format!(
                "Seguidores: {} · Siguiendo: {} · Posts: {} · Me gusta: {}",
                number(&u["followers"]),
                number(&u["following"]),
                number(&u["tweets"]),
                number(&u["likes"])
            ),
        ];
        for (k, label) in [
            ("location", "Ubicación"),
            ("website", "Web"),
            ("joined", "Se unió"),
        ] {
            let v = &u[k];
            let value = if v.is_object() {
                or(s(&v["display_url"]), s(&v["url"]))
            } else {
                s(v)
            };
            if !value.is_empty() {
                lines.push(format!("{label}: {value}"))
            }
        }
        lines.push("(Los posts recientes de una cuenta no se pueden listar; para eso usa la búsqueda web o pide el enlace de un post concreto.)".into());
        let mut page = Page::new(
            url,
            &format!(
                "{} (@{}) en X",
                str_value(&u["name"]),
                str_value(&u["screen_name"])
            ),
            lines.join("\n"),
        );
        add_image(&mut page, &u["avatar_url"]);
        Ok(page)
    }
    pub async fn bluesky(&self, url: &str) -> Result<Page> {
        let parts = path_of(url)
            .split('/')
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>();
        let ["profile", name, rest @ ..] = parts.as_slice() else {
            return self.html(url, &[BROWSER]).await;
        };
        let actor = quote(name, true);
        let base = "https://public.api.bsky.app/xrpc";
        if let ["post", id, ..] = rest {
            let uri = quote(&format!("at://{name}/app.bsky.feed.post/{id}"), false);
            let data = self
                .get_json(&format!(
                    "{base}/app.bsky.feed.getPostThread?uri={uri}&depth=1&parentHeight=1"
                ))
                .await?;
            let thread = &data["thread"];
            let post = &thread["post"];
            if !truth(post) {
                return Err(missing("Ese post de Bluesky no existe o no es público."));
            }
            let mut page = Page::new(
                url,
                &format!(
                    "Post de Bluesky de @{}",
                    str_value(&post["author"]["handle"])
                ),
                String::new(),
            );
            let mut lines = vec![skeet(post, &mut page)];
            let parent = &thread["parent"]["post"];
            if truth(parent) {
                lines.insert(
                    0,
                    format!(
                        "En respuesta a:\n  {}",
                        skeet(parent, &mut page).replace('\n', "\n  ")
                    ),
                )
            }
            let mut replies = as_list(&thread["replies"])
                .iter()
                .map(|r| &r["post"])
                .filter(|p| truth(p))
                .collect::<Vec<_>>();
            replies.sort_by_key(|r| std::cmp::Reverse(uint(&r["likeCount"])));
            for reply in replies.into_iter().take(5) {
                lines.push(format!(
                    "- Respuesta de @{}: {}",
                    str_value(&reply["author"]["handle"]),
                    s(&reply["record"]["text"])
                ))
            }
            page.text = lines.join("\n");
            return Ok(page);
        }
        // El perfil y el historial solo necesitan el identificador.
        let profile_url = format!("{base}/app.bsky.actor.getProfile?actor={actor}");
        let feed_url = format!("{base}/app.bsky.feed.getAuthorFeed?actor={actor}&limit=6");
        let (u, feed) = tokio::try_join!(self.get_json(&profile_url), self.get_json(&feed_url))?;
        let mut lines = vec![
            format!("Biografía: {}", or(s(&u["description"]), "—")),
            format!(
                "Seguidores: {} · Siguiendo: {} · Posts: {}",
                number(&u["followersCount"]),
                number(&u["followsCount"]),
                number(&u["postsCount"])
            ),
            "Posts recientes:".into(),
        ];
        for item in as_list(&feed["feed"]) {
            let p = &item["post"];
            let r = &p["record"];
            lines.push(format!(
                "- {} @{}: {}",
                first(s(&r["createdAt"]), 10),
                str_value(&p["author"]["handle"]),
                s(&r["text"])
            ))
        }
        Ok(Page::new(
            url,
            &format!(
                "{} (@{}) en Bluesky",
                s(&u["displayName"]),
                str_value(&u["handle"])
            ),
            lines.join("\n"),
        ))
    }
    pub async fn youtube(&self, url: &str) -> Result<Page> {
        static VIDEO: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^[\p{L}\p{N}_-]{6,20}$").expect("patrón fijo"));
        let path = path_of(url);
        let video = if host_of(url) == "youtu.be" {
            path.trim_matches('/')
                .split('/')
                .next()
                .unwrap_or_default()
                .to_string()
        } else if ["/shorts/", "/live/", "/embed/"]
            .iter()
            .any(|p| path.starts_with(p))
        {
            path.split('/').nth(2).unwrap_or_default().to_string()
        } else {
            Url::parse(url)
                .ok()
                .and_then(|u| {
                    u.query_pairs()
                        .find(|(k, v)| k == "v" && !v.is_empty())
                        .map(|(_, v)| v.into_owned())
                })
                .unwrap_or_default()
        };
        if !VIDEO.is_match(&video) {
            return self.html(url, &[BROWSER, FACEBOOK]).await;
        }
        let watch = format!("https://www.youtube.com/watch?v={video}");
        let response = self.get(&watch, BROWSER, PAGE_LIMIT, false).await?;
        let player = blocking(move || {
            response
                .text()
                .split_once("ytInitialPlayerResponse = ")
                .and_then(|(_, tail)| {
                    serde_json::Deserializer::from_str(tail)
                        .into_iter::<Value>()
                        .next()?
                        .ok()
                })
                .unwrap_or_default()
        })
        .await?;
        let details = &player["videoDetails"];
        let micro = &player["microformat"]["playerMicroformatRenderer"];
        if !truth(details) {
            return self
                .oembed(&watch, "https://www.youtube.com/oembed", BROWSER)
                .await;
        }
        let n = uint(&details["lengthSeconds"]);
        let duration = if n >= 3600 {
            format!("{}:{:02}:{:02}", n / 3600, n % 3600 / 60, n % 60)
        } else {
            format!("{}:{:02}", n / 60, n % 60)
        };
        let mut lines = vec![
            format!("Canal: {}", str_value(&details["author"])),
            format!("Duración: {duration}"),
            format!("Vistas: {}", number(&details["viewCount"])),
        ];
        if truth(&micro["publishDate"]) {
            lines.push(format!(
                "Publicado: {}",
                first(s(&micro["publishDate"]), 10)
            ))
        }
        if truth(&details["isLiveContent"]) {
            lines.push("Es (o fue) una emisión en directo.".into())
        }
        lines.push(format!(
            "Descripción:\n{}",
            or(s(&details["shortDescription"]), "—")
        ));
        let mut page = Page::new(&watch, s(&details["title"]), lines.join("\n"));
        page.images
            .push(format!("https://i.ytimg.com/vi/{video}/hqdefault.jpg"));
        Ok(page)
    }
    pub async fn gif_url(&self, url: &str) -> Result<Option<String>> {
        static GIF: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"contentUrl"\s*:\s*"(https://[^"]+?\.gif)""#).expect("patrón fijo")
        });
        let url = url.trim_matches(space).trim_matches(['<', '>']);
        let host = host_of(url);
        let path = path_of(url);
        if (host.ends_with("tenor.com") || host.ends_with("giphy.com"))
            && host != "tenor.com"
            && path.to_lowercase().ends_with(".gif")
        {
            return Ok(Some(url.into()));
        }
        if host == "giphy.com" && path.starts_with("/gifs/") {
            let id = path
                .trim_end_matches('/')
                .rsplit(['-', '/'])
                .next()
                .unwrap_or_default();
            if !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return Ok(Some(format!("https://i.giphy.com/{id}.gif")));
            }
        }
        if host == "tenor.com" {
            let response = self.get(url, BROWSER, 1_500_000, false).await?;
            return blocking(move || {
                let text = response.text();
                let html = text.replace("\\u002F", "/");
                if let Some(c) = GIF.captures(&html) {
                    return Some(c[1].into());
                }
                let img = Reader::parse(&text).first(&["og:image"]);
                img.split('?')
                    .next()
                    .unwrap_or_default()
                    .to_lowercase()
                    .ends_with(".gif")
                    .then(|| unescape(img))
            })
            .await;
        }
        Ok(None)
    }
}
fn add_image(page: &mut Page, v: &Value) {
    if let Some(url) = v.as_str().filter(|s| !s.is_empty()) {
        page.images.push(url.into())
    }
}
fn field(v: &Value, key: &str) -> String {
    v.get(key).map(str_value).unwrap_or_else(|| "?".into())
}
pub fn tweet_text(t: &Value, page: &mut Page, depth: usize) -> String {
    let a = &t["author"];
    let mut lines = vec![
        format!(
            "Autor: {} (@{})",
            str_value(&a["name"]),
            str_value(&a["screen_name"])
        ),
        format!("Fecha: {}", field(t, "created_at")),
        format!("Texto: {}", or(s(&t["text"]), "(sin texto)")),
        format!(
            "Respuestas: {} · Reposts: {} · Me gusta: {} · Vistas: {}",
            number(&t["replies"]),
            number(&t["retweets"]),
            number(&t["likes"]),
            number(&t["views"])
        ),
    ];
    let photos = as_list(&t["media"]["photos"]);
    let videos = as_list(&t["media"]["videos"]);
    for photo in photos {
        add_image(page, &photo["url"])
    }
    for video in videos {
        add_image(page, &video["thumbnail_url"])
    }
    if !photos.is_empty() || !videos.is_empty() {
        lines.push(format!(
            "Multimedia: {} foto(s), {} vídeo(s)/GIF.",
            photos.len(),
            videos.len()
        ))
    }
    if truth(&t["poll"]) {
        let options = as_list(&t["poll"]["choices"])
            .iter()
            .map(|c| {
                format!(
                    "{} {}%",
                    str_value(&c["label"]),
                    str_value(&c["percentage"])
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        lines.push(format!("Encuesta: {options}"))
    }
    if truth(&t["replying_to"]) {
        lines.push(format!("Responde a: @{}", str_value(&t["replying_to"])))
    }
    if depth == 0 && truth(&t["quote"]) {
        lines.push(format!(
            "Cita este post:\n  {}",
            tweet_text(&t["quote"], page, 1).replace('\n', "\n  ")
        ))
    }
    lines.join("\n")
}
pub fn skeet(p: &Value, page: &mut Page) -> String {
    let a = &p["author"];
    let r = &p["record"];
    let e = &p["embed"];
    let images = if truth(&e["images"]) {
        &e["images"]
    } else {
        &e["media"]["images"]
    };
    for image in as_list(images) {
        add_image(page, &image["fullsize"])
    }
    format!(
        "Autor: {} (@{})\nFecha: {}\nTexto: {}\nRespuestas: {} · Reposts: {} · Me gusta: {}",
        s(&a["displayName"]),
        str_value(&a["handle"]),
        field(r, "createdAt"),
        or(s(&r["text"]), "(sin texto)"),
        number(&p["replyCount"]),
        number(&p["repostCount"]),
        number(&p["likeCount"])
    )
}
