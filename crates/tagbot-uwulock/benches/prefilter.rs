//! uwulock.py: despacho sin tarea para mensajes sin lock y repost con REST local.
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use tagbot_app::{App, Config};
use tagbot_discord::{
    json,
    testkit::{guild, message, user},
};

fn routing(c: &mut Criterion) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let _enter = rt.enter();
    let state = App::memory(Config::default()).unwrap();
    state.put_lock(200, 50, 1, None, "uwu", false).unwrap();
    let m = message("hola gente");
    let mut locked = m.clone();
    locked["author"] = user(50, "Pepe");
    let mut g = guild(200);
    g["roles"][0]["permissions"] = json!("536882176");
    for enabled in [false, true] {
        let mut builder = state.builder();
        if enabled {
            tagbot_uwulock::install(&mut builder, &state).unwrap()
        }
        let (bot, rest) = builder.test().unwrap();
        rt.block_on(bot.dispatch("READY", json!({"user":user(999,"TagBot")})));
        rt.block_on(bot.dispatch("GUILD_CREATE", g.clone()));
        rt.block_on(bot.dispatch("MESSAGE_CREATE", m.clone()));
        let unlocked = |c: &mut Criterion, name: &str| {
            c.bench_function(name, |b| {
                b.iter_batched(
                    || m.clone(),
                    |value| bot.submit("MESSAGE_CREATE", value),
                    BatchSize::SmallInput,
                )
            });
        };
        if enabled {
            unlocked(c, "despacho con uwulock");
            rest.reply(
                "channels/300/webhooks",
                Ok(json!([{"id":"900","token":"t","user":{"id":"999"}}])),
            );
            rt.block_on(bot.dispatch("MESSAGE_CREATE", locked.clone()));
            assert_eq!(rest.take().len(), 3);
            unlocked(c, "despacho durante ventana de eco");
            let mut mid = 101;
            c.bench_function("repost sin red", |b| {
                b.iter_batched(
                    || {
                        mid += 1;
                        locked["id"] = json!(mid);
                        locked.clone()
                    },
                    |value| {
                        rt.block_on(bot.dispatch("MESSAGE_CREATE", value));
                        assert_eq!(rest.take().len(), 2);
                    },
                    BatchSize::SmallInput,
                )
            });
        } else {
            unlocked(c, "despacho base");
        }
        rt.block_on(bot.shutdown());
    }
}
criterion_group!(benches, routing);
criterion_main!(benches);
