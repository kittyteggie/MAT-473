//! replace de functions.py: patrones de regex y expansión de String.replace.
//! Se aceptan capturas (?P<n>...), (?<n>...), referencias \1, (?P=n), \g<n>,
//! anclas y aserciones según fancy-regex. El motor no implementa toda la sintaxis de
//! regex: por ejemplo coincidencias difusas de grupos, listas con nombre, conjuntos V1,
//! grupos de reinicio de numeración, grafemas \X y los modos BESTMATCH y REVERSE.
//! Un fallo de compilación, de retroceso o de tiempo produce el mismo TagError de 25 ms.
//! Las clases y el plegado Unicode son los de Rust. Ver también README.md.
mod pattern;

use crate::{MAX_CONTENT, py};
use fancy_regex::{Regex, RegexBuilder, RegexInput};
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::LazyLock,
    time::{Duration, Instant},
};
use tagbot_core::{Result, TagError};

const INVALID: &str = "La expresión de replace es inválida o agotó 25 ms.";
fn invalid() -> TagError {
    TagError::new(INVALID)
}
fn too_long() -> TagError {
    TagError::new("El resultado de replace supera 100.000 caracteres.")
}

fn build(pattern: &str, nonempty: bool) -> crate::Eval<Regex> {
    Ok(RegexBuilder::new(&pattern::translate(pattern)?)
        .case_insensitive(true)
        // La simplificación de repeticiones anidadas eludiría el límite de retroceso.
        .optimize(false)
        .find_not_empty(nonempty)
        .backtrack_limit(100_000)
        .delegate_size_limit(2 << 20)
        .max_prog_size(100_000)
        .build()
        .map_err(|_| invalid())?)
}

thread_local! {static CACHE:RefCell<HashMap<String,Rc<Regex>>>=RefCell::default();}
fn compile(pattern: &str) -> crate::Eval<Rc<Regex>> {
    CACHE.with_borrow_mut(|cache| {
        if let Some(re) = cache.get(pattern) {
            return Ok(re.clone());
        }
        let re = Rc::new(build(pattern, false)?);
        // Acotar también las expresiones compiladas de los usuarios.
        if pattern.len() <= 1024 {
            if cache.len() >= 16 {
                cache.clear()
            }
            cache.insert(pattern.into(), re.clone());
        }
        Ok(re)
    })
}

pub fn regex_replace(pattern: &str, replacement: &str, source: &str) -> Result<String> {
    replace_tag(pattern, replacement, source, false).map_err(public_error)
}

/// Expande referencias \1 y \g<nombre> en plantillas de Python. Las plantillas de
/// {replace} usan los dólares de JavaScript y dejan intactas las barras invertidas.
pub fn regex_replace_python(pattern: &str, replacement: &str, source: &str) -> Result<String> {
    replace_tag(pattern, replacement, source, true).map_err(public_error)
}

fn public_error(error: crate::Flow) -> TagError {
    match error {
        crate::Flow::Error(err) => err,
        _ => TagError::new("Argumentos inválidos para {replace}."),
    }
}

pub(super) fn replace_tag(
    pattern: &str,
    replacement: &str,
    source: &str,
    python: bool,
) -> crate::Eval {
    let pattern = py::strip(pattern);
    let re = compile(pattern)?;
    Ok(replace(pattern, &re, replacement, source, python)?)
}

fn replace(
    pattern: &str,
    re: &Regex,
    replacement: &str,
    source: &str,
    python: bool,
) -> Result<String> {
    static PY_TOKEN: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"\\(?:\\|[0-9]+|g<[^>]+>)").expect("referencias de Python")
    });
    static TOKEN: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"\$\$|\$&|\$`|\$'|\$\d{1,2}|\$<[^>]+>").expect("sustitución")
    });
    let named = re.capture_names().any(|n| n.is_some());
    let syntax = if python { &*PY_TOKEN } else { &*TOKEN };
    let tokens: Vec<_> = syntax.find_iter(replacement).collect();
    let mut output = String::new();
    let mut len = 0;
    let mut append = |s: &str| -> Result<()> {
        len += s.chars().count();
        if len > MAX_CONTENT {
            return Err(too_long());
        }
        output.push_str(s);
        Ok(())
    };
    let mut position = 0;
    let mut search = 0;
    let mut nonempty = None;
    let mut pending = None;
    let start = Instant::now();
    while search <= source.len() {
        let captures = if pending.is_some() {
            pending.take()
        } else {
            re.captures_from_pos(source, search)
                .map_err(|_| invalid())?
        };
        if start.elapsed() > Duration::from_millis(25) {
            return Err(invalid());
        }
        let Some(caps) = captures else { break };
        let m = caps.get(0).ok_or_else(invalid)?;
        append(source.get(position..m.start()).ok_or_else(invalid)?)?;
        let mut last = 0;
        for token in &tokens {
            append(&replacement[last..token.start()])?;
            last = token.end();
            let t = token.as_str();
            if python {
                if t == r"\\" {
                    append("\\")?;
                    continue;
                }
                let key = t
                    .strip_prefix(r"\g<")
                    .and_then(|s| s.strip_suffix('>'))
                    .unwrap_or(&t[1..]);
                let capture = if let Ok(i) = key.parse::<usize>() {
                    if i >= caps.len() {
                        return Err(invalid());
                    }
                    caps.get(i)
                } else {
                    if !re.capture_names().any(|name| name == Some(key)) {
                        return Err(invalid());
                    }
                    caps.name(key)
                };
                append(capture.map_or("", |v| v.as_str()))?;
                continue;
            }
            match t {
                "$$" => append("$")?,
                "$&" => append(m.as_str())?,
                "$`" => append(&source[..m.start()])?,
                "$'" => append(&source[m.end()..])?,
                _ if t.starts_with("$<") => append(if named {
                    caps.name(&t[2..t.len() - 1]).map_or("", |v| v.as_str())
                } else {
                    t
                })?,
                _ => {
                    let digits = &t[1..];
                    let i = py::int(digits).unwrap_or(0) as usize;
                    let first = digits.chars().next().ok_or_else(invalid)?.len_utf8();
                    let j = py::int(&digits[..first]).unwrap_or(0) as usize;
                    if (1..caps.len()).contains(&i) {
                        append(caps.get(i).map_or("", |v| v.as_str()))?
                    } else if (1..caps.len()).contains(&j) && digits.len() > first {
                        append(caps.get(j).map_or("", |v| v.as_str()))?;
                        append(&digits[first..])?
                    } else {
                        append(t)?
                    }
                }
            }
        }
        append(&replacement[last..])?;
        position = m.end();
        search = position;
        if m.start() == position {
            if position == source.len() {
                break;
            }
            // finditer permite una coincidencia no vacía justo después de una vacía.
            if let Some(alt) = nonempty.get_or_insert_with(|| build(pattern, true).ok()) {
                pending = alt
                    .captures_input(RegexInput::new(source).from_pos(position).anchored(true))
                    .map_err(|_| invalid())?;
            }
            if pending.is_none() {
                search += source[position..].chars().next().map_or(1, char::len_utf8);
            }
        }
    }
    append(&source[position..])?;
    Ok(output)
}
