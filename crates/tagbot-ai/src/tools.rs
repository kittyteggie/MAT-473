//! Port de tagbot/chat/tools.py.
use regex::Regex;
use std::sync::LazyLock;
pub const CASE_SENSITIVE: [&str; 13] = [
    "B", "GB", "Gb", "KB", "Kb", "KiB", "MB", "Mb", "MiB", "b", "kB", "m", "mi",
];
pub static DICE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?i)^\s*(\d{0,3})\s*d\s*(\d{1,4})\s*(?:([+-])\s*(\d{1,5}))?\s*$"##)
        .expect("patrón fijo")
});
pub static UNITS: LazyLock<std::collections::HashMap<&str, (&str, f64)>> = LazyLock::new(|| {
    std::collections::HashMap::from([
        ("mm", ("longitud", 0.001)),
        ("milímetro", ("longitud", 0.001)),
        ("milimetro", ("longitud", 0.001)),
        ("millimeter", ("longitud", 0.001)),
        ("cm", ("longitud", 0.01)),
        ("centímetro", ("longitud", 0.01)),
        ("centimetro", ("longitud", 0.01)),
        ("centimeter", ("longitud", 0.01)),
        ("m", ("longitud", 1.0)),
        ("metro", ("longitud", 1.0)),
        ("meter", ("longitud", 1.0)),
        ("metre", ("longitud", 1.0)),
        ("km", ("longitud", 1000.0)),
        ("kilómetro", ("longitud", 1000.0)),
        ("kilometro", ("longitud", 1000.0)),
        ("kilometer", ("longitud", 1000.0)),
        ("in", ("longitud", 0.0254)),
        ("inch", ("longitud", 0.0254)),
        ("pulgada", ("longitud", 0.0254)),
        ("\"", ("longitud", 0.0254)),
        ("ft", ("longitud", 0.3048)),
        ("foot", ("longitud", 0.3048)),
        ("feet", ("longitud", 0.3048)),
        ("pie", ("longitud", 0.3048)),
        ("pies", ("longitud", 0.3048)),
        ("'", ("longitud", 0.3048)),
        ("yd", ("longitud", 0.9144)),
        ("yard", ("longitud", 0.9144)),
        ("yarda", ("longitud", 0.9144)),
        ("mi", ("longitud", 1609.344)),
        ("mile", ("longitud", 1609.344)),
        ("milla", ("longitud", 1609.344)),
        ("nmi", ("longitud", 1852.0)),
        ("milla náutica", ("longitud", 1852.0)),
        ("milla nautica", ("longitud", 1852.0)),
        ("nautical mile", ("longitud", 1852.0)),
        ("ly", ("longitud", 9460730472580800.0)),
        ("año luz", ("longitud", 9460730472580800.0)),
        ("light year", ("longitud", 9460730472580800.0)),
        ("au", ("longitud", 149597870700.0)),
        ("ua", ("longitud", 149597870700.0)),
        ("mg", ("masa", 1e-06)),
        ("miligramo", ("masa", 1e-06)),
        ("g", ("masa", 0.001)),
        ("gramo", ("masa", 0.001)),
        ("gram", ("masa", 0.001)),
        ("kg", ("masa", 1.0)),
        ("kilo", ("masa", 1.0)),
        ("kilogramo", ("masa", 1.0)),
        ("kilogram", ("masa", 1.0)),
        ("t", ("masa", 1000.0)),
        ("tonelada", ("masa", 1000.0)),
        ("tonne", ("masa", 1000.0)),
        ("ton", ("masa", 1000.0)),
        ("oz", ("masa", 0.028349523125)),
        ("onza", ("masa", 0.028349523125)),
        ("ounce", ("masa", 0.028349523125)),
        ("lb", ("masa", 0.45359237)),
        ("lbs", ("masa", 0.45359237)),
        ("libra", ("masa", 0.45359237)),
        ("pound", ("masa", 0.45359237)),
        ("st", ("masa", 6.35029318)),
        ("stone", ("masa", 6.35029318)),
        ("ml", ("volumen", 0.001)),
        ("mililitro", ("volumen", 0.001)),
        ("milliliter", ("volumen", 0.001)),
        ("cl", ("volumen", 0.01)),
        ("centilitro", ("volumen", 0.01)),
        ("l", ("volumen", 1.0)),
        ("litro", ("volumen", 1.0)),
        ("liter", ("volumen", 1.0)),
        ("litre", ("volumen", 1.0)),
        ("m3", ("volumen", 1000.0)),
        ("m³", ("volumen", 1000.0)),
        ("metro cúbico", ("volumen", 1000.0)),
        ("tsp", ("volumen", 0.00492892159375)),
        ("cucharadita", ("volumen", 0.00492892159375)),
        ("teaspoon", ("volumen", 0.00492892159375)),
        ("tbsp", ("volumen", 0.01478676478125)),
        ("cucharada", ("volumen", 0.01478676478125)),
        ("tablespoon", ("volumen", 0.01478676478125)),
        ("cup", ("volumen", 0.2365882365)),
        ("taza", ("volumen", 0.2365882365)),
        ("floz", ("volumen", 0.0295735295625)),
        ("fl oz", ("volumen", 0.0295735295625)),
        ("onza líquida", ("volumen", 0.0295735295625)),
        ("pt", ("volumen", 0.473176473)),
        ("pint", ("volumen", 0.473176473)),
        ("pinta", ("volumen", 0.473176473)),
        ("qt", ("volumen", 0.946352946)),
        ("quart", ("volumen", 0.946352946)),
        ("gal", ("volumen", 3.785411784)),
        ("galón", ("volumen", 3.785411784)),
        ("galon", ("volumen", 3.785411784)),
        ("gallon", ("volumen", 3.785411784)),
        ("mm2", ("área", 1e-06)),
        ("mm²", ("área", 1e-06)),
        ("cm2", ("área", 0.0001)),
        ("cm²", ("área", 0.0001)),
        ("m2", ("área", 1.0)),
        ("m²", ("área", 1.0)),
        ("km2", ("área", 1000000.0)),
        ("km²", ("área", 1000000.0)),
        ("ha", ("área", 10000.0)),
        ("hectárea", ("área", 10000.0)),
        ("hectarea", ("área", 10000.0)),
        ("hectare", ("área", 10000.0)),
        ("acre", ("área", 4046.8564224)),
        ("acres", ("área", 4046.8564224)),
        ("ft2", ("área", 0.09290304)),
        ("ft²", ("área", 0.09290304)),
        ("sqft", ("área", 0.09290304)),
        ("in2", ("área", 0.00064516)),
        ("in²", ("área", 0.00064516)),
        ("mi2", ("área", 2589988.110336)),
        ("mi²", ("área", 2589988.110336)),
        ("m/s", ("velocidad", 1.0)),
        ("mps", ("velocidad", 1.0)),
        ("km/h", ("velocidad", 0.2777777777777778)),
        ("kmh", ("velocidad", 0.2777777777777778)),
        ("kph", ("velocidad", 0.2777777777777778)),
        ("mph", ("velocidad", 0.44704)),
        ("kn", ("velocidad", 0.5144444444444445)),
        ("kt", ("velocidad", 0.5144444444444445)),
        ("nudo", ("velocidad", 0.5144444444444445)),
        ("knot", ("velocidad", 0.5144444444444445)),
        ("ft/s", ("velocidad", 0.3048)),
        ("fps", ("velocidad", 0.3048)),
        ("c", ("velocidad", 299792458.0)),
        ("luz", ("velocidad", 299792458.0)),
        ("ms", ("tiempo", 0.001)),
        ("milisegundo", ("tiempo", 0.001)),
        ("s", ("tiempo", 1.0)),
        ("seg", ("tiempo", 1.0)),
        ("segundo", ("tiempo", 1.0)),
        ("second", ("tiempo", 1.0)),
        ("min", ("tiempo", 60.0)),
        ("minuto", ("tiempo", 60.0)),
        ("minute", ("tiempo", 60.0)),
        ("h", ("tiempo", 3600.0)),
        ("hr", ("tiempo", 3600.0)),
        ("hora", ("tiempo", 3600.0)),
        ("hour", ("tiempo", 3600.0)),
        ("d", ("tiempo", 86400.0)),
        ("día", ("tiempo", 86400.0)),
        ("dia", ("tiempo", 86400.0)),
        ("day", ("tiempo", 86400.0)),
        ("sem", ("tiempo", 604800.0)),
        ("semana", ("tiempo", 604800.0)),
        ("week", ("tiempo", 604800.0)),
        ("wk", ("tiempo", 604800.0)),
        ("mes", ("tiempo", 2629746.0)),
        ("month", ("tiempo", 2629746.0)),
        ("año", ("tiempo", 31556952.0)),
        ("ano", ("tiempo", 31556952.0)),
        ("year", ("tiempo", 31556952.0)),
        ("yr", ("tiempo", 31556952.0)),
        ("bit", ("datos", 0.125)),
        ("b", ("datos", 0.125)),
        ("B", ("datos", 1.0)),
        ("byte", ("datos", 1.0)),
        ("KB", ("datos", 1000.0)),
        ("kB", ("datos", 1000.0)),
        ("MB", ("datos", 1000000.0)),
        ("GB", ("datos", 1000000000.0)),
        ("TB", ("datos", 1000000000000.0)),
        ("PB", ("datos", 1000000000000000.0)),
        ("KiB", ("datos", 1024.0)),
        ("MiB", ("datos", 1048576.0)),
        ("GiB", ("datos", 1073741824.0)),
        ("TiB", ("datos", 1099511627776.0)),
        ("Kb", ("datos", 125.0)),
        ("kbit", ("datos", 125.0)),
        ("Mb", ("datos", 125000.0)),
        ("mbit", ("datos", 125000.0)),
        ("Gb", ("datos", 125000000.0)),
        ("gbit", ("datos", 125000000.0)),
        ("j", ("energía", 1.0)),
        ("julio", ("energía", 1.0)),
        ("joule", ("energía", 1.0)),
        ("kj", ("energía", 1000.0)),
        ("cal", ("energía", 4.184)),
        ("caloría", ("energía", 4.184)),
        ("caloria", ("energía", 4.184)),
        ("kcal", ("energía", 4184.0)),
        ("wh", ("energía", 3600.0)),
        ("kwh", ("energía", 3600000.0)),
        ("ev", ("energía", 1.602176634e-19)),
        ("btu", ("energía", 1055.05585262)),
        ("pa", ("presión", 1.0)),
        ("kpa", ("presión", 1000.0)),
        ("bar", ("presión", 100000.0)),
        ("mbar", ("presión", 100.0)),
        ("atm", ("presión", 101325.0)),
        ("psi", ("presión", 6894.757293168)),
        ("mmhg", ("presión", 133.322387415)),
        ("w", ("potencia", 1.0)),
        ("vatio", ("potencia", 1.0)),
        ("watt", ("potencia", 1.0)),
        ("kw", ("potencia", 1000.0)),
        ("mw", ("potencia", 1000000.0)),
        ("hp", ("potencia", 745.69987158227)),
        ("cv", ("potencia", 745.69987158227)),
        ("caballo", ("potencia", 745.69987158227)),
        ("deg", ("ángulo", 1.0)),
        ("°", ("ángulo", 1.0)),
        ("grado", ("ángulo", 1.0)),
        ("degree", ("ángulo", 1.0)),
        ("rad", ("ángulo", 57.29577951308232)),
        ("radián", ("ángulo", 57.29577951308232)),
        ("radian", ("ángulo", 57.29577951308232)),
        ("grad", ("ángulo", 0.9)),
    ])
});
fn temperature(s: &str) -> Option<&'static str> {
    match s {
        "c" => Some("C"),
        "°c" => Some("C"),
        "celsius" => Some("C"),
        "centígrado" => Some("C"),
        "centigrado" => Some("C"),
        "f" => Some("F"),
        "°f" => Some("F"),
        "fahrenheit" => Some("F"),
        "k" => Some("K"),
        "kelvin" => Some("K"),
        _ => None,
    }
}
use crate::py::*;
use chrono::{DateTime, Utc};
use serde_json::Value;
use tagbot_core::{Result, TagError};
use tagbot_py::Random;

pub fn find_unit(name: &str) -> Option<(&'static str, f64)> {
    let name = name.trim_matches(space);
    if let Some(unit) = UNITS.get(name) {
        return Some(*unit);
    }
    let lower = name.to_lowercase();
    let plural = ["es", "s"]
        .into_iter()
        .filter_map(|end| lower.strip_suffix(end))
        .find(|stem| stem.ends_with(|c: char| c.is_ascii_lowercase() || c == 'ñ'));
    std::iter::once(lower.as_str())
        .chain(plural)
        .filter(|n| !CASE_SENSITIVE.contains(n))
        .find_map(|n| UNITS.get(n).copied())
}
pub fn number_text(x: f64) -> String {
    if x == 0. {
        "0".into()
    } else if x.abs() >= 1e15 || x.abs() < 1e-6 {
        scientific(x)
    } else {
        general(x, 10)
    }
}
pub fn convert_units(args: &Value) -> Result<String> {
    let v = &args["value"];
    let value = match v {
        Value::Bool(b) => u8::from(*b) as f64,
        Value::String(t) => tagbot_core::config::parse_float(t)
            .filter(|_| valid_separators(t))
            .ok_or_else(|| TagError::new(format!("could not convert string to float: '{t}'")))?,
        _ => v.as_f64().ok_or_else(|| {
            TagError::new(format!(
                "float() argument must be a string or a real number, not '{}'",
                if v.is_array() {
                    "list"
                } else if v.is_object() {
                    "dict"
                } else {
                    "NoneType"
                }
            ))
        })?,
    };
    let source = s(&args["from"]).trim_matches(space);
    let target = s(&args["to"]).trim_matches(space);
    let start = number_text(value);
    if let (Some(hot), Some(cold)) = (
        temperature(&source.to_lowercase()),
        temperature(&target.to_lowercase()),
    ) {
        let c = match hot {
            "F" => (value - 32.) * 5. / 9.,
            "K" => value - 273.15,
            _ => value,
        };
        let result = match cold {
            "F" => c * 9. / 5. + 32.,
            "K" => c + 273.15,
            _ => c,
        };
        return Ok(format!("{start} °{hot} = {} °{cold}", number_text(result)).replace("°K", "K"));
    }
    let (a, b) = (find_unit(source), find_unit(target));
    let (Some((kind, factor)), Some((other, divisor))) = (a, b) else {
        let missing = if a.is_none() { source } else { target };
        return Ok(format!(
            "Error: no conozco la unidad «{missing}». Para monedas usa web_search."
        ));
    };
    if kind != other {
        return Ok(format!(
            "Error: no se puede pasar de {kind} ({source}) a {other} ({target})."
        ));
    }
    Ok(format!(
        "{start} {source} = {} {target}",
        number_text(value * factor / divisor)
    ))
}
pub fn random_pick(args: &Value, generator: Option<&mut Random>) -> Result<String> {
    let mut owned;
    let rng = match generator {
        Some(r) => r,
        None => {
            owned = Random::from_u64(rand::random());
            &mut owned
        }
    };
    let int = |key: &str, default| match args.get(key) {
        None => Ok(default),
        Some(v) => integer(v).ok_or_else(|| {
            TagError::new(format!(
                "invalid literal for int() with base 10: '{}'",
                str_value(v)
            ))
        }),
    };
    let kind = s(&args["kind"]).to_lowercase();
    match kind.as_str() {
        "coin" => return Ok((*rng.choice(&["cara", "cruz"])).into()),
        "dice" => {
            let Some(m) = DICE.captures(or(s(&args["dice"]), "1d6")) else {
                return Ok("Error: usa la notación de dados, por ejemplo 2d6+3.".into());
            };
            let count = or(&m[1], "1").parse::<usize>().unwrap_or_default();
            let sides = m[2].parse::<i64>().unwrap_or_default();
            if !(1..=100).contains(&count) || !(2..=1000).contains(&sides) {
                return Ok("Error: de 1 a 100 dados de 2 a 1000 caras.".into());
            }
            let rolls = (0..count)
                .map(|_| rng.randint(1, sides))
                .collect::<Vec<_>>();
            let mut total = rolls.iter().sum::<i64>();
            let mut extra = String::new();
            if m.get(3).is_some() {
                total +=
                    if &m[3] == "-" { -1 } else { 1 } * m[4].parse::<i64>().unwrap_or_default();
                extra = format!(" {} {}", &m[3], &m[4])
            }
            return Ok(format!("{count}d{sides}{extra}: {rolls:?} → total {total}"));
        }
        "number" => {
            let (mut lo, mut hi) = (int("min", 1)?, int("max", 100)?);
            if lo > hi {
                std::mem::swap(&mut lo, &mut hi)
            }
            let width = hi as i128 - lo as i128 + 1;
            let delta = if width > u64::MAX as i128 {
                rng.getrandbits(64)
            } else {
                rng.randbelow(width as u64)
            };
            return Ok((lo as i128 + delta as i128).to_string());
        }
        _ => (),
    }
    let mut options = as_list(&args["options"])
        .iter()
        .map(str_value)
        .filter(|o| !o.trim_matches(space).is_empty())
        .take(100)
        .map(|o| first(&o, 200).to_owned())
        .collect::<Vec<_>>();
    if kind == "shuffle" {
        if options.is_empty() {
            return Ok("Error: faltan las opciones.".into());
        }
        rng.shuffle(&mut options);
        return Ok(options
            .iter()
            .enumerate()
            .map(|(i, o)| format!("{}. {o}", i + 1))
            .collect::<Vec<_>>()
            .join(" · "));
    }
    if options.is_empty() {
        return Ok("Error: faltan las opciones entre las que elegir.".into());
    }
    let count = if truth(&args["count"]) {
        int("count", 1)?.clamp(1, options.len() as i64) as usize
    } else {
        1
    };
    Ok(rng.sample(&options, count).join(" · "))
}
pub fn when(moment: Option<DateTime<Utc>>) -> String {
    when_at(moment, Utc::now())
}
pub fn when_at(moment: Option<DateTime<Utc>>, now: DateTime<Utc>) -> String {
    let Some(t) = moment else { return "?".into() };
    format!(
        "{} (hace {} días)",
        t.format("%-Y-%m-%d"),
        (now - t)
            .num_microseconds()
            .unwrap_or_default()
            .div_euclid(86_400_000_000)
    )
}
