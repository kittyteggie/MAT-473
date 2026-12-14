//! tagbot/storage.py y tagbot/importer.py: cadenas y serialización JSON de Python.
#[path = "casefold.rs"]
mod casefold;

use serde_json::Value;
use std::borrow::Cow;

pub fn strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

pub fn casefold(s: &str) -> Cow<'_, str> {
    // La consulta más frecuente ya viene en minúsculas ASCII.
    if s.is_ascii() {
        return if s.bytes().any(|b| b.is_ascii_uppercase()) {
            Cow::Owned(s.to_ascii_lowercase())
        } else {
            Cow::Borrowed(s)
        };
    }
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase());
        } else if let Ok(i) = casefold::FOLD.binary_search_by_key(&c, |p| p.0) {
            out.push_str(casefold::FOLD[i].1);
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

// Igual que json.dumps(ensure_ascii=False): conserva el orden, espacios y exponentes.
pub fn dumps(value: &Value, pretty: bool) -> Result<String, serde_json::Error> {
    fn separator(buf: &mut Vec<u8>, depth: usize, pretty: bool, first: bool) {
        if !first {
            buf.push(b',');
        }
        if pretty {
            buf.push(b'\n');
            buf.resize(buf.len() + 2 * depth, b' ');
        } else if !first {
            buf.push(b' ');
        }
    }
    fn write_json(
        v: &Value,
        buf: &mut Vec<u8>,
        pretty: bool,
        depth: usize,
    ) -> Result<(), serde_json::Error> {
        match v {
            Value::Array(a) => {
                buf.push(b'[');
                for (i, val) in a.iter().enumerate() {
                    separator(buf, depth + 1, pretty, i == 0);
                    write_json(val, buf, pretty, depth + 1)?;
                }
                if pretty && !a.is_empty() {
                    separator(buf, depth, true, true);
                }
                buf.push(b']');
            }
            Value::Object(o) => {
                buf.push(b'{');
                for (i, (k, val)) in o.iter().enumerate() {
                    separator(buf, depth + 1, pretty, i == 0);
                    serde_json::to_writer(&mut *buf, k)?;
                    buf.extend_from_slice(b": ");
                    write_json(val, buf, pretty, depth + 1)?;
                }
                if pretty && !o.is_empty() {
                    separator(buf, depth, true, true);
                }
                buf.push(b'}');
            }
            Value::Number(n) if n.is_f64() => {
                if let Some(f) = n.as_f64() {
                    buf.extend_from_slice(tagbot_py::float_repr(f).as_bytes());
                }
            }
            _ => serde_json::to_writer(buf, v)?,
        }
        Ok(())
    }
    let mut buf = Vec::new();
    write_json(value, &mut buf, pretty, 0)?;
    String::from_utf8(buf).map_err(serde::ser::Error::custom)
}
