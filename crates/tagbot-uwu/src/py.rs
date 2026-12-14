//! uwu.py: semántica de str, re y unicodedata de Python 3.13 (Unicode 15.1).
use crate::tables::*;
use regex::Regex;
use std::borrow::Cow;
use unicode_normalization::{IsNormalized, UnicodeNormalization, is_nfc_quick};

#[inline]
fn lookup(c: char, pages: &[u8], data: &[u16]) -> u16 {
    let i = c as usize;
    data[usize::from(pages[i >> 8]) * 256 + (i & 255)]
}

macro_rules! flags {
    ($($name:ident: $bit:expr),*) => {$(
        #[inline]
        pub fn $name(c:char)->bool {lookup(c, PROPS_PAGE, PROPS) & (1 << $bit) != 0}
    )*};
}
flags!(alpha:0, alnum:1, decimal:2, digit:3, upper:4, lower:5, title:6, space:7,
       printable:8, mark:9, sign:10, assigned:11, invisible:12, flipped:13, leet_sign:14);

#[inline]
pub fn word(c: char) -> bool {
    c == '_' || alnum(c)
}

/// [^\W\d_] incluye números no decimales (p. ej., ²).
#[inline]
pub fn letter(c: char) -> bool {
    alnum(c) && !decimal(c)
}

pub fn isupper(s: &str) -> bool {
    let mut any = false;
    for c in s.chars() {
        if lower(c) || title(c) {
            return false;
        }
        any |= upper(c);
    }
    any
}

pub fn case(out: &mut String, c: char, up: bool) {
    if c.is_ascii() {
        out.push(if up {
            c.to_ascii_uppercase()
        } else {
            c.to_ascii_lowercase()
        });
        return;
    }
    let id = lookup(c, CASES_PAGE, CASES);
    if id == 0 {
        out.push(c)
    } else {
        let (lo, hi) = CASE[id as usize];
        out.push_str(if up { hi } else { lo });
    }
}

/// El generador evalúa _plain para todo Unicode, incluida su recursión NFKD.
pub fn _plain(c: char) -> Option<&'static str> {
    if c.is_ascii() {
        return None;
    }
    let id = lookup(c, GLYPHS_PAGE, GLYPHS);
    (id != 0).then(|| PLAIN[id as usize])
}

pub fn nfc(text: &str) -> Cow<'_, str> {
    if text.is_ascii() || is_nfc_quick(text.chars()) == IsNormalized::Yes {
        return Cow::Borrowed(text);
    }
    // NFC es estable para caracteres asignados. Los que 15.1 desconoce son
    // barreras: no se descomponen ni se combinan con sus vecinos.
    let mut result = String::with_capacity(text.len());
    let mut start = 0;
    for (i, c) in text.char_indices().filter(|&(_, c)| !assigned(c)) {
        result.extend(text[start..i].nfc());
        result.push(c);
        start = i + c.len_utf8();
    }
    result.extend(text[start..].nfc());
    Cow::Owned(result)
}

/// Se usa sólo con patrones constantes. Las clases de Python tienen una versión
/// y una definición distintas a las de regex (en particular \w, \s e i turca).
pub fn regex(pattern: &str) -> Regex {
    let pattern = pattern
        .replace(r"\w", WORD)
        .replace(r"\s", SPACE)
        .replace(r"\d", DECIMAL);
    Regex::new(&pattern).expect("patrón estático de uwu.py")
}

pub fn ignore_case(pattern: &str) -> String {
    // Los patrones de esta ruta solo contienen letras latinas, sin escapes
    // que empiecen por i. (?i) ya incluye ſ y K, pero no İ e ı.
    format!(
        "(?i:{})",
        pattern.replace("[a-z]", "[a-zİı]").replace('i', "[iİı]")
    )
}

pub fn before(text: &str, pos: usize) -> Option<char> {
    text[..pos].chars().next_back()
}
pub fn after(text: &str, pos: usize) -> Option<char> {
    text[pos..].chars().next()
}

/// re.sub sin asignar un búfer hasta encontrar el primer cambio.
pub struct Rewrite<'a> {
    text: &'a str,
    copied: usize,
    out: String,
}
impl<'a> Rewrite<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            copied: 0,
            out: String::new(),
        }
    }
    pub fn edit(&mut self, start: usize, end: usize) -> &mut String {
        if self.copied == 0 {
            self.out.reserve(self.text.len())
        }
        self.out.push_str(&self.text[self.copied..start]);
        self.copied = end;
        &mut self.out
    }
    pub fn finish(mut self) -> Cow<'a, str> {
        if self.copied == 0 {
            return Cow::Borrowed(self.text);
        }
        self.out.push_str(&self.text[self.copied..]);
        Cow::Owned(self.out)
    }
}

#[cfg(test)]
mod tests {
    //! uwu.py: todos los valores escalares Unicode, en bloques de 512.
    use super::*;
    use crate::{mock, seal, speak, unmask};
    #[test]
    fn unicode_15_1() {
        let data = include_str!("../tests/golden/unicode.json");
        let rows: Vec<[u32; 9]> = serde_json::from_str(data).unwrap();
        assert_eq!(rows.len() * 512, 0x110000 - 2048);
        for row in rows {
            let start = row[0];
            let text: String = (start..start + 512).filter_map(char::from_u32).collect();
            let (mut stress, mut plain, mut lo, mut hi) =
                (String::new(), String::new(), String::new(), String::new());
            for c in text.chars() {
                stress.extend(['a', c, '\u{308}', '|']);
                if let Some(s) = _plain(c) {
                    plain.push_str(s)
                } else {
                    plain.push(c)
                }
                case(&mut lo, c, false);
                case(&mut hi, c, true);
            }
            let got = [
                nfc(&stress).into_owned(),
                plain,
                lo,
                hi,
                unmask(&text).into_owned(),
                mock(&text, false, &[]),
                speak(&text, true, None),
                seal(&text, "uwu", &[]),
            ];
            for (column, output) in got.iter().enumerate() {
                assert_eq!(
                    crc32fast::hash(output.as_bytes()),
                    row[column + 1],
                    "U+{start:04X}, columna {column}"
                );
            }
        }
    }
}
