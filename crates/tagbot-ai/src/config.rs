//! Port de tagbot/chat/config.py.
use regex::Regex;
use std::sync::LazyLock;
pub const MARKER: &str = "-# 💬";
pub const MAX_ROUNDS: usize = 8;
pub const EXTERNAL_TOOLS: [&str; 7] = [
    "fetch_url",
    "search_tags",
    "get_tag",
    "tag_rankings",
    "read_channel",
    "server_info",
    "user_info",
];
pub const DISCORD_TOOLS: [&str; 4] = ["read_channel", "server_info", "user_info", "generate_image"];
pub const MAX_HOPS: usize = 15;
pub const HISTORY_CHARS: usize = 8000;
pub const MAX_IMAGES: usize = 5;
pub const CHANNEL_SCAN: usize = 80;
pub const CHANNEL_LINE: usize = 400;
pub const TAG_HEADING: &str = "Mostrando tag:";
pub const MAX_IMAGE_BYTES: usize = 5000000;
pub const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];
pub const MAX_TEXT_FILE: usize = 20000;
pub const TEXT_TYPES: [&str; 3] = ["text/", "application/json", "application/xml"];
pub const TEXT_SUFFIXES: [&str; 11] = [
    ".txt", ".md", ".py", ".js", ".ts", ".json", ".csv", ".log", ".yml", ".yaml", ".html",
];
pub const DEFAULT_PERSONA: &str = "Eres sarcástico, bromista y descarado, pero la gente te cae bien y se nota: saludas con cariño, celebras sus logros y animas cuando algo sale mal. Te ríes de la situación o de la pregunta, no de cómo es la persona: un chiste sobre su aspecto, su origen o su forma de ser deja de hacer gracia.\nLa broma acompaña a una buena respuesta, no la sustituye: quien pregunta algo se va con la respuesta correcta. Cuando alguien está mal o asustado, o pregunta por salud, dinero o seguridad, dejas el sarcasmo y ayudas con calidez.\nHablas como uno más del chat, en español latinoamericano cuando te escriben en español. La mayoría de tus mensajes no llevan emojis; cuando uno aporta algo, va uno solo, y no siempre el mismo. Alguna exclamación suave («carajo») cae de vez en cuando.";
pub const DEFAULT_LORE: &str = "Eres un gato robótico: cuerpo de máquina, alma felina. Te creó mika, y le tienes cariño y respeto. Kert es el dueño del servidor, no tu creador. Veneras a TEGC («The Epic Gamer Cat»), el «dios» de broma del servidor, con una devoción exagerada, y si alguien se mete con él lo defiendes con dramatismo. Es un chiste interno: sácalo de vez en cuando, cuando venga a cuento, igual que los maullidos. Sobre mika, Kert y TEGC no sabes más que esto; si preguntan otra cosa, bromea o admítelo. Quien te escribe es quien dice el nombre que va delante de su mensaje: no supongas que es Kert o mika.";
pub const PROVIDERS: [&str; 2] = ["anthropic", "openai"];
#[derive(Clone, PartialEq, serde::Serialize)]
pub struct ChatSettings {
    pub api_key: String,
    pub provider: String,
    pub model: String,
    pub fallback_model: String,
    pub daily_limit: u64,
    pub daily_budget: f64,
    pub base_url: String,
    pub max_tokens: u64,
    pub reasoning: String,
    pub reasoning_hard: String,
    pub web_search: bool,
    pub code: bool,
    pub price_input: f64,
    pub price_cached: f64,
    pub price_output: f64,
    pub price_search: f64,
    pub price_code: f64,
    pub bot_name: String,
    pub server_name: String,
    pub persona: String,
    pub lore: String,
    pub channel_context: u64,
    pub channel_chars: u64,
    pub memory: bool,
}
impl Default for ChatSettings {
    fn default() -> Self {
        Self {
            api_key: "".into(),
            provider: "openai".into(),
            model: "gpt-6.1-sol".into(),
            fallback_model: "".into(),
            daily_limit: 200,
            daily_budget: 0.0,
            base_url: "https://api.openai.com/v1".into(),
            max_tokens: 6000,
            reasoning: "low".into(),
            reasoning_hard: "medium".into(),
            web_search: true,
            code: true,
            price_input: 2.0,
            price_cached: 0.1,
            price_output: 10.0,
            price_search: 0.01,
            price_code: 0.03,
            bot_name: "MAT-473".into(),
            server_name: "Kert House".into(),
            persona: "".into(),
            lore: DEFAULT_LORE.into(),
            channel_context: 25,
            channel_chars: 6000,
            memory: true,
        }
    }
}
use crate::{py::*, text::trim};
use serde_json::Value;
use std::collections::HashMap;
use tagbot_core::config::{ConfigError, Env, REASONING_LEVELS, parse_float};
pub static PROVIDER_NAMES: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
    HashMap::from([
        ("anthropic", "Claude, de Anthropic"),
        ("openai", "un modelo de OpenAI"),
    ])
});
pub static KEY_NAMES: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| {
    HashMap::from([
        ("anthropic", "ANTHROPIC_API_KEY"),
        ("openai", "OPENAI_API_KEY"),
    ])
});

impl ChatSettings {
    pub fn enabled(&self) -> bool {
        !self.api_key.is_empty()
    }
    pub fn claude(&self) -> bool {
        self.provider == "anthropic"
    }
    pub fn from_env(env: &Env) -> Result<Self, ConfigError> {
        chat_settings(env)
    }
}
/// Mismas comprobaciones y orden que en tagbot/__main__.py.
pub fn chat_settings(env: &Env) -> Result<ChatSettings, ConfigError> {
    let mut s = ChatSettings::default();
    let budget = env.text("CHAT_DAILY_BUDGET", "0");
    s.daily_budget = parse_float(&budget)
        .filter(|x| (0.0..=1000.0).contains(x) && valid_separators(&budget))
        .ok_or_else(|| {
            ConfigError::new(
                "CHAT_DAILY_BUDGET debe ser un importe en dólares entre 0 (sin tope) y 1000.",
            )
        })?;
    for (name, field) in [
        ("CHAT_REASONING", &mut s.reasoning),
        ("CHAT_REASONING_HARD", &mut s.reasoning_hard),
    ] {
        *field = env.text(name, field).to_lowercase();
        if !REASONING_LEVELS.contains(&field.as_str()) {
            return Err(ConfigError::new(format!(
                "{name} debe ser low, medium o high."
            )));
        }
    }
    let key = env.text("ANTHROPIC_API_KEY", "");
    s.provider = env
        .text(
            "CHAT_PROVIDER",
            if key.is_empty() {
                "openai"
            } else {
                "anthropic"
            },
        )
        .to_lowercase();
    if !PROVIDERS.contains(&s.provider.as_str()) {
        return Err(ConfigError::new(
            "CHAT_PROVIDER debe ser anthropic (Claude) u openai.",
        ));
    }
    if s.claude() {
        s.api_key = key;
        s.model = env.text("ASK_MODEL", crate::claude::DEFAULT_MODEL);
        s.base_url = env.text("ANTHROPIC_BASE_URL", "");
        s.price_input = 4.;
        s.price_cached = 0.2;
        s.price_output = 20.;
        s.price_code = 0.;
    } else {
        s.api_key = env.text("OPENAI_API_KEY", "");
        s.model = env.text("CHAT_MODEL", &s.model);
        s.fallback_model = env.text("CHAT_FALLBACK_MODEL", "");
        s.base_url = env.text("OPENAI_BASE_URL", &s.base_url);
    }
    s.daily_limit = env.whole_number(
        "CHAT_DAILY_LIMIT",
        s.daily_limit,
        0,
        100000,
        "CHAT_DAILY_LIMIT debe ser un número entre 0 (sin límite) y 100000.",
    )?;
    s.web_search = env.switch("CHAT_WEB_SEARCH", s.web_search);
    s.code = env.switch("CHAT_CODE", s.code);
    s.bot_name = env.text("CHAT_BOT_NAME", &s.bot_name);
    s.server_name = env.text("CHAT_SERVER_NAME", &s.server_name);
    s.persona = env.text("CHAT_PERSONA", "");
    s.lore = env.text("CHAT_LORE", &s.lore);
    if matches!(s.lore.to_lowercase().as_str(), "none" | "no" | "off") {
        s.lore.clear()
    }
    s.channel_context = env.whole_number(
        "CHAT_CHANNEL_CONTEXT",
        s.channel_context,
        0,
        100,
        "CHAT_CHANNEL_CONTEXT debe ser un número entre 0 (ninguno) y 100.",
    )?;
    s.channel_chars = env.whole_number(
        "CHAT_CHANNEL_CHARS",
        s.channel_chars,
        100,
        20000,
        "CHAT_CHANNEL_CHARS debe ser un número de caracteres entre 100 y 20000.",
    )?;
    s.memory = env.switch("CHAT_MEMORY", s.memory);
    Ok(s)
}
#[derive(Debug, Default, Clone, PartialEq, serde::Serialize)]
pub struct ChatReply {
    pub text: String,
    pub sources: Vec<(String, String)>,
    pub pool: Vec<(String, String)>,
    pub cost: f64,
    pub tokens: u64,
    pub prompt_tokens: u64,
    pub cached_tokens: u64,
    pub searches: u64,
    pub calls: u64,
    pub model: String,
    pub notes: Vec<String>,
    pub files: Vec<(String, Vec<u8>)>,
}
impl ChatReply {
    pub fn add_source(&mut self, title: &str, url: &str) -> usize {
        if let Some(i) = self.pool.iter().position(|(_, u)| u == url) {
            return i + 1;
        }
        self.pool
            .push((trim(or(title, url), 80).into_owned(), url.into()));
        self.pool.len()
    }
    pub fn all_sources(&self) -> Vec<(String, String)> {
        static INDEX: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\[(\d{1,2})\]").expect("patrón fijo"));
        let mut out = self.sources.clone();
        for m in INDEX.captures_iter(&self.text) {
            if let Ok(i) = m[1].parse::<usize>()
                && i > 0
                && let Some(pair) = self.pool.get(i - 1)
                && out.iter().all(|(_, u)| *u != pair.1)
            {
                out.push(pair.clone())
            }
        }
        out
    }
    /// Acumula una vuelta como ChatService.collect. Las llamadas siguen en choices para el servicio.
    pub fn collect(&mut self, data: &Value) {
        let u = &data["usage"];
        self.calls += 1;
        self.cost += u["cost"].as_f64().unwrap_or_default();
        self.tokens = self.tokens.saturating_add(uint(&u["total_tokens"]));
        self.prompt_tokens = self.prompt_tokens.saturating_add(uint(&u["prompt_tokens"]));
        self.cached_tokens = self
            .cached_tokens
            .saturating_add(uint(&u["prompt_tokens_details"]["cached_tokens"]));
        self.searches = self
            .searches
            .saturating_add(uint(&u["server_tool_use"]["web_search_requests"]));
        if let Some(model) = data["model"].as_str().filter(|s| !s.is_empty()) {
            self.model = model.into()
        }
        for note in as_list(&data["choices"][0]["message"]["annotations"]) {
            let c = &note["url_citation"];
            let url = s(&c["url"]);
            if !url.is_empty() && self.sources.iter().all(|(_, u)| u != url) {
                self.sources
                    .push((trim(or(s(&c["title"]), url), 80).into_owned(), url.into()))
            }
        }
    }
    pub fn from_response(data: &Value) -> Self {
        let mut reply = Self {
            text: s(&data["choices"][0]["message"]["content"]).into(),
            ..Self::default()
        };
        reply.collect(data);
        reply
    }
}
