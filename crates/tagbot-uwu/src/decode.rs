//! uwu.py: morse, números, base64 y palabras hechas de signos.
use crate::{
    py::{self, Rewrite, after, before},
    speech::runs,
    tables::*,
};
use base64::{
    Engine, alphabet,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
};
use regex::Regex;
use std::{borrow::Cow, sync::LazyLock};

fn _readable(text: &str) -> bool {
    let (mut count, mut letters) = (0, 0);
    for c in text.chars() {
        if !py::printable(c) {
            return false;
        }
        count += 1;
        letters += usize::from(py::alpha(c) || py::space(c));
    }
    count >= 3 && letters as f64 >= count as f64 * 0.7
}

static MORSE_RUN: LazyLock<Regex> = LazyLock::new(|| {
    py::regex(r"(?:\A|[^\w.\-])([.\-·•‧∙—–−_]{1,7}(?:[ /|]+[.\-·•‧∙—–−_]{1,7}){2,})(?:[^\w.\-]|\z)")
});
static BINARY_RUN: LazyLock<Regex> =
    LazyLock::new(|| py::regex(r"(?:\A|[^\w])([01]{8}(?:\s*[01]{8})+)(?:[^\w]|\z)"));
static HEX_RUN: LazyLock<Regex> = LazyLock::new(|| {
    py::regex(
        r"(?:\A|[^\w])((?:0x)?[0-9a-fA-F]{2}(?:[ :,\-]?(?:0x)?[0-9a-fA-F]{2}){3,})(?:[^\w]|\z)",
    )
});
static DECIMAL_RUN: LazyLock<Regex> =
    LazyLock::new(|| py::regex(r"(?:\A|[^\w])(\d{2,3}(?:[ ,.\-]+\d{2,3}){3,})(?:[^\w]|\z)"));
static BASE64_RUN: LazyLock<Regex> = LazyLock::new(|| {
    py::regex(
        r"(?:\A|[^\w+/=])((?:[A-Za-z0-9+/]{12,}={0,2}|[A-Za-z0-9+/]{6,}={1,2}))(?:[^\w+/=]|\z)",
    )
});
static MORSE_SPLIT: LazyLock<Regex> = LazyLock::new(|| py::regex(" *[/|] *| {3,}"));

fn morse(found: &str) -> Option<String> {
    let normalized: String = found
        .chars()
        .map(|c| match c {
            '·' | '•' | '‧' | '∙' => '.',
            '—' | '–' | '−' | '_' => '-',
            _ => c,
        })
        .collect();
    let mut result = String::new();
    for word in MORSE_SPLIT.split(&normalized) {
        let mut first = true;
        for code in word.split_ascii_whitespace() {
            let (_, value) = MORSE.iter().find(|p| p.0 == code)?;
            if value.is_empty() {
                continue;
            }
            if first && !result.is_empty() {
                result.push(' ')
            }
            result.push_str(value);
            first = false;
        }
    }
    // «... - ...» y «- - -» suelen ser adornos.
    let mixed = normalized
        .split_ascii_whitespace()
        .any(|s| s.contains('.') && s.contains('-'));
    (result.chars().filter(|&c| py::alnum(c)).count() >= if mixed { 3 } else { 6 })
        .then_some(result)
}

fn numbers(bytes: Vec<u8>) -> Option<String> {
    let s = String::from_utf8(bytes).ok()?;
    _readable(&s).then_some(s)
}

fn binary(found: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(found.len() / 8);
    let mut n = 0u8;
    for (i, b) in found
        .bytes()
        .filter(|b| matches!(b, b'0' | b'1'))
        .enumerate()
    {
        n = (n << 1) | (b - b'0');
        if i % 8 == 7 {
            bytes.push(n)
        }
    }
    numbers(bytes)
}

fn hexadecimal(found: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(found.len() / 2);
    let clean = found.replace("0x", "");
    let mut digits = clean.chars().filter_map(|c| c.to_digit(16));
    while let (Some(hi), Some(lo)) = (digits.next(), digits.next()) {
        bytes.push((hi * 16 + lo) as u8)
    }
    numbers(bytes)
}

fn value(c: char) -> u16 {
    if c.is_ascii() {
        return c as u16 - b'0' as u16;
    }
    // Los decimales Unicode vienen en bloques consecutivos de diez.
    let mut n = c as u32;
    while char::from_u32(n - 1).is_some_and(py::decimal) {
        n -= 1
    }
    ((c as u32 - n) % 10) as u16
}

fn decimal(found: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(found.len() / 3);
    for (_, digits) in runs(found, py::decimal) {
        let n = digits.chars().fold(0, |n, c| n * 10 + value(c));
        bytes.push(u8::try_from(n).ok()?);
    }
    let s = numbers(bytes)?;
    // «85, 86, 87, 88» son notas, no «UVWX».
    (s.chars().any(|c| VOWELS.contains(c)) && s.chars().any(py::lower)).then_some(s)
}

fn base64(found: &str) -> Option<String> {
    // binascii tolera bits sobrantes pero no padding de más.
    const ENGINE: GeneralPurpose = GeneralPurpose::new(
        &alphabet::STANDARD,
        GeneralPurposeConfig::new()
            .with_decode_allow_trailing_bits(true)
            .with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    let raw = found.trim_end_matches('=');
    if found.len() - raw.len() > (4 - raw.len() % 4) % 4 {
        return None;
    }
    numbers(ENGINE.decode(raw).ok()?)
}

fn substitute<'a>(text: &'a str, re: &Regex, change: fn(&str) -> Option<String>) -> Cow<'a, str> {
    let mut out = Rewrite::new(text);
    let mut search = 0;
    // El delimitador consumido se vuelve a ofrecer a la siguiente búsqueda.
    while let Some(m) = re.captures_at(text, search).and_then(|cap| cap.get(1)) {
        if let Some(s) = change(m.as_str()) {
            out.edit(m.start(), m.end()).push_str(&s)
        }
        search = m.end() - before(text, m.end()).map_or(0, char::len_utf8);
    }
    out.finish()
}

/// Condiciones necesarias baratas, en una sola pasada. Una sustitución puede
/// descubrir otro disfraz: a partir de ella se prueban todos los pasos restantes.
#[derive(Default)]
pub(super) struct Hints {
    morse: bool,
    binary: bool,
    hexadecimal: bool,
    decimal: bool,
    base64: bool,
    pub leet: bool,
    pub separated: bool,
}

impl Hints {
    pub fn scan(text: &str) -> Self {
        let mut hints = Self::default();
        let (mut morse, mut binary, mut hex, mut decimal, mut base64) =
            (0usize, 0usize, 0usize, 0usize, 0usize);
        let (mut word, mut single) = (0usize, false);
        for c in text.chars().chain([' ']) {
            if py::alnum(c) {
                word += 1;
            } else if word != 0 {
                hints.separated |= single && word == 1;
                single = word == 1;
                word = 0;
            }
            if matches!(c, '.' | '-' | '·' | '•' | '‧' | '∙' | '—' | '–' | '−' | '_') {
                morse += 1
            } else if !matches!(c, ' ' | '/' | '|') {
                morse = 0
            }
            hints.morse |= morse >= 3;
            binary = if matches!(c, '0' | '1') {
                binary + 1
            } else {
                0
            };
            hints.binary |= binary >= 8;
            if c.is_ascii_hexdigit() {
                hex += 1
            } else if !matches!(c, 'x' | ' ' | ':' | ',' | '-') {
                hex = 0
            }
            hints.hexadecimal |= hex >= 8;
            decimal += usize::from(py::decimal(c));
            hints.base64 |= c == '=' && base64 >= 6;
            base64 = if c.is_ascii_alphanumeric() || matches!(c, '+' | '/') {
                base64 + 1
            } else {
                0
            };
            hints.base64 |= base64 >= 12;
            hints.leet |= py::leet_sign(c);
        }
        hints.decimal = decimal >= 8;
        hints
    }
}

pub(super) fn _decode<'a>(text: &'a str, hints: &Hints) -> Cow<'a, str> {
    let mut result = Cow::Borrowed(text);
    macro_rules! decode {
        ($pattern:ident, $change:ident) => {
            if (hints.$change || matches!(result, Cow::Owned(_)))
                && let Cow::Owned(next) = substitute(&result, &$pattern, $change)
            {
                result = Cow::Owned(next)
            }
        };
    }
    decode!(MORSE_RUN, morse);
    decode!(BINARY_RUN, binary);
    decode!(HEX_RUN, hexadecimal);
    decode!(DECIMAL_RUN, decimal);
    decode!(BASE64_RUN, base64);
    result
}

fn leet(c: char) -> Option<char> {
    LEET.iter()
        .find_map(|&(sign, letter)| sign.starts_with(c).then(|| letter.chars().next()).flatten())
}

pub(super) fn leet_word(text: &str) -> Cow<'_, str> {
    let mut out = Rewrite::new(text);
    let currency = |c| "$€£¥¢".contains(c);
    for (i, c) in text.char_indices() {
        if !("013457@|".contains(c) || currency(c)) || !before(text, i).is_some_and(py::letter) {
            continue;
        }
        let mut end = i;
        let mut buf = [' '; 4];
        let mut size = 0;
        for c in text[i..].chars().take(4) {
            let Some(mapped) = leet(c) else { break };
            buf[size] = mapped;
            size += 1;
            end += c.len_utf8();
        }
        if after(text, end).is_some_and(py::letter) {
            out.edit(i, end).extend(&buf[..size]);
        } else if currency(c)
            && text[..i].chars().rev().nth(1).is_some_and(py::letter)
            && !after(text, i + c.len_utf8()).is_some_and(|c| py::word(c) || currency(c))
        {
            out.edit(i, i + c.len_utf8()).push(buf[0]);
        }
    }
    out.finish()
}

static NUMBERISH: LazyLock<Regex> = LazyLock::new(|| py::regex(&format!(r"\A{NUMBERISH_RE}\z")));

fn decode(token: &str, sure: bool) -> Option<String> {
    let core = token.trim_matches(|c| LEET_END.contains(c));
    let signs = core
        .chars()
        .filter(|&c| LEET_SIGNS.contains(c))
        .take(2)
        .count();
    if signs == 0
        || core.chars().nth(1).is_none()
        || (!sure && signs < 2 && core.chars().nth(4).is_none())
    {
        return None;
    }
    // Las sustituciones largas van primero; ninguna elimina letras.
    let up = py::isupper(core);
    let mut out = Cow::Borrowed(core);
    for &(found, letter) in LEET_MULTI {
        if out.contains(found) {
            let mut upper = [0];
            let replacement = if up {
                upper[0] = letter.as_bytes()[0].to_ascii_uppercase();
                std::str::from_utf8(&upper).ok()?
            } else {
                letter
            };
            out = Cow::Owned(out.replace(found, replacement));
        }
    }
    if !out.chars().all(py::alpha) {
        return None;
    }
    if core.len() == token.len() {
        return Some(out.into_owned());
    }
    let head = token.len() - token.trim_start_matches(|c| LEET_END.contains(c)).len();
    Some(format!(
        "{}{}{}",
        &token[..head],
        out,
        &token[head + core.len()..]
    ))
}

pub(super) fn _leet(text: &str) -> Cow<'_, str> {
    if !text.chars().any(|c| LEET_SIGNS.contains(c)) {
        return Cow::Borrowed(text);
    }
    let mut decoded = Vec::new();
    for (start, token) in runs(text, |c| !py::space(c)) {
        if !NUMBERISH.is_match(token)
            && let Some(changed) = decode(token, false)
        {
            decoded.push((start, token.len(), changed))
        }
    }
    let mut out = Rewrite::new(text);
    if decoded.len() < 2 {
        for (start, len, changed) in decoded {
            out.edit(start, start + len).push_str(&changed)
        }
    } else {
        // «133» o «$1» entre palabras así son «lee» y «si».
        let mut decoded = decoded.into_iter().peekable();
        for (start, token) in runs(text, |c| !py::space(c)) {
            if let Some(s) = decoded
                .next_if(|p| p.0 == start)
                .map(|p| p.2)
                .or_else(|| decode(token, true))
            {
                out.edit(start, start + token.len()).push_str(&s);
            }
        }
    }
    out.finish()
}
