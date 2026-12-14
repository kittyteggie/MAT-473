//! Chat con IA: Claude y OpenAI, prompt, texto, calculadora, lector web (chat/*.py sin Discord).
pub mod api;
pub mod calc;
pub mod claude;
pub mod config;
pub mod prompt;
mod py;
pub mod text;
pub mod tools;
pub mod web;
pub use api::{OpenAIChat, Picture, http_client};
pub use claude::ClaudeChat;
pub use config::{ChatReply, ChatSettings, PROVIDERS, chat_settings};
