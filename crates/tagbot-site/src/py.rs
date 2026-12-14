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

pub fn field(data: &serde_json::Value, key: &str) -> String {
    use serde_json::Value;
    match data.get(key) {
        None => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) => "None".into(),
        Some(Value::Bool(b)) => {
            if *b {
                "True".into()
            } else {
                "False".into()
            }
        }
        Some(v) => v.to_string(),
    }
}
