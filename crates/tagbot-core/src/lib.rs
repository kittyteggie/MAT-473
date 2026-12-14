//! Errores, configuración (.env), base de datos (Store) e importador de NotSoBot.

pub mod config;
pub mod db;
pub mod errors;

pub use errors::{Result, TagError};

pub mod importer;
mod py;
pub mod storage;
pub use db::Db;
pub use importer::{ImportReport, import_tags};
pub use storage::{Store, StoreError, StoreResult, Tag};
