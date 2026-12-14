//! web/server.py: mazos, revisiones y render anticipado del feed.
use super::*;
use render::traits;
use server::{Query, number};
use sha2::{Digest, Sha256};
use std::sync::OnceLock;
use store::{DeckTag, FeedOptions};
use tagbot_py::Random;
type Revision = (String, String, [u8; 32]);
type RenderRx = watch::Receiver<Option<Value>>;
// El inicializador se ejecuta en un trabajador y fuera del mutex de la caché.
// Una invalidación cambia la celda incluso si aún se está cargando la anterior.
type Slot<T> = Arc<OnceLock<Result<Timed<Arc<T>>>>>;
fn slot<T>(entry: &mut Slot<T>) -> Slot<T> {
    if let Some(result) = entry.get()
        && !matches!(result, Ok((until, _)) if *until > Instant::now())
    {
        *entry = Slot::default();
    }
    entry.clone()
}

const MAX_DECK_BYTES: usize = 16 * 1024 * 1024;
const MAX_DECKS: usize = 300;
pub(super) struct Pool {
    pub rows: Vec<DeckTag>,
    bytes: usize,
}
struct Deck {
    pool: Arc<Pool>,
    order: Box<[usize]>,
}
type Decks = HashMap<(u64, i64, String), Timed<Arc<Deck>>>;

fn trim(decks: &mut Decks, now: Instant) {
    decks.retain(|_, (end, _)| *end > now);
    // Cada mazo tiene su orden, pero varios pueden retener la misma generación
    // del catálogo durante 30 minutos. Contar sus filas y cadenas una sola vez.
    let mut pools = HashSet::new();
    while decks.len() > MAX_DECKS || {
        pools.clear();
        let mut bytes = 0;
        for (_, d) in decks.values() {
            bytes += size_of_val(d.order.as_ref());
            if pools.insert(Arc::as_ptr(&d.pool)) {
                bytes += d.pool.bytes;
            }
        }
        bytes > MAX_DECK_BYTES
    } {
        let Some(key) = decks
            .iter()
            .min_by_key(|(_, v)| v.0)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        decks.remove(&key);
    }
}

#[derive(Default)]
pub(super) struct Feed {
    pool: Mutex<Slot<Pool>>,
    decks: Mutex<Decks>,
    owners: Mutex<HashMap<i64, Slot<Vec<OwnerId>>>>,
    rendering: Mutex<HashMap<(Revision, u64), RenderRx>>,
    results: Mutex<HashMap<Revision, (f64, Value)>>,
}
pub(super) fn revision(tag: &Tag) -> Revision {
    (
        tag.id.clone(),
        tag.stamp().into(),
        Sha256::digest(tag.content.as_bytes()).into(),
    )
}
pub(super) fn render_expiry(v: &Value) -> f64 {
    fn visit(v: &Value, end: &mut f64) {
        match v {
            Value::Object(o) => {
                for (k, v) in o {
                    if k != "src" {
                        visit(v, end)
                    }
                }
            }
            Value::Array(a) => {
                for item in a {
                    visit(item, end)
                }
            }
            Value::String(s) => {
                for url in refresh::CDN.find_iter(s) {
                    *end = end.min(tagbot_net::signature_expiry(url.as_str()) - 600.)
                }
            }
            _ => (),
        }
    }
    let mut end = now() + 1800.;
    visit(v, &mut end);
    end
}
pub(super) fn shown(row: &TagRow) -> bool {
    row.tag.nsfw == 0
        && row.tag.alias_of.as_deref().is_none_or(str::is_empty)
        && matches!(row.status.as_deref(), None | Some("" | "ok"))
        && !traits(&row.tag.content).discord
}
pub(super) fn editable(row: &TagRow, v: &Viewer) -> bool {
    v.manager || row.tag.owner_id == OwnerId::Discord(v.uid) && row.tag.locked == 0
}
pub(super) fn spread(rows: &[DeckTag], order: &mut [usize]) {
    for i in 1..order.len() {
        let previous = &rows[order[i - 1]].owner_id;
        if rows[order[i]].owner_id == *previous
            && let Some(j) =
                (i + 1..order.len().min(i + 12)).find(|&j| rows[order[j]].owner_id != *previous)
        {
            order.swap(i, j)
        }
    }
}
pub(super) fn shuffle(
    rows: &[DeckTag],
    kind: &str,
    seed: i64,
    seen: &HashSet<String>,
) -> Box<[usize]> {
    let mut rng = Random::from_i64(seed);
    let mut weighted: Vec<_> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| kind.is_empty() || r.kind == kind)
        .map(|(idx, r)| {
            let boost = 1. + 0.35 * (r.score.max(0) as f64) + 0.12 * (r.uses as f64).ln_1p();
            (rng.random().powf(1. / boost.min(4.)), idx)
        })
        .collect();
    weighted.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (mut fresh, mut old): (Vec<_>, Vec<_>) = weighted
        .into_iter()
        .map(|(_, idx)| idx)
        .partition(|&idx| !seen.contains(&rows[idx].id));
    spread(rows, &mut fresh);
    spread(rows, &mut old);
    fresh.extend(old);
    fresh.into_boxed_slice()
}
impl Site {
    pub(super) fn row(&self, uid: u64, id: &str, any: bool) -> Result<TagRow> {
        self.db
            .tag(self.gid, id, uid)?
            .filter(|r| any || shown(r))
            .ok_or_else(|| fail(404, "Ese tag no existe o solo funciona en Discord."))
    }
    pub(super) fn changed(&self) {
        let mut pool = self.feed.pool.lock();
        *pool = Slot::default();
        self.feed.decks.lock().clear();
        self.feed.owners.lock().clear();
        self.wake.notify_one()
    }
    pub(super) fn owners(&self, min: i64) -> Result<Arc<Vec<OwnerId>>> {
        let cell = slot(self.feed.owners.lock().entry(min).or_default());
        cell.get_or_init(|| {
            let rows = self.db.guess_owners(self.gid, min)?;
            Ok((Instant::now() + Duration::from_secs(600), Arc::new(rows)))
        })
        .clone()
        .map(|(_, rows)| rows)
    }
    pub(super) fn pool(&self) -> Result<Arc<Pool>> {
        let cell = slot(&mut self.feed.pool.lock());
        cell.get_or_init(|| {
            let mut rows = self.db.deck(self.gid)?;
            rows.retain_mut(|r| !traits(&std::mem::take(&mut r.content)).discord);
            let bytes = rows.capacity() * size_of::<DeckTag>()
                + rows
                    .iter()
                    .map(|r| {
                        r.id.capacity()
                            + r.kind.capacity()
                            + match &r.owner_id {
                                OwnerId::Discord(_) => 0,
                                OwnerId::Imported(s) => s.capacity(),
                            }
                    })
                    .sum::<usize>();
            Ok((
                Instant::now() + Duration::from_secs(30),
                Arc::new(Pool { rows, bytes }),
            ))
        })
        .clone()
        .map(|(_, pool)| pool)
    }
    fn deck(&self, uid: u64, seed: i64, kind: &str) -> Result<Arc<Deck>> {
        let key = (uid, seed, kind.to_owned());
        if let Some((_, d)) = self
            .feed
            .decks
            .lock()
            .get(&key)
            .filter(|(t, _)| *t > Instant::now())
        {
            return Ok(d.clone());
        }
        let pool = self.pool()?;
        let seen = self.db.seen_ids(self.gid, uid)?;
        let order = shuffle(&pool.rows, kind, seed, &seen);
        let deck = Arc::new(Deck { pool, order });
        // No repoblar la caché con un mazo invalidado durante la mezcla.
        let current = self.feed.pool.lock();
        if !deck.order.is_empty()
            && deck.pool.bytes + size_of_val(deck.order.as_ref()) <= MAX_DECK_BYTES
            && matches!(current.get(),Some(Ok((_,p))) if Arc::ptr_eq(p,&deck.pool))
        {
            let mut cache = self.feed.decks.lock();
            let time = Instant::now();
            cache.insert(key, (time + Duration::from_secs(1800), deck.clone()));
            trim(&mut cache, time);
        }
        Ok(deck)
    }
    fn feed_ids(&self, uid: u64, q: &Query, offset: i64, limit: i64) -> Result<Vec<String>> {
        let g = self.gid;
        let kind = q.get("kind");
        let mode = q.or("mode", "random");
        if !kind.is_empty() && !store::KINDS.contains(&kind) {
            return Err(fail(400, "Tipo desconocido."));
        }
        let opts = FeedOptions {
            offset,
            limit,
            kind,
            ..Default::default()
        };
        Ok(match mode {
            "random" => {
                let deck = self.deck(uid, number(q.get("seed"))?, kind)?;
                deck.order
                    .iter()
                    .skip(offset as usize)
                    .take(limit as usize)
                    .map(|&i| deck.pool.rows[i].id.clone())
                    .collect()
            }
            "top" | "new" | "uses" => self.db.feed(g, mode, opts)?,
            "user" => {
                let sort = match q.get("sort") {
                    s @ ("top" | "uses") => s,
                    _ => "new",
                };
                self.db.feed_for_owner(g, sort, opts, q.get("user"))?
            }
            "search" => {
                let query = prefix(q.get("q").trim(), 100);
                if query.is_empty() {
                    return Ok(vec![]);
                }
                self.db.feed(g, "uses", FeedOptions { query, ..opts })?
            }
            "following" => self.db.following_feed(g, uid, offset, limit, kind)?,
            "liked" => self.db.liked_feed(g, uid, offset, limit, kind)?,
            "trending" => self.db.trending(g, 7, limit, offset, kind)?,
            "collection" => {
                let item = self.collection(number(q.get("collection"))?)?;
                self.db.collection_feed(item.id, offset, limit, kind)?
            }
            _ => return Err(fail(400, "Modo de feed desconocido.")),
        })
    }
    pub(super) async fn feed(self: &Shared, v: &Viewer, q: Query) -> Result<Value> {
        let uid = v.uid;
        let offset = number(q.get("offset"))?;
        let limit = match number(q.get("limit"))? {
            0 => 12,
            n => n.min(36),
        };
        let render = q.get("render") == "1";
        // Una sola visita al pool bloqueante para el mazo y los datos de toda la página.
        let (rows, next) = self
            .scan(move |s| {
                let ids = s.feed_ids(uid, &q, offset, limit)?;
                Ok((
                    s.db.tags(s.gid, &ids, uid)?,
                    (ids.len() == limit as usize).then_some(offset + limit),
                ))
            })
            .await?;
        let items = self
            .rows_json(rows, v, render, if offset == 0 { 900 } else { 200 })
            .await?;
        Ok(json!({"items":items,"next":next}))
    }
    pub(super) async fn tag_json(self: &Shared, row: &TagRow, v: &Viewer) -> Result<Value> {
        let t = &row.tag;
        let owner_key = t.owner_id.to_string();
        let (mut owner, thumb) =
            tokio::join!(self.person(&owner_key, true), self.thumb(&row.thumb));
        if owner["username"].is_null()
            && !t.source_json.is_empty()
            && let Ok(raw) = serde_json::from_str::<Value>(&t.source_json)
            && truth(&raw["user"]["username"])
        {
            owner["name"] = raw["user"]["username"].clone()
        }
        let data;
        let viewer = if let Some(d) = &row.viewer {
            d
        } else {
            let (reactions, reacted) = self.db.reactions(&t.id, v.uid)?;
            data = store::ViewerData {
                reactions,
                reacted,
                saved: !self
                    .db
                    .saved_ids(self.gid, v.uid, std::slice::from_ref(&t.id))?
                    .is_empty(),
            };
            &data
        };
        let tr = traits(&t.content);
        Ok(
            json!({"id":t.id,"name":t.name,"owner":owner,"uses":t.uses,"created":t.created,"edited":t.edited,"ups":row.ups,"downs":row.downs,
        "score":row.ups-row.downs,"vote":row.mine,"comments":row.comments,"reactions":viewer.reactions,"reacted":viewer.reacted,"views":row.views,
        "imported":t.imported!=0,"editable":editable(row,v),"kind":(!row.kind.is_empty()).then_some(&row.kind),"thumb":thumb,"count":row.media_count,
        "saved":viewer.saved,"random":tr.random,"args":tr.args}),
        )
    }
    pub(super) fn cached(&self, key: &Revision) -> Option<Value> {
        self.feed
            .results
            .lock()
            .get(key)
            .filter(|(t, _)| *t > now())
            .map(|(_, v)| v.clone())
    }
    pub(super) async fn render_row(
        self: &Shared,
        row: &TagRow,
        v: &Viewer,
        args: &str,
    ) -> Result<Value> {
        let key = revision(&row.tag);
        if args.is_empty()
            && let Some(hit) = self.cached(&key)
        {
            return Ok(hit);
        }
        let Ok(result) = timeout(
            Duration::from_secs(45),
            self.render(&row.tag, v, args, false),
        )
        .await
        else {
            return Ok(json!({"retry":true}));
        };
        let tr = traits(&row.tag.content);
        if let Some(error) = result.get("error") {
            if truth(&result["retry"]) {
                return Ok(json!({"retry":true}));
            }
            if !args.is_empty() && !truth(&result["discord_only"]) {
                return Ok(json!({"error":error}));
            }
            let status = self.failed(&row.tag, &result, true, false)?;
            if tr.args && status == "ok" {
                return Ok(json!({"text":"","embeds":[],"media":[],"mentions":{},"ask":true}));
            }
            return Ok(json!({"skip":true}));
        }
        if args.is_empty() {
            self.learn(row, &result)?;
            if !tr.dynamic {
                let end = render_expiry(&result);
                let time = now();
                if end > time {
                    let mut cache = self.feed.results.lock();
                    if cache.len() > 2000 {
                        cache.retain(|_, (t, _)| *t > time);
                        if cache.len() > 2000 {
                            cache.clear()
                        }
                    }
                    cache.insert(key, (end, result.clone()));
                }
            }
        }
        Ok(result)
    }
    fn render_task(self: &Shared, row: &Arc<TagRow>, v: &Viewer) -> Option<RenderRx> {
        let rev = revision(&row.tag);
        if let Some(hit) = self.cached(&rev) {
            return Some(watch::channel(Some(hit)).1);
        }
        let key = (rev, v.uid);
        let mut tasks = self.feed.rendering.lock();
        if let Some(rx) = tasks.get(&key) {
            return Some(rx.clone());
        }
        if tasks.len() >= 48 {
            return None;
        }
        let (tx, rx) = watch::channel(None);
        tasks.insert(key.clone(), rx.clone());
        let site = self.clone();
        let v = v.clone();
        let row = row.clone();
        self.spawn(async move {
            let value = site.render_row(&row, &v, "").await.unwrap_or_else(|e| {
                tracing::error!("Fallo al mostrar el tag: {e:?}");
                json!({"retry":true})
            });
            let _ = tx.send(Some(value));
            site.feed.rendering.lock().remove(&key);
        });
        Some(rx)
    }
    pub(super) async fn render_api(
        self: &Shared,
        row: TagRow,
        v: &Viewer,
        args: &str,
    ) -> Result<Value> {
        if !args.is_empty() {
            self.limit(v.uid, "args", 500)?;
            return self.render_row(&row, v, prefix(args, 300)).await;
        }
        let row = Arc::new(row);
        if let Some(mut rx) = self.render_task(&row, v) {
            return Ok(rx
                .wait_for(Option::is_some)
                .await
                .ok()
                .and_then(|r| r.clone())
                .unwrap_or(json!({"retry":true})));
        }
        self.render_row(&row, v, "").await
    }
    pub(super) async fn broken(self: &Shared, row: &TagRow, v: &Viewer) -> Result<Value> {
        self.feed.results.lock().remove(&revision(&row.tag));
        Ok(json!({"broken":self.verify(&row.tag,v).await?!="ok"}))
    }
    pub(super) async fn rows_json(
        self: &Shared,
        rows: Vec<TagRow>,
        v: &Viewer,
        render: bool,
        budget: u64,
    ) -> Result<Vec<Value>> {
        let rows: Vec<_> = rows.into_iter().filter(shown).map(Arc::new).collect();
        for (i, row) in rows.iter().enumerate() {
            if render && i < 12 {
                self.prefetch(&row.tag.content)
            }
            self.prefetch(&row.thumb)
        }
        let mut tasks: Vec<_> = rows
            .iter()
            .take(if render { 12 } else { 0 })
            .map(|r| self.render_task(r, v))
            .collect();
        let first = tasks.iter_mut().flatten().take(2).map(|rx| async move {
            let _ = rx.wait_for(Option::is_some).await;
        });
        let _ = timeout(Duration::from_millis(budget), join_all(first)).await;
        let items = join_all(rows.iter().map(|r| self.tag_json(r, v))).await;
        let mut found = vec![];
        for (i, item) in items.into_iter().enumerate() {
            let mut item = item?;
            if let Some(rx) = tasks.get(i).and_then(Option::as_ref)
                && let Some(r) = rx.borrow().as_ref()
            {
                if truth(&r["skip"]) {
                    continue;
                }
                if !truth(&r["retry"]) {
                    item["render"] = r.clone()
                }
            }
            found.push(item)
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evict_oldest_deck_and_count_shared_pools_once() {
        let now = Instant::now();
        let mut cache = Decks::new();
        let pool = || {
            Arc::new(Pool {
                rows: Vec::new(),
                bytes: MAX_DECK_BYTES / 2 + 1,
            })
        };
        let p = pool();
        for seed in 0..=MAX_DECKS {
            cache.insert(
                (42, seed as i64, String::new()),
                (
                    now + Duration::from_secs(seed as u64 + 1),
                    Arc::new(Deck {
                        pool: p.clone(),
                        order: Box::new([0]),
                    }),
                ),
            );
        }
        trim(&mut cache, now);
        assert_eq!(cache.len(), MAX_DECKS);
        assert!(!cache.contains_key(&(42, 0, String::new())));
        cache.insert(
            (43, 0, String::new()),
            (
                now + Duration::from_secs(1000),
                Arc::new(Deck {
                    pool: pool(),
                    order: Box::new([0]),
                }),
            ),
        );
        trim(&mut cache, now);
        assert_eq!(cache.len(), 1);
        assert!(cache.contains_key(&(43, 0, String::new())));
        trim(&mut cache, now + Duration::from_secs(1001));
        assert!(cache.is_empty());
    }
}
