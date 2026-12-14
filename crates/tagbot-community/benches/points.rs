//! Coste de MESSAGE_CREATE de tagbot/points.py, incluido el despacho del marco.
#[path = "../src/points/filter.rs"]
mod filter;
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use tagbot_app::{App, Config};
use tagbot_discord::{
    json,
    testkit::{message, user},
};
fn listener(c: &mut Criterion) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let _enter = runtime.enter();
    let state = App::memory(Config::default()).unwrap();
    let mut b = state.builder();
    tagbot_community::install(&mut b, &state).unwrap();
    let (bot, _) = b.test().unwrap();
    runtime.block_on(bot.dispatch("READY", json!({"user":user(999,"TagBot")})));
    runtime.block_on(bot.dispatch("MESSAGE_CREATE", message("hola")));
    let filter = filter::Filter::default();
    filter.init(&bot);
    filter.accept(&message("hola"), ",");
    let mut robot = message("hola");
    robot["author"]["bot"] = json!(true);
    let mut dm = message("hola");
    dm["guild_id"] = json!(null);
    for (name, m) in [
        ("bot", robot),
        ("md", dm),
        ("comando sin ruta", message(" ,TIENDA")),
        ("cooldown", message("hola")),
    ] {
        c.bench_function(&format!("filtro/{name}"), |b| {
            b.iter(|| filter.accept(std::hint::black_box(&m), ","))
        });
        c.bench_function(name, |b| {
            b.iter_batched(
                || m.clone(),
                |m| bot.submit("MESSAGE_CREATE", m),
                BatchSize::SmallInput,
            )
        });
    }
    runtime.block_on(bot.shutdown());
}
criterion_group!(benches, listener);
criterion_main!(benches);
