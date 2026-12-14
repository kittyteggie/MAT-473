//! Semántica de Python usada por engine.py y functions.py.
use crate::names;
use num_bigint::BigInt;
use num_traits::{FromPrimitive, Signed, ToPrimitive};
use serde_json::Value;
use std::{borrow::Cow, collections::HashMap, fmt::Write};
use tagbot_core::{Result, TagError};

pub fn whitespace(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}
pub fn strip(s: &str) -> &str {
    s.trim_matches(whitespace)
}

pub fn fold(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    let mut out = String::new();
    for c in s.chars() {
        if let Some(v) = names::casefold_special(c) {
            out.push_str(v)
        } else {
            out.extend(c.to_lowercase())
        }
    }
    out
}

pub fn argument_list(value: &str) -> Result<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut started = false;
    let mut chars = value.chars();
    let error = || TagError::new("Hay comillas sin cerrar en los argumentos.");
    while let Some(c) = chars.next() {
        if quote == Some(c) {
            quote = None;
            continue;
        }
        if quote.is_none() && matches!(c, ' ' | '\t' | '\n' | '\r') {
            if started {
                words.push(std::mem::take(&mut word));
                started = false
            }
            continue;
        }
        started = true;
        match c {
            '\'' | '"' if quote.is_none() => quote = Some(c),
            '\\' if quote != Some('\'') => {
                let next = chars.next().ok_or_else(error)?;
                if quote.is_some() && !matches!(next, '"' | '\\') {
                    word.push('\\')
                }
                word.push(next);
            }
            _ => word.push(c),
        }
    }
    if quote.is_some() {
        return Err(error());
    }
    if started {
        words.push(word)
    }
    Ok(words)
}

pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"_.-~()*!'".contains(&b) {
            out.push(b as char)
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn decimal(c: char) -> Option<char> {
    let code = c as u32;
    let i = names::DECIMAL_ZEROS.partition_point(|&v| v <= code);
    char::from_digit(code - *names::DECIMAL_ZEROS.get(i.checked_sub(1)?)?, 10)
}

fn normalized(s: &str) -> Option<Cow<'_, str>> {
    let s = strip(s);
    if s.is_ascii() && !s.contains('_') {
        return Some(Cow::Borrowed(s));
    }
    let mut out = String::new();
    let mut prev = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if !prev || chars.peek().copied().and_then(decimal).is_none() {
                return None;
            }
            prev = false;
        } else {
            let c = if c.is_ascii() { c } else { decimal(c)? };
            prev = c.is_ascii_digit();
            out.push(c)
        }
    }
    Some(out.into())
}
pub fn integer(s: &str) -> Option<BigInt> {
    let v = normalized(s)?;
    if v.trim_start_matches(['+', '-']).len() > 4300 {
        return None;
    }
    v.parse().ok()
}
pub fn int(s: &str) -> Option<i64> {
    let trimmed = strip(s);
    trimmed.parse().ok().or_else(|| {
        integer(trimmed).map(|x| {
            x.to_i64()
                .unwrap_or(if x.is_negative() { i64::MIN } else { i64::MAX })
        })
    })
}
pub fn float(s: &str) -> Option<f64> {
    normalized(s)?.parse().ok()
}
// En las potencias de dos la distancia al flotante anterior es menor.
// El redondeo al par de tagbot-py a veces sale del intervalo que vuelve a x
// (p. ej. 2^-24). Solo entonces usamos los dígitos cortos sin redondearlos.
fn float_repr(x: f64) -> String {
    let rendered = tagbot_py::float_repr(x);
    if x.is_normal()
        && x.to_bits() & ((1 << 52) - 1) == 0
        && !(1e-4..1e16).contains(&x.abs())
        && rendered.parse::<f64>() != Ok(x)
        && let Some((mantissa, exponent)) = format!("{x:e}").split_once('e')
        && let Ok(exp) = exponent.parse::<i32>()
    {
        return format!("{mantissa}e{exp:+03}");
    }
    rendered
}

pub fn number(x: f64) -> String {
    if x.fract() == 0.0
        && let Some(i) = BigInt::from_f64(x)
    {
        return i.to_string();
    }
    float_repr(x)
}
pub fn json_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}
pub fn json(value: &Value, space: bool) -> String {
    json_with_numbers(value, space, &[])
}
fn json_with_numbers(value: &Value, space: bool, numbers: &[String]) -> String {
    fn append(v: &Value, buf: &mut String, space: bool, numbers: &[String]) {
        let sep = if space { ", " } else { "," };
        match v {
            Value::Object(map) => {
                buf.push('{');
                for (i, (k, v)) in map.iter().enumerate() {
                    if i != 0 {
                        buf.push_str(sep)
                    }
                    buf.push_str(&json_string(k));
                    buf.push_str(if space { ": " } else { ":" });
                    append(v, buf, space, numbers)
                }
                buf.push('}');
            }
            Value::Array(items) => {
                buf.push('[');
                for (i, v) in items.iter().enumerate() {
                    if i != 0 {
                        buf.push_str(sep)
                    }
                    append(v, buf, space, numbers)
                }
                buf.push(']');
            }
            Value::Number(n) if !numbers.is_empty() => {
                if let Some(v) = n.as_u64().and_then(|i| numbers.get(i as usize)) {
                    buf.push_str(v)
                }
            }
            Value::Number(n) if n.is_f64() => {
                buf.push_str(&float_repr(n.as_f64().unwrap_or_default()))
            }
            _ => buf.push_str(&v.to_string()),
        }
    }
    let mut out = String::new();
    append(value, &mut out, space, numbers);
    out
}
pub fn scalar(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        s.to_owned()
    } else {
        json(v, false)
    }
}
pub fn field(obj: &Value, key: &str, default: &str) -> String {
    match obj.get(key) {
        None => default.to_owned(),
        Some(Value::Null) => "None".into(),
        Some(Value::Bool(b)) => if *b { "True" } else { "False" }.into(),
        Some(v) => scalar(v),
    }
}
pub fn truth(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
        Value::String(s) => !s.is_empty(),
    }
}

/// SequenceMatcher de difflib. La palabra buscada es la segunda secuencia (autojunk).
pub fn oneof<'a>(word: &str, choices: &'a [String]) -> &'a str {
    let lower = word.to_lowercase();
    if let Some(v) = choices.iter().find(|s| s.to_lowercase().contains(&lower)) {
        return v;
    }
    let b: Vec<_> = word.chars().collect();
    let mut index: HashMap<char, Vec<usize>> = HashMap::new();
    for (i, &c) in b.iter().enumerate() {
        index.entry(c).or_default().push(i)
    }
    if b.len() >= 200 {
        index.retain(|_, v| v.len() <= b.len() / 100 + 1);
    }
    let mut best = (0.4, "");
    for choice in choices {
        let a: Vec<_> = choice.chars().collect();
        let len = a.len() + b.len();
        if len == 0 || 2.0 * a.len().min(b.len()) as f64 / (len as f64) < best.0 {
            continue;
        }
        let mut stack = vec![(0, a.len(), 0, b.len())];
        let mut matched = 0;
        // La fila inversa evita crear un diccionario por cada carácter.
        let mut row = vec![(0, 0); b.len() + 1];
        while let Some((al, ah, bl, bh)) = stack.pop() {
            let (mut x, mut y, mut size) = (al, bl, 0);
            row[bl..=bh].fill((0, 0));
            for (i, c) in a.iter().enumerate().take(ah).skip(al) {
                if let Some(js) = index.get(c) {
                    let start = js.partition_point(|&v| v < bl);
                    let end = js.partition_point(|&v| v < bh);
                    for &j in js[start..end].iter().rev() {
                        let k = if row[j].0 == i { row[j].1 + 1 } else { 1 };
                        row[j + 1] = (i + 1, k);
                        if k > size || (k == size && i + 1 == x + k && j + 1 < y + k) {
                            (x, y, size) = (i + 1 - k, j + 1 - k, k)
                        }
                    }
                }
            }
            while x > al && y > bl && a[x - 1] == b[y - 1] {
                x -= 1;
                y -= 1;
                size += 1
            }
            while x + size < ah && y + size < bh && a[x + size] == b[y + size] {
                size += 1
            }
            if size == 0 {
                continue;
            }
            matched += size;
            if x > al && y > bl {
                stack.push((al, x, bl, y))
            }
            if x + size < ah && y + size < bh {
                stack.push((x + size, ah, y + size, bh))
            }
        }
        let candidate = (2.0 * matched as f64 / len as f64, choice.as_str());
        if candidate > best {
            best = candidate
        }
    }
    best.1
}

/// Python permite enteros de miles de cifras y NaN/Infinity en json.loads.
/// Solo para estos documentos se conservan los lexemas fuera de serde_json.
/// Cada número se sustituye por su índice, sin reservar claves ni cadenas del usuario.
#[derive(Default)]
pub struct Numbers(Vec<String>);
impl Numbers {
    pub fn scalar(&self, value: &Value) -> String {
        if let Some(s) = value.as_str() {
            return s.into();
        }
        let text = json_with_numbers(value, false, &self.0);
        if value.is_number() {
            match text.as_str() {
                "NaN" => return "nan".into(),
                "Infinity" => return "inf".into(),
                "-Infinity" => return "-inf".into(),
                _ => (),
            }
        }
        text
    }
}

pub fn loads(input: &str) -> Option<(Value, Numbers)> {
    use regex::Regex;
    use std::sync::LazyLock;
    static SPECIAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"NaN|Infinity|-0|[0-9]{19}|[eE]\+?[0-9]{3}").expect("número JSON especial")
    });
    if !SPECIAL.is_match(input) {
        return Some((serde_json::from_str(input).ok()?, Numbers::default()));
    }
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#""(?:[^"\\]|\\.)*"|NaN|-?Infinity|-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?"#
    ).expect("números fuera de cadenas JSON")
    });
    let mut numbers = Vec::new();
    let mut json = String::with_capacity(input.len());
    let mut last = 0;
    for m in TOKEN.find_iter(input) {
        let raw = m.as_str();
        if raw.starts_with('"') {
            continue;
        }
        let text = if raw.contains(['.', 'e', 'E']) {
            match raw.parse::<f64>().ok()? {
                f64::INFINITY => "Infinity".into(),
                f64::NEG_INFINITY => "-Infinity".into(),
                f => float_repr(f),
            }
        } else if raw == "-0" {
            "0".into()
        } else if raw.trim_start_matches('-').len() > 4300 {
            return None;
        } else {
            raw.into()
        };
        json.push_str(&input[last..m.start()]);
        let _ = write!(json, " {} ", numbers.len());
        numbers.push(text);
        last = m.end()
    }
    json.push_str(&input[last..]);
    Some((serde_json::from_str(&json).ok()?, Numbers(numbers)))
}
