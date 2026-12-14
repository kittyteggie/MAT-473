//! Separación y análisis de scripts de engine.py.
use crate::{names, py};
use memchr::{memchr2, memchr3};
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::{BTreeSet, HashMap, HashSet},
    rc::Rc,
    sync::LazyLock,
};

pub static UPSTREAM_FUNCTIONS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    let mut names: HashSet<&str> = serde_json::from_str(include_str!("../upstream_functions.json"))
        .expect("catálogo incorporado");
    names.extend([
        "python",
        "py",
        "javascript",
        "js",
        "bash",
        "sh",
        "lua",
        "ruby",
        "php",
    ]);
    names
});

pub fn unsupported_functions(content: &str) -> Vec<String> {
    static PATTERN: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"\{[\s\x1c-\x1f]*([a-zA-Z][\pL\pN_.]*)[\s\x1c-\x1f]*[:}]")
            .expect("patrón estático")
    });
    let mut out = BTreeSet::new();
    for m in PATTERN.captures_iter(content) {
        let start = m.get(0).map_or(0, |v| v.start());
        if content[..start].ends_with('\\') {
            continue;
        }
        let name = m[1].to_lowercase();
        if UPSTREAM_FUNCTIONS.contains(name.as_str())
            && names::SUPPORTED_FUNCTIONS
                .binary_search(&name.as_str())
                .is_err()
        {
            out.insert(name);
        }
    }
    out.into_iter().collect()
}
pub(crate) fn lower(s: &str) -> Cow<'_, str> {
    if s.bytes().all(|b| b.is_ascii() && !b.is_ascii_uppercase()) {
        Cow::Borrowed(s)
    } else {
        Cow::Owned(s.to_lowercase())
    }
}

/// Aproximación conservadora. Un argumento de usuario podría no estar en la caché.
/// También se manda eval al trabajador: puede construir cualquier función.
pub fn needs_services(script: &str) -> bool {
    if script.starts_with("{attach:") {
        return true;
    }
    if !script.contains('{') {
        return false;
    }
    Tokens::new(script).any(|token| {
        let Token::Call {
            start,
            end,
            split,
            name,
        } = token
        else {
            return false;
        };
        let inner = &script[start..end];
        let Some(name) = name else {
            return needs_services(inner);
        };
        if matches!(
            name,
            "ignore" | "note" | "variables" | "ismaintag" | "isfromai" | "isfromcomponent"
        ) || name.starts_with("randchannel")
            || name.starts_with("randomuser")
            || name.starts_with("randomonline")
        {
            return false;
        }
        if matches!(name, "tag" | "eval" | "evalsilent")
            || names::service(name)
            || names::storage(name)
        {
            return true;
        }
        let raw = inner.get(split + 1..).unwrap_or("");
        !raw.is_empty()
            && (name.starts_with("json.")
                || names::user_key(name).is_some()
                || matches!(
                    name,
                    "channel" | "channelid" | "channelmention" | "messagecontent" | "userstatus"
                )
                || needs_services(raw))
    })
}

pub fn split_script(value: &str, amount: usize) -> Vec<Cow<'_, str>> {
    if !value.contains('|') {
        return vec![Cow::Borrowed(value)];
    }
    let bytes = value.as_bytes();
    let mut parts = Vec::new();
    let (mut depth, mut start, mut i) = (0usize, 0, 0);
    let mut buffer = None::<String>;
    let finish = |buffer: &mut Option<String>, start, end| match buffer.take() {
        Some(mut v) => {
            v.push_str(&value[start..end]);
            Cow::Owned(v)
        }
        None => Cow::Borrowed(&value[start..end]),
    };
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if bytes.get(i + 1).is_some_and(|v| b"{}|\\".contains(v)) => {
                if bytes[i + 1] == b'|' && depth == 0 {
                    buffer.get_or_insert_default().push_str(&value[start..i]);
                    start = i + 1;
                }
                i += 1;
            }
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            b'|' if depth == 0 && (amount == 0 || parts.len() + 1 < amount) => {
                parts.push(finish(&mut buffer, start, i));
                start = i + 1;
            }
            _ => (),
        }
        i += 1;
    }
    parts.push(finish(&mut buffer, start, value.len()));
    parts
}

#[derive(Clone, Copy)]
pub(crate) enum Token {
    Text(usize, usize),
    Call {
        start: usize,
        end: usize,
        split: usize,
        name: Option<&'static str>,
    },
    TooDeep,
}
pub(crate) struct Tokens<'s> {
    source: &'s str,
    pos: usize,
}
impl<'s> Tokens<'s> {
    pub fn new(s: &'s str) -> Self {
        Self { source: s, pos: 0 }
    }
}

impl Iterator for Tokens<'_> {
    type Item = Token;
    fn next(&mut self) -> Option<Token> {
        let start = self.pos;
        let bytes = self.source.as_bytes();
        let c = *bytes.get(start)?;
        self.pos += 1;
        if c == b'\\' && bytes.get(self.pos).is_some_and(|b| b"{}|\\".contains(b)) {
            self.pos += 1;
            return Some(Token::Text(start + 1, self.pos));
        }
        if c != b'{' {
            self.pos = memchr::memchr2(b'{', b'\\', &bytes[self.pos..])
                .map_or(bytes.len(), |i| self.pos + i);
            return Some(Token::Text(start, self.pos));
        }
        let mut depth = 1;
        while let Some(offset) = memchr3(b'{', b'}', b'\\', &bytes[self.pos..]) {
            self.pos += offset + 1;
            match bytes[self.pos - 1] {
                b'\\' if self.pos < bytes.len() => self.pos += 1,
                b'{' => {
                    depth += 1;
                    if depth > 32 {
                        self.pos = bytes.len();
                        return Some(Token::TooDeep);
                    }
                }
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        let inner = &self.source[start + 1..self.pos - 1];
                        let trimmed = inner.trim_start_matches(py::whitespace);
                        let start = self.pos - 1 - trimmed.len();
                        let inner = trimmed.trim_end_matches(py::whitespace);
                        let split = inner.find(':').unwrap_or(inner.len());
                        let name = names::canonical(&lower(&inner[..split]));
                        return Some(Token::Call {
                            start,
                            end: start + inner.len(),
                            split,
                            name,
                        });
                    }
                }
                _ => (),
            }
        }
        self.pos = bytes.len();
        Some(Token::Text(start, self.pos))
    }
}

// Por hilo y acotada: sin cerrojo compartido. El mapa compara el texto incluso si el hash colisiona.
thread_local! {static CACHE: RefCell<HashMap<String,Rc<[Token]>>>=RefCell::default();}
pub(crate) fn compiled(s: &str) -> Rc<[Token]> {
    CACHE.with_borrow_mut(|cache| {
        if let Some(hit) = cache.get(s) {
            return hit.clone();
        }
        let result: Rc<[Token]> = Tokens::new(s).collect();
        if cache.len() >= 128 {
            cache.clear()
        }
        cache.insert(s.to_owned(), result.clone());
        result
    })
}
pub(crate) fn plain(s: &str) -> bool {
    memchr2(b'{', b'\\', s.as_bytes()).is_none()
}
