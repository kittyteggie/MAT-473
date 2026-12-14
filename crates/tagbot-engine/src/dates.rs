//! Fechas de functions.py: datetime.fromisoformat y email.utils.parsedate_to_datetime.
use crate::py;
use chrono::{NaiveDate, Weekday};
use regex::Regex;
use std::sync::LazyLock;

pub fn parse_timestamp(value: &str, now: f64) -> Option<f64> {
    let value = py::strip(value);
    let lower = value.to_lowercase();
    let day = match lower.as_str() {
        "now" | "ahora" => return Some(now),
        "today" | "hoy" => Some(0.0),
        "tomorrow" | "mañana" => Some(1.0),
        "yesterday" | "ayer" => Some(-1.0),
        _ => None,
    };
    if let Some(day) = day {
        return Some(((now / 86400.0).floor() + day) * 86400.0);
    }
    static REL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:in\s+)?([+-]?\d+(?:\.\d+)?)\s*(seconds?|minutes?|hours?|days?|weeks?)(?:\s+(ago))?$").expect("tiempo relativo")
    });
    if let Some(c) = REL.captures(&lower) {
        let mult = match c[2].trim_end_matches('s') {
            "second" => 1.0,
            "minute" => 60.0,
            "hour" => 3600.0,
            "day" => 86400.0,
            _ => 604800.0,
        };
        return Some(now + py::float(&c[1])? * mult * if c.get(3).is_some() { -1.0 } else { 1.0 });
    }
    iso(value).or_else(|| email(value))
}
fn time_parts(s: &str) -> Option<(u32, u32, u32, u32)> {
    let (time, frac) = s.split_once(['.', ',']).unwrap_or((s, ""));
    let (h, m, sec) = match time.len() {
        2 => (time, "00", "00"),
        4 => (time.get(..2)?, time.get(2..)?, "00"),
        6 => (time.get(..2)?, time.get(2..4)?, time.get(4..)?),
        5 | 8 => {
            let mut it = time.split(':');
            (it.next()?, it.next()?, it.next().unwrap_or("00"))
        }
        _ => return None,
    };
    if [h, m, sec].iter().any(|v| v.len() != 2) {
        return None;
    }
    let mic = if frac.is_empty() {
        0
    } else {
        let n = frac.len().min(6);
        frac.get(..n)?.parse::<u32>().ok()? * 10u32.pow(6 - n as u32)
    };
    Some((h.parse().ok()?, m.parse().ok()?, sec.parse().ok()?, mic))
}
fn iso(value: &str) -> Option<f64> {
    static FORMAT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?s)^([0-9]{4})(-[0-9]{2}-[0-9]{2}|[0-9]{4}|-W[0-9]{2}(?:-[1-7])?|W[0-9]{2}[1-7]?)",
            r"(?:.([0-9]{2}(?::?[0-9]{2}(?::?[0-9]{2})?)?(?:[.,][0-9]+)?)",
            r"(?:Z|([+-])([0-9]{2}(?::?[0-9]{2}(?::?[0-9]{2})?)?(?:[.,][0-9]+)?))?)?$"
        ))
        .expect("fecha ISO")
    });
    let parts = FORMAT.captures(value)?;
    let year = parts[1].parse().ok()?;
    if year == 0 {
        return None;
    }
    let rest = parts[2].replace('-', "");
    let date = if let Some(week) = rest.strip_prefix('W') {
        let day = week
            .get(2..)
            .filter(|s| !s.is_empty())
            .unwrap_or("1")
            .parse::<u8>()
            .ok()?;
        NaiveDate::from_isoywd_opt(
            year,
            week.get(..2)?.parse().ok()?,
            Weekday::try_from(day.checked_sub(1)?).ok()?,
        )?
    } else {
        NaiveDate::from_ymd_opt(
            year,
            rest.get(..2)?.parse().ok()?,
            rest.get(2..)?.parse().ok()?,
        )?
    };
    let (hh, mm, ss, us) = time_parts(parts.get(3).map_or("00", |m| m.as_str()))?;
    let micros = date
        .and_hms_micro_opt(hh, mm, ss, us)?
        .and_utc()
        .timestamp_micros();
    let mut offset = 0i64;
    if let Some(tz) = parts.get(5) {
        let (h, m, s, u) = time_parts(tz.as_str())?;
        let seconds = h * 3600 + m * 60 + s;
        if seconds >= 86400 {
            return None;
        }
        if seconds != 0 {
            offset = (seconds as i64 * 1_000_000 + u as i64) * if &parts[4] == "-" { -1 } else { 1 }
        }
    }
    Some((micros - offset) as f64 / 1e6)
}
fn month(s: &str) -> Option<u32> {
    Some(match s.to_ascii_lowercase().as_str() {
        "jan" | "january" => 1,
        "feb" | "february" => 2,
        "mar" | "march" => 3,
        "apr" | "april" => 4,
        "may" => 5,
        "jun" | "june" => 6,
        "jul" | "july" => 7,
        "aug" | "august" => 8,
        "sep" | "september" => 9,
        "oct" | "october" => 10,
        "nov" | "november" => 11,
        "dec" | "december" => 12,
        _ => return None,
    })
}

fn email(s: &str) -> Option<f64> {
    let mut fields: Vec<_> = s
        .split(py::whitespace)
        .filter(|s| !s.is_empty())
        .take(6)
        .collect();
    let first = *fields.first()?;
    if first.ends_with(',')
        || matches!(
            first.to_ascii_lowercase().as_str(),
            "mon" | "tue" | "wed" | "thu" | "fri" | "sat" | "sun"
        )
    {
        fields.remove(0);
    } else if let Some((_, d)) = first.rsplit_once(',') {
        fields[0] = d
    }
    if fields.len() == 3 {
        let pieces: Vec<_> = fields[0].split('-').collect();
        if pieces.len() == 3 {
            fields.splice(0..1, pieces);
        }
    }
    if fields.len() == 4 {
        let t = fields[3];
        if let Some(i) = t.find('+').or_else(|| t.find('-')).filter(|&i| i > 0) {
            fields[3] = &t[..i];
            fields.push(&t[i..])
        } else {
            fields.push("")
        }
    }
    let [mut day, mut mon, mut year, mut time, mut zone, ..] = fields[..] else {
        return None;
    };
    if month(mon).is_none() {
        std::mem::swap(&mut day, &mut mon)
    }
    if year.find(':').is_some_and(|i| i > 0) {
        std::mem::swap(&mut year, &mut time)
    }
    year = year.strip_suffix(',').unwrap_or(year);
    if !year.chars().next()?.is_numeric() {
        std::mem::swap(&mut year, &mut zone)
    }
    let mut y = year.parse::<i32>().ok()?;
    if y < 100 {
        y += if y > 68 { 1900 } else { 2000 }
    }
    if !(1..=9999).contains(&y) {
        return None;
    }
    let date = NaiveDate::from_ymd_opt(
        y,
        month(mon)?,
        day.strip_suffix(',').unwrap_or(day).parse().ok()?,
    )?;
    let mut clock = time
        .strip_suffix(',')
        .unwrap_or(time)
        .split(if time.contains(':') { ':' } else { '.' });
    let h = clock.next()?.parse().ok()?;
    let m = clock.next()?.parse().ok()?;
    let sec = clock.next().unwrap_or("0").parse().ok()?;
    if clock.next().is_some() {
        return None;
    }
    let zone = match zone.to_ascii_uppercase().as_str() {
        "AST" | "EDT" => -400,
        "ADT" => -300,
        "EST" | "CDT" => -500,
        "CST" | "MDT" => -600,
        "MST" | "PDT" => -700,
        "PST" => -800,
        _ => py::int(zone).unwrap_or(0),
    };
    if zone.unsigned_abs() >= 2400 {
        return None;
    }
    let offset = zone / 100 * 3600 + zone % 100 * 60;
    if offset.abs() >= 86400 {
        return None;
    }
    Some((date.and_hms_opt(h, m, sec)?.and_utc().timestamp() - offset) as f64)
}
