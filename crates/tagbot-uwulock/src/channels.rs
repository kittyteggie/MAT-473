//! Canales con trato aparte: los que uwulock no toca y los que dejan contar.
use crate::{Cog, list, repost, s};
use parking_lot::{Mutex, RwLock};
use std::collections::BTreeSet;
use tagbot_core::{Store, StoreResult};
use tagbot_discord::{Bot, Value};

const LAST_NUMBER: u16 = 500;

/// Una lista por servidor en `guild_settings`, entera en memoria. El filtro de
/// mensajes la consulta en cada evento y no puede esperar a SQLite.
pub(super) struct Channels {
    key: &'static str,
    loaded: RwLock<BTreeSet<(u64, u64)>>,
    saving: Mutex<()>,
}
impl Channels {
    // Cargar antes de conectar: leerla al llegar cada servidor dejaba un hueco
    // tras reiniciar en el que se borraban mensajes de estos canales.
    pub fn load(store: &Store, key: &'static str) -> StoreResult<Self> {
        let mut loaded = BTreeSet::new();
        for (guild, value) in store.setting_everywhere(key)? {
            loaded.extend(
                value
                    .split(',')
                    .filter_map(|c| c.parse().ok())
                    .map(|c| (guild, c)),
            );
        }
        Ok(Self {
            key,
            loaded: RwLock::new(loaded),
            saving: Mutex::new(()),
        })
    }
    pub fn contains(&self, guild: u64, channel: u64) -> bool {
        self.loaded.read().contains(&(guild, channel))
    }
    pub fn of(&self, guild: u64) -> Vec<u64> {
        self.loaded
            .read()
            .range((guild, 0)..=(guild, u64::MAX))
            .map(|&(_, c)| c)
            .collect()
    }
    /// Añade el canal, o lo quita si ya estaba. Devuelve si queda en la lista.
    /// Escribe en SQLite: llamar desde `spawn_blocking`.
    pub fn toggle(&self, store: &Store, guild: u64, channel: u64) -> StoreResult<bool> {
        // Dos cambios a la vez no deben pisarse. Los lectores no esperan al disco.
        let _saving = self.saving.lock();
        let mut channels = self.of(guild);
        let before = channels.len();
        channels.retain(|&c| c != channel);
        let added = channels.len() == before;
        if added {
            channels.push(channel);
        }
        let value = channels.iter().map(u64::to_string).collect::<Vec<_>>();
        store.set_setting(guild, self.key, &value.join(","))?;
        let mut loaded = self.loaded.write();
        if added {
            loaded.insert((guild, channel));
        } else {
            loaded.remove(&(guild, channel));
        }
        Ok(added)
    }
}

impl Cog {
    /// Un hilo sigue a su canal. Si no está en caché, se aplica uwulock.
    pub(super) fn excluded(&self, bot: &Bot, guild: u64, channel: u64) -> bool {
        self.delisted.contains(guild, channel)
            || bot.cache().channel(channel).is_some_and(|room| {
                matches!(room["type"].as_u64(), Some(10..=12))
                    && tagbot_discord::id(&room["parent_id"])
                        .is_some_and(|parent| self.delisted.contains(guild, parent))
            })
    }
    pub(super) fn counts(&self, guild: u64, channel: u64, m: &Value) -> bool {
        self.numbers.contains(guild, channel) && number(m)
    }
}

/// Solo el número, escrito en cifras y sin nada más en el mensaje.
fn number(m: &Value) -> bool {
    let text = s(&m["content"]);
    if text.starts_with('0')
        || !text.bytes().all(|b| b.is_ascii_digit())
        || !text
            .parse::<u16>()
            .is_ok_and(|n| (1..=LAST_NUMBER).contains(&n))
        || !matches!(m["type"].as_u64(), Some(0 | 19))
        || ["sticker_items", "stickers"]
            .iter()
            .any(|k| !list(&m[*k]).is_empty())
    {
        return false;
    }
    // Discord añade campos sin avisar (`channel_type`). Uno sin texto no puede
    // romper la cuenta; cualquier otro desconocido sí impide la excepción.
    let mut known = m.clone();
    if let Some(fields) = known.as_object_mut() {
        fields.retain(|k, v| {
            repost::known_field(k)
                || !(v.is_null()
                    || v.is_boolean()
                    || v.is_number()
                    || v.as_array().is_some_and(Vec::is_empty))
        });
    }
    !repost::forced(&known)
}
