//! Port de los adjuntos de tagbot/chat/cog.py y de fetch_url de chat/service.py.
use crate::{
    Request, id, list, problem,
    service::{Input, external},
    string,
};
use futures::{
    future::join_all,
    stream::{FuturesUnordered, StreamExt},
};
use indexmap::IndexSet;
use std::{sync::Arc, time::Duration};
use tagbot_ai::{
    ChatReply,
    config::*,
    text::trim,
    web::{self, WebReader, media_links},
};
use tagbot_app::services::TagHttp;
use tagbot_core::TagError;
use tagbot_discord::{
    Result, Value,
    messages::{code, snowflake_time},
};
use tagbot_imaging::media::{self, API_LIMIT, MAX_SOURCE, Picture};
use tagbot_net::FetchOptions;

// Todas las rutas, incluidos los recursos de una página, pasan por el filtro de red.
#[derive(Clone, Copy)]
struct Http<'a>(&'a Request<'a>);
impl Http<'_> {
    async fn get(self, url: &str, opts: FetchOptions) -> tagbot_core::Result<tagbot_net::Download> {
        if let Some(fake) = self.0.ctx.bot.try_state::<Arc<dyn TagHttp>>() {
            fake.fetch(url, opts).await
        } else {
            self.0.chat.app.tag_http.fetch(url, opts).await
        }
    }
    async fn picture(self, url: &str, label: &str) -> Option<Picture> {
        let data = self
            .get(
                url,
                FetchOptions {
                    limit: MAX_SOURCE,
                    ..Default::default()
                },
            )
            .await
            .ok()?
            .data;
        media::prepare_async(data, label).await
    }
}
impl web::Fetch for Http<'_> {
    async fn fetch(
        &self,
        url: &str,
        opts: web::FetchOptions,
    ) -> tagbot_core::Result<web::Download> {
        let mut options = FetchOptions {
            limit: opts.limit,
            truncate: opts.truncate,
            raise_for_status: opts.raise_for_status,
            ..Default::default()
        };
        for &(name, value) in opts.headers {
            options.headers.insert(
                reqwest::header::HeaderName::from_bytes(name.as_bytes())
                    .map_err(|_| TagError::new("Cabecera inválida."))?,
                value
                    .parse()
                    .map_err(|_| TagError::new("Cabecera inválida."))?,
            );
        }
        let d = self.get(url, options).await?;
        Ok(web::Download {
            url: d.url,
            data: d.data.into(),
            content_type: d.content_type,
            charset: d.charset,
            status: d.status,
        })
    }
}
fn image(item: &Value) -> bool {
    IMAGE_TYPES.contains(&string(&item["content_type"]))
}
fn message_links(m: &Value) -> IndexSet<String> {
    let mut links: IndexSet<_> = media_links(string(&m["content"])).into_iter().collect();
    for e in list(&m["embeds"]) {
        if !matches!(string(&e["type"]), "gifv" | "image") {
            continue;
        }
        let found = media_links(string(&e["url"]));
        if found.is_empty() {
            if let Some(t) = e["thumbnail"]["url"].as_str().filter(|s| !s.is_empty()) {
                links.insert(t.into());
            }
        } else {
            links.extend(found)
        }
    }
    links
}
enum Attachment {
    Image(Picture),
    Text(String),
}
async fn load(http: Http<'_>, item: &Value, kind: &str, is_image: bool) -> Option<Attachment> {
    let name = string(&item["filename"]);
    let data = http
        .get(
            string(&item["url"]),
            FetchOptions {
                limit: if is_image { MAX_SOURCE } else { 200_000 },
                ..Default::default()
            },
        )
        .await
        .ok()?
        .data;
    if is_image {
        // También la codificación base64 de formatos desconocidos sale del ejecutor.
        let (name, kind) = (name.to_owned(), kind.to_owned());
        tokio::task::spawn_blocking(move || {
            media::prepare(&data, &name).or_else(|| {
                (kind != "image/gif" && data.len() <= API_LIMIT).then(|| Picture {
                    data_url: media::as_data_url(&kind, &data),
                    note: String::new(),
                })
            })
        })
        .await
        .ok()?
        .map(Attachment::Image)
    } else {
        Some(Attachment::Text(format!(
            "[Archivo {name}]\n{}",
            trim(&String::from_utf8_lossy(&data), MAX_TEXT_FILE)
        )))
    }
}
impl Request<'_> {
    async fn read_attachments(&self, items: Vec<&Value>) -> Input {
        let mut pictures = 0;
        let jobs = items.into_iter().filter_map(|item| {
            let kind = string(&item["content_type"])
                .split(';')
                .next()
                .unwrap_or_default();
            let size = item["size"].as_u64().unwrap_or_default();
            let is_image = IMAGE_TYPES.contains(&kind);
            if is_image {
                if pictures >= MAX_IMAGES || size > MAX_SOURCE as u64 {
                    return None;
                }
                pictures += 1;
            } else {
                let name = string(&item["filename"]).to_lowercase();
                if size > 200_000
                    || !(TEXT_TYPES.iter().any(|t| kind.starts_with(t))
                        || TEXT_SUFFIXES.iter().any(|s| name.ends_with(s)))
                {
                    return None;
                }
            }
            Some(load(Http(self), item, kind, is_image))
        });
        let mut input = Input::default();
        let mut texts = vec![];
        for loaded in join_all(jobs).await.into_iter().flatten() {
            match loaded {
                Attachment::Image(p) => {
                    input.images.push(p.data_url);
                    input.notes.push(p.note)
                }
                Attachment::Text(t) => texts.push(t),
            }
        }
        input.files = texts.join("\n\n");
        input
    }
    async fn linked_images(&self, input: &mut Input, links: IndexSet<String>) {
        let room = MAX_IMAGES.saturating_sub(input.images.len());
        let jobs = links.iter().take(room + 2).map(|link| async move {
            let reader = WebReader::new(Http(self));
            let target = reader.gif_url(link).await.ok()?;
            let host = web::host_of(link);
            let label = if host.contains("tenor") {
                "de Tenor"
            } else if host.contains("giphy") {
                "de Giphy"
            } else {
                ""
            };
            Http(self)
                .picture(target.as_deref().unwrap_or(link), label)
                .await
        });
        for (link, pic) in links.iter().zip(join_all(jobs).await) {
            if input.images.len() >= MAX_IMAGES {
                break;
            }
            if let Some(p) = pic {
                input.question = input.question.replace(
                    link,
                    if p.note.is_empty() {
                        "[imagen]"
                    } else {
                        "[GIF]"
                    },
                );
                input.images.push(p.data_url);
                input.notes.push(p.note)
            }
        }
        input.question = input.question.trim().into();
    }
    pub(crate) async fn initial_input(
        &self,
        question: &str,
        parent: Option<&Value>,
    ) -> (Input, bool) {
        let ctx = self.ctx;
        let mut files: Vec<_> = if ctx.is_interaction() {
            vec![]
        } else {
            list(&ctx.raw["attachments"]).iter().collect()
        };
        let arg = &ctx.args["attachment"];
        if arg.is_object()
            && !files
                .iter()
                .any(|a| *a == arg || (id(&arg["id"]).is_some() && id(&a["id"]) == id(&arg["id"])))
        {
            files.push(arg)
        }
        let mut ids = IndexSet::new();
        files.retain(|a| id(&a["id"]).is_none_or(|key| ids.insert(key)));
        if let Some(p) = parent
            && !files.iter().any(|a| image(a))
        {
            files.extend(list(&p["attachments"]).iter().filter(|i| image(i)));
        }
        let mut input = self.read_attachments(files).await;
        input.question = question.trim().to_owned();
        if !ctx.is_interaction() && input.images.len() < MAX_IMAGES {
            let mut links = message_links(&ctx.raw);
            if let Some(p) = parent {
                links.extend(message_links(p))
            }
            if links.is_empty() && input.images.is_empty() {
                return (input, true);
            }
            self.linked_images(&mut input, links).await;
        }
        (input, false)
    }
    async fn previous_media(&self, input: &mut Input, newest: Option<&Value>) {
        let fetched;
        let m = if let Some(m) = newest {
            m
        } else {
            let Ok(rows) = self
                .ctx
                .bot
                .rest()
                .history(self.ctx.channel_id(), 1, self.ctx.message_id(), None)
                .await
            else {
                return;
            };
            fetched = rows;
            let Some(m) = fetched.first() else { return };
            m
        };
        let Some((a, b)) = self.ctx.message_id().zip(id(&m["id"])) else {
            return;
        };
        if id(&m["author"]["id"]) != Some(self.u)
            || snowflake_time(a) - snowflake_time(b) > chrono::Duration::minutes(3)
        {
            return;
        }
        let more = self
            .read_attachments(
                list(&m["attachments"])
                    .iter()
                    .filter(|i| image(i))
                    .collect(),
            )
            .await;
        input.images = more.images;
        input.notes.resize(input.images.len(), String::new());
        self.linked_images(input, message_links(m)).await;
    }
    pub(crate) async fn read_input(
        &self,
        (mut input, previous): (Input, bool),
        newest: Option<&Value>,
    ) -> Result<Input> {
        if previous {
            self.previous_media(&mut input, newest).await
        }
        let files = !input.files.is_empty();
        if input.question.is_empty() && input.images.is_empty() && !files {
            let example = code(&format!(
                "{}ask ¿qué tiempo hace en Madrid?",
                self.ctx.bot.prefix()
            ));
            return Err(problem(format!(
                "Escribe tu pregunta, por ejemplo {example}. También puedes mencionarme o responder a uno de mis mensajes."
            )));
        }
        input.remembered = if !input.question.is_empty() {
            input.question.clone()
        } else if files {
            "[archivo]".into()
        } else {
            "[imagen]".into()
        };
        if matches!(input.question.as_str(), "" | "[GIF]" | "[imagen]") {
            input.question = if files {
                "Revisa el archivo adjunto."
            } else if input.notes.iter().any(|s| !s.is_empty()) {
                "[Me manda este GIF] Reacciona o responde a él."
            } else {
                "Describe la imagen."
            }
            .into();
        }
        for note in input.notes.iter().filter(|s| !s.is_empty()) {
            input.question.push_str(&format!("\n[{note}]"))
        }
        if !self.ctx.is_interaction() {
            let target = self.reply_target(&self.ctx.raw);
            let mut who = self.author_name().to_owned();
            if !target.is_empty() {
                who.push_str(" → ");
                who.push_str(&target)
            }
            input.question = format!("{who}: {}", input.question);
        }
        Ok(input)
    }
    async fn open_page(
        &self,
        url: &str,
        room: usize,
    ) -> tagbot_core::Result<(web::Page, Vec<Picture>)> {
        let mut page = WebReader::new(Http(self)).read(url).await?;
        let mut pictures = vec![];
        if self.settings().claude() && room > 0 {
            if let Some(raw) = page.image_data.take() {
                if let Some(p) = media::prepare_async(raw, "").await {
                    pictures.push(p)
                }
                page.image_data = Some(Vec::new());
            } else {
                pictures = join_all(
                    page.images
                        .iter()
                        .take(2)
                        .map(|u| Http(self).picture(u, "")),
                )
                .await
                .into_iter()
                .flatten()
                .take(room)
                .collect()
            }
        }
        Ok((page, pictures))
    }
    pub(crate) async fn fetch_local(
        &self,
        url: &str,
        limit: usize,
        reply: &mut ChatReply,
        images: &mut ToolImages,
    ) -> tagbot_core::Result<String> {
        let (page, pictures) = self.open_page(url, images.room()).await?;
        Ok(images.render(url, limit, reply, page, pictures))
    }
    pub(crate) async fn read_links(
        &self,
        question: &str,
        reply: &mut ChatReply,
        images: &mut ToolImages,
        nonce: &str,
    ) -> String {
        // El índice de las citas sigue el orden de llegada; los bloques, el del mensaje.
        let mut seen = IndexSet::new();
        let mut jobs = FuturesUnordered::new();
        for m in web::URL.find_iter(question) {
            let url = m.as_str();
            let (idx, added) = seen.insert_full(url);
            if !added {
                continue;
            }
            let room = images.room();
            jobs.push(async move {
                (
                    idx,
                    url,
                    tokio::time::timeout(Duration::from_secs(6), self.open_page(url, room)).await,
                )
            });
            if seen.len() == 2 {
                break;
            }
        }
        let mut blocks = [String::new(), String::new()];
        while let Some((idx, url, result)) = jobs.next().await {
            let Ok(Ok((page, pictures))) = result else {
                continue;
            };
            let rendered = images.render(url, 6000, reply, page, pictures);
            blocks[idx] = external(&trim(&rendered, 12000), nonce)
        }
        blocks
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}
#[derive(Default)]
pub(crate) struct ToolImages {
    pub pending: Vec<String>,
    shown: usize,
}
impl ToolImages {
    fn room(&self) -> usize {
        (MAX_IMAGES + 1).saturating_sub(self.shown + self.pending.len())
    }
    pub fn take(&mut self) -> Vec<String> {
        self.shown += self.pending.len();
        std::mem::take(&mut self.pending)
    }
    fn render(
        &mut self,
        url: &str,
        limit: usize,
        reply: &mut ChatReply,
        page: web::Page,
        pictures: Vec<Picture>,
    ) -> String {
        let mut notes = vec![];
        for pic in pictures.into_iter().take(self.room()) {
            self.pending.push(pic.data_url);
            notes.push(if pic.note.is_empty() {
                "Imagen de la página adjunta.".into()
            } else {
                pic.note
            })
        }
        let title = if page.title.is_empty() {
            url.rsplit("//").next().unwrap_or(url)
        } else {
            &page.title
        };
        let number = reply.add_source(title, url);
        let body = if page.image_data.is_some() && page.text.is_empty() {
            notes
                .into_iter()
                .next()
                .unwrap_or_else(|| "La URL es una imagen que no se pudo abrir.".into())
        } else {
            let mut body = page.render(limit);
            if !notes.is_empty() {
                body.push_str(&format!(
                    "\n\n[Imágenes adjuntas a este resultado: {}]",
                    notes.join(" ")
                ))
            }
            body
        };
        format!("[{number}] {url}\n{body}")
    }
}
