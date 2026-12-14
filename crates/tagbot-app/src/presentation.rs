//! Construcción de mensajes de tagbot/presentation.py.
use crate::util::{list, string};
use tagbot_core::{Result, TagError};
pub use tagbot_discord::messages::display_name;
use tagbot_discord::{File, Out, Value, json, messages::embed_len};
use tagbot_engine::RenderResult;

const INVALID: &str = "El tag contiene un embed inválido.";
fn invalid() -> TagError {
    TagError::new(INVALID)
}
fn length(v: &Value) -> usize {
    string(v).chars().count()
}
fn embed(raw: &Value, old: bool) -> Result<Value> {
    let mut v = raw.clone();
    let obj = v.as_object_mut().ok_or_else(invalid)?;
    obj.retain(|key, _| {
        matches!(
            key.as_str(),
            "flags"
                | "title"
                | "description"
                | "type"
                | "url"
                | "timestamp"
                | "color"
                | "fields"
                | "author"
                | "footer"
                | "image"
                | "thumbnail"
                | "video"
                | "provider"
        )
    });
    obj.entry("flags").or_insert(json!(0));
    for key in ["title", "description", "url"] {
        if let Some(value) = obj.get_mut(key) {
            if value.is_null() || *value == "" {
                obj.remove(key);
            } else if !value.is_string() {
                *value = json!(match value.as_bool() {
                    Some(true) => "True".into(),
                    Some(false) => "False".into(),
                    None => value.to_string(),
                });
            }
        }
    }
    if obj.get("color").is_some_and(|x| !x.is_i64() && !x.is_u64())
        || obj.get("fields").is_some_and(|x| !x.is_array())
    {
        return Err(invalid());
    }
    if let Some(t) = obj.get_mut("timestamp") {
        let dt = chrono::DateTime::parse_from_rfc3339(t.as_str().ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        *t = json!(tagbot_core::storage::isoformat(dt.to_utc()));
    }
    for (key, part) in [("author", "name"), ("footer", "text")] {
        if let Some(val) = obj.get(key)
            && (!val.is_object() || (!val[part].is_null() && !val[part].is_string()))
        {
            return Err(invalid());
        }
    }
    if old {
        let footer = string(&v["footer"]["text"]);
        let mut next =
            json!({"text":if footer.is_empty(){"old".into()}else{format!("{footer} · old")}});
        if let Some(url) = v["footer"]["icon_url"].as_str() {
            next["icon_url"] = json!(url)
        }
        v["footer"] = next;
    }
    if length(&v["title"]) > 256 || length(&v["description"]) > 4096 {
        return Err(TagError::new(
            "El título o la descripción del embed supera los límites de Discord.",
        ));
    }
    if list(&v["fields"]).len() > 25 || length(&v["footer"]["text"]) > 2048 {
        return Err(TagError::new(
            "El embed tiene demasiados campos o un pie demasiado largo.",
        ));
    }
    if length(&v["author"]["name"]) > 256 {
        return Err(TagError::new(
            "El nombre de autor del embed supera 256 caracteres.",
        ));
    }
    for field in list(&v["fields"]) {
        if !field["name"].is_string() || !field["value"].is_string() {
            return Err(invalid());
        }
        if length(&field["name"]) > 256 || length(&field["value"]) > 1024 {
            return Err(TagError::new(
                "Un campo del embed supera los límites de Discord.",
            ));
        }
    }
    Ok(v)
}

fn quote(s: &str) -> String {
    const ESCAPE: &percent_encoding::AsciiSet = &percent_encoding::CONTROLS
        .add(b' ')
        .add(b'"')
        .add(b'<')
        .add(b'>')
        .add(b'\\')
        .add(b'^')
        .add(b'`')
        .add(b'{')
        .add(b'|')
        .add(b'}');
    percent_encoding::utf8_percent_encode(s, ESCAPE).to_string()
}
fn join<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    parts
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}
fn too_long(text: &str) -> bool {
    text.len() > 2000 && text.encode_utf16().nth(2000).is_some()
}

pub fn message_options(
    result: &RenderResult,
    imported: bool,
    tag_name: Option<&str>,
    lead: Option<&str>,
) -> Result<Out> {
    let embeds = result
        .embeds
        .iter()
        .enumerate()
        .map(|(i, e)| embed(e, imported && i + 1 == result.embeds.len()))
        .collect::<Result<Vec<_>>>()?;
    if embeds.len() > 10 || embeds.iter().map(embed_len).sum::<usize>() > 6000 {
        return Err(TagError::new(
            "Los embeds superan el límite total de 6.000 caracteres.",
        ));
    }
    let links = join(
        result
            .file_links
            .iter()
            .map(|(url, spoiler)| {
                let url = quote(url);
                if *spoiler {
                    format!("||<{url}>||")
                } else {
                    url
                }
            })
            .collect::<Vec<_>>()
            .iter()
            .map(String::as_str),
    );
    let mut text = join([result.text.as_str(), &links]);
    let old = imported && embeds.is_empty();
    if old {
        text = join([text.trim_end(), "-# old"])
    }
    if text.trim().is_empty() && embeds.is_empty() && result.files.is_empty() {
        text = "El tag no generó contenido.".into()
    }
    let heading = lead
        .map(str::to_owned)
        .or_else(|| {
            tag_name.map(|s| {
                format!(
                    "Mostrando tag: `{}`",
                    s.chars().take(100).collect::<String>().replace('`', "´")
                )
            })
        })
        .unwrap_or_default();
    if !heading.is_empty() {
        text = join([heading.as_str(), &text]);
    }
    let mut out = Out::new(json!({"allowed_mentions":{"parse":[],"replied_user":false}}));
    if !embeds.is_empty() {
        out.body["embeds"] = Value::Array(embeds)
    }
    for f in &result.files {
        let mut file = File::new(&f.filename, f.data.as_slice());
        file.description = f.description.clone();
        if f.spoiler {
            file = file.spoiler()
        }
        out.files.push(file);
    }
    if too_long(&text) {
        let footer = if old { "-# old" } else { "" };
        text = join([&heading, "Resultado adjunto.", &links, footer]);
        let include = too_long(&text);
        let body = if include {
            text = join([&heading, "Resultado adjunto.", footer]);
            join([result.text.as_str(), &links])
        } else {
            result.text.clone()
        };
        let mut file = File::new("tag.txt", body.into_bytes());
        if include && result.file_links.iter().any(|(_, s)| *s) {
            file = file.spoiler()
        }
        out.files.push(file)
    }
    if out.files.len() > 10 {
        return Err(TagError::new(
            "El mensaje supera 10 archivos, contando el resultado de texto.",
        ));
    }
    out.body["content"] = if text.is_empty() {
        Value::Null
    } else {
        Value::String(text)
    };
    Ok(out)
}
