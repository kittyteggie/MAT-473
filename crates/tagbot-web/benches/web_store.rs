//! Micropruebas de tagbot/web/store.py sobre el mismo lote que web_store_cases.py --bench.
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use tagbot_core::db::Db;
use tagbot_web::{WebStore, store::FeedOptions};

fn feed(c: &mut Criterion) {
    let db = Db::memory().unwrap();
    db.lock()
        .execute_batch(include_str!("../tests/golden/schema.sql"))
        .unwrap();
    let store = WebStore::new(db.clone()).unwrap();
    db.lock()
        .execute_batch(include_str!("../tests/golden/bench.sql"))
        .unwrap();
    let ids = store.feed(1, "new", FeedOptions::default()).unwrap();
    assert_eq!(ids.len(), 20);
    let session = store.create_session(1, 7).unwrap();
    c.bench_function("session_info", |b| {
        b.iter(|| store.session_info(black_box(&session)).unwrap())
    });
    for mode in ["new", "top"] {
        c.bench_function(&format!("feed/{mode}"), |b| {
            b.iter(|| {
                store
                    .feed(1, black_box(mode), FeedOptions::default())
                    .unwrap()
            })
        });
    }
    c.bench_function("tags/20", |b| {
        b.iter(|| store.tags(1, black_box(&ids), 7).unwrap())
    });
}
criterion_group!(benches, feed);
criterion_main!(benches);
