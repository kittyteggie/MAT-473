//! Port de `tagbot/errors.py`. `TagError` es el error que se le enseña a la persona tal cual:
//! su texto (en español) es parte del comportamiento del bot.

use std::fmt;

/// De dónde viene el error, para quien necesite distinguirlo (como `isinstance` en Python).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// `TagError` a secas.
    Tag,
    /// `DownloadTooLarge`.
    DownloadTooLarge,
    /// `ChatError`.
    Chat,
    /// `ImageError`.
    Image,
    /// `MediaError`.
    Media,
    /// `AgentError` (agent.py).
    Agent,
    /// `LimitError` (engine.py).
    Limit,
    /// `LockedOut` (uwulock.py).
    LockedOut,
    /// `Missing`, `DiscordOnly`, `Transient` (chat/web.py, web/render.py).
    Missing,
    DiscordOnly,
    Transient,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagError {
    pub kind: Kind,
    pub message: String,
    /// `ChatError.status`: el código HTTP del proveedor, si lo hubo.
    pub status: Option<u16>,
    /// `DownloadTooLarge.url`.
    pub url: Option<String>,
}

pub type Result<T, E = TagError> = std::result::Result<T, E>;

impl TagError {
    pub fn new(message: impl Into<String>) -> Self {
        Self::of(Kind::Tag, message)
    }

    pub fn of(kind: Kind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            status: None,
            url: None,
        }
    }

    /// `DownloadTooLarge(url)`.
    pub fn download_too_large(url: impl Into<String>) -> Self {
        Self {
            url: Some(url.into()),
            ..Self::of(
                Kind::DownloadTooLarge,
                "El archivo supera el tamaño permitido en este servidor.",
            )
        }
    }

    /// `ChatError(message, status)`.
    pub fn chat(message: impl Into<String>, status: Option<u16>) -> Self {
        Self {
            status,
            ..Self::of(Kind::Chat, message)
        }
    }

    pub fn image(message: impl Into<String>) -> Self {
        Self::of(Kind::Image, message)
    }

    pub fn media(message: impl Into<String>) -> Self {
        Self::of(Kind::Media, message)
    }

    pub fn is(&self, kind: Kind) -> bool {
        self.kind == kind
    }
}

impl fmt::Display for TagError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for TagError {}

/// `raise TagError(...)` con formato: `bail!("El tag {name} no existe.")`.
#[macro_export]
macro_rules! bail {
    ($($arg:tt)*) => {
        return ::core::result::Result::Err($crate::errors::TagError::new(format!($($arg)*)).into())
    };
}
