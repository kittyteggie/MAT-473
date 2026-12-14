//! tagbot/agent.py y tagbot/agent_openai.py: semántica de cadenas y JSON de Python.
use crate::tables::{ALNUM, DECIMAL, MIME};
use serde_json::Value;
use std::{borrow::Cow, fmt::Write};

pub fn whitespace(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}
pub fn strip(s: &str) -> &str {
    s.trim_matches(whitespace)
}
// Tablas de Python 3.13: is_alphanumeric de Rust incluye algunas marcas combinantes.
fn range_start(c: char, ranges: &[(u32, u32)]) -> Option<u32> {
    let point = c as u32;
    let i = ranges.partition_point(|&(_, end)| end < point);
    let &(start, _) = ranges.get(i)?;
    (start <= point).then_some(start)
}
pub fn alnum(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_alphanumeric()
    } else {
        range_start(c, ALNUM).is_some()
    }
}

// httpx2 usa mimetypes.guess_type: se ignora la compresión y se conserva el tipo base.
pub fn mime(name: &str) -> &'static str {
    const DEFAULT: &str = "application/octet-stream";
    let Some((base, ext)) = name.rsplit_once('.') else {
        return DEFAULT;
    };
    let lower = ext.to_lowercase();
    let suffix = match lower.as_str() {
        "tgz" | "taz" | "tz" | "tbz2" | "txz" => "tar".into(),
        "svgz" => "svg".into(),
        _ if matches!(ext, "gz" | "Z" | "bz2" | "xz" | "br") => base
            .rsplit_once('.')
            .map(|(_, s)| s.to_lowercase())
            .unwrap_or_default(),
        _ => lower,
    };
    MIME.binary_search_by_key(&suffix.as_str(), |(k, _)| *k)
        .map_or(DEFAULT, |i| MIME[i].1)
}
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}
pub fn string(v: &Value) -> Cow<'_, str> {
    match v {
        Value::String(s) => Cow::Borrowed(s),
        Value::Null => Cow::Borrowed("None"),
        Value::Bool(b) => Cow::Borrowed(if *b { "True" } else { "False" }),
        Value::Number(n) if n.is_f64() => {
            Cow::Owned(tagbot_py::float_repr(n.as_f64().unwrap_or_default()))
        }
        _ => Cow::Owned(v.to_string()),
    }
}
pub fn text(v: &Value) -> Cow<'_, str> {
    if truthy(v) {
        string(v)
    } else {
        Cow::Borrowed("")
    }
}

pub fn integer(s: &str) -> Option<i128> {
    let s = strip(s);
    if s.is_ascii() && !s.contains('_') {
        return s.parse().ok();
    }
    let mut normalized = String::new();
    let mut digit = false;
    for (i, c) in s.chars().enumerate() {
        if i == 0 && matches!(c, '+' | '-') {
            normalized.push(c);
            continue;
        }
        if digit && c == '_' {
            digit = false;
            continue;
        }
        let start = range_start(c, DECIMAL)?;
        normalized.push((b'0' + ((c as u32 - start) % 10) as u8) as char);
        digit = true;
    }
    if digit { normalized.parse().ok() } else { None }
}

// json.dumps usa espacios, escapes ASCII (incluidos pares sustitutos) y repr(float).
// Las huellas existentes en SQLite dependen de cada byte.
pub fn dumps(v: &Value, sort: bool) -> String {
    fn quoted(out: &mut String, s: &str) {
        out.push('"');
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                '\u{8}' => out.push_str("\\b"),
                '\u{c}' => out.push_str("\\f"),
                ' '..='~' => out.push(c),
                _ => {
                    for unit in c.encode_utf16(&mut [0; 2]) {
                        let _ = write!(out, "\\u{unit:04x}");
                    }
                }
            }
        }
        out.push('"');
    }
    fn append(out: &mut String, v: &Value, sort: bool) {
        match v {
            Value::Object(map) => {
                out.push('{');
                let mut entries: Vec<_> = map.iter().collect();
                if sort {
                    entries.sort_unstable_by_key(|(k, _)| *k)
                }
                for (i, (key, val)) in entries.into_iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ")
                    }
                    quoted(out, key);
                    out.push_str(": ");
                    append(out, val, sort);
                }
                out.push('}');
            }
            Value::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ")
                    }
                    append(out, item, sort)
                }
                out.push(']');
            }
            Value::String(s) => quoted(out, s),
            Value::Number(n) if n.is_f64() => out.push_str(&string(v)),
            _ => {
                let _ = write!(out, "{v}");
            }
        }
    }
    let mut out = String::new();
    append(&mut out, v, sort);
    out
}
