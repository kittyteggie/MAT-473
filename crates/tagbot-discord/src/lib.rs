//! Marco de Discord de tagbot/bot.py. Los eventos conservan el JSON completo de Discord.
mod cache;
mod command;
mod context;
mod gateway;
mod http;
pub mod messages;
mod rest;
mod runtime;
pub mod testkit;
pub mod ui;
pub use cache::*;
pub use command::*;
pub use context::*;
pub use rest::*;
pub use runtime::*;
pub use serde_json::{Value, json};
pub use tagbot_core::TagError;
pub use tokio_util::sync::CancellationToken;
pub use twilight_http::request::Method;
pub use twilight_model::{self as model, guild::Permissions};

pub type Result<T = ()> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Tag(#[from] TagError),
    #[error("Solo en servidores")]
    GuildOnly,
    #[error("Faltan permisos")]
    MissingPermissions,
    #[error("Espera {0} segundos")]
    Cooldown(f64),
    #[error("Falta el archivo")]
    MissingAttachment,
    #[error("Argumento inválido")]
    Input,
    #[error("Comprobación fallida")]
    Check,
    #[error("Discord HTTP {0} (código {1})")]
    Http(u16, u64),
    #[error("La interacción ya está confirmada")]
    Responded,
    #[error("Se agotó el tiempo de espera")]
    Timeout,
    #[error("{0}")]
    Internal(String),
}
impl Error {
    pub fn not_found(&self) -> bool {
        matches!(self, Self::Http(404, _))
    }
    pub fn forbidden(&self) -> bool {
        matches!(self, Self::Http(403, _))
    }
    pub fn internal(e: impl std::fmt::Display) -> Self {
        Self::Internal(e.to_string())
    }
}
pub fn id(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|i| *i != 0)
}
pub(crate) fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
pub(crate) fn string(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

impl From<tagbot_core::StoreError> for Error {
    fn from(error: tagbot_core::StoreError) -> Self {
        match error {
            tagbot_core::StoreError::Tag(e) => Self::Tag(e),
            other => Self::internal(other),
        }
    }
}
impl From<tokio::task::JoinError> for Error {
    fn from(error: tokio::task::JoinError) -> Self {
        Self::internal(error)
    }
}
