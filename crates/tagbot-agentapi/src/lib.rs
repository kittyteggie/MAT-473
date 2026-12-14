//! tagbot/agent.py y tagbot/agent_openai.py: proveedores de «,agent» sin Discord.
mod anthropic;
mod http;
mod openai;
mod py;
mod settings;
mod tables;
mod text;

pub use anthropic::*;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
pub use http::{ANTHROPIC_VERSION, http_client};
pub use openai::*;
use serde_json::Value;
pub use settings::*;
use std::collections::BTreeMap;
use tagbot_core::{TagError, errors::Kind, storage::AgentSession};
pub use text::*;

pub type AgentError = TagError;
pub type ProgressCallback<'a> = &'a mut (dyn FnMut(String) -> BoxFuture<'static, ()> + Send + 'a);
pub type Session = (String, f64, bool);
pub const MAX_OUTPUT_BYTES: u64 = 10_000_000;
pub const MAX_OUTPUT_FILES: usize = 4;

#[derive(Debug, Default, Clone)]
pub struct AgentResult {
    pub text: String,
    pub files: Vec<(String, Bytes)>,
    pub cost: f64,
    pub total_cost: f64,
    pub tools: BTreeMap<String, u64>,
    pub seconds: f64,
    pub stop: String,
    pub errors: Vec<String>,
    pub skipped_files: Vec<String>,
    pub turn_id: String,
}

fn error(message: &str) -> AgentError {
    AgentError::of(Kind::Agent, message)
}
fn generic() -> AgentError {
    error("El agente no pudo completar la petición. Inténtalo de nuevo.")
}
fn storage_error(e: tagbot_core::StoreError) -> AgentError {
    tracing::error!("Error al guardar o consultar la sesión de ,agent: {e}");
    generic()
}
fn expired(row: &AgentSession, hours: f64) -> bool {
    DateTime::parse_from_rfc3339(&row.last_used)
        .ok()
        .is_none_or(|last| {
            (Utc::now() - last.to_utc())
                .num_microseconds()
                .is_none_or(|us| us as f64 > (hours * 3_600_000_000.).round_ties_even())
        })
}
fn field<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}
fn id(v: &Value) -> Result<&str, AgentError> {
    v["id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(generic)
}
fn array(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

impl AgentResult {
    fn attach(&mut self, name: String, data: Option<Bytes>) {
        if let Some(bytes) = data {
            self.files.push((name, bytes))
        } else {
            self.skipped_files.push(name)
        }
    }
}

// Dos inicios simultáneos para la misma persona deben reservar una sola sesión.
// El bloqueo se suelta al cancelar el futuro y no serializa a personas distintas.
type SessionLock = tokio::sync::Mutex<()>;
type SessionMap = std::collections::HashMap<(u64, u64), std::sync::Weak<SessionLock>>;
#[derive(Default)]
struct SessionLocks(parking_lot::Mutex<SessionMap>);

impl SessionLocks {
    async fn acquire(&self, guild_id: u64, user_id: u64) -> tokio::sync::OwnedMutexGuard<()> {
        let lock = {
            let mut active = self.0.lock();
            active.retain(|_, v| v.strong_count() > 0);
            let entry = active.entry((guild_id, user_id)).or_default();
            entry.upgrade().unwrap_or_else(|| {
                let lock = std::sync::Arc::new(SessionLock::new(()));
                *entry = std::sync::Arc::downgrade(&lock);
                lock
            })
        };
        lock.lock_owned().await
    }
}

// Mover el evento en vez de clonar todos los adjuntos en base64 al envolverlo.
fn events_body(event: Value) -> Value {
    let mut body = serde_json::Map::new();
    body.insert("events".into(), Value::Array(vec![event]));
    Value::Object(body)
}
