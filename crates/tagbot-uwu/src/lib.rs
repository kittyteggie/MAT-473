//! uwu.py y uwuglyphs.py: texto uwu, burla y eliminación de disfraces en Discord.
mod decode;
mod py;
mod speech;
mod tables;
mod unmask;

use py::Rewrite;
/// Clases de Python 3.13 compartidas con la auditoría de nombres e identificadores.
pub use py::{alnum as is_alphanumeric, decimal as is_decimal};
use regex::Regex;
use speech::{_decorate, _speak_japanese};
pub use speech::{_escape, speak};
use std::{borrow::Cow, sync::LazyLock};
use tables::*;
pub use tables::{FACES, LOUD_FACES};
use tagbot_py::Random;
pub use unmask::unmask;
use unmask::{Join, join};

/// Código, menciones, enlaces y demás trozos que Discord interpreta.
pub static PROTECTED: LazyLock<Regex> = LazyLock::new(|| py::regex(&format!("(?s){PROTECTED_RE}")));
/// Equivalente a EMOJI_LETTER.fullmatch; la primera captura es la letra.
pub static EMOJI_LETTER: LazyLock<Regex> =
    LazyLock::new(|| py::regex(&format!(r"\A{}\z", py::ignore_case(EMOJI_LETTER_RE))));
static EMOJI: LazyLock<Regex> = LazyLock::new(|| py::regex(EMOJI_RE));
static MENTION: LazyLock<Regex> = LazyLock::new(|| py::regex(&format!(r"\A{MENTION_RE}\z")));
static MESSAGE_LINK: LazyLock<Regex> =
    LazyLock::new(|| py::regex(&format!(r"\A{MESSAGE_LINK_RE}\z")));
const MAX_EMOJIS: usize = 3;

fn _emojis(text: &str) -> Cow<'_, str> {
    if !text.contains(':') {
        return Cow::Borrowed(text);
    }
    let text = join(text, Join::Colons);
    if !text.contains('<') {
        return text;
    }
    let mut out = Rewrite::new(&text);
    // Basta recordar los tres primeros distintos: cualquier otro se borra.
    let mut seen = [""; MAX_EMOJIS];
    for m in EMOJI.captures_iter(&text) {
        let found = m.get_match();
        let (whole, [name, id]) = m.extract();
        let replacement = if let Some(letter) = EMOJI_LETTER.captures(name).and_then(|c| c.get(1)) {
            letter.as_str()
        } else if seen.contains(&id) {
            whole
        } else if let Some(slot) = seen.iter_mut().find(|v| v.is_empty()) {
            *slot = id;
            whole
        } else {
            ""
        };
        if replacement != whole {
            out.edit(found.start(), found.end()).push_str(replacement)
        }
    }
    match out.finish() {
        Cow::Borrowed(_) => text,
        Cow::Owned(s) => Cow::Owned(s),
    }
}

fn _link(found: &str, mut change: impl FnMut(&str) -> String, links: &[&str]) -> String {
    let bare = found.starts_with("](");
    let url = if bare {
        &found[2..found.len() - 1]
    } else {
        found
    };
    let mut url = url.trim_matches(['<', '>']);
    let mut tail = "";
    if !bare && !found.starts_with('<') {
        let cut = url.trim_end_matches(|c| LINK_END.contains(c)).len();
        (url, tail) = url.split_at(cut);
    }
    if links.contains(&url) || MESSAGE_LINK.is_match(url) {
        return found.to_owned();
    }
    // Hasta la dirección o la vista previa de un enlace puede esconder texto.
    if bare {
        "]".to_owned()
    } else {
        format!("({}){tail}", change("enlace quitado"))
    }
}

/// Sólo se llama con coincidencias completas de PROTECTED.
fn _sealed<'a>(
    found: &'a str,
    mut change: impl FnMut(&str) -> String,
    links: &[&str],
) -> Cow<'a, str> {
    if found.starts_with('`') {
        let fence = if found.starts_with("```") { 3 } else { 1 };
        let edge = &found[..fence];
        return Cow::Owned(format!(
            "{edge}{}{edge}",
            change(&found[fence..found.len() - fence])
        ));
    }
    if found.starts_with("<:") || found.starts_with("<a:") {
        if let Some((_, id)) = found.rsplit_once(':') {
            let prefix = if found.starts_with("<a:") {
                "<a:"
            } else {
                "<:"
            };
            return Cow::Owned(format!("{prefix}uwu:{id}"));
        }
    } else if let Some(cmd) = found.strip_prefix("</") {
        if let Some((name, id)) = cmd.rsplit_once(':') {
            return Cow::Owned(format!("</{}:{id}", change(name)));
        }
    } else if let Some(name) = found.strip_prefix("<id:").and_then(|s| s.strip_suffix('>')) {
        if !GUIDE.contains(&name) {
            return Cow::Owned(change(name));
        }
    } else if found.starts_with(':') {
        return Cow::Owned(change(found));
    } else if found.starts_with("](")
        || found
            .trim_start_matches('<')
            .get(..4)
            .is_some_and(|s| s.eq_ignore_ascii_case("http"))
    {
        return Cow::Owned(_link(found, change, links));
    }
    Cow::Borrowed(found)
}

fn _strict(text: &str, mut change: impl FnMut(&str) -> String, links: &[&str]) -> String {
    let text = _emojis(text);
    let mut spans = PROTECTED.find_iter(&text).peekable();
    if spans.peek().is_none() {
        return change(&unmask(&text));
    }
    let mut result = String::with_capacity(text.len());
    let mut position = 0;
    for m in spans {
        result.push_str(&change(&unmask(&text[position..m.start()])));
        result.push_str(&_sealed(m.as_str(), |s| change(&unmask(s)), links));
        position = m.end();
    }
    result.push_str(&change(&unmask(&text[position..])));
    result
}

fn plain_stats(text: &str) -> (usize, bool, bool) {
    let (mut count, mut loud, mut digits) = (0, true, false);
    let mut position = 0;
    // Sin materializar el texto sin menciones ni la lista de letras.
    let mut scan = |s: &str| {
        for c in s.chars() {
            if py::alpha(c) {
                count += 1;
                loud &= py::upper(c)
            }
            digits |= py::digit(c);
        }
    };
    for m in PROTECTED.find_iter(text) {
        scan(&text[position..m.start()]);
        position = m.end();
    }
    scan(&text[position..]);
    (count, loud && count >= 3, digits)
}

fn remove_single(text: &str) -> String {
    // Una letra por mensaje también permite escribir. No tocar letras protegidas.
    let mut out = String::with_capacity(text.len());
    let mut position = 0;
    for m in PROTECTED.find_iter(text) {
        out.extend(
            text[position..m.start()]
                .chars()
                .filter(|&c| !py::letter(c)),
        );
        out.push_str(m.as_str());
        position = m.end();
    }
    out.extend(text[position..].chars().filter(|&c| !py::letter(c)));
    out
}

fn spoken(
    out: &mut String,
    part: &str,
    rng: &mut Random,
    strict: bool,
    budget: &mut u8,
    loud: bool,
) {
    if part.is_empty() {
        return;
    }
    let clean = if strict {
        unmask(part)
    } else {
        Cow::Borrowed(part)
    };
    let start = out.len();
    _speak_japanese(out, &clean, rng, strict);
    _decorate(out, start, rng, budget, loud);
}

/// Mensaje con carita y adornos. Sin generador explícito se usa el CRC32 del
/// texto original, para que una edición dé el mismo resultado.
pub fn uwuify(text: &str, rng: Option<&mut Random>, strict: bool, links: &[&str]) -> String {
    let mut seeded;
    let rng = if let Some(rng) = rng {
        rng
    } else {
        seeded = Random::from_u64(u64::from(crc32fast::hash(text.as_bytes())));
        &mut seeded
    };
    let mut text = if strict {
        _emojis(text)
    } else {
        Cow::Borrowed(text)
    };
    let (mut letters, loud, digits) = plain_stats(&text);
    if strict && letters == 1 && !digits {
        text = Cow::Owned(remove_single(&text));
        letters = 0;
    }
    let mut budget = 2;
    let mut result = String::with_capacity(text.len() + 32);
    let mut position = 0;
    for m in PROTECTED.find_iter(&text) {
        spoken(
            &mut result,
            &text[position..m.start()],
            rng,
            strict,
            &mut budget,
            loud,
        );
        let found = if strict {
            _sealed(m.as_str(), |s| speak(&unmask(s), true, Some(rng)), links)
        } else {
            Cow::Borrowed(m.as_str())
        };
        result.push_str(&found);
        if MENTION.is_match(&found) && rng.random() < 0.5 {
            let suffix = rng.choice(HONORIFICS);
            if loud {
                result.extend(suffix.chars().map(|c| c.to_ascii_uppercase()))
            } else {
                result.push_str(suffix)
            }
        }
        position = m.end();
    }
    spoken(
        &mut result,
        &text[position..],
        rng,
        strict,
        &mut budget,
        loud,
    );
    result.truncate(result.trim_end_matches(py::space).len());
    if letters != 0 && rng.random() < 0.1 {
        result.insert_str(0, rng.choice(OPENERS))
    }
    let ending = result.len();
    if letters != 0 && rng.random() < 0.3 {
        result.push(' ');
        result.push_str(rng.choice(ESCAPED_INTERJECTIONS))
    }
    if letters != 0 && rng.random() < 0.15 {
        result.push_str(" *");
        speech::speak_into(&mut result, rng.choice(ACTIONS), false, None);
        result.push('*')
    }
    result.push(' ');
    result.push_str(rng.choice(if loud {
        ESCAPED_LOUD_FACES
    } else {
        ESCAPED_FACES
    }));
    if loud {
        let upper = result[ending..].to_uppercase();
        result.truncate(ending);
        result.push_str(&upper);
    }
    let start = result.len() - result.trim_start_matches(py::space).len();
    if start != 0 {
        result.drain(..start);
    }
    result
}

/// Burla en mayúsculas alternas. En modo estricto también cambia código y enlaces.
pub fn mock(text: &str, strict: bool, links: &[&str]) -> String {
    let render = |mut upper: bool| {
        let mut flip = |segment: &str| {
            let mut out = String::with_capacity(segment.len());
            for c in segment.chars() {
                if py::alpha(c) {
                    py::case(&mut out, c, upper);
                    upper = !upper
                } else {
                    out.push(c)
                }
            }
            out
        };
        if strict {
            return _strict(text, flip, links);
        }
        let mut spans = PROTECTED.find_iter(text).peekable();
        if spans.peek().is_none() {
            return flip(text);
        }
        let mut out = String::with_capacity(text.len());
        let mut position = 0;
        for m in spans {
            out.push_str(&flip(&text[position..m.start()]));
            out.push_str(m.as_str());
            position = m.end();
        }
        out.push_str(&flip(&text[position..]));
        out
    };
    let mut result = render(false);
    if strict && result == text && text.chars().any(py::alpha) {
        result = render(true);
        if result == text {
            result.truncate(result.trim_end_matches(py::space).len());
            result.push_str(" xD")
        }
    }
    result
}

/// Aplica uwulock o mocklock, manteniendo solo enlaces ya comprobados.
pub fn seal(text: &str, mode: &str, links: &[&str]) -> String {
    if mode == "mock" {
        mock(text, true, links)
    } else {
        uwuify(text, None, true, links)
    }
}

/// Sin caritas ni adornos, para nombres y otros sitios con poco espacio.
pub fn seal_short(text: &str, mode: &str) -> String {
    if mode == "mock" {
        mock(text, true, &[])
    } else {
        _strict(text, |s| speak(s, true, None), &[])
    }
}
