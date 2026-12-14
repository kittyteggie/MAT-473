//! Estado y escrituras de tagbot/uwulock.py, bot.py y las compras de points.py.
use crate::App;
use chrono::{DateTime, TimeDelta, Utc};
use parking_lot::RwLock;
use std::{collections::HashMap, sync::Arc};
use tagbot_core::{Store, StoreError, StoreResult, TagError, storage::isoformat};

pub const LOCKED: &str = "Con uwulock no puedes crear ni cambiar tags.";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lock {
    pub expires: Option<DateTime<Utc>>,
    pub mode: &'static str,
    pub bought: bool,
    pub since: DateTime<Utc>,
}
impl Lock {
    fn active(self, now: DateTime<Utc>) -> bool {
        self.expires.is_none_or(|t| t > now)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum LockChange {
    Keep,
    Remove,
    Put {
        locked_by: u64,
        expires: Option<DateTime<Utc>>,
        mode: &'static str,
        bought: bool,
    },
}

#[derive(Default)]
pub struct LockIndex(RwLock<HashMap<(u64, u64), Lock>>);
impl LockIndex {
    pub(crate) fn load(store: &Store) -> StoreResult<Arc<Self>> {
        let parse = |s: &str| {
            DateTime::parse_from_rfc3339(s)
                .map(|t| t.to_utc())
                .map_err(|_| StoreError::Date)
        };
        let mut map = HashMap::new();
        for row in store.uwu_locks(None)? {
            let lock = Lock {
                expires: row.expires.as_deref().map(parse).transpose()?,
                mode: if row.mode == "mock" { "mock" } else { "uwu" },
                bought: row.bought,
                since: parse(&row.created)?,
            };
            map.insert((row.guild_id, row.user_id), lock);
        }
        let index = Arc::new(Self(RwLock::new(map)));
        let guard = index.clone();
        store.set_write_guard(Some(Arc::new(move |g, u| guard.tag_guard(g, u))));
        Ok(index)
    }
    /// La ruta de cada mensaje y el guard no vuelven a tomar la conexión de SQLite.
    pub fn get(&self, g: u64, u: u64) -> Option<Lock> {
        self.0
            .read()
            .get(&(g, u))
            .copied()
            .filter(|l| l.active(Utc::now()))
    }
    pub fn keys(&self) -> Vec<(u64, u64)> {
        let now = Utc::now();
        self.0
            .read()
            .iter()
            .filter(|(_, l)| l.active(now))
            .map(|(key, _)| *key)
            .collect()
    }
    pub fn is_empty(&self) -> bool {
        self.0.read().is_empty()
    }
    pub fn tag_guard(&self, g: u64, u: u64) -> tagbot_core::Result<()> {
        if self.get(g, u).is_some() {
            Err(TagError::new(LOCKED))
        } else {
            Ok(())
        }
    }
}
impl App {
    pub fn uwu_mode(&self, guild: impl Into<Option<u64>>, user: u64) -> Option<&'static str> {
        self.locks.get(guild.into()?, user).map(|l| l.mode)
    }
    pub fn tag_guard(&self, g: u64, u: u64) -> tagbot_core::Result<()> {
        self.locks.tag_guard(g, u)
    }

    /// Publicar en otro repositorio (p. ej. WebStore) sin que un lock pueda entrar
    /// entre la comprobación y la escritura. None si no hay permiso. Ejecutar en un
    /// trabajador, fuera de transacciones. No cambiar locks ni importar dentro de f.
    pub fn with_unlocked<T>(&self, g: u64, u: u64, f: impl FnOnce() -> T) -> Option<T> {
        let _guard = self.lock_changes.lock();
        self.locks.get(g, u).is_none().then(f)
    }

    /// Leer y purgar. Usar locks.get dentro de una transacción.
    pub fn lock(&self, g: u64, u: u64) -> StoreResult<Option<Lock>> {
        let lock = self.locks.0.read().get(&(g, u)).copied();
        if lock.is_some_and(|l| !l.active(Utc::now())) {
            return self
                .lock_transaction(g, u, |_, _| Ok(((), LockChange::Keep)))
                .map(|(_, l)| l);
        }
        Ok(lock)
    }

    /// La decisión, el cobro y el cambio de lock se hacen en la misma transacción.
    /// Solo se usa tx en la función. El índice se publica si COMMIT tuvo éxito.
    pub fn lock_transaction<T>(
        &self,
        g: u64,
        u: u64,
        f: impl FnOnce(&Store<&rusqlite::Connection>, Option<Lock>) -> StoreResult<(T, LockChange)>,
    ) -> StoreResult<(T, Option<Lock>)> {
        let _guard = self.lock_changes.lock();
        let key = (g, u);
        // Los predicados siguen leyendo el último estado publicado durante COMMIT.
        // El siguiente escritor no entra hasta que se actualice el índice.
        self.store.transaction_then(
            |tx| {
                let now = Utc::now();
                let old = self.locks.0.read().get(&key).copied();
                let current = old.filter(|l| l.active(now));
                let (value, change) = f(tx, current)?;
                let next = match change {
                    LockChange::Keep if old == current => return Ok((value, current, false)),
                    LockChange::Keep | LockChange::Remove => {
                        tx.uwu_unlock(g, u)?;
                        None
                    }
                    LockChange::Put {
                        locked_by,
                        expires,
                        mode,
                        bought,
                    } => {
                        if !matches!(mode, "uwu" | "mock") {
                            return Err(TagError::new("Modo de lock inválido.").into());
                        }
                        tx.uwu_lock(
                            g,
                            u,
                            locked_by,
                            expires.map(isoformat).as_deref(),
                            mode,
                            bought,
                        )?;
                        Some(Lock {
                            expires,
                            mode,
                            bought,
                            since: current.map_or(now, |l| l.since),
                        })
                    }
                };
                Ok((value, next, true))
            },
            |(value, next, changed)| {
                if changed {
                    let mut index = self.locks.0.write();
                    match next {
                        Some(l) => {
                            index.insert(key, l);
                        }
                        None => {
                            index.remove(&key);
                        }
                    }
                }
                (value, next)
            },
        )
    }
    pub fn put_lock(
        &self,
        g: u64,
        u: u64,
        locked_by: u64,
        seconds: Option<f64>,
        mode: &'static str,
        bought: bool,
    ) -> StoreResult<Lock> {
        let expires = seconds
            .filter(|&s| s != 0.)
            .map(|s| {
                let micros = (s * 1e6).round_ties_even();
                if !micros.is_finite() {
                    return Err(StoreError::Date);
                }
                Utc::now()
                    .checked_add_signed(TimeDelta::microseconds(micros as i64))
                    .ok_or(StoreError::Date)
            })
            .transpose()?;
        self.lock_transaction(g, u, |_, _| {
            Ok((
                (),
                LockChange::Put {
                    locked_by,
                    expires,
                    mode,
                    bought,
                },
            ))
        })?
        .1
        .ok_or(StoreError::Date)
    }
    pub fn remove_lock(&self, g: u64, u: u64) -> StoreResult<bool> {
        self.lock_transaction(g, u, |_, old| Ok((old.is_some(), LockChange::Remove)))
            .map(|(removed, _)| removed)
    }
}
