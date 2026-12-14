//! Sintaxis de regex usada por regex_replace de functions.py.
//! La traducción conserva la posición del último átomo para validar las
//! repeticiones antes de delegar la compilación y la búsqueda a fancy-regex.
use super::invalid;
use std::sync::LazyLock;
use tagbot_core::Result;

// Solo una llave con los dos límites bien formados inicia una repetición.
// Una llave incompleta vuelve a ser literal, incluso en «a{1,» y «a{1,x}».
fn repeat(s: &str) -> Result<Option<usize>> {
    let Some(body) = s.strip_prefix('{') else {
        return Ok(s.starts_with(['*', '+', '?']).then_some(1));
    };
    let digits = |c: char| c.is_ascii_digit();
    let rest = body.trim_start_matches(digits);
    let lower = &body[..body.len() - rest.len()];
    let (upper, rest) = if let Some(tail) = rest.strip_prefix(',') {
        let rest = tail.trim_start_matches(digits);
        (&tail[..tail.len() - rest.len()], rest)
    } else if lower.is_empty() {
        return Ok(None);
    } else {
        (lower, rest)
    };
    if !rest.starts_with('}') {
        return Ok(None);
    }
    let bound = |digits: &str, default| {
        if digits.is_empty() {
            Ok(default)
        } else {
            digits
                .parse::<u32>()
                .ok()
                .filter(|n| *n < u32::MAX)
                .ok_or_else(invalid)
        }
    };
    if bound(lower, 0)? > bound(upper, u32::MAX)? {
        return Err(invalid());
    }
    Ok(Some(s.len() - rest.len() + 1))
}

// regex intenta leer una restricción aun sin llave de cierre. Si reconoce
// el coste, «{imagen}» es un error; si no, «{audio}» y «{e,x}» son texto.
#[derive(Default)]
struct Fuzzy {
    errors: Option<u32>,
    insert: Option<u32>,
    delete: Option<u32>,
    substitute: Option<u32>,
}

impl Fuzzy {
    fn parse(body: &str) -> crate::Eval<Option<(usize, Self)>> {
        static ITEM: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(concat!(
                r"^(?:([0-9]+<=?)?([deis])(?:(<=?)([0-9]*))?",
                r"|([0-9]+[dis](?:\+[0-9]*[dis])*<=?)([0-9]*))",
            ))
            .expect("coste difuso")
        });
        let mut rest = body;
        let mut limits = Self::default();
        loop {
            let Some(c) = ITEM.captures(rest) else {
                return Ok(None);
            };
            if c.get(5).is_some() {
                // El módulo lanza ValueError, no regex.error, si falta el coste.
                if c[6].is_empty() {
                    return Err(crate::Flow::Invalid);
                }
                return Err(invalid().into());
            }
            let limit = match &c[2] {
                "i" => &mut limits.insert,
                "d" => &mut limits.delete,
                "s" => &mut limits.substitute,
                _ => &mut limits.errors,
            };
            // Un término repetido se vuelve a intentar como ecuación.
            if limit.is_some() && &c[2] != "e" && c.get(3).is_some() {
                if c[4].is_empty() {
                    return Err(crate::Flow::Invalid);
                }
                return Err(invalid().into());
            }
            if limit.is_some() || (c.get(1).is_some() && c.get(3).is_none()) {
                return Ok(None);
            }
            if c.get(1).is_some() {
                return Err(invalid().into());
            }
            *limit = Some(if let Some(op) = c.get(3) {
                c[4].parse::<u32>()
                    .ok()
                    .and_then(|v| v.checked_sub(u32::from(op.as_str() == "<")))
                    .ok_or_else(invalid)?
            } else {
                u32::MAX
            });
            rest = &rest[c[0].len()..];
            if let Some(tail) = rest.strip_prefix(',') {
                rest = tail;
                continue;
            }
            if !rest.starts_with('}') {
                return Err(invalid().into());
            }
            return Ok(Some((body.len() - rest.len() + 1, limits)));
        }
    }

    // Para un átomo de un carácter se puede expresar la búsqueda mediante
    // alternativas ordinarias. Los grupos exigirían un motor de distancia de edición.
    fn apply(&self, out: &mut String, pos: usize, terminal: bool) -> Result<()> {
        let item = &out[pos..];
        if item.starts_with(['^', '$']) || item == r"(?=\n?\z)" {
            return Ok(());
        }
        if item.starts_with('(') {
            return Err(invalid());
        }
        let default = if self.insert.is_none() && self.delete.is_none() && self.substitute.is_none()
        {
            u32::MAX
        } else {
            0
        };
        let errors = self.errors.unwrap_or(u32::MAX);
        let insert = self.insert.unwrap_or(default).min(errors);
        let delete = self.delete.unwrap_or(default) != 0;
        let substitute = self.substitute.unwrap_or(default) != 0;
        let translated = if substitute {
            if terminal {
                if delete { "(?s:.?)" } else { "(?s:.)" }.to_owned()
            } else {
                // Se intenta primero consumir un carácter; si falla el resto
                // de la expresión, se prueban inserciones y por último el borrado.
                let count = if insert == u32::MAX {
                    "+".to_owned()
                } else {
                    format!("{{1,{}}}", insert.saturating_add(1).min(errors))
                };
                // Si el primer carácter coincide no se gasta una sustitución.
                let exact = if insert == errors && errors != u32::MAX {
                    format!("|{item}(?s:.{{{errors}}})")
                } else {
                    String::new()
                };
                let fallback = if delete {
                    format!("|(?!{item})")
                } else {
                    String::new()
                };
                format!("(?:(?s:.{count}?){exact}{fallback})")
            }
        } else if insert != 0 {
            let count = if insert == u32::MAX {
                "*".to_owned()
            } else {
                format!("{{0,{insert}}}")
            };
            let tail = if terminal {
                String::new()
            } else {
                format!("(?s:.){count}?")
            };
            // regex no inserta al principio de la búsqueda actual.
            if delete {
                format!("(?:(?>{item}?)|(?s:.))")
            } else if insert == 1 && !terminal {
                format!(r"(?:{item}{tail}|(?!\G)(?s:.){item})")
            } else {
                format!(r"(?:(?!\G)(?s:.){count}?)?{item}{tail}")
            }
        } else if delete {
            format!("(?>{item}?)")
        } else {
            return Ok(());
        };
        out.truncate(pos);
        out.push_str(&translated);
        Ok(())
    }
}

#[derive(Clone, Copy, Default)]
struct Flags {
    multiline: bool,
    verbose: bool,
}

struct Group<'a> {
    start: usize,
    look: bool,
    capture: Option<usize>,
    name: Option<&'a str>,
    outer: Flags,
}

// Consumir la cabecera completa evita que el signo ?, el nombre o las
// opciones del grupo se interpreten como un elemento que se puede repetir.
fn open_group<'a>(
    s: &mut &'a str,
    out: &mut String,
    flags: &mut Flags,
    captures: &mut usize,
) -> Result<Option<Group<'a>>> {
    let mut group = Group {
        start: out.len(),
        look: false,
        capture: None,
        name: None,
        outer: *flags,
    };
    let Some(tail) = s.strip_prefix('?') else {
        *captures += 1;
        group.capture = Some(*captures);
        out.push('(');
        return Ok(Some(group));
    };
    if let Some(comment) = tail.strip_prefix('#') {
        let mut escaped = false;
        for (i, c) in comment.char_indices() {
            if !escaped && c == ')' {
                *s = &comment[i + 1..];
                return Ok(None);
            }
            escaped = !escaped && c == '\\';
        }
        return Err(invalid());
    }
    if tail.starts_with('|') || tail.starts_with("V0") || tail.starts_with("V1") {
        return Err(invalid());
    }
    let mut spec = "";
    if let Some(prefix) = ["<=", "<!", "=", "!", ">", ":"]
        .into_iter()
        .find(|p| tail.starts_with(p))
    {
        spec = prefix;
        group.look = matches!(prefix, "<=" | "<!" | "=" | "!");
    } else if let Some(named) = tail.strip_prefix("P<").or_else(|| tail.strip_prefix('<')) {
        let (name, rest) = named.split_once('>').ok_or_else(invalid)?;
        group.name = Some(name);
        *captures += 1;
        group.capture = Some(*captures);
        spec = &tail[..tail.len() - rest.len()];
    } else {
        let mut enabled = true;
        for (i, c) in tail.char_indices() {
            match c {
                'm' => flags.multiline = enabled,
                'x' => flags.verbose = enabled,
                '-' => enabled = false,
                'i' | 's' | 'u' => (),
                'a' | 'L' | 'r' | 'b' | 'f' | 'p' | 'w' => return Err(invalid()),
                ':' => {
                    spec = &tail[..=i];
                    break;
                }
                ')' => {
                    if i != 0 {
                        out.push_str("(?");
                        out.push_str(&tail[..=i]);
                    }
                    *s = &tail[i + 1..];
                    return Ok(None);
                }
                _ => break,
            }
        }
    }
    out.push_str("(?");
    out.push_str(spec);
    *s = &tail[spec.len()..];
    Ok(Some(group))
}

// Leer solo el prefijo posible. Buscar el cierre en todo el resto sería
// cuadrático en una sucesión de aperturas incompletas.
fn delimited<'a>(
    s: &'a str,
    end: &str,
    valid: impl Fn(char) -> bool,
) -> Option<(&'a str, &'a str)> {
    let tail = s.trim_start_matches(valid);
    Some((&s[..s.len() - tail.len()], tail.strip_prefix(end)?))
}

// Los conjuntos de regex V0 no usan las operaciones entre conjuntos de Rust.
fn class_open(s: &mut &str, out: &mut String) -> Result<()> {
    if let Some(tail) = s.strip_prefix(':')
        && let Some((name, rest)) = delimited(tail, ":]", |c| c.is_ascii_alphanumeric() || c == '^')
    {
        let (negate, name) = name.strip_prefix('^').map_or(("", name), |v| ("^", v));
        let property = match name {
            "alpha" => r"\p{Alphabetic}",
            "alnum" => r"\p{Alphabetic}0-9",
            "digit" => "0-9",
            "xdigit" => "0-9a-fA-F",
            "punct" => r"\p{P}\p{S}",
            "word" => r"\w",
            "space" => r"\s",
            "blank" => r"\t\p{Zs}",
            "lower" => r"\p{Lowercase}",
            "upper" => r"\p{Uppercase}",
            "cntrl" => r"\p{Cc}",
            "ascii" => r"\x00-\x7f",
            "graph" | "print" => {
                out.push_str("[:");
                out.push_str(negate);
                out.push_str(name);
                out.push_str(":]");
                *s = rest;
                return Ok(());
            }
            _ => return Err(invalid()),
        };
        out.push('[');
        out.push_str(negate);
        out.push_str(property);
        out.push(']');
        *s = rest;
    } else {
        out.push_str(r"\[");
    }
    Ok(())
}

fn escape(s: &mut &str, out: &mut String, class: bool, groups: &[Group<'_>]) -> Result<()> {
    use std::fmt::Write;
    let c = s.chars().next().ok_or_else(invalid)?;
    *s = &s[c.len_utf8()..];
    match c {
        'h' => out.push_str(r"[\t\p{Zs}]"),
        'H' | 'V' | 'O' | 'e' | 'k' | 'X' | 'L' => return Err(invalid()),
        'A' | 'B' | 'G' | 'K' | 'R' | 'Z' | 'z' if class => return Err(invalid()),
        'Z' => out.push_str(r"\z"),
        'm' if !class => out.push_str(r"\<"),
        'M' if !class => out.push_str(r"\>"),
        '<' | '>' => out.push(c),
        'N' => {
            if let Some(tail) = s.strip_prefix('{')
                && delimited(tail, "}", |c| c.is_ascii_alphanumeric() || " -".contains(c)).is_some()
            {
                return Err(invalid());
            }
            out.push('N');
        }
        'g' if !class => {
            static KEY: LazyLock<regex::Regex> = LazyLock::new(|| {
                regex::Regex::new(r"^<([0-9]+|[_\p{XID_Start}]\p{XID_Continue}*)>")
                    .expect("referencia")
            });
            if let Some(key) = KEY.captures(s)
                && !key[1].bytes().all(|d| d == b'0')
                && !groups.iter().any(|g| {
                    g.name == Some(&key[1]) || g.capture.is_some_and(|n| key[1].parse() == Ok(n))
                })
            {
                out.push_str(r"\k");
                out.push_str(&key[0]);
                *s = &s[key[0].len()..];
            } else {
                out.push('g');
            }
        }
        'p' | 'P' => {
            // La llave de una propiedad no es el inicio de un cuantificador.
            if let Some(tail) = s.strip_prefix('{')
                && let Some((prop, rest)) = delimited(tail, "}", |c| {
                    c.is_ascii_alphanumeric() || "_ -^:=".contains(c)
                })
            {
                out.push('\\');
                out.push(c);
                out.push('{');
                out.push_str(if prop.eq_ignore_ascii_case("digit") {
                    "Nd"
                } else {
                    prop
                });
                out.push('}');
                *s = rest;
            } else if s.starts_with(['C', 'L', 'M', 'N', 'P', 'S', 'Z']) {
                out.push('\\');
                out.push(c);
                out.push(s.as_bytes()[0] as char);
                *s = &s[1..];
            } else {
                out.push(c);
            }
        }
        'x' | 'u' | 'U' => {
            let n = match c {
                'x' => 2,
                'u' => 4,
                _ => 8,
            };
            let hex = s
                .get(..n)
                .filter(|text| text.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or_else(invalid)?;
            out.push('\\');
            out.push(c);
            out.push_str(hex);
            *s = &s[n..];
        }
        '0'..='9'
            if class
                || c == '0'
                || (c < '8'
                    && s.bytes()
                        .take(2)
                        .filter(|d| (b'0'..=b'7').contains(d))
                        .count()
                        == 2) =>
        {
            let mut value = c as u32 - '0' as u32;
            if value >= 8 {
                return Err(invalid());
            }
            for _ in 0..2 {
                let Some(n @ b'0'..=b'7') = s.as_bytes().first() else {
                    break;
                };
                value = value * 8 + u32::from(n - b'0');
                *s = &s[1..];
            }
            let _ = write!(out, r"\x{{{value:x}}}");
        }
        '1'..='9' => {
            let mut number = c as usize - '0' as usize;
            if let Some(digit @ b'0'..=b'9') = s.as_bytes().first() {
                number = number * 10 + usize::from(digit - b'0');
                *s = &s[1..];
            }
            if groups.iter().any(|g| g.capture == Some(number)) {
                return Err(invalid());
            }
            let _ = write!(out, r"\k<{number}>");
        }
        _ => {
            out.push('\\');
            out.push(c);
        }
    }
    Ok(())
}

pub(super) fn translate(pattern: &str) -> crate::Eval {
    let mut out = String::with_capacity(pattern.len());
    let mut class = false;
    let mut groups = Vec::new();
    let mut s = pattern;
    let mut atom = None;
    let mut flags = Flags::default();
    let mut captures = 0;
    while let Some(c) = s.chars().next() {
        if !class && let Some(n) = repeat(s)? {
            if atom.take().is_none() {
                return Err(invalid().into());
            }
            let n = n + usize::from(s[n..].starts_with(['?', '+']));
            out.push_str(&s[..n]);
            s = &s[n..];
            continue;
        }
        s = &s[c.len_utf8()..];
        let start = out.len();
        match c {
            '\\' => escape(&mut s, &mut out, class, &groups)?,
            '[' if class => class_open(&mut s, &mut out)?,
            '&' | '~' if class => {
                out.push('\\');
                out.push(c);
            }
            '-' if class && s.starts_with('-') => {
                // El segundo guion es el extremo derecho del intervalo.
                if out.ends_with('[') || out.ends_with("[^") {
                    out.push_str(r"\-");
                } else {
                    out.push_str(r"-\-");
                    s = &s[1..];
                }
            }
            ']' if class => {
                class = false;
                out.push(c);
                continue;
            }
            _ if class => out.push(c),
            '[' => {
                class = true;
                out.push(c);
                if let Some(tail) = s.strip_prefix('^') {
                    out.push('^');
                    s = tail;
                }
                if let Some(tail) = s.strip_prefix(']') {
                    out.push_str(r"\]");
                    s = tail;
                }
                atom = Some(start);
            }
            '#' if flags.verbose => {
                s = s.split_once('\n').map_or("", |(_, rest)| rest);
                continue;
            }
            _ if flags.verbose && c.is_ascii_whitespace() => continue,
            '(' => {
                if let Some(group) = open_group(&mut s, &mut out, &mut flags, &mut captures)? {
                    // Mismo máximo que fancy-regex, antes de insertar envoltorios.
                    if groups.len() >= 64 {
                        return Err(invalid().into());
                    }
                    groups.push(group);
                    atom = None;
                }
                continue;
            }
            ')' => {
                let group = groups.pop().ok_or_else(invalid)?;
                flags = group.outer;
                out.push(c);
                // fancy-regex no permite cuantificar una aserción directamente.
                if group.look && repeat(s)?.is_some() {
                    out.insert_str(group.start, "(?>");
                    out.push(')');
                }
                atom = Some(group.start);
                continue;
            }
            '|' => {
                atom = None;
                out.push('|');
                continue;
            }
            '{' => {
                if let Some((n, limits)) = Fuzzy::parse(s)? {
                    s = &s[n..];
                    if limits.errors != Some(0) {
                        let pos = atom.take().ok_or_else(invalid)?;
                        limits.apply(&mut out, pos, s.is_empty())?;
                    }
                    continue;
                }
                out.push_str(r"\{");
            }
            '$' if !flags.multiline => out.push_str(if repeat(s)?.is_some() {
                r"(?>(?=\n?\z))"
            } else {
                r"(?=\n?\z)"
            }),
            _ => out.push(c),
        }
        if !class {
            atom = Some(start);
        }
    }
    Ok(out)
}
