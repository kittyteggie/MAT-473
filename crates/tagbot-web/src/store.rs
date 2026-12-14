//! Port de tagbot/web/store.py. Conexión compartida con el bot, sin esperas asíncronas
//! dentro de una operación. Las consultas que recorren tablas se despachan en spawn_blocking.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, FixedOffset, SecondsFormat, TimeDelta, Utc};
use rusqlite::{Connection, OptionalExtension, Params, Result as SqlResult, Row, params};
use serde::{Serialize, Serializer};
use sha2::{Digest, Sha256};
use tagbot_core::{TagError, bail, db::Db};

use crate::py;

pub const SCHEMA: &str = include_str!("store/schema.sql");
pub const LOGIN_MINUTES: i64 = 10;
pub const SESSION_DAYS: i64 = 30;
pub const SESSION_RENEW_DAYS: i64 = 1;
pub const MAX_COMMENT: usize = 500;
pub const MAX_COLLECTIONS: i64 = 50;
pub const REACTIONS: [&str; 6] = ["😂", "🔥", "💀", "😭", "❤️", "🤯"];
pub const KINDS: [&str; 8] = [
    "image", "video", "audio", "text", "link", "youtube", "file", "embed",
];

// Fragmentos literales para componer el SQL una sola vez con concat!.
// Una edición deja sin efecto la clasificación anterior, incluso con edited="".
macro_rules! current_index {
    () => {
        "web_index i ON i.tag_id=t.id AND i.stamp=COALESCE(t.edited,t.created) "
    };
}
macro_rules! index {
    () => {
        concat!(" LEFT JOIN ", current_index!())
    };
}
// Los tags sin comprobar se enseñan hasta que se abran.
macro_rules! shown {
    () => {
        " t.alias_of IS NULL AND t.nsfw=0 AND COALESCE(i.status,'ok')='ok' "
    };
}
// Fijar el orden evita buscar el nombre de cada columna para cada fila en bases migradas.
macro_rules! tag_fields {
    () => {
        "t.id,t.guild_id,t.name,t.name_key,t.content,t.owner_id,t.alias_of,t.created,t.edited,
        t.last_used,t.uses,t.locked,t.nsfw,t.imported,t.source_id,t.source_json"
    };
}
// La clave de votos empieza por tag_id. Así no se materializan votos de otros servidores.
macro_rules! score {
    () => {
        "COALESCE((SELECT SUM(value) FROM tag_votes WHERE tag_id=t.id),0)"
    };
}

mod activity;
mod feed;
mod index;
mod session;
mod social;

pub use activity::*;
pub use feed::*;
pub use index::*;
pub use social::*;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Tag(#[from] TagError),
    #[error(transparent)]
    Sql(#[from] rusqlite::Error),
    #[error(transparent)]
    Random(#[from] getrandom::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("Fecha fuera de rango.")]
    Date,
}
pub type Result<T> = std::result::Result<T, StoreError>;
pub type Counts = BTreeMap<String, i64>;

#[derive(Clone)]
pub struct WebStore {
    db: Db,
    clock: Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>,
}

impl WebStore {
    pub fn new(db: Db) -> Result<Self> {
        Self::with_clock(db, utcnow)
    }

    pub fn with_clock(
        db: Db,
        clock: impl Fn() -> DateTime<Utc> + Send + Sync + 'static,
    ) -> Result<Self> {
        {
            let conn = db.lock();
            conn.execute_batch(SCHEMA)?;
            // Conservar el esquema compartido idéntico al de Python. El índice
            // adicional solo interesa al sitio y evita ordenar todos los tags.
            conn.execute_batch(
                "CREATE INDEX IF NOT EXISTS tags_guild_created_name ON tags(guild_id, created DESC, name_key)",
            )?;
        }
        Ok(Self {
            db,
            clock: Arc::new(clock),
        })
    }

    fn now(&self) -> DateTime<Utc> {
        (self.clock)()
    }

    fn execute(&self, sql: &str, args: impl Params) -> Result<usize> {
        Ok(self.db.lock().prepare_cached(sql)?.execute(args)?)
    }

    fn one<T>(
        &self,
        sql: &str,
        args: impl Params,
        f: impl FnOnce(&Row<'_>) -> SqlResult<T>,
    ) -> Result<T> {
        Ok(self.db.lock().prepare_cached(sql)?.query_row(args, f)?)
    }

    fn optional<T>(
        &self,
        sql: &str,
        args: impl Params,
        f: impl FnOnce(&Row<'_>) -> SqlResult<T>,
    ) -> Result<Option<T>> {
        Ok(self
            .db
            .lock()
            .prepare_cached(sql)?
            .query_row(args, f)
            .optional()?)
    }

    fn rows<T, C: FromIterator<T>>(
        &self,
        sql: &str,
        args: impl Params,
        f: impl FnMut(&Row<'_>) -> SqlResult<T>,
    ) -> Result<C> {
        Ok(self
            .db
            .lock()
            .prepare_cached(sql)?
            .query_map(args, f)?
            .collect::<SqlResult<_>>()?)
    }
    fn scan_rows<T, C: FromIterator<T>>(
        &self,
        sql: &str,
        args: impl Params,
        f: impl FnMut(&Row<'_>) -> SqlResult<T>,
    ) -> Result<C> {
        Ok(self
            .db
            .scan()
            .prepare_cached(sql)?
            .query_map(args, f)?
            .collect::<SqlResult<_>>()?)
    }
    fn scan_one<T>(
        &self,
        sql: &str,
        args: impl Params,
        f: impl FnOnce(&Row<'_>) -> SqlResult<T>,
    ) -> Result<T> {
        Ok(self.db.scan().prepare_cached(sql)?.query_row(args, f)?)
    }
}

fn first<T: rusqlite::types::FromSql>(r: &Row<'_>) -> SqlResult<T> {
    r.get(0)
}

fn snowflake(r: &Row<'_>, col: usize) -> SqlResult<u64> {
    r.get_ref(col)?.as_str()?.parse().map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(col, rusqlite::types::Type::Text, Box::new(e))
    })
}

fn as_text<S: Serializer>(id: &u64, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    serializer.collect_str(id)
}

pub fn digest(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

pub fn utcnow() -> DateTime<Utc> {
    let now = Utc::now();
    now - TimeDelta::nanoseconds(i64::from(now.timestamp_subsec_nanos() % 1000))
}

pub fn stamp(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Secs, false)
}

fn isoformat(value: DateTime<FixedOffset>) -> String {
    let precision = if value.timestamp_subsec_micros() == 0 {
        SecondsFormat::Secs
    } else {
        SecondsFormat::Micros
    };
    value.to_rfc3339_opts(precision, false)
}

fn parse_date(value: &str) -> Option<DateTime<FixedOffset>> {
    let time = DateTime::parse_from_rfc3339(value).ok()?;
    // fromisoformat conserva como máximo seis cifras decimales.
    time.checked_sub_signed(TimeDelta::nanoseconds(i64::from(
        time.timestamp_subsec_nanos() % 1000,
    )))
}

pub fn is_after(value: &str, moment: DateTime<impl chrono::TimeZone>) -> bool {
    parse_date(value).is_some_and(|time| time > moment)
}

fn later(now: DateTime<Utc>, delta: TimeDelta) -> Result<String> {
    now.checked_add_signed(delta)
        .map(stamp)
        .ok_or(StoreError::Date)
}

fn kind_filter(kind: &str) -> Option<&str> {
    KINDS.contains(&kind).then_some(kind)
}
