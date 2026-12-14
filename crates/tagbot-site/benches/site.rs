//! web/server.py: medir una página ya caliente, con y sin render en línea.
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use criterion::{Criterion, criterion_group, criterion_main};
use tagbot_app::{App, Config};
use tagbot_discord::{json, testkit::*};
use tagbot_site::{Site, install};
use tower::ServiceExt;
fn feed(c: &mut Criterion) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let mut cfg = Config::default();
    cfg.web.enabled = true;
    cfg.web.guild_id = Some(200);
    let app = App::memory(cfg).unwrap();
    for i in 0..200 {
        app.store
            .create(
                200,
                &format!("foto {i}"),
                "hola\nhttps://example.com/a.png",
                42,
                None,
                false,
            )
            .unwrap();
    }
    let mut b = app.builder();
    install(&mut b, &app).unwrap();
    let (bot, _) = b.test().unwrap();
    let mut g = guild(200);
    g["members"] = json!([member(user(42, "ana"))]);
    rt.block_on(bot.dispatch("GUILD_CREATE", g));
    let site = Site::new(bot.clone()).unwrap();
    let router = site.router();
    let cookie = format!(
        "mika_session={}",
        bot.state::<tagbot_web::WebStore>()
            .unwrap()
            .create_session(200, 42)
            .unwrap()
    );
    for path in ["/api/feed?seed=9", "/api/feed?seed=9&render=1"] {
        c.bench_function(path, |b| {
            b.iter(|| {
                rt.block_on(async {
                    let req = Request::builder()
                        .uri(path)
                        .header("cookie", &cookie)
                        .header("accept-encoding", "gzip")
                        .body(Body::empty())
                        .unwrap();
                    let r = router.clone().oneshot(req).await.unwrap();
                    assert_eq!(r.status(), 200);
                    to_bytes(r.into_body(), 1 << 20).await.unwrap()
                })
            })
        });
    }
    rt.block_on(site.close());
    rt.block_on(bot.shutdown());
}
criterion_group!(benches, feed);
criterion_main!(benches);
