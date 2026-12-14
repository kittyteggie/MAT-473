//! Lectura de valores del entorno (.env): los ayudantes de `tagbot/__main__.py`.
//!
//! Cada crate lee sus propios ajustes con estos ayudantes (`ChatSettings::from_env` en
//! tagbot-ai, `ImageSettings` en tagbot-imaging, …) y el binario los junta en `Config`.

use std::collections::{BTreeSet, HashMap};
use std::fmt;

/// Un valor del .env no es válido; el mensaje dice cuál y cómo arreglarlo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl ConfigError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

/// Las variables de entorno (el `Mapping[str, str]` de Python).
#[derive(Debug, Clone, Default)]
pub struct Env(HashMap<String, String>);

impl Env {
    pub fn new() -> Self {
        Self::default()
    }

    /// Las del proceso (`os.environ`), tras cargar el .env.
    pub fn from_process() -> Self {
        Self(std::env::vars().collect())
    }

    pub fn from_pairs<K: Into<String>, V: Into<String>>(
        pairs: impl IntoIterator<Item = (K, V)>,
    ) -> Self {
        Self(
            pairs
                .into_iter()
                .map(|(key, value)| (key.into(), value.into()))
                .collect(),
        )
    }

    pub fn set(&mut self, name: impl Into<String>, value: impl Into<String>) -> &mut Self {
        self.0.insert(name.into(), value.into());
        self
    }

    /// `env.get(name)`: el valor tal cual, sin recortar.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    /// `text(env, name, default)`: recortado; vacío → `default`.
    pub fn text(&self, name: &str, default: &str) -> String {
        match self.get(name).map(str::trim) {
            Some(value) if !value.is_empty() => value.to_owned(),
            _ => default.to_owned(),
        }
    }

    /// `switch(env, name, default)`: «off», «0», «no» y «false» apagan; vacío → `default`.
    pub fn switch(&self, name: &str, default: bool) -> bool {
        let raw = self.get(name).unwrap_or("").trim().to_lowercase();
        if raw.is_empty() {
            default
        } else {
            !OFF_WORDS.contains(&raw.as_str())
        }
    }

    /// `whole_number(env, name, default, low, high, message)`.
    pub fn whole_number(
        &self,
        name: &str,
        default: u64,
        low: u64,
        high: u64,
        message: &str,
    ) -> Result<u64, ConfigError> {
        let raw = match self.get(name) {
            Some(value) if !value.is_empty() => value.trim().to_owned(),
            _ => default.to_string(),
        };
        bounded_integer(&raw, low, high, message)
    }

    /// `decimal(env, name, default, low, high, message)`: admite coma decimal.
    pub fn decimal(
        &self,
        name: &str,
        default: f64,
        low: f64,
        high: f64,
        message: &str,
    ) -> Result<f64, ConfigError> {
        let raw = self
            .text(name, &tagbot_py::float_repr(default))
            .replace(',', ".");
        match parse_float(&raw) {
            Some(value) if low <= value && value <= high => Ok(value),
            _ => Err(ConfigError::new(message)),
        }
    }

    /// `id_list(env, name)`: IDs separados por comas, punto y coma o espacios.
    pub fn id_list(&self, name: &str) -> Result<BTreeSet<u64>, ConfigError> {
        self.get(name)
            .unwrap_or("")
            .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
            .filter(|item| !item.is_empty())
            .map(|item| discord_id(item, name))
            .collect()
    }
}

pub const OFF_WORDS: [&str; 4] = ["off", "0", "no", "false"];
pub const REASONING_LEVELS: [&str; 8] = [
    "low", "medium", "high", "xhigh", "max", "off", "none", "minimal",
];

/// `float(raw)` de Python para lo que cabe en un .env: sin «nan»/«inf» con adornos raros.
pub fn parse_float(raw: &str) -> Option<f64> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    // Python admite guiones bajos entre dígitos («1_000.5»); Rust no.
    let cleaned: String = raw.chars().filter(|&c| c != '_').collect();
    if raw.contains("__") || raw.starts_with('_') || raw.ends_with('_') {
        return None;
    }
    let lower = cleaned.to_ascii_lowercase();
    match lower.trim_start_matches(['+', '-']) {
        "inf" | "infinity" | "nan" => {}
        text if text
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'+' | b'-')) => {}
        _ => return None,
    }
    lower.parse().ok()
}

/// `bounded_integer(raw, low, high, message)`: solo dígitos, dentro de [low, high].
pub fn bounded_integer(raw: &str, low: u64, high: u64, message: &str) -> Result<u64, ConfigError> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ConfigError::new(message));
    }
    match raw.parse::<u64>() {
        Ok(value) if low <= value && value <= high => Ok(value),
        _ => Err(ConfigError::new(message)),
    }
}

/// `discord_id(raw, name)`.
pub fn discord_id(raw: &str, name: &str) -> Result<u64, ConfigError> {
    bounded_integer(
        raw,
        1,
        u64::MAX,
        &format!("{name} debe contener IDs numéricos válidos de Discord."),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_switch_and_numbers() {
        let env = Env::from_pairs([
            ("A", "  x "),
            ("B", ""),
            ("S", "OFF"),
            ("N", " 12 "),
            ("D", "2,5"),
            ("IDS", "11;22, 11\t33\n44"),
        ]);
        assert_eq!(env.text("A", "d"), "x");
        assert_eq!(env.text("B", "d"), "d");
        assert_eq!(env.text("C", "d"), "d");
        assert!(!env.switch("S", true) && env.switch("B", true) && !env.switch("C", false));
        assert_eq!(env.whole_number("N", 7, 0, 100, "m"), Ok(12));
        assert_eq!(env.whole_number("C", 7, 0, 100, "m"), Ok(7));
        assert_eq!(
            env.whole_number("N", 7, 0, 10, "m"),
            Err(ConfigError::new("m"))
        );
        assert_eq!(env.decimal("D", 0.0, 0.0, 10.0, "m"), Ok(2.5));
        assert_eq!(
            env.id_list("IDS").unwrap().into_iter().collect::<Vec<_>>(),
            [11, 22, 33, 44]
        );
    }

    #[test]
    fn invalid_discord_ids_name_the_variable() {
        for value in ["0", "²", "18446744073709551616", "abc"] {
            let error = discord_id(value, "WEB_GUILD_ID").unwrap_err();
            assert!(error.0.contains("WEB_GUILD_ID"));
        }
    }
}
