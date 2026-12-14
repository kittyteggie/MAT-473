//! Config de tagbot/bot.py y load_config de tagbot/__main__.py.
use std::collections::BTreeSet;
use tagbot_agentapi::AgentSettings;
use tagbot_ai::ChatSettings;
use tagbot_core::config::{ConfigError, Env, discord_id};
use tagbot_imaging::ImageSettings;
use tagbot_web::WebSettings;

const GUESS: u64 = 100000000000000001;

// Sin Debug: contiene las claves de los proveedores.
#[derive(Clone)]
pub struct Config {
    pub prefix: String,
    pub database_path: String,
    pub guild_id: Option<u64>,
    pub ai_guilds: BTreeSet<u64>,
    pub ai_admins: BTreeSet<u64>,
    pub backup_keep: i64,
    pub chat: ChatSettings,
    pub images: ImageSettings,
    pub agent: AgentSettings,
    pub guess_user_id: Option<u64>,
    pub guess_name: String,
    pub web: WebSettings,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            prefix: ",".into(),
            database_path: "data/tags.sqlite3".into(),
            guild_id: None,
            ai_guilds: Default::default(),
            ai_admins: Default::default(),
            backup_keep: 7,
            chat: ChatSettings::default(),
            images: ImageSettings::default(),
            agent: AgentSettings::default(),
            guess_user_id: Some(GUESS),
            guess_name: "Kert".into(),
            web: WebSettings::default(),
        }
    }
}

pub fn load_config(env: &Env) -> Result<Config, ConfigError> {
    let base = Config::default();
    let prefix = env.get("COMMAND_PREFIX").unwrap_or(&base.prefix);
    if !(1..=10).contains(&prefix.chars().count()) {
        return Err(ConfigError::new(
            "COMMAND_PREFIX debe tener entre 1 y 10 caracteres.",
        ));
    }
    let guild = env.text("DISCORD_GUILD_ID", "");
    let guild_id = (!guild.is_empty())
        .then(|| discord_id(&guild, "DISCORD_GUILD_ID"))
        .transpose()?;
    let guess = env.text("GUESS_USER_ID", &GUESS.to_string());
    let guess_user_id = match guess.to_ascii_lowercase().as_str() {
        "0" | "off" | "no" | "none" => None,
        _ => Some(discord_id(&guess, "GUESS_USER_ID")?),
    };
    let ai_guilds = env.id_list("AI_GUILD_IDS")?;
    let ai_admins = env.id_list("AI_ADMIN_IDS")?;
    let chat = ChatSettings::from_env(env)?;
    let fallback = guild_id.or_else(|| {
        if ai_guilds.len() == 1 {
            ai_guilds.first().copied()
        } else {
            None
        }
    });
    Ok(Config {
        prefix: prefix.into(),
        database_path: env.text("DATABASE_PATH", &base.database_path),
        guild_id,
        ai_guilds,
        ai_admins,
        backup_keep: env.whole_number(
            "BACKUP_KEEP",
            7,
            0,
            365,
            "BACKUP_KEEP debe ser un número entre 0 (desactivado) y 365.",
        )? as i64,
        images: ImageSettings::from_env(env)?,
        agent: AgentSettings::from_env(env, &chat.bot_name, &chat.server_name)?,
        chat,
        guess_user_id,
        guess_name: env
            .text("GUESS_NAME", &base.guess_name)
            .chars()
            .take(32)
            .collect(),
        web: WebSettings::from_env(env, fallback)?,
    })
}
