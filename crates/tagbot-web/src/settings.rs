//! Port de `WebSettings` de tagbot/web/__init__.py y `web_settings` de tagbot/__main__.py.
use tagbot_core::config::{ConfigError, Env, discord_id};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct WebSettings {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub url: String,
    pub guild_id: Option<u64>,
}

impl Default for WebSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            host: "127.0.0.1".into(),
            port: 8740,
            url: "https://mika.onl".into(),
            guild_id: None,
        }
    }
}

pub fn web_settings(env: &Env, fallback_guild: Option<u64>) -> Result<WebSettings, ConfigError> {
    WebSettings::from_env(env, fallback_guild)
}

impl WebSettings {
    pub fn from_env(env: &Env, fallback_guild: Option<u64>) -> Result<Self, ConfigError> {
        let base = Self::default();
        let raw_guild = env.text("WEB_GUILD_ID", "");
        let mut url = env.text("WEB_URL", &base.url);
        url.truncate(url.trim_end_matches('/').len());
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(ConfigError::new(
                "WEB_URL debe empezar por https:// (por ejemplo https://mika.onl).",
            ));
        }
        Ok(Self {
            enabled: env.switch("WEB", base.enabled),
            host: env.text("WEB_HOST", &base.host),
            port: env.whole_number(
                "WEB_PORT",
                base.port.into(),
                1,
                65535,
                "WEB_PORT debe ser un puerto entre 1 y 65535.",
            )? as u16,
            url,
            guild_id: if raw_guild.is_empty() {
                fallback_guild
            } else {
                Some(discord_id(&raw_guild, "WEB_GUILD_ID")?)
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_invalid_discord_ids_raise_named_config_errors() {
        for value in ["0", "²", "18446744073709551616"] {
            let err = web_settings(&Env::from_pairs([("WEB_GUILD_ID", value)]), None).unwrap_err();
            assert!(err.0.contains("WEB_GUILD_ID"));
        }
    }
}
