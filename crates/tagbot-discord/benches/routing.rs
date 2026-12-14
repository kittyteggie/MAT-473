//! Rutas calientes de tagbot/bot.py y lectura de nombres de tags.
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use tagbot_discord::{Builder, COMMANDS, Command, quoted_word};

fn routing(c: &mut Criterion) {
    let mut b = Builder::default();
    for meta in COMMANDS.iter() {
        b.command(
            Command::port(&meta.name, |_| async { Ok(()) })
                .unwrap()
                .dynamic_cooldown(|_| None),
        )
    }
    let (bot, _) = b.test().unwrap();
    for text in [
        "hola, ¿cómo estás?",
        "<@999> help",
        ",desconocido",
        ",t add «mi tag» 😄",
    ] {
        c.bench_function(text, |b| {
            b.iter(|| black_box(bot.match_prefix(black_box(text))))
        });
    }
    c.bench_function("StringView", |b| {
        b.iter(|| quoted_word(&mut black_box(" «mi tag» 😄")))
    });
}
criterion_group!(benches, routing);
criterion_main!(benches);
