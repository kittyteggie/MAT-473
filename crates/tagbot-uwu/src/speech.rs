//! uwu.py: sonidos, palabras japonesas y adornos del mensaje.
use crate::{
    py::{self, Rewrite, after, before},
    tables::*,
};
use regex::Regex;
use std::{borrow::Cow, sync::LazyLock};
use tagbot_py::Random;

pub(super) fn runs(text: &str, test: impl Fn(char) -> bool) -> impl Iterator<Item = (usize, &str)> {
    let mut iter = text.char_indices().peekable();
    std::iter::from_fn(move || {
        let (start, _) = iter.find(|&(_, c)| test(c))?;
        while iter.next_if(|&(_, c)| test(c)).is_some() {}
        let end = iter.peek().map_or(text.len(), |p| p.0);
        Some((start, &text[start..end]))
    })
}

fn _same_case(out: &mut String, original: &str, replacement: &str, next: Option<char>) {
    if py::isupper(original)
        && (original.chars().nth(1).is_some() || next.is_none_or(|c| py::upper(c) || !py::alpha(c)))
    {
        for c in replacement.chars() {
            py::case(out, c, true)
        }
    } else if original.starts_with(py::upper) {
        let mut letters = replacement.chars();
        if let Some(c) = letters.next() {
            py::case(out, c, true)
        }
        out.push_str(letters.as_str());
    } else {
        out.push_str(replacement)
    }
}

fn _force(out: &mut String, word: &str, rng: Option<&mut Random>) {
    // La tirada se consume incluso si por longitud o vocal no se usa.
    if rng.is_some_and(|r| r.random() >= 0.85)
        && word.chars().nth(2).is_some()
        && let Some(last) = word.chars().next_back().filter(|&c| VOWELS.contains(c))
    {
        out.push_str(word);
        out.push(last);
        out.push('~');
        return;
    }
    let cut = word
        .char_indices()
        .find_map(|(i, c)| {
            ("bcdfghjkmpstvxzBCDFGHJKMPSTVXZ".contains(c)
                && after(word, i + 1).is_some_and(|c| VOWELS.contains(c)))
            .then_some(i + 1)
        })
        .unwrap_or_else(|| word.chars().next().map_or(0, char::len_utf8));
    out.push_str(&word[..cut]);
    out.push(if py::isupper(word) { 'W' } else { 'w' });
    out.push_str(&word[cut..]);
}

fn laugh(word: &str) -> bool {
    let bytes = word.as_bytes();
    bytes.len() >= 4
        && bytes.iter().enumerate().all(|(i, b)| {
            if i % 2 == 0 {
                matches!(b, b'j' | b'J')
            } else {
                matches!(b, b'a' | b'e' | b'o' | b'A' | b'E' | b'O')
            }
        })
}

fn vowel(c: char) -> bool {
    VOWELS.contains(c) || matches!(c, 'İ' | 'ı')
}

fn words(word: &str) -> Option<&'static str> {
    if word.eq_ignore_ascii_case("ya") {
        return Some("nya");
    }
    let mut chars = word.chars();
    if matches!(chars.next(), Some('S' | 's' | 'ſ'))
        && let Some(second) = chars.next()
        && chars.as_str().is_empty()
        && matches!(second, 'i' | 'I' | 'í' | 'Í' | 'İ' | 'ı')
    {
        return Some(match second {
            'í' | 'Í' => "shí",
            'İ' => "shi\u{307}",
            'ı' => "shı",
            _ => "shi",
        });
    }
    None
}

fn u_sound(prev: Option<char>, next: Option<char>) -> bool {
    prev.zip(next).is_some_and(|(prev, next)| {
        ("qQſK".contains(prev) || U_AFTER.contains(prev)) && vowel(next)
            || "gG".contains(prev) && "aoáóAOÁÓ".contains(next)
    })
}

/// Cada sustitución cambia la palabra: para decidir si forzarla no hace
/// falta construir el resultado provisional de _sounds.
fn changes(word: &str) -> bool {
    words(word).is_some()
        || laugh(word)
        || word.char_indices().any(|(i, c)| match c {
            'r' | 'l' | 'R' | 'L' | 'ñ' | 'Ñ' => true,
            'n' | 'N' => after(word, i + 1).is_some_and(vowel),
            'u' | 'U' => u_sound(before(word, i), after(word, i + 1)),
            _ => false,
        })
}

fn _sounds(out: &mut String, text: &str) {
    let mut first = Rewrite::new(text);
    for (start, word) in runs(text, py::letter) {
        let end = start + word.len();
        let sides = [before(text, start), after(text, end)];
        if sides.iter().flatten().copied().any(py::word) {
            continue;
        }
        if laugh(word) {
            first
                .edit(start, end)
                .extend(word.chars().enumerate().map(|(i, c)| {
                    if i % 2 == 0 {
                        c
                    } else if c.is_ascii_uppercase() {
                        'I'
                    } else {
                        'i'
                    }
                }));
        } else if !sides.contains(&Some('-'))
            && let Some(swap) = words(word)
        {
            _same_case(first.edit(start, end), word, swap, None);
        }
    }

    // En swap, Python usa match.end() de la cadena ya ampliada por WORDS
    // para leer «after» en la cadena original. «Ya llegaste» da «Nya wegaste».
    let changed = first.finish();
    let mut original = text.chars();
    let mut letters = changed.char_indices().peekable();
    while let Some((i, c)) = letters.next() {
        original.next();
        let replacement = match c {
            'r' | 'l' | 'R' | 'L' => {
                while letters
                    .next_if(|&(_, c)| matches!(c, 'r' | 'l' | 'R' | 'L'))
                    .is_some()
                {
                    original.next();
                }
                let end = letters.peek().map_or(changed.len(), |p| p.0);
                if changed[i..end].eq_ignore_ascii_case("ll")
                    && original.clone().next().is_some_and(|c| VOWELS.contains(c))
                {
                    "y"
                } else {
                    "w"
                }
            }
            'ñ' | 'Ñ' => "ny",
            'n' | 'N' if letters.peek().is_some_and(|p| vowel(p.1)) => "ny",
            'u' | 'U' if u_sound(before(&changed, i), letters.peek().map(|p| p.1)) => "w",
            _ => {
                out.push(c);
                continue;
            }
        };
        let end = letters.peek().map_or(changed.len(), |p| p.0);
        _same_case(out, &changed[i..end], replacement, original.clone().next());
    }
}

pub(super) fn speak_into(out: &mut String, text: &str, full: bool, mut rng: Option<&mut Random>) {
    if !full {
        return _sounds(out, text);
    }
    let mut forced = Rewrite::new(text);
    for (start, word) in runs(text, py::letter) {
        if word.chars().nth(1).is_none() {
            continue;
        }
        let end = start + word.len();
        // «ya» y «sí» pegadas a un número o guion se fuerzan también.
        if changes(word)
            && ![before(text, start), after(text, end)]
                .into_iter()
                .flatten()
                .any(|c| matches!(c, '_' | '-') || py::decimal(c))
        {
            continue;
        }
        _force(forced.edit(start, end), word, rng.as_deref_mut());
    }
    _sounds(out, &forced.finish())
}

/// Solo los sonidos. Con full se fuerza toda palabra de dos letras o más.
pub fn speak(text: &str, full: bool, rng: Option<&mut Random>) -> String {
    let mut out = String::with_capacity(text.len());
    speak_into(&mut out, text, full, rng);
    out
}

// La captura de cada alternativa sustituye a JAPANESE_PATTERNS. Incluir
// ambos límites permite retroceder de «hola» a «holaa+» y de «???» a «??».
static JAPANESE_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    let groups = JAPANESE
        .iter()
        .map(|(pat, _)| format!("({pat})"))
        .collect::<Vec<_>>()
        .join("|");
    py::regex(&format!(
        r"(?:\A|[^\w-]){}(?:[^\w-]|\z)",
        py::ignore_case(&groups)
    ))
});

fn _japanese(out: &mut String, found: &str, options: &[&str], rng: &mut Random) {
    let word = rng.choice(options);
    _same_case(out, found, word, None);
}

pub(super) fn _speak_japanese(out: &mut String, text: &str, rng: &mut Random, full: bool) {
    let mut position = 0;
    let mut search = 0;
    let mut loc = JAPANESE_WORDS.capture_locations();
    while JAPANESE_WORDS
        .captures_read_at(&mut loc, text, search)
        .is_some()
    {
        let Some((options, (start, end))) = JAPANESE
            .iter()
            .enumerate()
            .find_map(|(i, (_, words))| loc.get(i + 1).map(|span| (words, span)))
        else {
            break;
        };
        // El carácter final también puede servir de límite izquierdo al siguiente.
        search = end - before(text, end).map_or(0, char::len_utf8);
        if rng.random() > 0.55 {
            continue;
        }
        speak_into(out, &text[position..start], full, Some(rng));
        _japanese(out, &text[start..end], options, rng);
        position = end;
    }
    speak_into(out, &text[position..], full, Some(rng));
}

pub fn _escape(face: &str) -> Cow<'_, str> {
    let mut out = Rewrite::new(face);
    for (i, c) in face.char_indices().filter(|&(_, c)| "*_~`|".contains(c)) {
        let target = out.edit(i, i + 1);
        target.push('\\');
        target.push(c);
    }
    out.finish()
}

pub(super) fn _decorate(
    out: &mut String,
    start: usize,
    rng: &mut Random,
    budget: &mut u8,
    loud: bool,
) {
    // Máximo dos inserciones. Guardar sus posiciones evita copiar todo el
    // mensaje y conserva el orden de las tiradas (primero palabras, luego pausas).
    if *budget > 0 {
        let text = &out[start..];
        let mut positions = [(0, ' '); 2];
        let mut used = 0;
        for (i, word) in runs(text, py::letter) {
            if before(text, i).is_some_and(|c| py::word(c) || c == '-')
                || word.chars().nth(1).is_none()
            {
                continue;
            }
            if rng.random() <= 0.14
                && let Some(first) = word.chars().next()
            {
                *budget -= 1;
                positions[used] = (start + i, first);
                used += 1;
                if *budget == 0 {
                    break;
                }
            }
        }
        for &(i, c) in positions[..used].iter().rev() {
            out.insert(i, '-');
            out.insert(i, c);
        }
    }
    let text = &out[start..];
    let mut pauses = Rewrite::new(text);
    // Un recorrido por secuencia de signos; evita el coste cuadrático de «!!!!…».
    for (i, punct) in runs(text, |c| matches!(c, '.' | '!' | '?')) {
        let end = i + punct.len();
        let rest = &text[end..];
        if !rest.starts_with(py::space) || rest.trim_start_matches(py::space).is_empty() {
            continue;
        }
        let roll = rng.random();
        if roll < 0.2 {
            let dest = pauses.edit(i, end);
            dest.push_str(punct);
            dest.push(' ');
            dest.push_str(rng.choice(ESCAPED_FACES));
        } else if roll < 0.4 {
            let dest = pauses.edit(i, end);
            dest.push(' ');
            let word = rng.choice(ESCAPED_INTERJECTIONS);
            if loud {
                dest.extend(word.chars().map(|c| c.to_ascii_uppercase()))
            } else {
                dest.push_str(word)
            }
            dest.push_str(punct);
        }
    }
    if let Cow::Owned(changed) = pauses.finish() {
        out.truncate(start);
        out.push_str(&changed);
    }
}
