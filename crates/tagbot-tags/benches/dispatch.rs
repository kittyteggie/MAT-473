//! Rutas calientes de tagbot/tags.py. Sin gateway, DNS ni transporte real.
use criterion::{Criterion, criterion_group, criterion_main};
use futures::future::BoxFuture;
use std::sync::Arc;
use tagbot_app::{App, Config, services::TagHttp};
use tagbot_discord::{json, testkit::*};
use tagbot_net::{Download, FetchOptions, discord_media_key};

struct Offline;
impl TagHttp for Offline {
    fn fetch<'a>(
        &'a self,
        _: &'a str,
        _: FetchOptions,
    ) -> BoxFuture<'a, tagbot_core::Result<Download>> {
        panic!("Se esperaba un acierto de caché")
    }
}
fn dispatch(c: &mut Criterion) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let app = App::memory(Config::default()).unwrap();
    let mut b = app.builder();
    b.state::<Arc<dyn TagHttp>>(Arc::new(Offline));
    tagbot_tags::install(&mut b, &app).unwrap();
    let (bot, rest) = b.test().unwrap();
    rt.block_on(bot.dispatch("GUILD_CREATE", guild(200)));
    let url = "https://cdn.discordapp.com/attachments/1/2/gato.png?ex=ffffffff&hm=s";
    let key = discord_media_key(url).unwrap();
    app.store
        .create(200, "foto", &format!("{{attach:{url}}}"), 42, None, false)
        .unwrap();
    app.store
        .create(200, "hola", "Hola", 42, None, false)
        .unwrap();
    let mut ms = 1u64;
    for (name, bytes, header) in [
        ("hola", 0, false),
        ("foto", 65536, false),
        ("foto", 65536, true),
        ("foto", 1048576, false),
        ("foto", 1048576, true),
    ] {
        let mut hit = Download::new(vec![1; bytes], url, 200, "image/png");
        // El mismo nombre en Content-Disposition fuerza la ruta general del motor.
        if header {
            hit.headers.insert(
                "content-disposition",
                "attachment; filename=gato.png".parse().unwrap(),
            );
        }
        app.media_cache.put(&key, hit);
        let m = message(&format!(",t {name}"));
        c.bench_function(&format!("prefijo {name} {bytes} cabecera={header}"), |b| {
            b.iter(|| {
                ms += 6000;
                let mut m = m.clone();
                m["id"] = json!((ms << 22).to_string());
                rt.block_on(bot.dispatch("MESSAGE_CREATE", m));
                let out = rest.take();
                assert!(out[0].data()["content"].is_string());
                if bytes > 0 {
                    assert_eq!(out[0].files[0].data.len(), bytes)
                }
            })
        });
    }
    rt.block_on(bot.shutdown());
}
criterion_group!(benches, dispatch);
criterion_main!(benches);
