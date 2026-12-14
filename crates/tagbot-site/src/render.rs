//! web/render.py: contexto de solo lectura, clasificación y presentación de un reel.
use super::*;
use refresh::attachment;
use tagbot_ai::web::{X_HOSTS, host_of};
use tagbot_core::errors::Kind;
use url::Url;
static URL: LazyLock<Regex> = LazyLock::new(|| pattern(r#"https?://[^\s<>"'`|]+"#));
static YOUTUBE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?:youtube\.com/(?:watch\?(?:.*&)?v=|shorts/|embed/|live/)|youtu\.be/)([A-Za-z0-9_-]{11})",
    )
});
static GIF: LazyLock<Regex> = LazyLock::new(|| pattern(r"^media\d*\.(?:tenor|giphy)\.com$"));
static FUNCTION: LazyLock<Regex> = LazyLock::new(|| pattern(r"\{\s*([A-Za-z_.]+)"));
static BREAKS: LazyLock<Regex> = LazyLock::new(|| pattern(r"\n{3,}"));
const PAGES: &[&str] = &[
    "tenor.com",
    "giphy.com",
    "klipy.com",
    "instagram.com",
    "kkinstagram.com",
    "vxinstagram.com",
    "ddinstagram.com",
    "kkclip.com",
    "tiktok.com",
    "kktiktok.com",
    "vxtiktok.com",
    "tnktok.com",
    "streamable.com",
];
#[derive(Default, Debug)]
pub struct Traits {
    pub random: bool,
    pub args: bool,
    pub dynamic: bool,
    pub discord: bool,
}
pub fn traits(content: &str) -> Traits {
    let mut t = Traits::default();
    for m in FUNCTION.captures_iter(content) {
        let name = m[1].to_ascii_lowercase();
        let name = match name.as_str() {
            "attachment" | "file" => "attach",
            "attachmentspoiler" | "filespoiler" => "attachspoiler",
            "last_attachment" | "lattachment" | "lattach" => "lastattachment",
            s => s,
        };
        t.dynamic |= !matches!(name, "attach" | "attachspoiler");
        t.random |= matches!(name, "choose" | "rnd" | "range") || name.starts_with("rand");
        t.args |= matches!(name, "arg" | "args" | "argsafe" | "argssafe" | "argslen");
        t.discord |= tagbot_engine::SERVICE_FUNCTIONS.contains(&name)
            && !matches!(name, "text" | "textfromhtml" | "attach" | "attachspoiler");
    }
    t
}
pub fn valid_url(s: &str) -> bool {
    URL.find(s).is_some_and(|m| m.as_str() == s)
}
fn in_hosts(host: &str, hosts: &[&str]) -> bool {
    hosts
        .iter()
        .any(|h| host == *h || host.strip_suffix(h).is_some_and(|s| s.ends_with('.')))
}
pub fn stable(url: &str) -> bool {
    in_hosts(
        &host_of(url),
        &[
            "tenor.com",
            "giphy.com",
            "klipy.com",
            "twimg.com",
            "imgur.com",
            "ytimg.com",
        ],
    )
}
fn lasting(url: &str) -> bool {
    attachment(url) || stable(url)
}
fn path(url: &str) -> &str {
    let rest = url.split(['?', '#']).next().unwrap_or_default();
    rest.split_once("://")
        .map_or(rest, |(_, r)| r.find('/').map_or("", |i| &r[i..]))
}
fn ext(url: &str) -> String {
    path(url)
        .rsplit('/')
        .next()
        .and_then(|s| s.rsplit_once('.'))
        .map_or(String::new(), |(_, e)| e.to_ascii_lowercase())
}
fn filename(url: &str) -> String {
    prefix(
        &percent_encoding::percent_decode_str(path(url).rsplit('/').next().unwrap_or_default())
            .decode_utf8_lossy(),
        120,
    )
    .into()
}
pub fn proxy(url: &str, params: &str) -> Option<String> {
    if !attachment(url) {
        return None;
    }
    let query = url
        .split('#')
        .next()?
        .split_once('?')
        .map_or("", |(_, s)| s.trim_matches('&'));
    Some(format!(
        "https://media.discordapp.net{}?{query}{}{params}",
        path(url),
        if query.is_empty() { "" } else { "&" }
    ))
}
pub(super) fn reel_image(url: &str) -> Option<String> {
    if matches!(ext(url).as_str(), "png" | "jpg" | "jpeg" | "webp") {
        proxy(url, "format=webp&width=1280")
    } else {
        None
    }
}
fn unwrap_url(raw: &str) -> String {
    if let Ok(parts) = Url::parse(raw)
        && parts.host_str() == Some("proxy.notsobot.com")
    {
        for key in ["url", "backup"] {
            if let Some((_, target)) = parts.query_pairs().find(|(k, v)| k == key && !v.is_empty())
                && valid_url(&target)
            {
                return target.into_owned();
            }
        }
    }
    raw.into()
}
pub fn classify(url: &str) -> Option<Value> {
    if let Some(m) = YOUTUBE.captures(url) {
        return Some(json!({"type":"youtube","id":&m[1],"url":url}));
    }
    let parsed = Url::parse(url).ok()?;
    let host = parsed.host_str().unwrap_or_default();
    let kind = match ext(url).as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "bmp" => "image",
        _ if host == "i.giphy.com" => "image",
        "mp4" | "webm" | "mov" | "m4v" => "video",
        "mp3" | "ogg" | "wav" | "m4a" | "flac" | "opus" => "audio",
        "gifv" if host == "i.imgur.com" => {
            let p = path(url);
            let next = format!("{}.mp4", &p[..p.len() - 5]);
            return Some(json!({"type":"video","url":url.replacen(p,&next,1)}));
        }
        _ if host == "i.imgur.com" || GIF.is_match(host) => "image",
        _ => return None,
    };
    let mut item = json!({"type":kind,"url":url});
    if attachment(url) && filename(url).starts_with("SPOILER_") {
        item["spoiler"] = true.into()
    }
    Some(item)
}
#[derive(PartialEq)]
enum State {
    Ok,
    Unknown,
    Gone,
    Skip,
}
fn direct(url: &str, attach: Option<&Value>) -> Option<Value> {
    classify(url).or_else(|| {
        attachment(url).then(|| {
            let name = attach
                .map(|a| string(&a["name"]))
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| filename(url));
            json!({"type":"file","url":url,"name":name})
        })
    })
}
impl Site {
    fn context(&self, tag: &Tag, v: &Viewer, args: &str) -> Result<Value> {
        let guild = self.guild()?;
        let info = guild.info();
        let count = info["member_count"].as_u64().unwrap_or(0);
        let gid = self.gid.to_string();
        let user = messages::user_data(&v.member["user"], &v.member, Some(self.gid));
        let mut users = self.users(&guild);
        users[v.uid.to_string()] = user.clone();
        Ok(
            json!({"user":user,"users":users,"guild":info["name"],"guild_id":gid,"member_count":count,
    "channel":"mika-onl","channel_id":"0","channel_mention":"#mika.onl","prefix":self.app.config.prefix,
    "tag_id":tag.source_id.as_deref().filter(|s|!s.is_empty()).unwrap_or(&tag.id),"tag_name":tag.name,"tag_owner_id":tag.owner_id,
    "tag_content":tag.content,"message_content":args,"storage_tag_id":tag.id,"max_file_size":25*1024*1024,
    "nsfw":false,"channels":{},"guild_json":{"id":gid,"name":info["name"],"memberCount":count},
    "channel_json":{"id":"0","name":"mika-onl","mention":"#mika.onl","guildId":gid},"message_json":null,"reply_json":null,"media":[]}),
        )
    }
    pub(super) async fn render(
        self: &Shared,
        tag: &Tag,
        v: &Viewer,
        args: &str,
        offline: bool,
    ) -> Value {
        let slow = || json!({"error":"Este tag tardó demasiado.","retry":true});
        let Ok(context) = self.context(tag, v, args) else {
            return json!({"error":"No se pudo mostrar este tag.","retry":true});
        };
        let mut services = tagbot_app::TagServices::web(
            self.app.clone(),
            self.bot.rest().clone(),
            self.gid,
            offline,
        )
        .tracked_by(&self.tasks);
        if let Some(http) = &self.http {
            services = services.with_http(http.clone())
        }
        let Ok(permit) = self.renderer.acquire().await else {
            return slow();
        };
        let render = timeout(
            Duration::from_secs(20),
            tagbot_app::render_async(
                services,
                context,
                prefix(args, 300).into(),
                tag.content.clone(),
            ),
        )
        .await;
        drop(permit);
        let rendered = match render {
            Err(_) => return slow(),
            Ok(Err(e)) => {
                return match e.kind {
                    Kind::DiscordOnly => json!({"error":e.message,"discord_only":true}),
                    Kind::Transient => json!({"error":e.message,"retry":true}),
                    _ => json!({"error":e.message}),
                };
            }
            Ok(Ok(r)) => r,
        };
        timeout(Duration::from_secs(30), self.present(rendered, offline))
            .await
            .unwrap_or_else(|_| slow())
    }
    async fn lookup(
        self: &Shared,
        url: String,
        attach: bool,
        offline: bool,
    ) -> (Vec<Value>, State) {
        if Url::parse(&url).is_err() {
            return (vec![], State::Skip);
        }
        let media = self.unfurl(&url, true, offline).await;
        if media.is_null() {
            return (vec![], State::Unknown);
        }
        if !list(&media).is_empty() {
            return (
                list(&media)
                    .iter()
                    .filter(|m| m.is_object())
                    .map(|m| merge(m.clone(), json!({"page":url})))
                    .collect(),
                State::Ok,
            );
        }
        let host = host_of(&url);
        if attach || in_hosts(&host, PAGES) || in_hosts(&host, &X_HOSTS) {
            return (vec![], State::Gone);
        }
        if offline {
            return (vec![], State::Skip);
        }
        let card = self.unfurl(&url, false, false).await;
        (
            if card.is_object() { vec![card] } else { vec![] },
            State::Ok,
        )
    }
    async fn present(self: &Shared, r: tagbot_app::services::Rendered, offline: bool) -> Value {
        let mut caption = r.result.text;
        let mut raws = vec![];
        for m in URL.find_iter(&caption) {
            let raw = m
                .as_str()
                .trim_end_matches([')', '.', ',', '>', ']', '*', '_', '~']);
            if !raws.contains(&raw) {
                raws.push(raw)
            }
            if raws.len() == 20 {
                break;
            }
        }
        let mut links = 0;
        let attachments = &r.attached[..r.attached.len().min(10)];
        let jobs = attachments
            .iter()
            .map(|a| (string(&a["url"]), Some(a)))
            .chain(raws.iter().map(|s| (*s, None)))
            .map(|(raw, a)| {
                let url = unwrap_url(raw);
                let found = direct(&url, a);
                if found.is_none() && a.is_none() {
                    links += 1
                }
                let network = a.is_some() || links <= 3;
                async move {
                    if let Some(item) = found {
                        (vec![item], State::Ok)
                    } else if network {
                        self.lookup(url, a.is_some(), offline).await
                    } else {
                        (vec![], State::Skip)
                    }
                }
            });
        let results = join_all(jobs).await;
        let mut media: Vec<Value> = vec![];
        let mut pending = r.deferred;
        let mut gone = false;
        let mut text = caption.clone();
        for (i, (items, state)) in results.into_iter().enumerate() {
            pending |= state == State::Unknown;
            gone |= state == State::Gone;
            if i >= attachments.len() {
                let raw = raws[i - attachments.len()];
                if items.first().is_some_and(|a| a["type"] != "link") {
                    text = text.replacen(raw, "", 1)
                } else if matches!(state, State::Unknown | State::Gone) && text.trim() == raw {
                    text.clear()
                }
            }
            for mut item in items {
                if let Some(a) = attachments.get(i) {
                    item["spoiler"] = json!(truth(&a["spoiler"]) || truth(&item["spoiler"]))
                }
                if media.len() < 10 && !media.iter().any(|m| m["url"] == item["url"]) {
                    media.push(item)
                }
            }
        }
        caption = BREAKS.replace_all(&text, "\n\n").trim().to_string();
        let mut embeds: Vec<_> = r
            .result
            .embeds
            .into_iter()
            .filter(Value::is_object)
            .take(10)
            .collect();
        let urls: HashSet<_> = media
            .iter()
            .map(|m| string(&m["url"]))
            .chain(embed_images(&embeds))
            .filter(|s| !offline && attachment(s))
            .collect();
        let renewed: HashMap<String, String> = join_all(
            urls.into_iter()
                .map(|url| async move { (url.to_owned(), self.resolve(url).await.0) }),
        )
        .await
        .into_iter()
        .collect();
        let renew = |m: &mut Value| {
            let url = string(&m["url"]);
            if !url.is_empty() {
                let fresh = renewed.get(url).cloned();
                m["src"] = json!(url);
                if let Some(u) = fresh {
                    m["url"] = u.into()
                }
            }
        };
        for item in &mut media {
            renew(item);
            let url = string(&item["url"]);
            if item["type"] == "image"
                && let Some(view) = reel_image(url)
            {
                item["view"] = view.into()
            }
        }
        for e in &mut embeds {
            for k in ["image", "thumbnail"] {
                if let Some(m) = e.get_mut(k) {
                    renew(m)
                }
            }
        }
        let mut mentions = json!({});
        let mut searchable = caption.clone();
        for e in &embeds {
            searchable.push_str(&e.to_string())
        }
        for m in MENTION.captures_iter(&searchable) {
            mentions[&m[1]] = json!(
                m[1].parse()
                    .ok()
                    .and_then(|u| self.cached_person(u))
                    .map(|p| p["name"].clone())
                    .unwrap_or(json!("usuario"))
            );
        }
        let empty = caption.is_empty() && embeds.is_empty() && media.is_empty();
        let mut shown =
            json!({"text":prefix(&caption,6000),"embeds":embeds,"media":media,"mentions":mentions});
        if !empty {
            return shown;
        }
        if pending {
            if offline {
                shown["pending"] = true.into();
                shown
            } else {
                json!({"error":"No se pudo leer una página que usa el tag.","retry":true})
            }
        } else if gone {
            json!({"error":"Sus archivos ya no existen.","gone":true})
        } else {
            json!({"error":"El tag no generó nada que enseñar."})
        }
    }
}
pub fn embed_text(e: &Value) -> bool {
    ["title", "description", "fields"]
        .iter()
        .any(|k| truth(&e[*k]))
        || ["author", "footer"]
            .iter()
            .any(|k| truth(&e[*k]["name"]) || truth(&e[*k]["text"]))
}
pub fn src(m: &Value) -> &str {
    m["src"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| string(&m["url"]))
}
pub fn embed_images(embeds: &[Value]) -> impl Iterator<Item = &str> {
    embeds
        .iter()
        .flat_map(|e| [&e["image"], &e["thumbnail"]])
        .filter(|m| truth(&m["url"]))
        .map(src)
}
pub fn cover(result: &Value) -> (&str, String, i64) {
    let media = list(&result["media"]);
    let count = media.len() as i64;
    let mut visual = media
        .iter()
        .filter(|m| matches!(string(&m["type"]), "image" | "video" | "youtube"))
        .peekable();
    if let Some(first) = visual.peek().copied() {
        for m in visual.filter(|m| !truth(&m["spoiler"])) {
            let source = match string(&m["type"]) {
                "youtube" => format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", string(&m["id"])),
                "video" if !attachment(string(&m["src"])) => string(&m["poster"]).into(),
                _ => src(m).into(),
            };
            if lasting(&source) {
                return (string(&first["type"]), source, count);
            }
        }
        return (string(&first["type"]), String::new(), count);
    }
    if let Some(m) = media.first() {
        let image = string(&m["image"]);
        return (
            string(&m["type"]),
            if m["type"] == "link" && lasting(image) {
                image.into()
            } else {
                String::new()
            },
            count,
        );
    }
    let embeds = list(&result["embeds"]);
    if !embeds.is_empty() {
        (
            "embed",
            embed_images(embeds)
                .find(|u| lasting(u))
                .unwrap_or_default()
                .into(),
            0,
        )
    } else {
        ("text", String::new(), 0)
    }
}
