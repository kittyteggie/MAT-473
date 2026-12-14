//! web/server.py: miembros, presentación, búsqueda local y perfiles.
use super::*;
type Members = HashMap<u64, Timed<Option<Arc<Value>>>>;
const MEMBER_TTL: Duration = Duration::from_secs(600);
pub(super) struct People {
    pub(super) members: Mutex<Members>,
    users: Mutex<HashMap<String, Timed<Value>>>,
    context: Mutex<Option<(Instant, std::sync::Weak<Guild>, Value)>>,
    known: Mutex<Option<Timed<Vec<u64>>>>,
    gate: Semaphore,
}
impl Default for People {
    fn default() -> Self {
        Self {
            members: Default::default(),
            users: Default::default(),
            context: Default::default(),
            known: Default::default(),
            gate: Semaphore::new(4),
        }
    }
}
// El gateway no garantiza eventos de todos los miembros. Si llega una baja o un
// cambio de roles, no reutilizar los permisos durante los diez minutos de caché.
pub(super) fn install(b: &mut Builder, gid: u64) {
    b.state(Arc::new(People::default()));
    for event in [
        "GUILD_MEMBER_ADD",
        "GUILD_MEMBER_REMOVE",
        "GUILD_MEMBER_UPDATE",
    ] {
        b.listen_if(
            event,
            move |d| id(&d["guild_id"]) == Some(gid),
            |ctx| async move {
                let people = ctx.bot.state::<Arc<People>>()?;
                if let Some(uid) = id(&ctx.raw["user"]["id"]) {
                    let current = ctx
                        .guild_id()
                        .and_then(|g| ctx.bot.cache().guild(g))
                        .and_then(|g| g.member(uid));
                    people
                        .members
                        .lock()
                        .insert(uid, (Instant::now() + MEMBER_TTL, current));
                    people.users.lock().remove(&uid.to_string());
                    *people.context.lock() = None;
                }
                Ok(())
            },
        );
    }
    b.listen_if(
        "GUILD_CREATE",
        move |d| id(&d["id"]) == Some(gid),
        |ctx| async move {
            let people = ctx.bot.state::<Arc<People>>()?;
            // El plazo empieza cuando llegó la ficha, no en la primera visita a la web.
            let until = Instant::now() + MEMBER_TTL;
            let guild = id(&ctx.raw["id"]).and_then(|g| ctx.bot.cache().guild(g));
            let rows = guild
                .into_iter()
                .flat_map(|g| g.members())
                .filter_map(|m| Some((id(&m["user"]["id"])?, (until, Some(m)))))
                .collect();
            *people.members.lock() = rows;
            people.users.lock().clear();
            Ok(())
        },
    );
}
fn data(g: u64, key: &str, user: &Value, m: &Value) -> Value {
    let u = messages::user_data(user, m, Some(g));
    let avatar = string(&u["avatar"]).replace("?size=1024", "");
    json!({"id":key,"name":u["nick"],"username":user["username"],"avatar":format!("{avatar}?size=128")})
}
fn missing(key: &str) -> Value {
    json!({"id":key,"name":format!("ID {key}"),"username":null,"avatar":null})
}
impl Site {
    pub(super) fn users(&self, g: &Arc<Guild>) -> Value {
        let mut cache = self.people.context.lock();
        if let Some((t, old, users)) = &*cache
            && *t > Instant::now()
            && old.ptr_eq(&Arc::downgrade(g))
        {
            return users.clone();
        }
        let mut users = json!({});
        for m in g.members() {
            if let Some(uid) = id(&m["user"]["id"]) {
                users[uid.to_string()] = messages::user_data(&m["user"], &m, Some(self.gid))
            }
        }
        *cache = Some((
            Instant::now() + Duration::from_secs(60),
            Arc::downgrade(g),
            users.clone(),
        ));
        users
    }
    pub(super) async fn member(&self, uid: u64) -> Option<Arc<Value>> {
        self.checked_member(uid).await.ok().flatten()
    }
    pub(super) async fn checked_member(&self, uid: u64) -> Result<Option<Arc<Value>>> {
        if let Some((t, v)) = self.people.members.lock().get(&uid)
            && *t > Instant::now()
        {
            return Ok(v.clone());
        }
        // Sin intent de miembros, find_member puede devolver indefinidamente la
        // misma ficha de GUILD_CREATE. Al vencer el plazo, consultar a Discord.
        let result = match self
            .bot
            .rest()
            .get(format!("guilds/{}/members/{uid}", self.gid))
            .await
        {
            Err(e) if e.not_found() => Ok(None),
            other => other.map(Some),
        };
        // Una caída de Discord no confirma los permisos ni implica que la persona salió.
        let unavailable = || {
            fail(
                503,
                "El bot todavía se está conectando. Prueba en unos segundos.",
            )
        };
        let m = result.map_err(|_| unavailable())?.map(Arc::new);
        if m.as_ref()
            .is_some_and(|m| id(&m["user"]["id"]) != Some(uid))
        {
            return Err(unavailable());
        }
        let mut members = self.people.members.lock();
        // Una baja o un cambio de permisos durante la consulta tiene prioridad.
        if let Some((t, current)) = members.get(&uid)
            && *t > Instant::now()
        {
            return Ok(current.clone());
        }
        members.insert(uid, (Instant::now() + MEMBER_TTL, m.clone()));
        Ok(m)
    }
    pub(super) fn cached_person(&self, uid: u64) -> Option<Value> {
        let key = uid.to_string();
        if let Some(m) = self.bot.cache().guild(self.gid).and_then(|g| g.member(uid)) {
            return Some(data(self.gid, &key, &m["user"], &m));
        }
        self.bot
            .cache()
            .user(uid)
            .map(|u| data(self.gid, &key, &u, &Value::Null))
    }
    fn known_person(&self, key: &str) -> Option<Value> {
        self.people
            .users
            .lock()
            .get(key)
            .filter(|(t, _)| *t > Instant::now())
            .map(|(_, p)| p.clone())
    }
    fn cache_person(&self, key: &str, p: Value) -> Value {
        let mut cache = self.people.users.lock();
        if cache.len() > 5000 {
            cache.clear()
        }
        let ttl = if p["username"].is_null() { 600 } else { 3600 };
        cache.insert(
            key.into(),
            (Instant::now() + Duration::from_secs(ttl), p.clone()),
        );
        p
    }
    pub(super) async fn person(&self, key: &str, fetch: bool) -> Value {
        if let Some(p) = self.known_person(key) {
            return p;
        }
        let Ok(uid) = key.parse::<u64>() else {
            return missing(key);
        };
        if let Some(p) = self.cached_person(uid) {
            return self.cache_person(key, p);
        }
        if !fetch {
            return missing(key);
        }
        let _permit = self.people.gate.acquire().await;
        if let Some(p) = self.known_person(key) {
            return p;
        }
        let p = match self.bot.rest().get(format!("users/{uid}")).await {
            Ok(user) if user["username"].is_string() => data(self.gid, key, &user, &Value::Null),
            _ => missing(key),
        };
        self.cache_person(key, p)
    }
    pub(super) async fn people(&self, keys: Vec<String>, fetch: bool) -> Vec<Value> {
        let mut seen = HashSet::new();
        join_all(
            keys.iter()
                .filter(|k| seen.insert(k.as_str()))
                .map(|k| self.person(k, fetch)),
        )
        .await
    }
    pub(super) async fn viewer(self: &Shared, token: &str, renew: &mut bool) -> Result<Viewer> {
        let Some((g, uid, due)) = self
            .db
            .session_info(token)?
            .filter(|(g, _, _)| *g == self.gid)
        else {
            return Err(fail(401, "Inicia sesión con ,web en el servidor."));
        };
        let guild = self.guild()?;
        let Some(member) = self.checked_member(uid).await? else {
            self.scan(move |s| Ok(s.db.end_sessions(g, uid)?)).await?;
            return Err(fail(403, "Ya no estás en el servidor."));
        };
        if due {
            if !self.db.renew_if_active(token)? {
                return Err(fail(401, "Inicia sesión con ,web en el servidor."));
            }
            *renew = true
        }
        self.online.lock().insert(uid, Instant::now());
        let manager = guild
            .permissions(uid, &member, None)
            .contains(Permissions::MANAGE_GUILD);
        Ok(Viewer {
            uid,
            member,
            manager,
        })
    }
    pub(super) async fn search(self: &Shared, uid: u64, q: &str, mentions: bool) -> Result<Value> {
        let q = if mentions {
            casefold(prefix(q.trim().trim_start_matches('@'), 32)).into_owned()
        } else {
            casefold(prefix(q.trim(), 100))
                .trim_start_matches('@')
                .to_owned()
        };
        if !mentions && q.is_empty() {
            return Ok(json!({"people":[]}));
        }
        let keys = self
            .scan(move |s| {
                if !mentions {
                    return Ok(s.owners(1)?.iter().map(ToString::to_string).collect());
                }
                let mut known = s.people.known.lock();
                if known.as_ref().is_none_or(|(t, _)| *t <= Instant::now()) {
                    *known = Some((
                        Instant::now() + Duration::from_secs(300),
                        s.db.known_people(s.gid)?,
                    ))
                }
                Ok(known
                    .iter()
                    .flat_map(|(_, ids)| ids.iter().take(300).map(ToString::to_string))
                    .collect())
            })
            .await?;
        let mut starts = vec![];
        let mut contains = vec![];
        for p in self.people(keys, false).await {
            if p["username"].is_null() || mentions && id(&p["id"]) == Some(uid) {
                continue;
            }
            let names = [
                casefold(string(&p["name"])),
                casefold(string(&p["username"])),
            ];
            if mentions && names.iter().any(|s| s.starts_with(&q)) {
                starts.push(p)
            } else if names.iter().any(|s| s.contains(&q)) {
                contains.push(p)
            }
        }
        starts.extend(contains);
        starts.truncate(8);
        if !mentions {
            return Ok(json!({"people":starts}));
        }
        if !q.is_empty()
            && starts.len() < 8
            && let Ok(Ok(members)) = timeout(
                Duration::from_secs(3),
                self.bot.query_members(self.gid, &q, 8),
            )
            .await
        {
            for m in members {
                if starts.len() >= 8 {
                    break;
                }
                let Some(u) = id(&m["user"]["id"]) else {
                    continue;
                };
                if u == uid || truth(&m["user"]["bot"]) {
                    continue;
                }
                let key = u.to_string();
                let p = self.cache_person(&key, data(self.gid, &key, &m["user"], &m));
                self.people
                    .members
                    .lock()
                    .insert(u, (Instant::now() + MEMBER_TTL, Some(Arc::new(m))));
                if !starts.iter().any(|p| id(&p["id"]) == Some(u)) {
                    starts.push(p)
                }
            }
        }
        Ok(json!({"items":starts}))
    }
    pub(super) async fn profile(self: &Shared, user: u64, viewer: u64) -> Result<Value> {
        let g = self.guild()?;
        let member = match g.member(user) {
            Some(m) => Some(m),
            None => self.member(user).await,
        };
        let m = member.as_deref().unwrap_or(&Value::Null);
        let mut roles: Vec<_> = list(&m["roles"])
            .iter()
            .filter_map(id)
            .filter(|r| *r != self.gid)
            .filter_map(|r| g.role(r))
            .collect();
        roles.sort_by_key(|r| std::cmp::Reverse(r["position"].as_i64()));
        let roles:Vec<_>=roles.iter().take(6).map(|r|json!({"name":r["name"],"color":r["color"].as_u64().filter(|c|*c!=0).map(|c|format!("#{c:06x}"))})).collect();
        let joined = m["joined_at"]
            .as_str()
            .and_then(|d| chrono::DateTime::parse_from_rfc3339(d).ok())
            .map(|d| tagbot_core::storage::isoformat(d.to_utc()));
        let profile=self.scan(move|s|{
        let db=&s.db;let g=s.gid;let p=db.profile(g,user)?;
        let mut badges=vec![];
        for (value,steps,icon,label) in [(p.tags,&[10,50,100,250,500][..],"🎨","tags"),(p.uses,&[100,1000,5000,10000,50000],"🔥","usos"),(p.score,&[10,50,100,500],"⭐","puntos")]{
            if let Some(&n)=steps.iter().rev().find(|&&n|n<=value){
                let shown=if n>=1000{format!("{}.{:03}",n/1000,n%1000)}else{n.to_string()};
                badges.push(json!({"icon":icon,"label":format!("{shown} {label}")}))
            }
        }
        let awards=db.awards(g,user)?;
        if awards>0{let times=if awards>1{format!(" ×{awards}")}else{String::new()};badges.push(json!({"icon":"🏆","label":format!("Top 1 de la semana{times}")}))}
        if db.guess_top(g,1)?.first().is_some_and(|t|t.user_id==user){badges.push(json!({"icon":"🕵️","label":"Detective n.º 1"}))}
        if db.comment_count(g,user)? >=50{badges.push(json!({"icon":"💬","label":"Comentarista"}))}
        Ok(merge(merge(json!(p),json!(db.follow_info(g,user,viewer)?)),json!({"joined":joined,"badges":badges,"roles":roles,"guess":db.guess_stats(g,user)?,"kinds":db.kinds(g,Some(user))?})))
    }).await?;
        Ok(merge(self.person(&user.to_string(), true).await, profile))
    }
}
