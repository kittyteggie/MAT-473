//! uwu.py: dibujos, glifos, texto al revés y letras separadas.
use crate::{
    decode::{_decode, _leet, Hints, leet_word},
    py::{self, _plain, Rewrite, after, before},
    speech::runs,
    tables::*,
};
use std::borrow::Cow;

fn drawn(line: &str) -> bool {
    let mut count = 0usize;
    let mut signs = 0usize;
    let mut gaps = false;
    let mut spaced = false;
    // Si un signo ocupa el 70%, es la mayoría absoluta. Boyer-Moore permite
    // comprobarlo en dos pasadas sin contar cada carácter distinto por separado.
    let mut candidate = ' ';
    let mut votes = 0;
    for c in line.chars() {
        if py::space(c) {
            spaced = count != 0;
            continue;
        }
        gaps |= spaced || (count == 0 && !py::alpha(c));
        count += 1;
        signs +=
            usize::from(matches!(c,'\u{2500}'..='\u{25ff}'|'\u{2800}'..='\u{28ff}') || py::sign(c));
        if votes == 0 {
            candidate = c
        }
        if c == candidate {
            votes += 1
        } else {
            votes -= 1
        }
    }
    let threshold = count as f64 * 0.7;
    count >= 3
        && (signs as f64 >= threshold
            || gaps
                && count >= 4
                && votes > 0
                && line.matches(candidate).count() as f64 >= threshold)
}

fn _drawings(text: &str) -> Cow<'_, str> {
    if !text.contains('\n') {
        return Cow::Borrowed(text);
    }
    let mut hits = 0;
    let mut kept = String::new();
    let mut last = 0;
    for line in text.split_inclusive('\n') {
        if drawn(line.trim_end_matches('\n')) {
            if hits == 0 {
                kept.push_str(&text[..last])
            }
            hits += 1;
        } else if hits > 0 {
            kept.push_str(line)
        }
        last += line.len();
    }
    if hits < 2 {
        return Cow::Borrowed(text);
    }
    if text.ends_with('\n') || !kept.is_empty() && !kept.ends_with('\n') {
        kept.push('\n')
    }
    kept.push_str("(dibujo quitado)");
    Cow::Owned(kept)
}

fn _flags(text: &str) -> Cow<'_, str> {
    let mut out = Rewrite::new(text);
    for (start, flags) in runs(text, |c| matches!(c, '🇦'..='🇿')) {
        let letters: String = flags
            .chars()
            .map(|c| char::from(b'A' + (c as u32 - 0x1f1e6) as u8))
            .collect();
        if letters.len().is_multiple_of(2)
            && (0..letters.len())
                .step_by(2)
                .all(|i| COUNTRIES.binary_search(&&letters[i..i + 2]).is_ok())
        {
            continue;
        }
        out.edit(start, start + flags.len())
            .extend(letters.chars().map(|c| c.to_ascii_lowercase()));
    }
    out.finish()
}

fn flipped(text: &str) -> bool {
    !text.is_ascii() && text.chars().filter(|&c| py::flipped(c)).nth(1).is_some()
}

fn flip(c: char) -> char {
    match c {
        'b' => 'q',
        'q' => 'b',
        'd' => 'p',
        'p' => 'd',
        'n' => 'u',
        'u' => 'n',
        'B' => 'Q',
        'Q' => 'B',
        'D' => 'P',
        'P' => 'D',
        'N' => 'U',
        'U' => 'N',
        _ => c,
    }
}

fn backward(text: &str) -> bool {
    // COMMON solo contiene palabras ASCII de hasta siete letras. Una vocal
    // acentuada o una ñ sigue dentro de la palabra, pero impide la coincidencia.
    let mut buf = [0; 7];
    let mut len = 0;
    let mut forward = 0;
    let mut backward = 0;
    for c in text.chars().chain([' ']) {
        if c.is_ascii_alphabetic() || matches!(c, 'K' | 'İ') {
            if len < buf.len() {
                buf[len] = match c {
                    'K' => b'k',
                    'İ' => b'i',
                    _ => c.to_ascii_lowercase() as u8,
                }
            }
            len += 1;
            if c != 'İ' {
                continue;
            } // «İ».lower() termina con un punto combinante.
        } else if "áéíóúñÁÉÍÓÚÑ".contains(c) {
            len = buf.len() + 1;
            continue;
        }
        if (2..=buf.len()).contains(&len) {
            let word = &mut buf[..len];
            forward += usize::from(common(word));
            if !word.iter().eq(word.iter().rev()) {
                word.reverse();
                backward += usize::from(common(word));
            }
        }
        len = 0;
    }
    backward >= 2 && backward > forward * 2
}

fn _reversed(text: &str, upside_down: bool) -> Cow<'_, str> {
    if !upside_down && !backward(text) {
        return Cow::Borrowed(text);
    }
    let mut result = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i != 0 {
            result.push('\n')
        }
        if upside_down {
            result.extend(line.chars().rev().map(flip))
        } else {
            result.extend(line.chars().rev())
        }
    }
    Cow::Owned(result)
}

fn glyphs(text: &str) -> Cow<'_, str> {
    if text.is_ascii() {
        return Cow::Borrowed(text);
    }
    let mut out = Rewrite::new(text);
    let mut near = false;
    let mut iter = text.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        if c.is_ascii() {
            near = c.is_ascii_alphanumeric();
            continue;
        }
        if let Some(s) = _plain(c) {
            out.edit(i, i + c.len_utf8()).push_str(s);
            near = s.ends_with(py::alnum);
            continue;
        }
        if py::invisible(c) || ('\u{e0000}'..='\u{e0fff}').contains(&c) {
            // Entre emojis sí hace falta el ZWJ (👨‍👩‍👧).
            if c != '\u{200d}'
                || near
                || iter.peek().is_some_and(|&(_, next)| {
                    _plain(next).map_or_else(|| py::alnum(next), |s| s.starts_with(py::alnum))
                })
            {
                out.edit(i, i + c.len_utf8());
                continue;
            }
        }
        if near && py::mark(c) {
            out.edit(i, i + c.len_utf8());
            continue;
        }
        near = py::alnum(c);
    }
    out.finish()
}

fn lowercase_l(text: &str) -> Cow<'_, str> {
    let mut out = Rewrite::new(text);
    for (i, _) in text.match_indices('I') {
        if i > 0
            && text.as_bytes()[i - 1].is_ascii_lowercase()
            && text
                .as_bytes()
                .get(i + 1)
                .is_some_and(u8::is_ascii_lowercase)
        {
            out.edit(i, i + 1).push('l')
        }
    }
    out.finish()
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Join {
    Spaced,
    Glued,
    Loose,
    Colons,
}

fn one(c: char) -> bool {
    matches!(c,'a'..='z'|'A'..='Z'|'À'..='Ö'|'Ø'..='ö'|'ø'..='ÿ')
}

impl Join {
    fn separator(self, text: &str) -> bool {
        let len = text.chars().count();
        match self {
            Self::Spaced => {
                len <= 3
                    && (text.chars().all(|c| !py::word(c) && c != '\n')
                        || text.chars().all(|c| py::space(c) || c == '_'))
            }
            Self::Glued => {
                len <= 4
                    && text
                        .chars()
                        .all(|c| !py::alnum(c) && !py::space(c) && !"<>@#:/".contains(c))
            }
            Self::Loose => matches!(text, " " | "  "),
            Self::Colons => text == ":",
        }
    }
    fn blocked(self, c: char, left: bool) -> bool {
        if self == Self::Colons {
            py::word(c) || c == ':' || c == if left { '<' } else { '>' }
        } else {
            py::alnum(c)
        }
    }
}

/// Las cuatro expresiones eligen el final válido más largo. No se consume el
/// separador siguiente: puede ser el límite de otra coincidencia.
pub(super) fn join(text: &str, mode: Join) -> Cow<'_, str> {
    let mut out = Rewrite::new(text);
    let mut skip = 0;
    for (start, c) in text.char_indices() {
        if start < skip || !one(c) || before(text, start).is_some_and(|c| mode.blocked(c, true)) {
            continue;
        }
        let mut pos = start + c.len_utf8();
        if after(text, pos).is_none_or(py::alnum) {
            continue;
        }
        let mut count = 1;
        let mut best = None;
        loop {
            let mut next = text[pos..].char_indices().take(5);
            let Some((delta, c)) = next.find(|&(_, c)| py::alnum(c)) else {
                break;
            };
            if delta == 0 || !one(c) || !mode.separator(&text[pos..pos + delta]) {
                break;
            }
            pos += delta + c.len_utf8();
            count += 1;
            if (mode != Join::Spaced || count >= 4)
                && !after(text, pos).is_some_and(|c| mode.blocked(c, false))
            {
                best = Some(pos);
            }
            if mode == Join::Loose && count == 3 {
                break;
            }
        }
        if let Some(end) = best {
            skip = end;
            let found = &text[start..end];
            if mode == Join::Loose
                && (found
                    .chars()
                    .all(|c| c == ' ' || ONE_LETTER_WORDS.contains(c))
                    || found.chars().any(py::upper))
            {
                continue;
            }
            out.edit(start, end)
                .extend(found.chars().filter(|&c| one(c)));
        }
    }
    out.finish()
}

/// Quita disfraces en el mismo orden que Python. Devuelve el préstamo original
/// si ningún paso necesita cambiar el mensaje.
pub fn unmask(text: &str) -> Cow<'_, str> {
    let mut result = py::nfc(text);
    macro_rules! step {
        ($next:expr) => {
            if let Cow::Owned(next) = $next {
                result = Cow::Owned(next)
            }
        };
    }
    step!(_drawings(&result));
    if result.contains(|c| matches!(c, '🇦'..='🇿')) {
        step!(_flags(&result))
    }
    if flipped(&result) {
        step!(_reversed(&result, true))
    }
    step!(glyphs(&result));
    step!(lowercase_l(&result));
    let hints = Hints::scan(&result);
    let mut changed = false;
    if let Cow::Owned(decoded) = _decode(&result, &hints) {
        result = Cow::Owned(decoded);
        changed = true;
    }
    if changed || hints.leet {
        for convert in [leet_word, _leet] {
            if let Cow::Owned(next) = convert(&result) {
                result = Cow::Owned(next);
                changed = true;
            }
        }
    }
    if changed || hints.separated {
        for mode in [Join::Spaced, Join::Glued, Join::Loose] {
            step!(join(&result, mode))
        }
    }
    step!(_reversed(&result, flipped(&result)));
    result
}
