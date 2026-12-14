//! web/server.py: actividad, comentarios, colecciones, exploración y juego.
use super::*;
use cog::Notice;
use feed::shown;
use store::{Collection, Comment};
use tagbot_py::Random;
pub(super) struct Round {
    until: Instant,
    uid: u64,
    tag: String,
    pub(super) answer: OwnerId,
}
fn mentioned(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    MENTION
        .captures_iter(text)
        .map(|m| m[1].to_owned())
        .filter(|id| seen.insert(id.clone()))
        .collect()
}
impl Site {
    pub(super) async fn explore(self: &Shared, v: &Viewer, tab: &str) -> Result<Value> {
        let uid = v.uid;
        let tab = tab.to_owned();
        match tab.as_str() {
            "creators" => {
                let rows = self.scan(|s| Ok(s.db.creators(s.gid, 30)?)).await?;
                let items = join_all(rows.iter().map(|r| async move {
                    merge(
                        json!(r),
                        json!({"person":self.person(&r.owner_id.to_string(),true).await}),
                    )
                }))
                .await;
                Ok(json!({"items":items}))
            }
            "totals" => {
                self.scan(|s| {
                    Ok(merge(
                        merge(json!(s.db.stats(s.gid)?), json!(s.db.totals(s.gid)?)),
                        json!({"kinds":s.db.kinds(s.gid,None)?}),
                    ))
                })
                .await
            }
            _ => {
                let rows = self
                    .scan(move |s| {
                        let ids = if tab == "trending" {
                            s.db.trending(s.gid, 7, 60, 0, "")?
                        } else {
                            s.db.feed(
                                s.gid,
                                match tab.as_str() {
                                    "new" | "uses" => &tab,
                                    _ => "top",
                                },
                                store::FeedOptions {
                                    limit: 60,
                                    ..Default::default()
                                },
                            )?
                        };
                        Ok(s.db.tags(s.gid, &ids, uid)?)
                    })
                    .await?;
                Ok(json!({"items":self.rows_json(rows,v,false,0).await?}))
            }
        }
    }
    pub(super) async fn activity(self: &Shared, v: &Viewer) -> Result<Value> {
        let uid = v.uid;
        let (seen, events, rows) = self
            .scan(move |s| {
                let seen = s.db.activity_seen(s.gid, uid)?;
                let events = s.db.activity(s.gid, uid, 60)?;
                let mut unique = HashSet::new();
                let ids: Vec<_> = events
                    .iter()
                    .map(|e| &e.tag_id)
                    .filter(|id| !id.is_empty() && unique.insert(*id))
                    .cloned()
                    .collect();
                let rows = s.db.tags(s.gid, &ids, uid)?;
                Ok((seen, events, rows))
            })
            .await?;
        let actors = events
            .iter()
            .filter_map(|e| e.actor.map(|u| u.to_string()))
            .collect();
        let (tags, people) =
            tokio::join!(self.rows_json(rows, v, false, 0), self.people(actors, true));
        let tags = tags?;
        let mut unread = 0;
        let mut items = vec![];
        for e in events {
            let tag = if e.tag_id.is_empty() {
                Value::Null
            } else {
                let Some(t) = tags.iter().find(|t| t["id"] == e.tag_id) else {
                    continue;
                };
                json!({"id":t["id"],"name":t["name"],"kind":t["kind"],"thumb":t["thumb"],"score":t["score"]})
            };
            let actor = e
                .actor
                .and_then(|u| people.iter().find(|p| id(&p["id"]) == Some(u)));
            let new = store::is_after(&e.created, seen);
            unread += i32::from(new);
            items.push(json!({"type":e.kind,"actor":actor,"tag":tag,"text":self.plain(&e.text).await,"count":e.n,"created":e.created,"unread":new}))
        }
        Ok(json!({"items":items,"unread":unread}))
    }
    async fn names(&self, text: &str) -> Value {
        let mut names = json!({});
        for p in self
            .people(mentioned(text).into_iter().take(20).collect(), true)
            .await
        {
            names[string(&p["id"])] = p["name"].clone()
        }
        names
    }
    async fn plain(&self, text: &str) -> String {
        let names = self.names(text).await;
        MENTION
            .replace_all(text, |m: &regex::Captures<'_>| {
                format!("@{}", names[&m[1]].as_str().unwrap_or("usuario"))
            })
            .into_owned()
    }
    async fn comment_json(&self, c: &Comment, uid: u64) -> Value {
        let key = c.user_id.to_string();
        let (author, names) = tokio::join!(self.person(&key, true), self.names(&c.content));
        json!({"id":c.id,"content":c.content,"created":c.created,"author":author,"mine":c.user_id==uid,"mentions":names})
    }
    pub(super) async fn comments(self: &Shared, tag: String, v: &Viewer) -> Result<Value> {
        let rows = self.scan(move |s| Ok(s.db.comments(&tag, 200)?)).await?;
        self.people(rows.iter().map(|r| r.user_id.to_string()).collect(), true)
            .await;
        let items = join_all(rows.iter().map(|c| self.comment_json(c, v.uid))).await;
        Ok(json!({"items":items,"manager":v.manager}))
    }
    pub(super) async fn comment(self: &Shared, t: &Tag, uid: u64, content: &str) -> Result<Value> {
        self.unlocked(uid)?;
        self.limit(uid, "comment", 5000)?;
        let tag_id = t.id.clone();
        let text = content.to_owned();
        let c = self
            .scan(move |s| {
                s.publish(uid, || {
                    s.row(uid, &tag_id, false)?;
                    Ok(s.db.add_comment(s.gid, &tag_id, uid, &text)?)
                })
            })
            .await?;
        let plain = self.plain(&c.content).await;
        if let OwnerId::Discord(owner) = t.owner_id
            && owner != uid
        {
            self.notify(
                owner,
                Notice::Comment {
                    author: uid,
                    tag: t.name.clone(),
                    content: plain.clone(),
                    mention: false,
                },
            )
        }
        for u in mentioned(&c.content)
            .into_iter()
            .filter_map(|s| s.parse().ok())
            .filter(|&u| u != uid && t.owner_id != OwnerId::Discord(u))
            .take(5)
        {
            if self.member(u).await.is_some() {
                self.notify(
                    u,
                    Notice::Comment {
                        author: uid,
                        tag: t.name.clone(),
                        content: plain.clone(),
                        mention: true,
                    },
                )
            }
        }
        Ok(self.comment_json(&c, uid).await)
    }
    pub(super) async fn vote(self: &Shared, t: &Tag, v: &Viewer, value: &Value) -> Result<Value> {
        let value = match value.as_f64() {
            Some(1.) => 1,
            Some(-1.) => -1,
            _ if value == true => 1,
            _ => return Err(fail(400, "Un voto es 1 o -1.")),
        };
        self.app.store.vote(self.gid, &t.id, v.uid, value)?;
        let updated = self.row(v.uid, &t.id, false)?;
        let mut reached = None;
        for m in [5, 10, 25, 50, 100, 250, 500] {
            if updated.ups - updated.downs >= m && self.db.milestone(&t.id, m)? {
                reached = Some(m)
            }
        }
        if let Some(score) = reached
            && let OwnerId::Discord(owner) = t.owner_id
            && owner != v.uid
        {
            self.notify(
                owner,
                Notice::Milestone {
                    tag: t.name.clone(),
                    score,
                },
            );
        }
        self.tag_json(&updated, v).await
    }
    pub(super) fn collection(&self, id: i64) -> Result<Collection> {
        self.db
            .collection(self.gid, id)?
            .ok_or_else(|| fail(404, "Esa colección no existe."))
    }
    pub(super) fn own_collection(&self, id: i64, uid: u64) -> Result<()> {
        if self.collection(id)?.owner_id != uid {
            return Err(fail(403, "Esa colección no es tuya."));
        }
        Ok(())
    }
    pub(super) async fn collection_json(self: &Shared, c: &Collection, uid: u64) -> Value {
        let key = c.owner_id.to_string();
        let (owner, thumb) = tokio::join!(self.person(&key, true), self.thumb(&c.cover));
        let mut item = json!({"id":c.id,"name":c.name,"size":c.size,"owner":owner,"mine":c.owner_id==uid,"thumb":thumb});
        if let Some(has) = c.has {
            item["has"] = has.into()
        }
        item
    }
    pub(super) async fn collections(self: &Shared, uid: u64, q: server::Query) -> Result<Value> {
        let owner = match q.get("user") {
            "" => uid,
            s => match s.parse() {
                Ok(id) => id,
                Err(_) => return Ok(json!({"items":[]})),
            },
        };
        let items = self
            .scan(move |s| {
                Ok(s.db.collections(s.gid, owner, q.0.get("tag").map(String::as_str))?)
            })
            .await?;
        let items = join_all(items.iter().map(|c| self.collection_json(c, uid))).await;
        Ok(json!({"items":items}))
    }
    pub(super) async fn guess(self: &Shared, v: &Viewer) -> Result<Value> {
        self.limit(v.uid, "guess", 500)?;
        let (owners, pool) = self
            .scan(|s| {
                let owners = s.owners(3)?;
                if owners.len() < 4 {
                    return Err(fail(400, "Hace falta más gente con tags para jugar."));
                }
                let set: HashSet<_> = owners.iter().collect();
                let pool: Vec<_> = s
                    .pool()?
                    .rows
                    .iter()
                    .filter(|t| set.contains(&t.owner_id))
                    .map(|t| t.id.clone())
                    .collect();
                Ok((owners, pool))
            })
            .await?;
        let mut rng = Random::from_u64(getrandom::u64().map_err(internal)?);
        for _ in 0..12 {
            if pool.is_empty() {
                break;
            }
            let Some(row) = self
                .db
                .tag(self.gid, rng.choice(&pool), v.uid)?
                .filter(shown)
            else {
                continue;
            };
            let owner = &row.tag.owner_id;
            if !owners.contains(owner) {
                continue;
            }
            let result = self.render_row(&row, v, "").await?;
            if truth(&result["skip"]) || truth(&result["retry"]) {
                continue;
            }
            let others: Vec<_> = owners
                .iter()
                .filter(|&o| o != owner)
                .map(ToString::to_string)
                .collect();
            let mut options = rng.sample(&others, 3);
            options.push(owner.to_string());
            rng.shuffle(&mut options);
            let key = token::<9>()?;
            {
                let now = Instant::now();
                let mut rounds = self.rounds.lock();
                rounds.retain(|_, r| r.until > now);
                rounds.insert(
                    key.clone(),
                    Round {
                        until: now + Duration::from_secs(900),
                        uid: v.uid,
                        tag: row.tag.id,
                        answer: owner.clone(),
                    },
                );
            }
            return Ok(
                json!({"round":key,"render":result,"uses":row.tag.uses,"options":self.people(options,true).await,"stats":self.db.guess_stats(self.gid,v.uid)?}),
            );
        }
        Err(fail(503, "No encontré un tag para jugar. Prueba otra vez."))
    }
    pub(super) async fn answer(
        self: &Shared,
        v: &Viewer,
        key: &str,
        body: axum::body::Body,
    ) -> Result<Value> {
        let choice = py::field(&server::body(body).await?, "choice");
        // Comprobar y consumir en la misma sección, solo para el jugador de la ronda.
        let round = {
            let mut rounds = self.rounds.lock();
            let ended = || fail(404, "Esa ronda ya terminó.");
            if rounds.get(key).is_none_or(|r| r.uid != v.uid) {
                return Err(ended());
            }
            rounds
                .remove(key)
                .filter(|r| r.until >= Instant::now())
                .ok_or_else(ended)?
        };
        let answer = round.answer.to_string();
        let correct = choice == answer;
        let stats = self.db.guess_result(self.gid, v.uid, correct)?;
        let tag = match self.db.tag(self.gid, &round.tag, v.uid)?.filter(shown) {
            Some(row) => self.tag_json(&row, v).await?,
            None => Value::Null,
        };
        Ok(
            json!({"correct":correct,"answer":self.person(&answer,true).await,"tag":tag,"stats":stats}),
        )
    }
    pub(super) async fn guess_top(self: &Shared) -> Result<Value> {
        let rows = self.scan(|s| Ok(s.db.guess_top(s.gid, 20)?)).await?;
        let items = join_all(rows.iter().map(|r| async move {
            merge(
                json!(r),
                json!({"person":self.person(&r.user_id.to_string(),true).await}),
            )
        }))
        .await;
        Ok(json!({"items":items}))
    }
}
