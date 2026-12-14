//! tagbot/storage.py: consultas y escritura por mensaje en una base en memoria.
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use tagbot_core::Store;

fn measure(c: &mut Criterion) {
    let db = Store::memory().unwrap();
    let tag = db
        .create(1, "Hola", "Hola {user}", 10, None, false)
        .unwrap();
    db.bot_admin_add(10, 1).unwrap();
    db.tegc_add(1, 10, 1, "inicio").unwrap();
    c.bench_function("get", |b| b.iter(|| db.get(1, black_box("hola")).unwrap()));
    c.bench_function("get_id", |b| {
        b.iter(|| db.get_id(1, black_box(&tag.id)).unwrap())
    });
    c.bench_function("bot_admin", |b| {
        b.iter(|| db.bot_admin(black_box(10)).unwrap())
    });
    c.bench_function("tegc", |b| b.iter(|| db.tegc(1, black_box(10)).unwrap()));
    c.bench_function("tegc_message", |b| {
        b.iter(|| db.tegc_message(1, 10, "2026-01-02", 1, i64::MAX).unwrap())
    });
}
criterion_group!(benches, measure);
criterion_main!(benches);
