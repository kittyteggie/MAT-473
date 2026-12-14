//! Lectura por mensaje en bot.py y uwulock.py.
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use tagbot_app::{App, Config};
fn lookup(c: &mut Criterion) {
    let app = App::memory(Config::default()).unwrap();
    app.put_lock(200, 42, 1, Some(3600.), "mock", false)
        .unwrap();
    for (label, uid) in [("sin lock", 43), ("lock vigente", 42)] {
        c.bench_function(label, |b| {
            b.iter(|| black_box(app.uwu_mode(black_box(200), black_box(uid))))
        });
    }
}
criterion_group!(benches, lookup);
criterion_main!(benches);
