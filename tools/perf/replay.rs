//! Ensayo sin red de bot.py, con el montaje completo y respuestas de Discord simuladas.
use anyhow::{Result, ensure};
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde::Deserialize;
use std::{
    hint::black_box,
    sync::Arc,
    time::{Duration, Instant},
};
use tagbot_app::{App, Config, services::TagHttp};
use tagbot_core::Store;
use tagbot_discord::{Value, json, testkit::*};
use tagbot_net::{Download, FetchOptions, discord_media_key};
use tagbot_site::Site;
use tagbot_web::WebStore;
use tower::ServiceExt;

#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;
const MSG: &str = include_str!("message.json");
const URL: &str = "https://cdn.discordapp.com/attachments/1/2/ana.png?ex=ffffffff&is=1&hm=2";
const ROWS: usize = 5000;
struct Offline;
impl TagHttp for Offline {
    fn fetch<'a>(
        &'a self,
        _: &'a str,
        _: FetchOptions,
    ) -> futures::future::BoxFuture<'a, tagbot_core::Result<Download>> {
        Box::pin(async { panic!("falló la caché, se prohibió la descarga") })
    }
}
#[derive(Deserialize)]
struct PartialEvent<'a> {
    #[serde(borrow)]
    d: PartialData<'a>,
}
#[derive(Deserialize)]
struct PartialData<'a> {
    content: &'a str,
    author: Author<'a>,
    guild_id: &'a str,
}
#[derive(Deserialize)]
struct Author<'a> {
    id: &'a str,
}
fn rss(name: &str) {
    let text = std::fs::read_to_string("/proc/self/status").unwrap();
    println!(
        "{name} {}",
        text.lines().find(|s| s.starts_with("VmRSS:")).unwrap()
    );
}
mod timing;
use timing::{measure, stats};
fn storage(value: &Value) -> (usize, usize, usize) {
    let mut n = 0;
    let mut count = 0;
    let mut bytes = 0;
    match value {
        Value::String(s) => {
            n += usize::from(!s.is_empty());
            bytes += s.capacity();
        }
        Value::Array(a) => {
            count += usize::from(a.capacity() > 0);
            bytes += a.capacity() * size_of::<Value>();
            for v in a {
                let (s, c, b) = storage(v);
                n += s;
                count += c;
                bytes += b;
            }
        }
        Value::Object(o) => {
            count += usize::from(!o.is_empty());
            for (key, v) in o {
                let (s, c, b) = storage(v);
                n += s + usize::from(!key.is_empty());
                count += c;
                bytes += b + size_of::<(String, Value)>() + key.capacity();
            }
        }
        _ => {}
    }
    (n, count, bytes)
}
fn database() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("replay.db");
    let db = Store::open(&path)?;
    db.transaction(|tx| {
        for i in 0..ROWS {
            tx.create(
                200,
                &format!("row{i}"),
                "Una publicación para medir el coste de recorrer los tags",
                42,
                None,
                false,
            )?;
        }
        Ok(())
    })?;

    let scan = |s: &Store| {
        black_box(s.search_tags(200, "never-matches", true, 10).unwrap());
    };
    measure("WAL indexed get", 1000, || {
        black_box(db.get(200, "row1").unwrap());
    });
    measure("WAL scan", 25, || scan(&db));
    // Un solo Store como en producción. El control antiguo abría otro escritor.
    for label in [
        "lookup during search",
        "lookup during top",
        "lookup during backup",
    ] {
        let web = WebStore::new(db.db())?;
        let mut times = Vec::new();
        std::thread::scope(|s| {
            let handle = s.spawn(|| match label {
                "lookup during search" => {
                    for _ in 0..50 {
                        scan(&db);
                    }
                }
                "lookup during top" => {
                    for _ in 0..50 {
                        black_box(web.feed(200, "top", Default::default()).unwrap());
                    }
                }
                _ => {
                    for _ in 0..10 {
                        black_box(db.backup(dir.path(), 1).unwrap());
                    }
                }
            });
            while times.is_empty() || !handle.is_finished() {
                let t = Instant::now();
                black_box(db.get(200, "row1").unwrap());
                times.push(t.elapsed());
                std::thread::sleep(Duration::from_micros(100));
            }
            handle.join().unwrap();
        });
        stats(label, times);
    }
    let app = App::with_store(Config::default(), db)?;
    std::thread::scope(|scope| {
        let writer = scope.spawn(|| {
            measure("WAL lock change", 3000, || {
                app.put_lock(200, 43, 999, None, "uwu", false).unwrap();
            });
        });
        let mut reads = Vec::new();
        while reads.is_empty() || !writer.is_finished() {
            let t = Instant::now();
            black_box(app.uwu_mode(Some(200), 42));
            reads.push(t.elapsed());
            std::thread::yield_now();
        }
        writer.join().unwrap();
        stats("predicate during commits", reads);
    });
    Ok(())
}

// Alternar el orden de las dos variantes. Solo se modifica la base desechable.
fn imports() -> Result<()> {
    let tags: Vec<_> = (0..ROWS)
        .map(|i| {
            json!({
                "name":format!("row{i}"),"id":i.to_string(),"content":"Hola {user}, ¿cómo estás?",
                "user":{"id":(i%100+1).to_string()},"uses":i%37,
                "created":format!("2024-03-01T13:28:21.{:06}+00:00", (i*1999)%1000000)
            })
        })
        .collect();
    let payload = serde_json::to_vec(&tags)?;
    let mut samples = [Vec::new(), Vec::new()];
    let mut replacements = [Vec::new(), Vec::new()];
    for round in 0..12 {
        for i in [round % 2, 1 - round % 2] {
            let dir = tempfile::tempdir()?;
            let db = Store::open(dir.path().join("import.db"))?;
            WebStore::new(db.db())?;
            if i == 0 {
                db.db()
                    .lock()
                    .execute_batch("DROP INDEX IF EXISTS tags_guild_created_name")?;
            } else {
                db.db().lock().execute_batch("CREATE INDEX IF NOT EXISTS tags_guild_created_name ON tags(guild_id, created DESC, name_key)")?;
            }
            let t = Instant::now();
            let report = tagbot_core::import_tags(&db, &payload, 200, 42, false)?;
            let elapsed = t.elapsed();
            ensure!(report.created == ROWS, "{report:?}");
            let t = Instant::now();
            let report = tagbot_core::import_tags(&db, &payload, 200, 42, true)?;
            let updated = t.elapsed();
            ensure!(report.updated == ROWS, "{report:?}");
            if round > 0 {
                samples[i].push(elapsed);
                replacements[i].push(updated);
            }
        }
    }
    let [before, after] = samples;
    stats("import 5000 no index", before);
    stats("import 5000 with index", after);
    let [before, after] = replacements;
    stats("replace 5000 no index", before);
    stats("replace 5000 with index", after);
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let start = Instant::now();
    let args = std::env::args().collect::<Vec<_>>();
    let n = args
        .get(1)
        .map(|v| v.parse())
        .transpose()?
        .unwrap_or(300usize)
        .max(1);
    let latency = Duration::from_millis(args.get(2).map(|v| v.parse()).transpose()?.unwrap_or(0));
    let mut config = Config::default();
    config.web.guild_id = Some(200);
    config.web.enabled = true;
    let state = App::memory(config)?;
    let open = start.elapsed();
    let (pre, _) = tagbot_bot::assemble(&state)?.test()?;
    tagbot_bot::verify(&pre, true)?;
    drop(pre);
    let mut builder = tagbot_bot::assemble(&state)?;
    builder.state::<Arc<dyn TagHttp>>(Arc::new(Offline));
    let (bot, rest) = builder.test()?;
    rest.set_latency(latency);
    let assembled = start.elapsed();
    let _ = bot.rest().get("users/@me").await?;
    bot.sync(999, None).await?;
    bot.dispatch("READY", json!({"user":user(999,"TagBot")}))
        .await;
    let mut g = guild(200);
    g["roles"][0]["permissions"] = json!("536947712");
    g["members"]
        .as_array_mut()
        .unwrap()
        .push(member(user(42, "Ana")));
    bot.dispatch("GUILD_CREATE", g).await;
    println!(
        "open={open:?} verified+assembled={assembled:?} fake READY={:?} workers={} latency={latency:?}",
        start.elapsed(),
        tokio::runtime::Handle::current().metrics().num_workers()
    );
    rss("idle");
    rest.take();
    let text = state.store.create(200, "saludo", "Hola", 42, None, false)?;
    state
        .store
        .create(200, "foto", &format!("{{attach:{URL}}}"), 42, None, false)?;
    state.media_cache.put(
        &discord_media_key(URL).unwrap(),
        Download::new(vec![42; 1024 * 1024], URL, 200, "image/png"),
    );
    state.put_lock(200, 43, 999, None, "uwu", false)?;
    rest.reply(
        "channels/300/webhooks",
        Ok(json!([{"user":{"id":"999"},"id":"777","token":"fake"}])),
    );
    // Tamaño de las asignaciones vivas, sin instrumentar el asignador ni usar unsafe.
    // Solo el almacenamiento de las cadenas y los contenedores visibles en Value.
    let tree: Value = serde_json::from_str(MSG)?;
    let (strings, containers, bytes) = storage(&tree);
    println!(
        "wire={} bytes, Value strings={strings} containers={containers} heap lower bound={bytes} bytes",
        MSG.len()
    );
    measure("Value parse + drop", 10000, || {
        black_box(serde_json::from_str::<Value>(black_box(MSG)).unwrap());
    });
    measure("borrowed partial + drop", 10000, || {
        let v: PartialEvent = serde_json::from_str(black_box(MSG)).unwrap();
        black_box((v.d.content, v.d.author.id, v.d.guild_id));
    });
    for case in ["ignored", "text", "attachment", "vote", "locked", "mixed"] {
        let mut times = vec![];
        let mut requests = 0;
        for i in 0..n + 5 {
            let kind = if case == "mixed" {
                match i % 100 {
                    90..=95 => "text",
                    96 => "attachment",
                    97 => "vote",
                    98..=99 => "locked",
                    _ => "ignored",
                }
            } else {
                case
            };
            let mut event: Value = serde_json::from_str(MSG)?;
            let data = &mut event["d"];
            match kind {
                "text" => data["content"] = json!(",t saludo"),
                "attachment" => data["content"] = json!(",t foto"),
                "vote" => *data = click(100, &format!("vote:up:{}", text.id)),
                "locked" => {
                    data["author"]["id"] = json!("43");
                    data["content"] = json!("El perro corre por la carretera.");
                }
                _ => {}
            }
            // Avanzar el reloj de Discord, no saltarse el cooldown del comando.
            let seq =
                1_400_000_000_000_000_000u64 + (((requests_offset(case) + i as u64) * 6000) << 22);
            data["id"] = json!(seq.to_string());
            if kind == "vote" {
                event["t"] = json!("INTERACTION_CREATE");
            }
            let line = event.to_string();
            let t = Instant::now();
            let mut packet: Value = serde_json::from_str(&line)?;
            let data = packet["d"].take();
            bot.dispatch(packet["t"].as_str().unwrap(), data).await;
            let elapsed = t.elapsed();
            let calls = rest.take();
            if i < 5 {
                continue;
            }
            let valid = match kind {
                "ignored" => calls.is_empty(),
                "text" => {
                    calls.len() == 1
                        && calls[0].data()["content"]
                            .as_str()
                            .is_some_and(|s| s.ends_with("Hola"))
                }
                "attachment" => {
                    calls.len() == 1
                        && calls[0]
                            .files
                            .first()
                            .is_some_and(|f| f.data.len() == 1024 * 1024)
                }
                "vote" => calls.len() == 2 && calls[0].body["type"] == 7 && calls[1].ephemeral(),
                "locked" => calls.len() == 2 && calls[1].path.starts_with("webhooks/777/"),
                _ => false,
            };
            ensure!(
                valid,
                "{kind} inesperado {:?}",
                calls.iter().map(|c| (&c.path, &c.body)).collect::<Vec<_>>()
            );
            requests += calls.len();
            times.push(elapsed);
        }
        stats(&format!("{case} ({requests} calls)"), times);
    }
    rss("after replay");
    for i in 0..ROWS {
        state
            .store
            .create(200, &format!("row{i}"), "hola", 42, None, false)?;
    }
    let token = bot.state::<WebStore>()?.create_session(200, 42)?;
    let site = Site::new(bot.clone())?;
    let router = site.router();
    for mode in [
        "random&seed=5",
        "new",
        "top",
        "search&q=row",
        "new&render=1",
    ] {
        let mut times = vec![];
        for i in 0..51 {
            let req = Request::builder()
                .uri(format!("/api/feed?mode={mode}"))
                .header("host", "mika.onl")
                .header("cookie", format!("mika_session={token}"))
                .body(Body::empty())?;
            let t = Instant::now();
            let response = router.clone().oneshot(req).await?;
            let status = response.status();
            let bytes = to_bytes(response.into_body(), 1024 * 1024).await?;
            let elapsed = t.elapsed();
            let body: Value = serde_json::from_slice(&bytes)?;
            ensure!(
                status.is_success()
                    && body["items"]
                        .as_array()
                        .is_some_and(|rows| rows.len() == 12),
                "{status} {body}"
            );
            if i > 0 {
                times.push(elapsed);
            } else {
                println!("{mode} cold={elapsed:?}");
            }
        }
        stats(mode, times);
    }
    rss("after feeds");
    if args.get(3).is_some_and(|s| s == "stress") {
        let mut times = Vec::new();
        for seed in 6..=304 {
            let req = Request::builder()
                .uri(format!("/api/feed?mode=random&seed={seed}"))
                .header("host", "mika.onl")
                .header("cookie", format!("mika_session={token}"))
                .body(Body::empty())?;
            let start = Instant::now();
            let response = router.clone().oneshot(req).await?;
            ensure!(response.status().is_success());
            let bytes = to_bytes(response.into_body(), 1024 * 1024).await?;
            times.push(start.elapsed());
            ensure!(
                serde_json::from_slice::<Value>(&bytes)?["items"]
                    .as_array()
                    .is_some_and(|v| v.len() == 12)
            );
        }
        stats("new deck per page", times);
        rss("after 300 decks");
        imports()?;
    }
    if latency.is_zero() {
        // El registro no aplica los límites de Discord. Aquí se mide solo la concurrencia local.
        let mut packet: Value = serde_json::from_str(MSG)?;
        packet["d"]["content"] = json!(",t saludo");
        rest.set_latency(Duration::from_millis(25));
        let t = Instant::now();
        for i in 0..100 {
            packet["d"]["author"]["id"] = json!((5000 + i).to_string());
            bot.submit("MESSAGE_CREATE", packet["d"].clone());
        }
        bot.idle().await;
        let calls = rest.take();
        ensure!(
            calls.len() == 100
                && calls.iter().all(|c| c.data()["content"]
                    .as_str()
                    .is_some_and(|s| s.ends_with("Hola")))
        );
        println!(
            "100 concurrent text, simulated 25 ms each = {:?}",
            t.elapsed()
        );
        let t = Instant::now();
        for i in 0..10000 {
            let mut event: Value = serde_json::from_str(MSG)?;
            event["d"]["id"] = json!((1_400_000_000_000_000_000u64 + i).to_string());
            bot.submit("MESSAGE_CREATE", event["d"].take());
        }
        bot.idle().await;
        println!("10k ignored with parser, id update = {:?}", t.elapsed());
        rss("before 64 MiB cache");
        for i in 0..64 {
            state.media_cache.put(
                &format!("dummy{i}"),
                Download::new(vec![42; 1024 * 1024], URL, 200, "image/png"),
            );
        }
        rss("after 64 MiB cache");
    }
    site.close().await;
    bot.shutdown().await;
    database()?;
    Ok(())
}
fn requests_offset(s: &str) -> u64 {
    ["ignored", "text", "attachment", "vote", "locked", "mixed"]
        .iter()
        .position(|&x| x == s)
        .unwrap() as u64
        * 100_000
}
