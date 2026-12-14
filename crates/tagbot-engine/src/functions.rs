//! Funciones de functions.py y operaciones con argumentos ya evaluados de engine.py.
use crate::{
    Engine, Eval, Flow, MAX_CONTENT, dates, disconnected, error, names, py, safe_math, split_script,
};
use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::{FromPrimitive, Signed};
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;
use uuid::Uuid;

pub fn safe_filename(value: &str) -> String {
    let name = value
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty() && *part != ".")
        .unwrap_or("");
    let name: String = name
        .chars()
        .filter(|&c| c >= '\x20' && !r#"<>:"|?*"#.contains(c))
        .take(200)
        .collect();
    let name = name.trim_matches([' ', '.']);
    if name.is_empty() {
        "attachment.bin".into()
    } else {
        name.into()
    }
}
pub fn traverse_json<'a>(path: &str, mut value: &'a Value) -> Option<&'a Value> {
    static KEYS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"([^.\[\]]+)|\[(?:"([^"\\]*)"|'([^'\\]*)'|(\d+))\]"#).expect("rutas de JSON")
    });
    for m in KEYS.captures_iter(path) {
        let key = m.iter().skip(1).flatten().next()?.as_str();
        value = match value {
            Value::Array(a) if key.chars().all(char::is_numeric) => {
                a.get(usize::try_from(py::int(key)?).ok()?)?
            }
            Value::Object(o) => o.get(key)?,
            _ => return None,
        }
    }
    Some(value)
}
fn int(s: &str) -> Eval<i64> {
    py::int(s).ok_or(Flow::Invalid)
}
fn float(s: &str) -> Eval<f64> {
    py::float(s).ok_or(Flow::Invalid)
}
fn bigint(s: &str) -> Eval<BigInt> {
    py::integer(s).ok_or(Flow::Invalid)
}
fn safe_args(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c == '|' && !out.ends_with('\\') {
            out.push('\\')
        }
        out.push(c)
    }
    out
}
fn string_type(p: &[String], raw: &str) -> String {
    static INTEGER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[+-]?\d+").expect("entero"));
    static FLOAT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?").expect("decimal")
    });
    let re = match p[0].to_lowercase().as_str() {
        "number" => &*INTEGER,
        "float" => &*FLOAT,
        _ => return format!("{{type:{raw}}}"),
    };
    p.iter()
        .skip(1)
        .take(2)
        .find_map(|s| py::float(re.find(py::strip(s))?.as_str()))
        .map(py::number)
        .unwrap_or_default()
}
impl Engine<'_> {
    pub(super) fn service(&mut self, name: &str, parts: &[&str]) -> Eval {
        let services = self.services.ok_or_else(|| disconnected(name))?;
        self.call_service(|engine| services.external(name, parts, engine))
    }
    pub(super) fn user(&mut self, name: &str, key: &str, raw: &str, d: usize) -> Eval {
        let value = self.render_at(raw, d)?;
        let ident = py::strip(&value).trim_matches(['<', '@', '!', '>']);
        let current = &self.context["user"];
        let id = py::field(current, "id", "");
        let users = self.context["users"].as_object();
        let found = if !id.is_empty() && id == ident {
            Some(current)
        } else {
            users.and_then(|u| u.get(ident))
        };
        let found = found.or_else(|| {
            let target = py::fold(ident);
            users
                .into_iter()
                .flat_map(|m| m.iter())
                .map(|(k, u)| if k == &id { current } else { u })
                .chain((!id.is_empty()).then_some(current))
                .find(|u| {
                    ["name", "nick", "tag"]
                        .iter()
                        .any(|k| py::fold(&py::field(u, k, "")) == target)
                })
        });
        if let Some(user) = found {
            return Ok(py::field(user, key, ""));
        }
        self.service(name, &[&value])
    }
    fn storage(&mut self, name: &str, raw: &str, d: usize) -> Eval {
        let services = self.services.ok_or_else(|| error(crate::NO_STORE))?;
        let action = ["variables", "delete", "set", "get"]
            .into_iter()
            .find(|a| name.starts_with(a))
            .ok_or(Flow::Invalid)?;
        let scope = &name[action.len()..];
        let p = split_script(raw, 2);
        let key = self.render_at(&p[0], d)?;
        let value = if action == "set" {
            if p.len() < 2 {
                return Err(error(format!("Usa {{{name}:clave|valor}}.")));
            }
            Some(self.render_at(&p[1], d)?)
        } else {
            None
        };
        let scope_id = match scope {
            "server" => &self.context["guild_id"],
            "channel" => &self.context["channel_id"],
            "user" => &self.context["user"]["id"],
            _ => &Value::Null,
        };
        let scope_id = scope_id
            .as_u64()
            .or_else(|| scope_id.as_str()?.parse().ok())
            .unwrap_or(0);
        let tag_id = py::field(
            &self.context,
            "storage_tag_id",
            &py::field(&self.context, "tag_id", ""),
        );
        let result = self.call_service(|_| {
            services.storage(
                &tag_id,
                scope,
                scope_id,
                action,
                py::strip(&key),
                value.as_deref().map(py::strip),
            )
        })?;
        if action == "get" && result.is_none() && p.len() == 2 {
            return self.render_at(&p[1], d);
        }
        Ok(result.unwrap_or_default())
    }
    fn foreach(&mut self, raw: &str, d: usize) -> Eval {
        static COUNT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+$").expect("contador"));
        const TOO_MANY: &str = "foreach admite como máximo 200 elementos.";
        let p = split_script(raw, 2);
        if p.len() != 2 {
            return Ok(format!("{{foreach:{raw}}}"));
        }
        let value = self.render_at(&p[0], d)?;
        let values: Vec<(String, String)> = if COUNT.is_match(py::strip(&value)) {
            let count = int(&value)?;
            if count > 200 {
                return Err(error(TOO_MANY));
            }
            (0..count).map(|i| (i.to_string(), i.to_string())).collect()
        } else {
            let Some((mut data, numbers)) = py::loads(&value) else {
                return Ok(String::new());
            };
            if let Value::String(s) = &data {
                data = json!(py::argument_list(s)?)
            }
            match data {
                Value::Object(m) => {
                    if m.len() > 200 {
                        return Err(error(TOO_MANY));
                    }
                    m.into_iter()
                        .map(|(k, v)| (k, numbers.scalar(&v)))
                        .collect()
                }
                Value::Array(a) => {
                    if a.len() > 200 {
                        return Err(error(TOO_MANY));
                    }
                    a.iter()
                        .enumerate()
                        .map(|(i, v)| (i.to_string(), numbers.scalar(v)))
                        .collect()
                }
                _ => return Ok(String::new()),
            }
        };
        // El cuerpo es el mismo hasta 200 veces. Reutilizar el análisis incluso en tags anidados.
        let body = &p[1];
        let compiled = (self.cache_scripts
            && values.len() > 1
            && body.len() <= 4096
            && !crate::parser::plain(body))
        .then(|| crate::parser::compiled(body));
        let saved = ["idx", "valuex"].map(|k| (k, self.variables.get(k).cloned()));
        let result = (|| {
            let mut output = String::new();
            let mut len = 0;
            for (key, value) in values {
                for (name, item) in [("idx", key), ("valuex", value)] {
                    if let Some(slot) = self.variables.get_mut(name) {
                        *slot = item.into()
                    } else {
                        self.variables.insert(name.into(), item.into());
                    }
                }
                let text = if let Some(tokens) = &compiled {
                    self.check_input(body, d)?;
                    self.execute(body, d, tokens.iter().copied())?
                } else {
                    self.render_at(body, d)?
                };
                len += text.chars().count();
                if len > MAX_CONTENT {
                    return Err(error("La salida de foreach supera 100.000 caracteres."));
                }
                output.push_str(&text)
            }
            Ok(output)
        })();
        for (k, v) in saved {
            if let Some(v) = v {
                self.variables.insert(k.into(), v);
            } else {
                self.variables.shift_remove(k);
            }
        }
        result
    }
    fn choose_context(&mut self, name: &str) -> String {
        let channel = name.starts_with("randchannel");
        let online = name.contains("online");
        let field = if name.ends_with("id") {
            "id"
        } else if name.ends_with("tag") {
            "tag"
        } else if name.ends_with("mention") {
            "mention"
        } else {
            "name"
        };
        let key = if channel { "channels" } else { "users" };
        let filter =
            |v: &&Value| !online || matches!(v["status"].as_str(), Some("online" | "idle" | "dnd"));
        let count = self.context[key]
            .as_object()
            .map_or(0, |m| m.values().filter(filter).count());
        if count == 0 {
            return String::new();
        }
        let i = self.rng().choice_index(count);
        self.context[key]
            .as_object()
            .and_then(|m| m.values().filter(filter).nth(i))
            .map(|v| py::field(v, field, ""))
            .unwrap_or_default()
    }
    fn clock(&self) -> f64 {
        self.now
            .unwrap_or_else(|| chrono::Utc::now().timestamp_micros() as f64 / 1e6)
    }
    fn uuid(&mut self, version: &str) -> Eval {
        let bits = match version {
            "" | "4" => {
                let rng = self.rng();
                let bits = rng.getrandbits(64) as u128 | (rng.getrandbits(64) as u128) << 64;
                bits & !(15 << 76 | 3 << 62) | 4 << 76 | 2 << 62
            }
            "7" => {
                let ms = (self.clock() * 1000.0) as i128 as u128;
                let rng = self.rng();
                ms << 80
                    | 7 << 76
                    | (rng.getrandbits(12) as u128) << 64
                    | 2 << 62
                    | rng.getrandbits(62) as u128
            }
            _ => return Err(error("Usa {uuid:4} o {uuid:7}.")),
        };
        Ok(Uuid::from_u128(bits).to_string())
    }
    pub(super) fn advanced(&mut self, name: &str, raw: &str, d: usize) -> Eval {
        if names::service(name) {
            let parts = self.parts(raw, 0, d)?;
            if let [v] = &parts[..] {
                return self.service(name, &[v]);
            }
            let refs: Vec<_> = parts.iter().map(String::as_str).collect();
            return self.service(name, &refs);
        }
        if names::storage(name) {
            return self.storage(name, raw, d);
        }
        match name {
            "foreach" => return self.foreach(raw, d),
            "replace" => {
                let p = split_script(raw, 3);
                if p.len() != 3 {
                    return Ok(format!("{{replace:{raw}}}"));
                }
                let pattern = self.render_at(&p[0], d)?;
                let a = self.render_at(&p[1], d)?;
                let b = self.render_at(&p[2], d)?;
                let (replacement, source) = if let Some(v) = a.strip_prefix("with:") {
                    (v, &b)
                } else if let Some(v) = b.strip_prefix("with:") {
                    (v, &a)
                } else {
                    (a.as_str(), &b)
                };
                return crate::replace::replace_tag(
                    &pattern,
                    replacement,
                    source.strip_prefix("in:").unwrap_or(source),
                    false,
                );
            }
            "unix" | "unixs" => {
                let value = self.render_at(raw, d)?;
                let t = if value.is_empty() {
                    self.clock()
                } else {
                    dates::parse_timestamp(&value, self.clock()).ok_or(Flow::Invalid)?
                };
                return Ok(
                    BigInt::from_f64(t * if name == "unix" { 1000.0 } else { 1.0 })
                        .ok_or(Flow::Invalid)?
                        .to_string(),
                );
            }
            "uuid" => {
                let version = self.render_at(raw, d)?;
                return self.uuid(&version);
            }
            "ismaintag" => return Ok((self.nested_tags == 0).to_string()),
            "isfromai" | "isfromcomponent" => return Ok(py::truth(&self.context[name]).to_string()),
            "userstatus" if raw.is_empty() => {
                return Ok(py::field(&self.context["user"], "status", "offline"));
            }
            "userstatus" => {
                let value = self.render_at(raw, d)?;
                return self.service(name, &[&value]);
            }
            n if n.starts_with("json.") => {
                if !raw.is_empty() {
                    let value = self.render_at(raw, d)?;
                    return self.service(name, &[&value]);
                }
                let key = match &name[5..] {
                    "guild" => "guild_json",
                    "channel" => "channel_json",
                    "message" => "message_json",
                    "messagereply" => "reply_json",
                    _ => "user",
                };
                let v = &self.context[key];
                return Ok(if v.is_null() {
                    String::new()
                } else {
                    py::json(v, false)
                });
            }
            n if n.starts_with("rand") && n != "random" => return Ok(self.choose_context(name)),
            _ => (),
        }
        let parts = self.parts(raw, 0, d)?;
        self.eager(name, raw, &parts)
    }

    fn eager(&mut self, name: &str, raw: &str, p: &[String]) -> Eval {
        let joined;
        let arg = if p.len() == 1 {
            p[0].as_str()
        } else {
            joined = p.join("|");
            &joined
        };
        if let Some((before, after)) = names::markup(name) {
            return Ok(format!("{before}{arg}{after}"));
        }
        Ok(match name {
            "arg" | "argsafe" => {
                let i = if arg.is_empty() { 0 } else { int(arg)? };
                let i = if i < 0 { i + self.args.len() as i64 } else { i };
                let v = self.args.get(i as usize).map_or("", String::as_str);
                if name == "argsafe" {
                    safe_args(v)
                } else {
                    v.into()
                }
            }
            "args" | "argssafe" => {
                let value = if arg.is_empty() {
                    self.arguments.clone()
                } else {
                    let len = self.args.len() as i64;
                    let bound = |i: i64| {
                        if i < 0 {
                            (len + i).max(0) as usize
                        } else {
                            i.min(len) as usize
                        }
                    };
                    let a = if p[0].is_empty() {
                        0
                    } else {
                        bound(int(&p[0])?)
                    };
                    let b = if p.len() > 1 {
                        bound(int(&p[1])?)
                    } else {
                        len as usize
                    };
                    self.args[a.min(b)..b].join(" ")
                };
                if name == "argssafe" {
                    safe_args(&value)
                } else {
                    value
                }
            }
            "argslen" => self.args.len().to_string(),
            "range" | "random" | "rnd" => {
                let mut bounds = [0i64; 2];
                for (i, v) in p.iter().enumerate() {
                    let n = float(v)?;
                    if !n.is_finite() {
                        return Err(Flow::Invalid);
                    }
                    if i < 2 {
                        bounds[i] = n as i64
                    }
                }
                let [a, b] = bounds;
                if a.unsigned_abs() > 1_000_000_000_000_000
                    || b.unsigned_abs() > 1_000_000_000_000_000
                {
                    return Err(error("Rango demasiado grande."));
                }
                self.rng().randint(a.min(b), a.max(b)).to_string()
            }
            "lower" => arg.to_lowercase(),
            "upper" => arg.to_uppercase(),
            "reverse" => arg.chars().rev().collect(),
            "len" | "length" => arg.encode_utf16().count().to_string(),
            "repeat" => {
                let count = int(&p[0])?;
                let text = p[1..].join("|");
                let text = py::strip(&text);
                if !(0..=MAX_CONTENT as i64).contains(&count)
                    || count as usize * text.chars().count() > MAX_CONTENT
                {
                    return Err(error("Repetición demasiado grande."));
                }
                text.repeat(count as usize)
            }
            "url" | "urlencode" => py::quote(arg),
            "jsonify" => py::json_string(arg),
            "math" => safe_math(arg)?,
            "abs" | "sin" | "cos" | "tan" | "min" | "max" => {
                let value = if matches!(name, "min" | "max") {
                    let mut v = float(&p[0])?;
                    for part in &p[1..] {
                        let x = float(part)?;
                        if (name == "min" && x < v) || (name == "max" && x > v) {
                            v = x
                        }
                    }
                    v
                } else {
                    let x = float(arg)?;
                    match name {
                        "abs" => x.abs(),
                        "sin" => x.sin(),
                        "cos" => x.cos(),
                        _ => x.tan(),
                    }
                };
                if !value.is_finite() {
                    return Err(Flow::Invalid);
                }
                py::number(value)
            }
            "pi" => tagbot_py::float_repr(std::f64::consts::PI),
            "e" => tagbot_py::float_repr(std::f64::consts::E),
            "unixsnowflake" => ((bigint(arg)? >> 22usize) + 1420070400000i64).to_string(),
            "newline" => "\n".into(),
            "bracketleft" => "{".into(),
            "bracketright" => "}".into(),
            "splitterargument" => "|".into(),
            "splitterfunction" => ":".into(),
            "embedjson" => {
                let embed: Value = serde_json::from_str(arg).map_err(|_| Flow::Invalid)?;
                if !embed.is_object() {
                    return Err(error("{embedjson} necesita un objeto JSON."));
                }
                if self.result.embeds.len() >= 10 {
                    return Err(error("Máximo 10 embeds."));
                }
                self.result.embeds.push(embed);
                String::new()
            }
            "exit" | "exitsilent" => return Err(Flow::Exit(arg.into(), name == "exitsilent")),
            "markupescape" => {
                let mut out = String::new();
                for c in arg.chars() {
                    if "\\`*_~|>".contains(c) {
                        out.push('\\')
                    }
                    out.push(c)
                }
                out
            }
            "markupquote" => arg
                .split('\n')
                .map(|s| format!("> {s}"))
                .collect::<Vec<_>>()
                .join("\n"),
            "markuplistdotted" | "markuplistnumbered" => p
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    if name == "markuplistdotted" {
                        format!("- {v}")
                    } else {
                        format!("{}. {v}", i + 1)
                    }
                })
                .collect::<Vec<_>>()
                .join("\n"),
            "markuptime" => {
                let mut ts = if p[0].is_empty() {
                    BigInt::from_f64(self.clock()).ok_or(Flow::Invalid)?
                } else {
                    bigint(&p[0])?
                };
                if ts.abs() > 100_000_000_000i64.into() {
                    ts = ts.div_floor(&1000.into())
                }
                let style = p.get(1).map_or("f", String::as_str);
                if !matches!(style, "t" | "T" | "d" | "D" | "f" | "F" | "R") {
                    return Err(error(
                        "Formato de tiempo inválido; usa t, T, d, D, f, F o R.",
                    ));
                }
                format!("<t:{ts}:{style}>")
            }
            "attachtext" => {
                let index = self.result.files.len() + 1;
                let filename = if index == 1 {
                    "content.txt".into()
                } else {
                    format!("content.{index}.txt")
                };
                self.add_file(arg.as_bytes().to_vec(), &filename, false, None)?;
                String::new()
            }
            "getfilename" | "setfilename" => {
                let index = int(&p[0])?.saturating_sub(1);
                let f = self
                    .result
                    .files
                    .get_mut(index as usize)
                    .ok_or_else(|| error("No existe ese número de archivo."))?;
                if name == "getfilename" {
                    return Ok(f.filename.clone());
                }
                let (base, ext) = f.filename.rsplit_once('.').unwrap_or((&f.filename, ""));
                let new_base = p.get(1).ok_or(Flow::Invalid)?.as_str();
                let base = if new_base.is_empty() { base } else { new_base };
                let ext = p.get(2).map_or(ext, String::as_str);
                f.filename = if ext.is_empty() {
                    safe_filename(base)
                } else {
                    safe_filename(&format!("{base}.{ext}"))
                };
                String::new()
            }
            "indexof" => {
                let text = p[1..].join("|");
                text.find(&p[0]).map_or_else(
                    || "-1".into(),
                    |i| text[..i].encode_utf16().count().to_string(),
                )
            }
            "oneof" => py::oneof(&p[0], &p[1..]).into(),
            "traversejson" => py::loads(&p[1..].join("|"))
                .and_then(|(v, numbers)| {
                    traverse_json(&p[0], &v).map(|value| numbers.scalar(value))
                })
                .unwrap_or_default(),
            "type" => string_type(p, raw),
            "markupurl" => {
                let title = p
                    .get(2)
                    .filter(|s| !s.is_empty())
                    .map(|s| format!(" \"{}\"", s.replace('"', "\\\"")))
                    .unwrap_or_default();
                format!("[{}]({}{title})", p[0], p.get(1).ok_or(Flow::Invalid)?)
            }
            "settings" => {
                if p.len() == 2 {
                    let settings = self
                        .variables
                        .entry("__settings")
                        .or_insert_with(|| json!({}));
                    settings
                        .as_object_mut()
                        .ok_or(Flow::Invalid)?
                        .insert(p[0].to_uppercase(), p[1].clone().into());
                }
                String::new()
            }
            "nsfw" => {
                if !py::truth(&self.context["nsfw"]) {
                    return Err(error(
                        "Este tag solo se puede mostrar en un canal marcado como NSFW.",
                    ));
                }
                String::new()
            }
            _ => return Err(error(format!("Función sin implementar: {name}."))),
        })
    }
}
