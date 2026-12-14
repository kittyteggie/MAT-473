//! tagbot/storage.py y web/store.py: un escritor compartido por Store y WebStore
//! y un lector WAL para consultas largas fuera de las transacciones.

use std::{sync::Arc, time::Duration};

use parking_lot::{Mutex, MutexGuard};
use rusqlite::{Connection, OpenFlags};

/// Conexión compartida. Clonarla es barato; `lock()` da acceso exclusivo durante una operación.
#[derive(Clone)]
pub struct Db {
    writer: Arc<Mutex<Connection>>,
    reader: Option<Arc<Mutex<Connection>>>,
}

impl Db {
    pub fn new(connection: Connection) -> Self {
        Self {
            writer: Arc::new(Mutex::new(connection)),
            reader: None,
        }
    }

    pub(crate) fn wal(writer: Connection) -> rusqlite::Result<Self> {
        // SQLite devuelve la ruta real (vacía para :memory: y las bases temporales).
        let Some(path) = writer.path().filter(|p| !p.is_empty()) else {
            return Ok(Self::new(writer));
        };
        let reader = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        reader.busy_timeout(Duration::from_secs(5))?;
        reader.execute_batch("PRAGMA query_only=ON; PRAGMA cache_size=-8192;")?;
        reader.set_prepared_statement_cache_capacity(64);
        Ok(Self {
            writer: Arc::new(Mutex::new(writer)),
            reader: Some(Arc::new(Mutex::new(reader))),
        })
    }

    /// Solo SELECT independientes en un trabajador. Al finalizar la sentencia se
    /// suelta la instantánea WAL, por lo que la siguiente ve todo COMMIT previo.
    pub fn scan(&self) -> MutexGuard<'_, Connection> {
        self.reader.as_ref().unwrap_or(&self.writer).lock()
    }

    pub(crate) fn reader(&self) -> Option<MutexGuard<'_, Connection>> {
        self.reader.as_ref().map(|r| r.lock())
    }

    /// Base en memoria, para pruebas.
    pub fn memory() -> rusqlite::Result<Self> {
        Connection::open_in_memory().map(Self::new)
    }

    /// El guard no es Send. Un manejador de Discord o HTTP no puede conservarlo
    /// durante un await, ni siquiera si el resto de la tarea sí es Send.
    ///
    /// ```compile_fail
    /// fn handler(_: impl Future<Output = ()> + Send) {}
    /// let db = tagbot_core::Db::memory().unwrap();
    /// handler(async move {
    ///     let guard = db.lock();
    ///     std::future::pending::<()>().await;
    ///     drop(guard);
    /// });
    /// ```
    pub fn lock(&self) -> MutexGuard<'_, Connection> {
        self.writer.lock()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Store, StoreResult};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn readonly_scans_release_wal_and_share_only_in_memory() -> StoreResult<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::open(dir.path().join("wal.db"))?;
        let db = store.db();
        {
            let reader = db.scan();
            assert!(reader.is_readonly(rusqlite::MAIN_DB)?);
            assert!(reader.execute("DELETE FROM tags", []).is_err());
            for (pragma, expected) in [
                ("query_only", 1),
                ("cache_size", -8192),
                ("busy_timeout", 5000),
            ] {
                assert_eq!(
                    reader.pragma_query_value(None, pragma, |r| r.get::<_, i32>(0))?,
                    expected
                );
            }
            assert!(db.writer.try_lock().is_some());
        }
        assert!(Store::memory()?.db().reader.is_none());
        store.transaction_then(
            |tx| tx.create(1, "hola", "texto", 1, None, false),
            |tag| {
                assert!(db.writer.is_locked());
                assert_eq!(store.all(1).unwrap(), [tag]);
            },
        )?;
        // Un fallo en COMMIT no publica ni deja el escritor en una transacción.
        db.lock().execute_batch(
            "CREATE TABLE child(id TEXT REFERENCES tags(id) DEFERRABLE INITIALLY DEFERRED)",
        )?;
        let res = store.transaction_then(
            |tx| {
                tx.connection()?
                    .execute("INSERT INTO child VALUES ('no-existe')", [])?;
                Ok(())
            },
            |()| panic!("publicación tras un COMMIT fallido"),
        );
        assert!(res.is_err());
        assert!(db.lock().is_autocommit());
        Ok(())
    }

    #[test]
    fn tag_writes_check_guard_with_exclusive_connection() -> StoreResult<()> {
        let store = Store::memory()?;
        let db = store.db();
        let checks = Arc::new(AtomicUsize::new(0));
        let count = checks.clone();
        store.set_write_guard(Some(Arc::new(move |g, u| {
            assert_eq!((g, u), (200, 42));
            assert!(db.writer.is_locked());
            count.fetch_add(1, Ordering::Relaxed);
            Ok(())
        })));
        store.create(200, "uno", "A", 42, None, false)?;
        store.edit(200, "uno", "B", 42, false)?;
        store.append(200, "uno", "C", 42, false)?;
        store.restore(200, "uno", 1, 42, false)?;
        store.rename(200, "uno", "dos", 42, false)?;
        assert_eq!(checks.load(Ordering::Relaxed), 5);
        Ok(())
    }
}
