//! formatting.py: texto de Discord sin LaTeX, tablas ni encabezados rotos.
use crate::{names, py};
use regex::{Captures, Regex};
use std::sync::LazyLock;

macro_rules! pattern {
    ($name:ident,$pattern:literal) => {
        static $name: LazyLock<Regex> =
            LazyLock::new(|| Regex::new($pattern).expect("patrón de formato"));
    };
}
pattern!(SPACES, r"[ \t]{2,}");
pattern!(CODE, r"(?s)```.*?```|`[^`\n]+`");
pattern!(DISPLAY, r"(?s)\\\[(.+?)\\\]|\$\$(.+?)\$\$");
pattern!(MATHY, r"\\[A-Za-z]+|[\^_{}]");
pattern!(LATEX, r"\\([A-Za-z]+)");
pattern!(
    SEPARATOR,
    r"^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)+\|?\s*$"
);
pattern!(HEADING, r"(?m)^[ \t]{0,3}#{1,6}[ \t]+(.+?)[ \t#]*$");
pattern!(RULE, r"(?m)^[ \t]*(?:-{3,}|\*{3,}|_{3,})[ \t]*$\n?");
pattern!(BREAK, r"(?i)<br\s*/?>");
pattern!(BLANKS, r"\n{3,}");
static INLINE: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
    fancy_regex::Regex::new(
    r"\\\((.+?)\\\)|(?<![\\$\pL\pN_])\$(?![\s\x1c-\x1f])([^$\n]+?)(?<![\s\x1c-\x1f])\$(?![\pL\pN_$])"
).expect("fórmula en línea")
});

fn read_command(text: &str) -> (&str, &str) {
    let mut n = text.bytes().take_while(u8::is_ascii_alphabetic).count();
    if n == 0 {
        n = text.chars().next().map_or(0, char::len_utf8)
    }
    text.split_at(n)
}
fn read_argument<'s>(text: &mut &'s str) -> &'s str {
    *text = text.trim_start_matches(' ');
    let Some(first) = text.chars().next() else {
        return "";
    };
    let n = match first {
        '{' => {
            let mut depth = 0;
            for (i, c) in text.char_indices() {
                if text[..i].ends_with('\\') {
                    continue;
                }
                match c {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            let body = &text[1..i];
                            *text = &text[i + 1..];
                            return body;
                        }
                    }
                    _ => (),
                }
            }
            let body = &text[1..];
            *text = "";
            return body;
        }
        '\\' => 1 + read_command(&text[1..]).0.len(),
        _ => first.len_utf8(),
    };
    let (arg, tail) = text.split_at(n);
    *text = tail;
    arg
}
pub fn script(mark: char, value: &str) -> String {
    let value = py::strip(value);
    let convert = if mark == '^' {
        names::superscript
    } else {
        names::subscript
    };
    if !value.is_empty()
        && let Some(mapped) = value.chars().map(convert).collect::<Option<String>>()
    {
        return mapped;
    }
    if value.chars().count() == 1 {
        format!("{mark}{value}")
    } else {
        format!("{mark}({value})")
    }
}
fn group(value: String) -> String {
    if !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
    {
        value
    } else {
        format!("({value})")
    }
}
pub fn unlatex(text: &str) -> String {
    formula(text, 0)
}

fn formula(mut text: &str, depth: usize) -> String {
    // Una respuesta malformada no debe agotar la pila del bot.
    if depth > 128 {
        return text.to_owned();
    }
    let recurse = |s: &str| formula(s, depth + 1);
    let mut output = String::with_capacity(text.len());
    let mut prev_alnum = false;
    while let Some(c) = text.chars().next() {
        text = &text[c.len_utf8()..];
        let start = output.len();
        match c {
            '\\' => {
                let (name, tail) = read_command(text);
                text = tail;
                match name {
                    "" => break,
                    "\\" => output.push('\n'),
                    "{" | "}" | "%" | "$" | "&" | "_" | "#" | "|" => output.push_str(name),
                    "frac" | "dfrac" | "tfrac" => {
                        let a = read_argument(&mut text);
                        let b = read_argument(&mut text);
                        output.push_str(&group(recurse(a)));
                        output.push('/');
                        output.push_str(&group(recurse(b)));
                    }
                    "sqrt" => {
                        text = text.trim_start_matches(' ');
                        if let Some((root, tail)) =
                            text.strip_prefix('[').and_then(|s| s.split_once(']'))
                        {
                            if !root.is_empty() {
                                output.push_str(&script('^', &recurse(root)))
                            }
                            text = tail
                        }
                        output.push('√');
                        output.push_str(&group(recurse(read_argument(&mut text))))
                    }
                    "boxed" => {
                        output.push('[');
                        output.push_str(&recurse(read_argument(&mut text)));
                        output.push(']')
                    }
                    "mathbb" => {
                        let arg = read_argument(&mut text);
                        output.push_str(names::blackboard(arg).unwrap_or(arg))
                    }
                    "text" | "mbox" => output.push_str(read_argument(&mut text)),
                    "begin" | "end" => {
                        read_argument(&mut text);
                        continue;
                    }
                    n if names::DROPPED.binary_search(&n).is_ok() => continue,
                    n if names::TRANSPARENT.binary_search(&n).is_ok() => {
                        output.push_str(&recurse(read_argument(&mut text)))
                    }
                    n if names::FUNCTIONS.binary_search(&n).is_ok() => {
                        if prev_alnum {
                            output.push(' ')
                        }
                        output.push_str(n)
                    }
                    n => {
                        if let Some(accent) = names::accent(n) {
                            output.push_str(&recurse(read_argument(&mut text)));
                            output.push_str(accent)
                        } else {
                            output.push_str(names::symbol(n).unwrap_or(n))
                        }
                    }
                }
            }
            '^' | '_' => output.push_str(&script(c, &recurse(read_argument(&mut text)))),
            '{' | '}' => continue,
            '&' => output.push(' '),
            _ => output.push(c),
        }
        prev_alnum = output[start..]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric);
    }
    SPACES
        .replace_all(&output, " ")
        .split('\n')
        .map(py::strip)
        .collect::<Vec<_>>()
        .join("\n")
}
fn has_latex(s: &str) -> bool {
    LATEX
        .captures_iter(s)
        .any(|m| names::LATEX_WORDS.binary_search(&&m[1]).is_ok())
}
pub fn math_to_text(part: &str) -> String {
    if !part.contains(['$', '\\']) {
        return part.into();
    }
    let display = DISPLAY.replace_all(part, |m: &Captures<'_>| {
        let src = m.get(1).or_else(|| m.get(2)).map_or("", |v| v.as_str());
        let body = py::strip(&unlatex(src)).replace("```", "");
        if body.is_empty() {
            body
        } else {
            format!("\n```\n{body}\n```\n")
        }
    });
    let mut text = String::with_capacity(display.len());
    let mut last = 0;
    for caps in INLINE.captures_iter(display.as_ref()) {
        let Ok(m) = caps else { break };
        let Some(full) = m.get(0) else { continue };
        let Some(src) = m.get(1).or_else(|| m.get(2)) else {
            continue;
        };
        // «$5 y $10» es dinero.
        if m.get(2).is_some() && !MATHY.is_match(src.as_str()) {
            continue;
        }
        text.push_str(&display[last..full.start()]);
        last = full.end();
        let body = py::strip(&unlatex(src.as_str())).replace('`', "");
        if !body.is_empty() {
            text.push('`');
            text.push_str(&body);
            text.push('`')
        }
    }
    text.push_str(&display[last..]);
    if !has_latex(&text) {
        return text;
    }
    text.split('\n')
        .map(|line| {
            if has_latex(line) {
                unlatex(line)
            } else {
                line.into()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn tables_to_code(part: &str) -> String {
    if !part.contains('|') {
        return part.into();
    }
    let mut lines = part.split('\n').peekable();
    let mut out = Vec::new();
    while let Some(line) = lines.next() {
        if line.contains('|') && lines.peek().is_some_and(|s| SEPARATOR.is_match(s)) {
            out.push("```");
            out.push(line);
            out.extend(lines.next());
            while let Some(row) = lines.next_if(|s| s.contains('|')) {
                out.push(row)
            }
            out.push("```")
        } else {
            out.push(line)
        }
    }
    out.join("\n")
}
pub fn tidy(part: &str) -> String {
    let lines = BREAK.replace_all(part, "\n");
    let headings = HEADING.replace_all(&lines, "**$1**");
    tables_to_code(&RULE.replace_all(&headings, ""))
}
pub fn outside_code(text: &str, change: impl Fn(&str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for m in CODE.find_iter(text) {
        out.push_str(&change(&text[last..m.start()]));
        out.push_str(m.as_str());
        last = m.end();
    }
    out.push_str(&change(&text[last..]));
    out
}
pub fn format_discord(text: &str) -> String {
    let text = outside_code(text, math_to_text);
    let text = outside_code(&text, tidy);
    py::strip(&BLANKS.replace_all(&text, "\n\n")).into()
}
