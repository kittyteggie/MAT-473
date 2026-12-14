//! safe_math de engine.py. Solo se recorre la lista blanca del AST, sin ejecutar Python.
use crate::py;
use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::{ToPrimitive, Zero};
use rustpython_parser::{
    Mode, Parse, Tok,
    ast::{Constant, Expr, Operator as Op, UnaryOp},
    lexer::{self, LexicalError, LexicalErrorType},
};
use std::{borrow::Cow, cell::RefCell, collections::HashMap, sync::LazyLock};
use tagbot_core::{Result, TagError};
use unicode_normalization::UnicodeNormalization;

const INVALID: &str = "Expresión matemática inválida.";
const BOUNDS: &str = "El resultado matemático está fuera de los límites.";
const UNSUPPORTED: &str = "La expresión solo admite números, pi, e y operadores aritméticos.";

enum Number {
    Int(BigInt),
    Float(f64),
}
use Number::{Float, Int};

impl Number {
    fn as_float(&self) -> f64 {
        match self {
            Int(i) => i.to_f64().unwrap_or(f64::INFINITY),
            Float(f) => *f,
        }
    }
    fn checked(self) -> Result<Self> {
        let value = self.as_float();
        if matches!(self, Int(_)) && !value.is_finite() {
            // math.isfinite convierte el entero a double y puede lanzar OverflowError.
            return Err(TagError::new(INVALID));
        }
        if !value.is_finite() || value.abs() > 1e15 {
            return Err(TagError::new(BOUNDS));
        }
        Ok(self)
    }
}

// divmod de CPython: corrige el signo del resto y redondea el cociente casi entero.
fn divmod(x: f64, y: f64) -> (f64, f64) {
    let mut rem = x % y;
    let mut div = (x - rem) / y;
    if rem == 0.0 {
        rem = 0.0_f64.copysign(y)
    } else if rem.is_sign_negative() != y.is_sign_negative() {
        rem += y;
        div -= 1.0
    }
    let mut quotient = div.floor();
    if div - quotient > 0.5 {
        quotient += 1.0
    }
    (quotient, rem)
}

fn binary(left: Number, op: Op, right: Number) -> Result<Number> {
    let y = right.as_float();
    if op == Op::Pow && y.abs() > 12.0 {
        return Err(TagError::new("El exponente máximo es 12."));
    }
    if matches!(op, Op::Div | Op::FloorDiv | Op::Mod) && y == 0.0 {
        return Err(TagError::new(INVALID));
    }
    if let (Int(a), Int(b)) = (&left, &right) {
        match op {
            Op::Add => return Ok(Int(a + b)),
            Op::Sub => return Ok(Int(a - b)),
            Op::Mult => return Ok(Int(a * b)),
            Op::Mod => return Ok(Int(a.mod_floor(b))),
            Op::FloorDiv => return Ok(Int(a.div_floor(b))),
            Op::Pow if y >= 0.0 => return Ok(Int(a.pow(y as u32))),
            Op::Pow if a.is_zero() => return Err(TagError::new(INVALID)),
            _ => (),
        }
    }
    // Ambos operandos ya pasaron el límite de 10^15; los enteros caben exactamente en f64.
    let x = left.as_float();
    Ok(Float(match op {
        Op::Add => x + y,
        Op::Sub => x - y,
        Op::Mult => x * y,
        Op::Div => x / y,
        Op::FloorDiv => divmod(x, y).0,
        Op::Mod => divmod(x, y).1,
        Op::Pow => {
            let result = x.powf(y);
            if result.is_infinite() {
                return Err(TagError::new(INVALID));
            }
            result
        }
        _ => return Err(TagError::new(UNSUPPORTED)),
    }))
}
fn visit(expr: &Expr, source: &str) -> Result<Number> {
    match expr {
        Expr::Constant(c) => match &c.value {
            Constant::Int(i) => Int(i.clone()),
            Constant::Float(f) => Float(*f),
            _ => return Err(TagError::new(UNSUPPORTED)),
        },
        Expr::Name(n) => Float(
            match source
                .get(n.range.start().to_usize()..n.range.end().to_usize())
                .ok_or_else(|| TagError::new(INVALID))?
                .nfkc()
                .collect::<String>()
                .as_str()
            {
                "pi" => std::f64::consts::PI,
                "e" => std::f64::consts::E,
                _ => return Err(TagError::new(UNSUPPORTED)),
            },
        ),
        Expr::UnaryOp(u) if matches!(u.op, UnaryOp::UAdd | UnaryOp::USub) => {
            let v = visit(&u.operand, source)?;
            if u.op == UnaryOp::USub {
                match v {
                    Int(i) => Int(-i),
                    Float(f) => Float(-f),
                }
            } else {
                v
            }
        }
        Expr::BinOp(b)
            if matches!(
                b.op,
                Op::Add | Op::Sub | Op::Mult | Op::Div | Op::Mod | Op::FloorDiv | Op::Pow
            ) =>
        {
            binary(visit(&b.left, source)?, b.op, visit(&b.right, source)?)?
        }
        _ => return Err(TagError::new(UNSUPPORTED)),
    }
    .checked()
}

pub fn safe_math(expression: &str) -> Result<String> {
    if expression.chars().count() > 512 {
        return Err(TagError::new("Expresión matemática demasiado larga."));
    }
    // El resultado es puro; los contadores y las fórmulas suelen repetirse entre tags.
    thread_local! {static CACHE:RefCell<HashMap<String,String>>=RefCell::default();}
    if let Some(result) = CACHE.with_borrow(|cache| cache.get(expression).cloned()) {
        return Ok(result);
    }
    let result = evaluate(expression)?;
    CACHE.with_borrow_mut(|cache| {
        if cache.len() >= 128 {
            cache.clear()
        }
        cache.insert(expression.into(), result.clone());
    });
    Ok(result)
}
// RustPython 0.4 usa Unicode 10 y además admite emojis como nombres. CPython
// 3.13 usa XID de Unicode 15.1. Damos al lexer caracteres de la misma categoría
// y longitud UTF-8, y recuperamos el nombre original antes de normalizarlo.
// El lexer decide si el carácter pertenece a una cadena o comentario: allí
// incluso un emoji es válido. El contenido de las cadenas nunca se evalúa.
fn lexical_source(source: &str) -> Cow<'_, str> {
    if source.is_ascii() {
        return Cow::Borrowed(source);
    }
    static CHAR: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"([\p{XID_Start}&&\p{Age:15.1}&&[^\x00-\x7f]])|",
            r"([\p{XID_Continue}&&\p{Age:15.1}&&[^\x00-\x7f]])|",
            r"[^\x00-\x7f]"
        ))
        .expect("XID de Python")
    });
    CHAR.replace_all(source, |c: &regex::Captures<'_>| {
        let replacements = if c.get(1).is_some() {
            ["π", "字", "𐀀"]
        } else if c.get(2).is_some() {
            ["·", "०", "𝟎"]
        } else {
            ["§", "☃", "𐄂"]
        };
        replacements[c[0].len() - 2]
    })
}

fn evaluate(expression: &str) -> Result<String> {
    if expression.contains('\0') || expression.starts_with('\u{feff}') {
        return Err(TagError::new(INVALID));
    }
    let source = expression.replace('^', "**");
    // eval permite mezclar espacios y tabulaciones en las líneas vacías.
    let source = if source.contains(" \t") {
        source.replace('\t', " ")
    } else {
        source
    };
    let text = lexical_source(&source);
    let mut nesting = 0usize;
    let mut start = true;
    let parameters = source.contains('=') || source.contains("lambda");
    let tokens = lexer::lex(&text, Mode::Expression).map(|token| {
        let (mut kind, range) = token?;
        let invalid = || LexicalError::new(LexicalErrorType::NestingError, range.start());
        match &mut kind {
            // ast.parse deja la comprobación de parámetros duplicados para
            // la compilación. RustPython la adelanta al análisis sintáctico.
            // Distinguirlos por posición; visit lee el nombre real de la fuente.
            Tok::Name { name } if parameters => *name = range.start().to_usize().to_string(),
            // La sangría al final solo es un error tras un salto lógico.
            Tok::Newline
                if !range.is_empty()
                    && source.ends_with([' ', '\t'])
                    && source
                        .rsplit(['\n', '\r'])
                        .next()
                        .is_some_and(|s| s.trim_matches([' ', '\t', '\x0c']).is_empty()) =>
            {
                return Err(LexicalError::new(
                    LexicalErrorType::IndentationError,
                    range.end(),
                ));
            }
            Tok::Lpar | Tok::Lsqb | Tok::Lbrace => {
                nesting += 1;
                if nesting > 200 {
                    return Err(invalid());
                }
            }
            Tok::Rpar | Tok::Rsqb | Tok::Rbrace => nesting = nesting.saturating_sub(1),
            // eval acepta una lista de expresiones, sin desempaquetado al nivel superior.
            Tok::Star if start && nesting == 0 => return Err(invalid()),
            _ => (),
        }
        start = matches!(kind, Tok::Comma);
        Ok((kind, range))
    });
    let ast = Expr::parse_tokens(tokens, "<tag>").map_err(|_| TagError::new(INVALID))?;
    Ok(match visit(&ast, &source)? {
        Int(i) => i.to_string(),
        Float(f) => py::number(f),
    })
}
