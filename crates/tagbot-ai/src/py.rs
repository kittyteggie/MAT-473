//! Semántica de Python compartida por tagbot/chat/*.py.
use serde_json::Value;
use tagbot_py::float_repr;
pub fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
pub fn as_list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
pub fn or<'a>(value: &'a str, fallback: &'a str) -> &'a str {
    if value.is_empty() { fallback } else { value }
}
pub fn truth(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}
pub fn uint(v: &Value) -> u64 {
    v.as_u64()
        .or_else(|| s(v).trim().parse().ok())
        .unwrap_or_default()
}
pub fn integer(v: &Value) -> Option<i64> {
    match v {
        Value::Bool(b) => Some(*b as i64),
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|n| n as i64)),
        Value::String(t) if valid_separators(t) => t.trim().replace('_', "").parse().ok(),
        _ => None,
    }
}
pub fn valid_separators(t: &str) -> bool {
    t.match_indices('_').all(|(i, _)| {
        i > 0
            && t.as_bytes()[i - 1].is_ascii_digit()
            && t.as_bytes().get(i + 1).is_some_and(u8::is_ascii_digit)
    })
}
pub fn first(t: &str, n: usize) -> &str {
    &t[..offset(t, n)]
}
pub fn offset(t: &str, n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    if n >= t.len() {
        return t.len();
    }
    // Contar caracteres por bloques aprovecha la ruta vectorizada de str.
    // Al menos un byte por carácter, sin pasar nunca de la frontera buscada.
    let (mut pos, mut left) = (0, n);
    while left >= 32 && pos < t.len() {
        let end = t.floor_char_boundary((pos + left).min(t.len()));
        left -= t[pos..end].chars().count();
        pos = end;
    }
    if left == 0 {
        return pos;
    }
    t[pos..]
        .char_indices()
        .nth(left)
        .map_or(t.len(), |(i, _)| pos + i)
}
pub fn space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}
pub fn join_words(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    for word in t.split(space).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ')
        }
        out.push_str(word)
    }
    out
}
pub fn str_value(v: &Value) -> String {
    v.as_str()
        .map(str::to_string)
        .unwrap_or_else(|| render(v, false))
}
pub fn dumps(v: &Value) -> String {
    render(v, true)
}
fn render(v: &Value, json: bool) -> String {
    match v {
        Value::Null if !json => "None".into(),
        Value::Bool(b) if !json => if *b { "True" } else { "False" }.into(),
        Value::Number(n) if n.is_f64() => float_repr(n.as_f64().unwrap_or_default()),
        Value::String(t) if !json => {
            let quote = if t.contains('\'') && !t.contains('"') {
                '"'
            } else {
                '\''
            };
            let mut out = String::new();
            out.push(quote);
            for c in t.chars() {
                match c {
                    '\n' => out.push_str("\\n"),
                    '\t' => out.push_str("\\t"),
                    '\r' => out.push_str("\\r"),
                    c if c == quote || c == '\\' => {
                        out.push('\\');
                        out.push(c)
                    }
                    c => out.push(c),
                }
            }
            out.push(quote);
            out
        }
        Value::Array(a) => format!(
            "[{}]",
            a.iter()
                .map(|v| render(v, json))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Object(o) => format!(
            "{{{}}}",
            o.iter()
                .map(|(k, v)| format!(
                    "{}: {}",
                    render(&Value::String(k.clone()), json),
                    render(v, json)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => v.to_string(),
    }
}
// El exponente de g se elige después de redondear las cifras significativas.
pub fn general(value: f64, digits: usize) -> String {
    if !value.is_finite() {
        return float_repr(value);
    }
    let sci = format!("{:.*e}", digits - 1, value);
    let Some((mantissa, power)) = sci.split_once('e') else {
        return sci;
    };
    let exp = power.parse::<i32>().unwrap_or_default();
    if exp < -4 || exp >= digits as i32 {
        return format!(
            "{}e{exp:+03}",
            mantissa.trim_end_matches('0').trim_end_matches('.')
        );
    }
    let precision = (digits as i32 - exp - 1) as usize;
    let mut out = format!("{value:.precision$}");
    if precision > 0 {
        out.truncate(out.trim_end_matches('0').trim_end_matches('.').len())
    }
    out
}
pub fn scientific(value: f64) -> String {
    let sci = format!("{value:.6e}");
    if let Some((mantissa, power)) = sci.split_once('e')
        && let Ok(exp) = power.parse::<i32>()
    {
        return format!("{mantissa}e{exp:+03}");
    }
    sci
}
