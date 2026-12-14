//! Port de tagbot/chat/calc.py. Solo se analiza el AST, nunca se ejecuta Python.
use crate::py::*;
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;
use num_bigint::BigInt;
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{FromPrimitive, One, Signed, ToPrimitive, Zero};
use rustpython_parser::{
    Parse,
    ast::{Constant, Expr, Operator as Op, UnaryOp},
};
use serde_json::Value;
use std::{
    cmp::Ordering,
    f64::consts::{E, PI, TAU},
};
use tagbot_core::{Result, TagError};

pub const MAX_BITS: u64 = 14000;
const BIG: &str = "Número demasiado grande.";
const FINITE: &str = "El resultado debe ser un número real finito.";
const INVALID: &str = "Expresión no admitida.";
const DOMAIN: &str = "math domain error";
const FLOAT_INT: &str = "'float' object cannot be interpreted as an integer";
fn error<T>(msg: &str) -> Result<T> {
    Err(TagError::new(msg))
}

#[derive(Clone)]
enum Number {
    Int(BigInt),
    Float(f64),
}
use Number::*;
impl Number {
    fn float(&self) -> Result<f64> {
        match self {
            Float(x) => Ok(*x),
            Int(i) => i
                .to_f64()
                .filter(|f| f.is_finite())
                .ok_or_else(|| TagError::new("int too large to convert to float")),
        }
    }
    fn int(&self) -> Result<&BigInt> {
        match self {
            Int(i) => Ok(i),
            _ => error(FLOAT_INT),
        }
    }
    fn checked(self) -> Result<Self> {
        match &self {
            Int(i) if i.bits() > MAX_BITS => error(BIG),
            Float(f) if !f.is_finite() => error(FINITE),
            _ => Ok(self),
        }
    }
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Int(i), Int(j)) => i.cmp(j),
            (Float(f), Float(g)) => f.partial_cmp(g).unwrap_or(Ordering::Equal),
            (Int(i), Float(f)) => i
                .cmp(&BigInt::from_f64(*f).unwrap_or_default())
                .then_with(|| 0f64.partial_cmp(&f.fract()).unwrap_or(Ordering::Equal)),
            (Float(_), Int(_)) => other.cmp(self).reverse(),
        }
    }
    fn exceeds(&self, n: u64) -> bool {
        match self {
            Int(i) => i.abs() > n.into(),
            Float(f) => f.abs() > n as f64,
        }
    }
}
fn power(a: Number, b: Number) -> Result<Number> {
    if b.exceeds(4096) || (matches!(a, Int(_)) && a.exceeds(1_000_000) && b.float()? > 64.) {
        return error("Potencia demasiado grande.");
    }
    if let Int(base) = &a {
        if (base.bits() as f64 - 1.) * b.float()? > MAX_BITS as f64 {
            return error(BIG);
        }
        if let Int(exp) = &b
            && let Some(k) = exp.to_u32()
        {
            return Ok(Int(base.pow(k)));
        }
    }
    let (x, y) = (a.float()?, b.float()?);
    if x == 0. && y < 0. {
        return error("0.0 cannot be raised to a negative power");
    }
    let result = x.powf(y);
    if result.is_infinite() {
        return error("(34, 'Numerical result out of range')");
    }
    Ok(Float(result))
}
fn binary(a: Number, op: Op, b: Number) -> Result<Number> {
    if op == Op::Pow {
        return power(a, b);
    }
    if let (Int(x), Int(y)) = (&a, &b) {
        return Ok(Int(match op {
            Op::Add => x + y,
            Op::Sub => x - y,
            Op::Mult => x * y,
            Op::Div => {
                if y.is_zero() {
                    return error("division by zero");
                }
                // Pasar los operandos por f64 por separado pierde cifras y desborda en (10^400)/(10^400).
                let value = BigRational::new_raw(x.clone(), y.clone())
                    .to_f64()
                    .filter(|n| n.is_finite())
                    .ok_or_else(|| {
                        TagError::new("integer division result too large for a float")
                    })?;
                return Ok(Float(value));
            }
            Op::FloorDiv if y.is_zero() => return error("integer division or modulo by zero"),
            Op::Mod if y.is_zero() => return error("integer modulo by zero"),
            Op::FloorDiv => x.div_floor(y),
            Op::Mod => x.mod_floor(y),
            _ => return error(INVALID),
        }));
    }
    let (x, y) = (a.float()?, b.float()?);
    Ok(Float(match op {
        Op::Add => x + y,
        Op::Sub => x - y,
        Op::Mult => x * y,
        Op::Div if y == 0. => return error("float division by zero"),
        Op::Div => x / y,
        Op::Mod if y == 0. => return error("float modulo by zero"),
        Op::FloorDiv if y == 0. => return error("float floor division by zero"),
        Op::FloorDiv | Op::Mod => {
            // Como _float_div_mod de CPython: el resto tiene el signo del divisor.
            let mut rem = x % y;
            let mut div = (x - rem) / y;
            if rem != 0. && rem.is_sign_negative() != y.is_sign_negative() {
                rem += y;
                div -= 1.
            }
            if op == Op::Mod {
                if rem == 0. { 0f64.copysign(y) } else { rem }
            } else if div == 0. {
                0f64.copysign(x / y)
            } else {
                let floor = div.floor();
                floor + f64::from(div - floor > 0.5)
            }
        }
        _ => return error(INVALID),
    }))
}
fn round(value: &Number, digits: Option<&Number>) -> Result<Number> {
    let Some(d) = digits else {
        return match value {
            Int(_) => Ok(value.clone()),
            Float(f) => as_integer(f.round_ties_even()),
        };
    };
    if d.exceeds(MAX_BITS) {
        return error(BIG);
    }
    let n = d.int()?.to_i32().unwrap_or_default();
    if let Int(i) = value {
        if n >= 0 {
            return Ok(value.clone());
        }
        let base = BigInt::from(10).pow(n.unsigned_abs());
        let (mut q, r) = i.div_mod_floor(&base);
        let twice = r << 1;
        if twice > base || (twice == base && q.is_odd()) {
            q += 1
        }
        return Ok(Int(q * base));
    }
    let f = value.float()?;
    if n > 323 {
        return Ok(value.clone());
    }
    if n < -308 {
        return Ok(Float(0f64.copysign(f)));
    }
    if n >= 0 {
        return Ok(Float(format!("{:.*}", n as usize, f).parse().unwrap_or(f)));
    }
    let scale = BigInt::from(10).pow(n.unsigned_abs());
    let ratio = BigRational::from_float(f).ok_or_else(|| TagError::new(FINITE))? / scale.clone();
    let (mut q, r) = ratio.numer().div_mod_floor(ratio.denom());
    let twice: BigInt = r << 1;
    if &twice > ratio.denom() || (&twice == ratio.denom() && q.is_odd()) {
        q += 1
    }
    let result = (q * scale).to_f64().unwrap_or(f64::INFINITY);
    if !result.is_finite() {
        return error("rounded value too large to represent");
    }
    Ok(Float(result.copysign(f)))
}
fn as_integer(f: f64) -> Result<Number> {
    BigInt::from_f64(f)
        .map(Int)
        .ok_or_else(|| TagError::new(FINITE))
}
fn combinatorial(name: &str, args: &[Number]) -> Result<Number> {
    let a = &args[0];
    let b = args.get(1).unwrap_or(a);
    if name == "factorial" && (a.exceeds(170) || a.cmp(&Int(0.into())).is_lt())
        || name == "perm" && b.cmp(&Int(2048.into())).is_gt()
    {
        return error(BIG);
    }
    let n = a.int()?;
    let k = b.int()?;
    if n.is_negative() {
        if name == "perm" && args.len() == 1 {
            return error("factorial() not defined for negative values");
        }
        return error("n must be a non-negative integer");
    }
    if k.is_negative() {
        return error("k must be a non-negative integer");
    }
    if k > n {
        return Ok(Int(BigInt::zero()));
    }
    let comb = name == "comb";
    let k = if comb {
        k.clone().min(n - k)
    } else {
        k.clone()
    };
    if k > MAX_BITS.into() {
        return error(BIG);
    }
    let mut result = BigInt::one();
    // Se corta en cuanto supera el tope, antes de construir una permutación gigantesca.
    for i in 0..k.to_u32().unwrap_or_default() {
        result *= n - i;
        if comb {
            result /= i + 1
        }
        if result.bits() > MAX_BITS {
            return error(BIG);
        }
    }
    Ok(Int(result))
}

fn logarithm(a: &Number, base: u8) -> Result<f64> {
    let log = |x: f64| match base {
        2 => x.log2(),
        10 => x.log10(),
        _ => x.ln(),
    };
    if let Int(i) = a
        && i.is_positive()
        && i.bits() > 1023
    {
        let shift = i.bits() - 53;
        return Ok(log((i >> shift).to_f64().unwrap_or_default()) + shift as f64 * log(2.));
    }
    let x = a.float()?;
    if x <= 0. {
        return error(DOMAIN);
    }
    Ok(log(x))
}
const FUNCTIONS: &[&str] = &[
    "sqrt",
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "log",
    "log10",
    "log2",
    "exp",
    "abs",
    "round",
    "floor",
    "ceil",
    "min",
    "max",
    "degrees",
    "radians",
    "hypot",
    "gcd",
    "lcm",
    "comb",
    "perm",
    "factorial",
    "pow",
    "sum",
    "mean",
    "sinh",
    "cosh",
    "tanh",
];

fn call(name: &str, args: &[Number]) -> Result<Number> {
    let n = args.len();
    let wrong = |msg: String| Err(TagError::new(msg));
    match name {
        "sum" | "mean" => {
            let mut total = Int(0.into());
            let mut correction = 0.;
            for term in args {
                if matches!(total, Float(_)) || matches!(term, Float(_)) {
                    let (x, y) = (total.float()?, term.float()?);
                    let sum = x + y;
                    correction += if x.abs() >= y.abs() {
                        (x - sum) + y
                    } else {
                        (y - sum) + x
                    };
                    total = Float(sum)
                } else {
                    total = binary(total, Op::Add, term.clone())?
                }
            }
            if let Float(x) = &mut total
                && correction.is_finite()
            {
                *x += correction
            }
            return if name == "mean" {
                binary(total, Op::Div, Int(n.into()))
            } else {
                Ok(total)
            };
        }
        "min" | "max" => {
            if n == 0 {
                return wrong(format!("{name} expected at least 1 argument, got 0"));
            }
            let mut best = &args[0];
            if n == 1 {
                return wrong(format!(
                    "'{}' object is not iterable",
                    if matches!(best, Int(_)) {
                        "int"
                    } else {
                        "float"
                    }
                ));
            }
            for value in &args[1..] {
                if value.cmp(best)
                    == if name == "max" {
                        Ordering::Greater
                    } else {
                        Ordering::Less
                    }
                {
                    best = value
                }
            }
            return Ok(best.clone());
        }
        "hypot" => {
            let mut length = 0f64;
            for a in args {
                length = length.hypot(a.float()?)
            }
            return Ok(Float(length));
        }
        "gcd" | "lcm" => {
            let mut value = BigInt::from(u8::from(name == "lcm"));
            for a in args {
                let b = a.int()?;
                value = if name == "gcd" {
                    value.gcd(b)
                } else {
                    value.lcm(b)
                }
            }
            return Ok(Int(value));
        }
        "log" => {
            if n == 0 {
                return error("log expected at least 1 argument, got 0");
            }
            if n > 2 {
                return wrong(format!("log expected at most 2 arguments, got {n}"));
            }
            let mut x = logarithm(&args[0], 0)?;
            if n == 2 {
                let base = logarithm(&args[1], 0)?;
                if base == 0. {
                    return error("float division by zero");
                }
                x /= base
            }
            return Ok(Float(x));
        }
        "perm" | "comb" | "round" | "pow" | "factorial" => {
            let (label, first, second, required, cap) = match name {
                "perm" => ("_perm", "n", "k", 1, 2),
                "comb" => ("_comb", "n", "k", 2, 2),
                "round" => ("_round", "value", "digits", 1, 2),
                "pow" => ("<lambda>", "a", "b", 2, 2),
                _ => ("<lambda>", "n", "", 1, 1),
            };
            if n < required {
                if n == 0 && required == 2 {
                    return wrong(format!(
                        "{label}() missing 2 required positional arguments: '{first}' and '{second}'"
                    ));
                }
                return wrong(format!(
                    "{label}() missing 1 required positional argument: '{}'",
                    if n == 0 { first } else { second }
                ));
            }
            if n > cap {
                let expected = if required != cap {
                    "from 1 to 2 positional arguments"
                } else if cap == 1 {
                    "1 positional argument"
                } else {
                    "2 positional arguments"
                };
                return wrong(format!("{label}() takes {expected} but {n} were given"));
            }
            return match name {
                "pow" => power(args[0].clone(), args[1].clone()),
                "round" => round(&args[0], args.get(1)),
                _ => combinatorial(name, args),
            };
        }
        _ => (),
    }
    if n != 1 {
        return wrong(format!(
            "{}{name}() takes exactly one argument ({n} given)",
            if name == "abs" { "" } else { "math." }
        ));
    }
    let a = &args[0];
    if name == "abs" {
        return Ok(match a {
            Int(i) => Int(i.abs()),
            Float(x) => Float(x.abs()),
        });
    }
    if name == "log10" || name == "log2" {
        return Ok(Float(logarithm(a, if name == "log10" { 10 } else { 2 })?));
    }
    if matches!(name, "floor" | "ceil") && matches!(a, Int(_)) {
        return Ok(a.clone());
    }
    let x = a.float()?;
    let y = match name {
        "floor" => return as_integer(x.floor()),
        "ceil" => return as_integer(x.ceil()),
        "sqrt" => x.sqrt(),
        "sin" => x.sin(),
        "cos" => x.cos(),
        "tan" => x.tan(),
        "asin" => x.asin(),
        "acos" => x.acos(),
        "atan" => x.atan(),
        "exp" => x.exp(),
        "sinh" => x.sinh(),
        "cosh" => x.cosh(),
        "tanh" => x.tanh(),
        "degrees" => x.to_degrees(),
        "radians" => x.to_radians(),
        _ => return error(INVALID),
    };
    if y.is_nan() {
        return error(DOMAIN);
    }
    if y.is_infinite() {
        return error("math range error");
    }
    Ok(Float(y))
}
fn evaluate(expr: &Expr) -> Result<Number> {
    let value = match expr {
        Expr::Constant(c) => match &c.value {
            Constant::Bool(_) => return error("Solo números."),
            Constant::Int(i) => Int(i.clone()),
            Constant::Float(x) => Float(*x),
            _ => return error(INVALID),
        },
        Expr::Name(n) => Float(match n.id.as_str() {
            "pi" => PI,
            "tau" => TAU,
            "e" => E,
            _ => return error(INVALID),
        }),
        Expr::UnaryOp(u) if matches!(u.op, UnaryOp::UAdd | UnaryOp::USub) => {
            let value = evaluate(&u.operand)?;
            if u.op == UnaryOp::UAdd {
                value
            } else {
                match value {
                    Int(i) => Int(-i),
                    Float(f) => Float(-f),
                }
            }
        }
        Expr::BinOp(bin) => binary(evaluate(&bin.left)?, bin.op, evaluate(&bin.right)?)?,
        Expr::Call(c) if c.keywords.is_empty() && c.args.len() <= 4 => {
            let Expr::Name(id) = &*c.func else {
                return error(INVALID);
            };
            if !FUNCTIONS.contains(&id.id.as_str()) {
                return error(INVALID);
            }
            let args = c.args.iter().map(evaluate).collect::<Result<Vec<_>>>()?;
            call(id.id.as_str(), &args)?
        }
        _ => return error(INVALID),
    };
    value.checked()
}

fn syntax_error(source: &str) -> TagError {
    let mut stack = Vec::new();
    let mut line = 1;
    let error = |msg: &str, n: usize| TagError::new(format!("{msg} (<unknown>, line {n})"));
    for c in source.chars() {
        match c {
            '(' | '[' | '{' => stack.push((c, line)),
            ')' | ']' | '}' => {
                let Some((left, _)) = stack.pop() else {
                    return error(&format!("unmatched '{c}'"), line);
                };
                if !matches!((left, c), ('(', ')') | ('[', ']') | ('{', '}')) {
                    return error(
                        &format!(
                            "closing parenthesis '{c}' does not match opening parenthesis '{left}'"
                        ),
                        line,
                    );
                }
            }
            '\n' if stack.is_empty() => return error("invalid syntax", line),
            '\n' => line += 1,
            c if !c.is_ascii() && !c.is_alphabetic() => {
                return error(
                    &format!("invalid character '{c}' (U+{:04X})", c as u32),
                    line,
                );
            }
            _ => (),
        }
    }
    if let Some((c, n)) = stack.last() {
        return error(&format!("'{c}' was never closed"), *n);
    }
    let msg = if source.starts_with('0') && source.bytes().all(|b| b.is_ascii_digit()) {
        "leading zeros in decimal integer literals are not permitted; use an 0o prefix for octal integers"
    } else if source.starts_with("0x") || source.starts_with("0X") {
        "invalid hexadecimal literal"
    } else if source.starts_with("0b") || source.starts_with("0B") {
        "invalid binary literal"
    } else if source.starts_with("0o") || source.starts_with("0O") {
        "invalid octal literal"
    } else if source
        .as_bytes()
        .windows(2)
        .any(|w| w[0].is_ascii_digit() && (w[1].is_ascii_alphabetic() || w[1] == b'_'))
    {
        "invalid decimal literal"
    } else {
        "invalid syntax"
    };
    error(msg, line)
}
pub fn calculate(expression: &str) -> Result<String> {
    let expression = expression.trim_matches(space);
    if expression.is_empty() || expression.chars().nth(200).is_some() {
        return error("Expresión vacía o demasiado larga.");
    }
    // El circunflejo debe tener la precedencia y asociatividad de **.
    if expression.contains('\0') {
        return error("source code string cannot contain null bytes");
    }
    let source = expression.replace('^', "**");
    // RustPython admite nombres compuestos solo por emoji. CPython los
    // rechaza al tokenizar, pero sí pueden aparecer en cadenas y comentarios.
    if !source.is_ascii() && rustpython_parser::lexer::lex(&source, rustpython_parser::Mode::Expression)
        .flatten().any(|(tok,_)|matches!(tok,rustpython_parser::Tok::Name{name} if name.starts_with(|c:char|!c.is_ascii()&&!c.is_alphabetic()))) {
        return Err(syntax_error(&source))
    }
    let node = Expr::parse(&source, "<unknown>").map_err(|_| syntax_error(&source))?;
    Ok(match evaluate(&node)? {
        Int(i) => describe_integer(&i),
        Float(f) if f.fract() == 0. && f.abs() < 1e15 => (f as i64).to_string(),
        Float(f) => general(f, 12),
    })
}
pub fn describe_integer(i: &BigInt) -> String {
    let number = i.to_string();
    let sign = if i.is_negative() { "-" } else { "" };
    let digits = &number[sign.len()..];
    let len = digits.len();
    if len <= 12 {
        return number;
    }
    format!(
        "{number} (≈ {sign}{}.{}×10^{}, {len} cifras)",
        &digits[..1],
        &digits[1..5],
        len - 1
    )
}
pub const WEEKDAYS: [&str; 7] = [
    "lunes",
    "martes",
    "miércoles",
    "jueves",
    "viernes",
    "sábado",
    "domingo",
];
pub const LIMA: Tz = chrono_tz::America::Lima;
fn weekday(t: &impl Datelike) -> &'static str {
    WEEKDAYS[t.weekday().num_days_from_monday() as usize]
}
pub fn stamp<T: TimeZone>(moment: DateTime<T>, seconds: bool, zone: bool) -> String
where
    T::Offset: std::fmt::Display,
{
    let mut out = moment
        .format(if seconds {
            "%-Y-%m-%d %H:%M:%S"
        } else {
            "%-Y-%m-%d %H:%M"
        })
        .to_string();
    if zone {
        out.push(' ');
        out.push_str(&moment.format("%Z").to_string())
    }
    format!("{out} ({})", weekday(&moment))
}
pub fn local_now() -> String {
    local_now_at(Utc::now())
}
pub fn local_now_at(now: DateTime<Utc>) -> String {
    format!(
        "{} en Lima, {} UTC",
        stamp(now.with_timezone(&LIMA), false, false),
        now.format("%H:%M")
    )
}
pub fn current_time(zone: &str, now: DateTime<Utc>) -> String {
    match or(zone, "UTC").parse::<Tz>() {
        Ok(tz) => stamp(now.with_timezone(&tz), true, true),
        Err(_) => format!("Error: zona horaria desconocida «{zone}»."),
    }
}
fn iso_local(t: &str) -> Option<NaiveDateTime> {
    use regex::Regex;
    use std::sync::LazyLock;
    // Las anchuras de Python son estrictas. Chrono acepta «2026-1-2».
    static ISO: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?:^([0-9]{4}(?:-[0-9]{2}-[0-9]{2}|[0-9]{4}|-W[0-9]{2}(?:-[1-7])?|W[0-9]{2}[1-7]?)))",
        r"(?:(?s:.)([0-9]{2}(?::[0-9]{2}(?::[0-9]{2})?|[0-9]{2}(?:[0-9]{2})?)?)",
        r"(?:[.,]([0-9]+))?(?:Z|[+-]([0-9]{2}(?::[0-9]{2}(?::[0-9]{2})?|[0-9]{2}(?:[0-9]{2})?)?)(?:[.,][0-9]+)?)?)?$"
    )).expect("patrón ISO fijo")
    });
    let m = ISO.captures(t)?;
    let day = &m[1];
    let date = if day.contains('W') {
        let mut code = day.replace('-', "");
        if code.len() == 7 {
            code.push('1')
        }
        NaiveDate::parse_from_str(&code, "%GW%V%u").ok()?
    } else {
        NaiveDate::parse_from_str(
            day,
            if day.contains('-') {
                "%Y-%m-%d"
            } else {
                "%Y%m%d"
            },
        )
        .ok()?
    };
    let clock = |i: usize| -> Option<(u32, u32, u32)> {
        let Some(part) = m.get(i) else {
            return Some((0, 0, 0));
        };
        let mut fields = part.as_str().bytes().filter(u8::is_ascii_digit);
        let mut pair = || {
            let a = fields.next().unwrap_or(b'0') - b'0';
            let b = fields.next().unwrap_or(b'0') - b'0';
            u32::from(a) * 10 + u32::from(b)
        };
        Some((pair(), pair(), pair()))
    };
    let (h, min, sec) = clock(2)?;
    let (zh, zm, zs) = clock(4)?;
    if zh * 3600 + zm * 60 + zs >= 86400 {
        return None;
    }
    let mut micros = 0;
    if let Some(fraction) = m.get(3) {
        for d in fraction
            .as_str()
            .bytes()
            .chain(std::iter::repeat(b'0'))
            .take(6)
        {
            micros = micros * 10 + u32::from(d - b'0');
        }
    }
    date.and_hms_micro_opt(h, min, sec, micros)
}

fn parse_date(value: &Value, now: DateTime<Utc>) -> Result<NaiveDateTime> {
    let text = if truth(value) {
        str_value(value)
    } else {
        String::new()
    };
    let t = text.trim_matches(space);
    if matches!(t.to_lowercase().as_str(), "hoy" | "today" | "now" | "ahora") {
        return Ok(now.with_timezone(&LIMA).date_naive().into());
    }
    // fromisoformat(...).replace(tzinfo=UTC) conserva la hora de pared.
    let result = iso_local(t);
    result
        .filter(|t| (1..=9999).contains(&t.year()))
        .ok_or_else(|| TagError::new(format!("Fecha inválida «{t}»: usa AAAA-MM-DD.")))
}
pub fn date_math(args: &Value) -> Result<String> {
    date_math_at(args, Utc::now())
}
pub fn date_math_at(args: &Value, now: DateTime<Utc>) -> Result<String> {
    let start = parse_date(&args["start"], now)?;
    if !args["end"].is_null() && args["end"] != "" {
        let end = parse_date(&args["end"], now)?;
        let days = (end - start)
            .num_microseconds()
            .unwrap_or_default()
            .div_euclid(86_400_000_000);
        let sign = if days >= 0 { "faltan" } else { "pasaron" };
        let n = days.abs();
        return Ok(format!(
            "{} ({}) → {} ({}): {sign} {n} días ({} semanas y {} días).",
            start.format("%-Y-%m-%d"),
            weekday(&start),
            end.format("%-Y-%m-%d"),
            weekday(&end),
            n / 7,
            n % 7
        ));
    }
    let days = integer(&args["days"]).ok_or_else(|| {
        TagError::new("Indica `end` (otra fecha) o `days` (días a sumar o restar).")
    })?;
    if days.unsigned_abs() > 365000 {
        return error("Demasiados días.");
    }
    let result = start + TimeDelta::days(days);
    if !(1..=9999).contains(&result.year()) {
        return error("date value out of range");
    }
    Ok(format!(
        "{} {} {} días = {} ({}).",
        start.format("%-Y-%m-%d"),
        if days >= 0 { "+" } else { "-" },
        days.abs(),
        result.format("%-Y-%m-%d"),
        weekday(&result)
    ))
}
