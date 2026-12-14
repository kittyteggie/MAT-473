//! Diferenciales de tagbot/web/store.py y tagbot/__main__.py contra Python 1.50.2.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use pretty_assertions::assert_eq;
use serde_json::{Value as V, json};
use std::{
    collections::HashMap,
    path::Path,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
};
use tagbot_core::{config::Env, db::Db};
use tagbot_web::{store::*, web_settings};

fn corpus() -> V {
    serde_json::from_str(include_str!("golden/web_store.json")).unwrap()
}

#[test]
fn python_settings() {
    let data = corpus();
    for step in data["settings"].as_array().unwrap() {
        let env = Env::from_pairs(
            step[0]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k, v.as_str().unwrap())),
        );
        let result = match web_settings(&env, step[1].as_u64()) {
            Ok(settings) => json!(settings),
            Err(e) => json!({"error":e.to_string()}),
        };
        assert_eq!(result, step[2], "{env:?}")
    }
}

fn isoformat(date: DateTime<chrono::FixedOffset>) -> String {
    date.to_rfc3339_opts(
        if date.timestamp_subsec_micros() == 0 {
            SecondsFormat::Secs
        } else {
            SecondsFormat::Micros
        },
        false,
    )
}

struct Replay {
    store: WebStore,
    db: Db,
    clock: Arc<AtomicI64>,
    tokens: HashMap<String, String>,
}

impl Replay {
    fn run(&mut self, step: &V) -> Result<V> {
        let w = &self.store;
        let op = step[0].as_str().unwrap();
        let args = &step[1];
        let opts = &step[2];
        let s = |n: usize| args[n].as_str().unwrap();
        let id = |n| s(n).parse::<u64>().unwrap();
        let i = |n: usize| args[n].as_i64().unwrap();
        let b = |n: usize| args[n].as_bool().unwrap();
        let token = || self.tokens.get(s(0)).map_or_else(|| s(0), String::as_str);
        let ids = |n: usize| serde_json::from_value::<Vec<String>>(args[n].clone()).unwrap();
        let strings = |v: Vec<u64>| v.into_iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let sorted = |v: std::collections::HashSet<String>| {
            let mut list: Vec<_> = v.into_iter().collect();
            list.sort();
            list
        };
        let pair = |(g, u): (u64, u64)| [g.to_string(), u.to_string()];
        Ok(match op {
            "advance" => {
                let delta = i(0) * 1_000_000;
                let now = self.clock.fetch_add(delta, Ordering::Relaxed) + delta;
                json!(isoformat(
                    DateTime::from_timestamp_micros(now).unwrap().fixed_offset()
                ))
            }
            "scalar" => json!(
                self.db
                    .lock()
                    .query_row(s(0), [], |r| r.get::<_, String>(0))?
            ),
            "is_after" => json!(is_after(
                s(0),
                DateTime::from_timestamp_micros(self.clock.load(Ordering::Relaxed))
                    .unwrap()
                    .fixed_offset()
            )),
            "sql" => {
                self.db.lock().execute_batch(s(0))?;
                V::Null
            }
            "create_login" | "create_session" => {
                let t = if op == "create_login" {
                    w.create_login(id(0), id(1))?
                } else {
                    w.create_session(id(0), id(1))?
                };
                assert_eq!(t.len(), 43);
                assert_eq!(URL_SAFE_NO_PAD.decode(&t).unwrap().len(), 32);
                assert!(!self.tokens.values().any(|old| old == &t));
                let alias = format!("$token{}", self.tokens.len());
                self.tokens.insert(alias.clone(), t);
                json!(alias)
            }
            "redeem_login" => json!(w.redeem_login(token())?.map(pair)),
            "session" => json!(w.session(token())?.map(pair)),
            "session_info" => json!(w.session_info(token())?.map(|(g, u, stale)| (
                g.to_string(),
                u.to_string(),
                stale
            ))),
            "renew_session" => json!(w.renew_session(token())?),
            "end_session" => json!(w.end_session(token())?),
            "end_sessions" => json!(w.end_sessions(id(0), id(1))?),
            "feed" => json!(w.feed(
                id(0),
                s(1),
                FeedOptions {
                    owner_id: opts["owner_id"].as_str().map(|v| v.parse().unwrap()),
                    offset: opts["offset"].as_i64().unwrap_or_default(),
                    limit: opts["limit"].as_i64().unwrap_or(20),
                    query: opts["query"].as_str().unwrap_or_default(),
                    kind: opts["kind"].as_str().unwrap_or_default(),
                }
            )?),
            "deck" => json!(w.deck(id(0))?),
            "seen_ids" => json!(sorted(w.seen_ids(id(0), id(1))?)),
            "tag" => json!(w.tag(id(0), s(1), id(2))?),
            "tags" => json!(w.tags(id(0), &ids(1), id(2))?),
            "saved_ids" => json!(sorted(w.saved_ids(id(0), id(1), &ids(2))?)),
            "profile" => json!(w.profile(id(0), id(1))?),
            "stats" => json!(w.stats(id(0))?),
            "kinds" => json!(w.kinds(id(0), args[1].as_str().map(|v| v.parse().unwrap()))?),
            "liked_feed" => json!(w.liked_feed(id(0), id(1), i(2), i(3), s(4))?),
            "comments" => json!(w.comments(s(0), i(1))?),
            "add_comment" => json!(w.add_comment(id(0), s(1), id(2), s(3))?),
            "comment" => json!(w.comment(i(0))?),
            "delete_comment" => json!(w.delete_comment(i(0))?),
            "comment_count" => json!(w.comment_count(id(0), id(1))?),
            "index_put" => json!(w.index_put(
                s(0),
                s(1),
                s(2),
                IndexOptions {
                    content: opts["content"].as_str(),
                    kind: opts["kind"].as_str().unwrap_or_default(),
                    thumb: opts["thumb"].as_str().unwrap_or_default(),
                    reason: opts["reason"].as_str().unwrap_or_default(),
                    count: opts["count"].as_i64().unwrap_or_default(),
                    verified: opts["verified"].as_bool().unwrap_or_default(),
                    fails: opts["fails"].as_i64().unwrap_or_default(),
                    again: TimeDelta::seconds(opts["again"].as_i64().unwrap_or(604800)),
                }
            )?),
            "index_get" => json!(w.index_get(s(0))?),
            "index_drop" => json!(w.index_drop(s(0))?),
            "index_postpone" => json!(w.index_postpone(s(0), s(1), TimeDelta::seconds(i(2)))?),
            "index_missing" => json!(w.index_missing(id(0), i(1))?),
            "index_due" => json!(w.index_due(id(0), i(1))?),
            "index_summary" => json!(w.index_summary(id(0))?),
            "index_prune" => json!(w.index_prune()?),
            "unfurl" => json!(w.unfurl(s(0))?),
            "save_unfurl" => json!(w.save_unfurl(s(0), &args[1], args[2].as_f64().unwrap())?),
            "drop_unfurl" => json!(w.drop_unfurl(s(0))?),
            "prune_unfurl" => json!(w.prune_unfurl()?),
            "follow" => json!(w.follow(id(0), id(1), id(2), b(3))?),
            "follow_info" => json!(w.follow_info(id(0), id(1), id(2))?),
            "followed_ids" => json!(strings(w.followed_ids(id(0), id(1))?)),
            "following_feed" => json!(w.following_feed(id(0), id(1), i(2), i(3), s(4))?),
            "react" => json!(w.react(id(0), s(1), id(2), s(3))?),
            "reactions" => json!(w.reactions(s(0), id(1))?),
            "collections" => json!(w.collections(id(0), id(1), args[2].as_str())?),
            "collection" => json!(w.collection(id(0), i(1))?),
            "create_collection" => json!(w.create_collection(id(0), id(1), s(2))?),
            "delete_collection" => json!(w.delete_collection(i(0))?),
            "toggle_item" => json!(w.toggle_item(i(0), s(1))?),
            "collection_feed" => json!(w.collection_feed(i(0), i(1), i(2), s(3))?),
            "has_item" => json!(w.has_item(i(0), s(1))?),
            "collection_cover" => json!(w.collection_cover(i(0))?),
            "view" => json!(w.view(id(0), s(1), id(2))?),
            "views" => json!(w.views(s(0))?),
            "trending" => json!(w.trending(id(0), i(1), i(2), i(3), s(4))?),
            "creators" => json!(w.creators(id(0), i(1))?),
            "totals" => json!(w.totals(id(0))?),
            "pref" => json!(w.pref(id(0), id(1), s(2), s(3))?),
            "set_pref" => json!(w.set_pref(id(0), id(1), s(2), s(3))?),
            "milestone" => json!(w.milestone(s(0), i(1))?),
            "award" => json!(w.award(id(0), s(1), id(2), s(3))?),
            "awards" => json!(w.awards(id(0), id(1))?),
            "guess_owners" => json!(w.guess_owners(id(0), i(1))?),
            "guess_result" => json!(w.guess_result(id(0), id(1), b(2))?),
            "guess_stats" => json!(w.guess_stats(id(0), id(1))?),
            "guess_top" => json!(w.guess_top(id(0), i(1))?),
            "upload_usage" => json!(w.upload_usage(id(0), id(1))?),
            "add_upload" => json!(w.add_upload(s(0), id(1), id(2), i(3))?),
            "activity" => json!(w.activity(id(0), id(1), i(2))?),
            "activity_seen" => json!(isoformat(w.activity_seen(id(0), id(1))?)),
            "unread" => json!(w.unread(id(0), id(1))?),
            "mark_read" => json!(w.mark_read(id(0), id(1), s(2))?),
            "known_people" => json!(strings(w.known_people(id(0))?)),
            _ => panic!("{op}"),
        })
    }
}

#[test]
fn python_store_replay() {
    let data = corpus();
    let db = Db::memory().unwrap();
    db.lock()
        .execute_batch(include_str!("golden/schema.sql"))
        .unwrap();
    db.lock()
        .execute_batch(data["inserts"].as_str().unwrap())
        .unwrap();
    let start = data["start"]
        .as_str()
        .unwrap()
        .parse::<DateTime<Utc>>()
        .unwrap();
    let clock = Arc::new(AtomicI64::new(start.timestamp_micros()));
    let time = clock.clone();
    let store = WebStore::with_clock(db.clone(), move || {
        DateTime::from_timestamp_micros(time.load(Ordering::Relaxed)).unwrap()
    })
    .unwrap();
    let mut replay = Replay {
        store,
        db,
        clock,
        tokens: HashMap::new(),
    };
    for (n, step) in data["calls"].as_array().unwrap().iter().enumerate() {
        let value = match replay.run(step) {
            Ok(value) => value,
            Err(e) => json!({"error":e.to_string()}),
        };
        assert_eq!(
            value, step[3],
            "paso {n}: {} {} {}",
            step[0], step[1], step[2]
        );
    }
}

fn python(path: &Path, tokens: &[String]) -> Vec<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let python = std::env::var_os("TAGBOT_PYTHON").unwrap_or_else(|| "python3".into());
    let out = Command::new(python)
        .current_dir(root.join("python-ref"))
        .args(["-B", "../tools/golden/web_store_cases.py", "--cross"])
        .arg(path)
        .args(tokens)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

#[test]
fn database_python_rust_python() {
    // Necesita el bot de Python 1.50.2, que no va en el repositorio (ver CONTRIBUTING.md).
    let reference = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../python-ref/tagbot");
    if std::env::var_os("TAGBOT_PYTHON").is_none() || !reference.is_dir() {
        eprintln!("omitida: hace falta TAGBOT_PYTHON y el bot de Python en python-ref/");
        return;
    }
    const G: u64 = 111111111111111111;
    const A: u64 = 222222222222222222;
    const C: u64 = u64::MAX;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tagbot.sqlite");
    let tokens = python(&file, &[]);
    let db = Db::new(rusqlite::Connection::open(&file).unwrap());
    let start = corpus()["start"]
        .as_str()
        .unwrap()
        .parse::<DateTime<Utc>>()
        .unwrap();
    let w = WebStore::with_clock(db, move || start).unwrap();
    assert_eq!(w.redeem_login(&tokens[0]).unwrap(), Some((G, C)));
    assert_eq!(w.session_info(&tokens[1]).unwrap(), Some((G, A, false)));
    assert_eq!(w.comments("t0", 200).unwrap()[0].content, "desde Python");
    assert_eq!(
        w.unfurl(&"💀".repeat(301)).unwrap().unwrap().1,
        json!(["vista"])
    );
    let login = w.create_login(G, A).unwrap();
    let session = w.create_session(G, C).unwrap();
    w.add_comment(G, "t0", A, "desde Rust").unwrap();
    w.save_unfurl(&"💀".repeat(301), &json!(["desde Rust"]), 9e12)
        .unwrap();
    let row = w.tag(G, "t0", A).unwrap().unwrap();
    w.index_put(
        "t0",
        row.tag.stamp(),
        "ok",
        IndexOptions {
            kind: "text",
            ..Default::default()
        },
    )
    .unwrap();
    w.react(G, "t0", A, "🔥").unwrap();
    let col = w.create_collection(G, A, "🐱").unwrap();
    w.toggle_item(col, "t0").unwrap();
    drop(w);
    python(&file, &[login, session]);
}
