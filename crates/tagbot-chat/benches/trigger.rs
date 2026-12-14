//! Ruta de mensajes ordinarios de tagbot/chat/cog.py, sin construir la entrada en la medida.
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use tagbot_app::{App, Config};
use tagbot_discord::testkit::message;

fn trigger(c: &mut Criterion) {
    let state = App::memory(Config::default()).unwrap();
    let mut builder = state.builder();
    tagbot_chat::install(&mut builder, &state).unwrap();
    let (bot, r) = builder.test().unwrap();
    let ordinary = message("hola a todos 😺 ¿cómo están?");
    c.bench_function("chat/descartar_mensaje", |b| {
        b.iter_batched(
            || ordinary.clone(),
            |m| bot.submit("MESSAGE_CREATE", m),
            BatchSize::SmallInput,
        )
    });
    assert!(r.calls().is_empty());
}
criterion_group!(benches, trigger);
criterion_main!(benches);
