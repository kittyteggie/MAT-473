//! Caché y permisos para tagbot/discordutil.py, services.py y uwulock.py.
use crate::{Bot, Error, Permissions, Result, Value, id, list};
use parking_lot::RwLock;
use std::{collections::HashMap, sync::Arc};
type Entries = RwLock<HashMap<u64, Arc<Value>>>;
#[derive(Default)]
pub struct Cache {
    guilds: RwLock<HashMap<u64, Arc<Guild>>>,
    me: RwLock<Value>,
}
#[derive(Default)]
pub struct Guild {
    pub id: u64,
    info: RwLock<Arc<Value>>,
    channels: Entries,
    roles: Entries,
    members: Entries,
}
fn insert(map: &Entries, v: &Value) -> Option<Arc<Value>> {
    map.write().insert(id(&v["id"])?, Arc::new(v.clone()))
}
fn merge(old: &Value, patch: &Value) -> Value {
    let mut v = old.clone();
    if let (Some(obj), Some(changes)) = (v.as_object_mut(), patch.as_object()) {
        obj.extend(changes.clone())
    }
    v
}
impl Cache {
    pub fn me(&self) -> Value {
        self.me.read().clone()
    }
    pub fn guild(&self, g: u64) -> Option<Arc<Guild>> {
        self.guilds.read().get(&g).cloned()
    }
    pub fn guilds(&self) -> Vec<Arc<Guild>> {
        self.guilds.read().values().cloned().collect()
    }
    pub fn channel(&self, c: u64) -> Option<Arc<Value>> {
        self.guilds.read().values().find_map(|g| g.channel(c))
    }
    pub fn channel_guild(&self, c: u64) -> Option<u64> {
        self.guilds.read().values().find_map(|g| {
            let room = g.channel(c)?;
            (!matches!(room["type"].as_u64()?, 1 | 3)).then_some(g.id)
        })
    }
    pub fn user(&self, u: u64) -> Option<Value> {
        let me = self.me.read();
        if id(&me["id"]) == Some(u) {
            return Some(me.clone());
        }
        self.guilds
            .read()
            .values()
            .find_map(|g| Some(g.member(u)?["user"].clone()))
    }
    /// Solo se conservan los datos que usan los cogs. No deserializamos dos veces los mensajes
    /// ni dependemos de que un modelo tipado conozca los nuevos tipos de componentes.
    pub(crate) fn update(&self, event: &str, d: &Value) -> Option<Arc<Value>> {
        match event {
            "READY" => {
                *self.me.write() = d["user"].clone();
                self.guilds.write().clear();
                return None;
            }
            "USER_UPDATE" => {
                *self.me.write() = d.clone();
                return None;
            }
            "GUILD_CREATE" => {
                let g = Guild {
                    id: id(&d["id"])?,
                    ..Default::default()
                };
                if d["unavailable"] == true {
                    self.guilds.write().remove(&g.id);
                    return None;
                }
                let mut info = d.clone();
                for name in [
                    "channels",
                    "threads",
                    "members",
                    "roles",
                    "presences",
                    "voice_states",
                ] {
                    if let Some(Value::Array(rows)) = info.as_object_mut()?.remove(name) {
                        for row in rows {
                            let (map, key) = match name {
                                "channels" | "threads" => (&g.channels, id(&row["id"])),
                                "members" => (&g.members, id(&row["user"]["id"])),
                                "roles" => (&g.roles, id(&row["id"])),
                                _ => continue,
                            };
                            if let Some(key) = key {
                                map.write().insert(key, Arc::new(row));
                            }
                        }
                    }
                }
                *g.info.write() = Arc::new(info);
                self.guilds.write().insert(g.id, Arc::new(g));
                return None;
            }
            "GUILD_DELETE" => {
                self.guilds.write().remove(&id(&d["id"])?);
                return None;
            }
            "GUILD_UPDATE" => {
                let g = self.guild(id(&d["id"])?)?;
                let mut patch = d.clone();
                if let Some(Value::Array(roles)) = patch.as_object_mut()?.remove("roles") {
                    *g.roles.write() = roles
                        .into_iter()
                        .filter_map(|v| Some((id(&v["id"])?, Arc::new(v))))
                        .collect();
                }
                let mut old = g.info.write();
                let before = old.clone();
                *old = Arc::new(merge(&before, &patch));
                return Some(before);
            }
            "CHANNEL_CREATE"
            | "CHANNEL_UPDATE"
            | "CHANNEL_DELETE"
            | "THREAD_CREATE"
            | "THREAD_UPDATE"
            | "THREAD_DELETE"
            | "THREAD_LIST_SYNC"
            | "GUILD_ROLE_CREATE"
            | "GUILD_ROLE_UPDATE"
            | "GUILD_ROLE_DELETE"
            | "VOICE_STATE_UPDATE"
            | "GUILD_MEMBER_ADD"
            | "GUILD_MEMBER_REMOVE"
            | "GUILD_MEMBER_UPDATE" => {}
            _ => return None,
        }
        let g = self.guild(id(&d["guild_id"])?)?;
        match event {
            "CHANNEL_DELETE" => {
                let key = id(&d["id"])?;
                let mut channels = g.channels.write();
                let old = channels.remove(&key);
                channels.retain(|_, v| !is_thread(v) || id(&v["parent_id"]) != Some(key));
                old
            }
            "THREAD_DELETE" => g.channels.write().remove(&id(&d["id"])?),
            "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => insert(&g.roles, &d["role"]),
            "GUILD_ROLE_DELETE" => {
                let role = id(&d["role_id"])?;
                let old = g.roles.write().remove(&role);
                // No llega un MEMBER_UPDATE por cada afectado. Un ID huérfano
                // impediría calcular incluso los permisos restantes del bot.
                for member in g.members.write().values_mut() {
                    if list(&member["roles"]).iter().any(|r| id(r) == Some(role))
                        && let Some(roles) = Arc::make_mut(member)["roles"].as_array_mut()
                    {
                        roles.retain(|r| id(r) != Some(role));
                    }
                }
                old
            }
            "VOICE_STATE_UPDATE" => {
                // MemberCacheFlags.voice de discord.py sin el intent de miembros.
                let key = id(&d["user_id"])?;
                if d.get("channel_id")?.is_null() {
                    if Some(key) == id(&self.me.read()["id"]) {
                        return None;
                    }
                    return g.members.write().remove(&key);
                }
                let member = d.get("member")?;
                if id(&member["user"]["id"]) != Some(key) {
                    return None;
                }
                g.members.write().insert(key, Arc::new(member.clone()))
            }
            "GUILD_MEMBER_REMOVE" => g.members.write().remove(&id(&d["user"]["id"])?),
            "GUILD_MEMBER_ADD" | "GUILD_MEMBER_UPDATE" => {
                let key = id(&d["user"]["id"])?;
                let mut members = g.members.write();
                let next = if event == "GUILD_MEMBER_UPDATE"
                    && let Some(old) = members.get(&key)
                {
                    let mut v = merge(old, d);
                    v["user"] = merge(&old["user"], &d["user"]);
                    v
                } else {
                    d.clone()
                };
                members.insert(key, Arc::new(next))
            }
            "THREAD_LIST_SYNC" => {
                let mut channels = g.channels.write();
                channels.retain(|_, c| {
                    !is_thread(c)
                        || d.get("channel_ids").is_some()
                            && !list(&d["channel_ids"])
                                .iter()
                                .any(|p| id(p) == id(&c["parent_id"]))
                });
                for thread in list(&d["threads"]) {
                    if let Some(key) = id(&thread["id"]) {
                        channels.insert(key, Arc::new(thread.clone()));
                    }
                }
                None
            }
            _ => {
                let key = id(&d["id"])?;
                let mut channels = g.channels.write();
                let next = channels
                    .get(&key)
                    .map_or_else(|| d.clone(), |old| merge(old, d));
                if is_thread(&next) && next["thread_metadata"]["archived"] == true {
                    channels.remove(&key)
                } else {
                    channels.insert(key, Arc::new(next))
                }
            }
        }
    }
}
fn is_thread(v: &Value) -> bool {
    matches!(v["type"].as_u64(), Some(10..=12))
}
impl Guild {
    pub fn info(&self) -> Arc<Value> {
        self.info.read().clone()
    }
    pub fn channel(&self, c: u64) -> Option<Arc<Value>> {
        self.channels.read().get(&c).cloned()
    }
    pub fn channels(&self) -> Vec<Arc<Value>> {
        self.channels.read().values().cloned().collect()
    }
    pub fn member(&self, u: u64) -> Option<Arc<Value>> {
        self.members.read().get(&u).cloned()
    }
    pub fn members(&self) -> Vec<Arc<Value>> {
        self.members.read().values().cloned().collect()
    }
    /// Thread.is_nsfw() en discord.py 2.7.1 consulta el canal padre.
    pub fn is_nsfw(&self, channel: u64) -> bool {
        let Some(room) = self.channel(channel) else {
            return false;
        };
        if is_thread(&room) {
            id(&room["parent_id"])
                .and_then(|p| self.channel(p))
                .is_some_and(|c| crate::messages::is_nsfw(&c))
        } else {
            crate::messages::is_nsfw(&room)
        }
    }
    /// Incluye @everyone, como len(guild.roles) en discord.py.
    pub fn role_count(&self) -> usize {
        self.roles.read().len()
    }
    pub fn role(&self, r: u64) -> Option<Arc<Value>> {
        self.roles.read().get(&r).cloned()
    }
    /// Sin canal devuelve los permisos raíz. Si faltan datos se deniega el acceso.
    pub fn permissions(&self, user: u64, member: &Value, channel: Option<u64>) -> Permissions {
        self.calculate(user, member, channel)
            .unwrap_or_else(Permissions::empty)
    }
    fn calculate(&self, user: u64, member: &Value, channel: Option<u64>) -> Option<Permissions> {
        if user == 0 {
            return None;
        }
        if id(&self.info()["owner_id"]) == Some(user) {
            return Some(Permissions::all());
        }
        let roles = self.roles.read();
        let bits = |v: &Value| Some(Permissions::from_bits_retain(v.as_str()?.parse().ok()?));
        let mut base = bits(&roles.get(&self.id)?["permissions"])?;
        let mut assigned = smallvec::SmallVec::<[u64; 8]>::new();
        for item in member["roles"].as_array()? {
            let key = id(item)?;
            base |= bits(&roles.get(&key)?["permissions"])?;
            assigned.push(key);
        }
        drop(roles);
        if base.contains(Permissions::ADMINISTRATOR) {
            return Some(Permissions::all());
        }
        if let Some(c) = channel {
            let mut room = self.channel(c)?;
            let thread = is_thread(&room);
            if thread {
                room = self.channel(id(&room["parent_id"])?)?;
            }
            // Igual que GuildChannel.permissions_for y Thread.permissions_for. El
            // calculador de Twilight quita permisos de texto en voz y usa SEND_MESSAGES
            // para los adjuntos incluso en un hilo. No clonar el JSON de los overwrites.
            let mut layers = [(Permissions::empty(), Permissions::empty()); 3];
            for overwrite in room["permission_overwrites"].as_array()? {
                let key = id(&overwrite["id"])?;
                let layer = match overwrite["type"].as_u64()? {
                    0 if key == self.id => 0,
                    0 if assigned.contains(&key) => 1,
                    1 if key == user => 2,
                    _ => continue,
                };
                layers[layer].0 |= bits(&overwrite["deny"])?;
                layers[layer].1 |= bits(&overwrite["allow"])?;
            }
            for (deny, allow) in layers {
                base.remove(deny);
                base.insert(allow);
            }
            if !base.contains(Permissions::VIEW_CHANNEL) {
                return Some(Permissions::empty());
            }
            if !base.contains(if thread {
                Permissions::SEND_MESSAGES_IN_THREADS
            } else {
                Permissions::SEND_MESSAGES
            }) {
                base.remove(
                    Permissions::SEND_TTS_MESSAGES
                        | Permissions::MENTION_EVERYONE
                        | Permissions::EMBED_LINKS
                        | Permissions::ATTACH_FILES,
                );
            }
            let voice = Permissions::CONNECT
                | Permissions::SPEAK
                | Permissions::STREAM
                | Permissions::PRIORITY_SPEAKER
                | Permissions::USE_VAD
                | Permissions::MUTE_MEMBERS
                | Permissions::DEAFEN_MEMBERS
                | Permissions::MOVE_MEMBERS
                | Permissions::USE_SOUNDBOARD
                | Permissions::USE_EXTERNAL_SOUNDS
                | Permissions::USE_EMBEDDED_ACTIVITIES;
            match room["type"].as_u64()? {
                0 | 5 | 15 | 16 if !thread => base.remove(voice),
                2 | 13 if !base.contains(Permissions::CONNECT) => {
                    base.remove(voice | Permissions::MANAGE_CHANNELS | Permissions::MANAGE_ROLES)
                }
                _ => {}
            }
        }
        if let Some(until) = member["communication_disabled_until"].as_str()
            && chrono::DateTime::parse_from_rfc3339(until).ok()? > chrono::Utc::now()
        {
            base &= Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY;
        }
        Some(base)
    }
}
impl Bot {
    pub async fn find_member(&self, guild: u64, user: u64) -> Result<Option<Value>> {
        if let Some(v) = self.cache().guild(guild).and_then(|g| g.member(user)) {
            return Ok(Some((*v).clone()));
        }
        match self
            .rest()
            .get(format!("guilds/{guild}/members/{user}"))
            .await
        {
            Err(Error::Http(404, _)) => Ok(None),
            other => other.map(Some),
        }
    }
    pub fn bot_permissions(&self, guild: u64, channel: u64) -> Permissions {
        let Some(g) = self.cache().guild(guild) else {
            return Permissions::empty();
        };
        let Some(uid) = id(&self.cache().me()["id"]) else {
            return Permissions::empty();
        };
        let Some(member) = g.member(uid) else {
            return Permissions::empty();
        };
        g.permissions(uid, &member, Some(channel))
    }
}
