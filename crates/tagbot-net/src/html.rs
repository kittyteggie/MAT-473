//! services.py — HTMLText, como una llamada a HTMLParser.feed sin close.
use crate::{py::whitespace, tables::ENTITIES};
use regex::Regex;
use std::sync::LazyLock;

static SCRIPT_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</\s*script\s*>").unwrap());
static STYLE_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</\s*style\s*>").unwrap());
static COMMENT_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"--\s*>").unwrap());
static CDATA_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"]\s*]\s*>").unwrap());

pub struct HTMLText;

impl HTMLText {
    /// Salida sin recortar. Se conservan los saltos, incluso los de etiquetas consecutivas.
    pub fn parse(mut input: &str) -> String {
        let mut output = String::new();
        while let Some((data, rest)) = input.split_once('<') {
            unescape(data, &mut output);
            input = rest;
            if let Some(body) = rest.strip_prefix("!--") {
                let Some(end) = COMMENT_END.find(body) else {
                    return output;
                };
                input = &body[end.end()..];
            } else if let Some(body) = rest.strip_prefix("![CDATA[") {
                let Some(end) = CDATA_END.find(body) else {
                    return output;
                };
                input = &body[end.end()..];
            } else if rest.starts_with(['/', '!', '?']) {
                let Some((_, tail)) = rest.split_once('>') else {
                    return output;
                };
                input = tail;
            } else if rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
                let name = rest
                    .split(['\t', '\n', '\r', '\x0c', ' ', '/', '>', '\0'])
                    .next()
                    .unwrap_or_default();
                let Some((tail, empty)) = tag_end(&rest[name.len()..]) else {
                    return output;
                };
                input = tail;
                if ["p", "div", "br", "li", "h1", "h2", "h3"]
                    .iter()
                    .any(|tag| name.eq_ignore_ascii_case(tag))
                {
                    output.push('\n');
                } else if !empty
                    && (name.eq_ignore_ascii_case("script") || name.eq_ignore_ascii_case("style"))
                {
                    // HTMLParser solo trata script y style como texto sin etiquetas internas.
                    let end = if name.eq_ignore_ascii_case("style") {
                        &STYLE_END
                    } else {
                        &SCRIPT_END
                    };
                    let Some(found) = end.find(input) else {
                        return output;
                    };
                    input = &input[found.end()..];
                }
            } else if !rest.is_empty() {
                output.push('<');
            }
        }
        // feed retiene el último tramo si una entidad podría continuar en la próxima llamada.
        if let Some((_, suffix)) = input.rsplit_once('&')
            && suffix.chars().take(34).count() < 34
            && !suffix.contains(|c| c == ';' || whitespace(c))
        {
            return output;
        }
        unescape(input, &mut output);
        output
    }

    /// Resultado de {textfromhtml}.
    pub fn text(input: &str) -> String {
        let mut output = Self::parse(input);
        output.truncate(output.trim_end_matches(whitespace).len());
        let start = output.len() - output.trim_start_matches(whitespace).len();
        output.drain(..start);
        output
    }
}

fn tag_end(mut s: &str) -> Option<(&str, bool)> {
    while !s.is_empty() {
        s = s.trim_start_matches(whitespace);
        if let Some(rest) = s.strip_prefix("/>") {
            return Some((rest, true));
        }
        if let Some(rest) = s.strip_prefix('>') {
            return Some((rest, false));
        }
        if let Some(rest) = s.strip_prefix('/') {
            s = rest;
            continue;
        }
        let end = s.find(|c| whitespace(c) || matches!(c, '/' | '>' | '='))?;
        s = s[end..].trim_start_matches(whitespace);
        if s.starts_with('=') {
            s = s.trim_start_matches('=').trim_start_matches(whitespace);
            if let Some(quote @ ('\'' | '"')) = s.chars().next() {
                s = s[1..].split_once(quote)?.1;
            } else {
                s = &s[s.find(|c| whitespace(c) || c == '>')?..];
            }
        }
    }
    None
}

fn unescape(mut s: &str, out: &mut String) {
    while let Some((before, rest)) = s.split_once('&') {
        out.push_str(before);
        s = rest;
        if let Some(number) = s.strip_prefix('#') {
            let (digits, base) = number
                .strip_prefix(['x', 'X'])
                .map_or((number, 10), |hex| (hex, 16));
            let n = digits
                .bytes()
                .take_while(|b| b.is_ascii_digit() || (base == 16 && b.is_ascii_hexdigit()))
                .count();
            if n != 0 {
                let code = u32::from_str_radix(&digits[..n], base).unwrap_or(0xfffd);
                numeric(code, out);
                s = &digits[n..];
                s = s.strip_prefix(';').unwrap_or(s);
                continue;
            }
        }
        // La coincidencia más larga puede terminar antes del punto y coma (&notit;).
        let n = s
            .bytes()
            .take(32)
            .take_while(u8::is_ascii_alphanumeric)
            .count();
        let end = n + usize::from(s.as_bytes().get(n) == Some(&b';'));
        let found = (2..=end).rev().find_map(|len| {
            ENTITIES
                .binary_search_by_key(&&s[..len], |&(name, _)| name)
                .ok()
        });
        if let Some(i) = found {
            let (name, value) = ENTITIES[i];
            out.push_str(value);
            s = &s[name.len()..];
        } else {
            out.push('&');
        }
    }
    out.push_str(s);
}

fn numeric(code: u32, out: &mut String) {
    match code {
        0 => out.push('\u{fffd}'),
        1..=8 | 11 | 14..=31 | 127 | 0xfdd0..=0xfdef => (),
        0x80..=0x9f => out.push_str(
            &encoding_rs::WINDOWS_1252
                .decode_without_bom_handling(&[code as u8])
                .0,
        ),
        n if n <= 0x10ffff && n & 0xffff >= 0xfffe => (),
        _ => out.push(char::from_u32(code).unwrap_or('\u{fffd}')),
    }
}
