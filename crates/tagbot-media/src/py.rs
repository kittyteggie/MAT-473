//! Port de tagbot/media.py: convenciones numéricas y de espacio de Python.
use std::borrow::Cow;
use unicode_general_category::{GeneralCategory, get_general_category};

pub fn space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\x1c'..='\x1f')
}
pub fn strip(s: &str) -> &str {
    s.trim_matches(space)
}
pub fn digits(s: &str) -> Cow<'_, str> {
    if s.is_ascii() {
        return Cow::Borrowed(s);
    }
    s.chars()
        .map(|c| {
            let decimal = |c| get_general_category(c) == GeneralCategory::DecimalNumber;
            if c.is_ascii() || !decimal(c) {
                return c;
            }
            let mut start = c as u32;
            while start > 0 && char::from_u32(start - 1).is_some_and(decimal) {
                start -= 1;
            }
            (b'0' + ((c as u32 - start) % 10) as u8) as char
        })
        .collect::<String>()
        .into()
}
pub fn float(text: &str) -> Option<f64> {
    let s = digits(text.trim());
    if !s.contains('_') {
        return s.parse().ok();
    }
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'_'
            && (i == 0
                || !bytes[i - 1].is_ascii_digit()
                || !bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            return None;
        }
    }
    s.replace('_', "").parse().ok()
}
/// Seis cifras significativas y exponente de dos dígitos, como «:g».
pub fn g(x: f64) -> String {
    if !x.is_finite() {
        return tagbot_py::float_repr(x);
    }
    let scientific = format!("{x:.5e}");
    let Some((mantissa, exp)) = scientific.split_once('e') else {
        return scientific;
    };
    let exp: i32 = exp.parse().unwrap_or(0);
    let trim = |s: &str| s.trim_end_matches('0').trim_end_matches('.').to_owned();
    if !(-4..6).contains(&exp) {
        return format!("{}e{exp:+03}", trim(mantissa));
    }
    let decimals = (5 - exp) as usize;
    let s = format!("{x:.decimals$}");
    if decimals == 0 { s } else { trim(&s) }
}
