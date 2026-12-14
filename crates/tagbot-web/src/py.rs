//! Semántica de cadenas de Python para tagbot/web/store.py.
pub fn whitespace(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}

/// s[:n] sin copiar ni recorrer el resto de una URL larga.
pub fn prefix(s: &str, n: usize) -> &str {
    if s.len() > n
        && let Some((end, _)) = s.char_indices().nth(n)
    {
        &s[..end]
    } else {
        s
    }
}

// La versión de unicase es posterior a Unicode 15.1 (Python 3.13). Los 76 caracteres
// que ahora se pliegan en estos intervalos todavía no tenían equivalencia en Python.
fn newer_case(c: char) -> bool {
    matches!(c as u32, 0x1c89 | 0xa7cb..=0xa7ce | 0xa7d2 | 0xa7d4 | 0xa7da..=0xa7dd |
        0xa7e2 | 0xab6c..=0xab6d | 0x10d50..=0x10d65 | 0x16ea0..=0x16eb8 | 0x1df40..=0x1df95)
}

pub fn casefold(s: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    use unicase::UniCase;
    if s.is_ascii() && !s.bytes().any(|b| b.is_ascii_uppercase()) {
        return Cow::Borrowed(s);
    }
    if !s.contains(newer_case) {
        return Cow::Owned(UniCase::new(s).to_folded_case());
    }
    let mut result = String::with_capacity(s.len());
    let mut tail = s;
    while let Some((offset, c)) = tail.char_indices().find(|&(_, c)| newer_case(c)) {
        result.push_str(&UniCase::new(&tail[..offset]).to_folded_case());
        result.push(c);
        tail = &tail[offset + c.len_utf8()..];
    }
    result.push_str(&UniCase::new(tail).to_folded_case());
    Cow::Owned(result)
}

use serde::Serialize;
use std::io::{self, Write};

/// json.dumps(ensure_ascii=False) conserva espacios, orden y exponentes en web_unfurl.
struct JsonFormat;
impl serde_json::ser::Formatter for JsonFormat {
    fn begin_array_value<W: Write + ?Sized>(&mut self, w: &mut W, first: bool) -> io::Result<()> {
        if first { Ok(()) } else { w.write_all(b", ") }
    }
    fn begin_object_key<W: Write + ?Sized>(&mut self, w: &mut W, first: bool) -> io::Result<()> {
        self.begin_array_value(w, first)
    }
    fn begin_object_value<W: Write + ?Sized>(&mut self, w: &mut W) -> io::Result<()> {
        w.write_all(b": ")
    }
    fn write_f64<W: Write + ?Sized>(&mut self, w: &mut W, v: f64) -> io::Result<()> {
        w.write_all(tagbot_py::float_repr(v).as_bytes())
    }
}

pub fn dumps(value: &serde_json::Value) -> serde_json::Result<String> {
    let mut bytes = Vec::new();
    value.serialize(&mut serde_json::Serializer::with_formatter(
        &mut bytes, JsonFormat,
    ))?;
    String::from_utf8(bytes).map_err(serde::ser::Error::custom)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn casefold_unicode_15() {
        assert_eq!(
            casefold("¿Straße? \u{1c89} ẞ\u{1df95}"),
            "¿strasse? \u{1c89} ss\u{1df95}"
        );
    }
}
