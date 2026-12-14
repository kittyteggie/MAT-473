//! services.py — detalles de str, int y urllib.parse de CPython.
use num_bigint::BigUint;
use num_traits::ToPrimitive;
use std::borrow::Cow;

pub fn whitespace(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\x1c'..='\x1f')
}

pub fn clean_url(s: &str) -> Cow<'_, str> {
    let s = s.trim_start_matches(|c| c <= ' ');
    if s.contains(['\t', '\r', '\n']) {
        Cow::Owned(s.replace(['\t', '\r', '\n'], ""))
    } else {
        Cow::Borrowed(s)
    }
}

/// urlsplit conserva la ruta literal, incluidos los segmentos «..» y las barras.
pub fn authority(s: &str) -> Option<&str> {
    if let Some(rest) = s.strip_prefix("//") {
        return Some(rest);
    }
    let (scheme, rest) = s.split_once("://")?;
    (scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"+-.".contains(&c)))
    .then_some(rest)
}

pub fn quote_plus(out: &mut String, s: &str) {
    const HEX: &[u8] = b"0123456789ABCDEF";
    for b in s.bytes() {
        match b {
            b' ' => out.push('+'),
            b'-' | b'_' | b'.' | b'~' | b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' => {
                out.push(b as char)
            }
            _ => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 15) as usize] as char);
            }
        }
    }
}

pub fn hex_float(s: &str) -> Option<f64> {
    let s = s.trim();
    let (sign, digits) = if let Some(rest) = s.strip_prefix('-') {
        (-1.0, rest)
    } else {
        (1.0, s.strip_prefix('+').unwrap_or(s))
    };
    let digits = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
        .map(|d| d.strip_prefix('_').unwrap_or(d))
        .unwrap_or(digits);
    if digits.len() <= 16 && digits.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Some(sign * u64::from_str_radix(digits, 16).ok()? as f64);
    }
    if digits.starts_with('_') || digits.ends_with('_') || digits.contains("__") {
        return None;
    }
    // Hasta 256 dígitos significativos caben en un float finito.
    let mut hex = Vec::new();
    for c in digits.chars().filter(|c| *c != '_') {
        let digit = c.to_digit(16).or_else(|| {
            crate::tables::ZEROS
                .iter()
                .find_map(|zero| (c as u32).checked_sub(*zero).filter(|d| *d < 10))
        })?;
        if digit != 0 || !hex.is_empty() {
            if hex.len() == 256 {
                return None;
            }
            hex.push(digit as u8);
        }
    }
    let n = BigUint::from_radix_be(&hex, 16)?.to_f64()?;
    n.is_finite().then_some(sign * n)
}

// aiohttp usa json.dumps con ensure_ascii=True y un espacio después de cada separador.
struct JsonFormatter;

impl serde_json::ser::Formatter for JsonFormatter {
    fn begin_array_value<W: std::io::Write + ?Sized>(
        &mut self,
        w: &mut W,
        first: bool,
    ) -> std::io::Result<()> {
        if !first {
            w.write_all(b", ")?;
        }
        Ok(())
    }

    fn begin_object_key<W: std::io::Write + ?Sized>(
        &mut self,
        w: &mut W,
        first: bool,
    ) -> std::io::Result<()> {
        self.begin_array_value(w, first)
    }

    fn begin_object_value<W: std::io::Write + ?Sized>(&mut self, w: &mut W) -> std::io::Result<()> {
        w.write_all(b": ")
    }

    fn write_string_fragment<W: std::io::Write + ?Sized>(
        &mut self,
        w: &mut W,
        s: &str,
    ) -> std::io::Result<()> {
        let mut start = 0;
        for (i, c) in s.char_indices().filter(|(_, c)| *c >= '\u{7f}') {
            w.write_all(&s.as_bytes()[start..i])?;
            for unit in c.encode_utf16(&mut [0; 2]) {
                write!(w, "\\u{unit:04x}")?;
            }
            start = i + c.len_utf8();
        }
        w.write_all(&s.as_bytes()[start..])
    }

    fn write_f64<W: std::io::Write + ?Sized>(&mut self, w: &mut W, n: f64) -> std::io::Result<()> {
        w.write_all(tagbot_py::float_repr(n).as_bytes())
    }
}

pub fn dumps(value: &serde_json::Value) -> serde_json::Result<bytes::Bytes> {
    use serde::Serialize;
    let mut buf = Vec::new();
    value.serialize(&mut serde_json::Serializer::with_formatter(
        &mut buf,
        JsonFormatter,
    ))?;
    Ok(buf.into())
}
