//! uwu.py: coste por mensaje en las tres rutas frecuentes.
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use tagbot_uwu::{seal, unmask, uwuify};

fn chat(c: &mut Criterion) {
    let sample = include_str!("chat.txt").repeat(16);
    for n in [20, 200, 2000] {
        let text: String = sample.chars().take(n).collect();
        assert_eq!(text.chars().count(), n);
        let mut group = c.benchmark_group(format!("chat/{n}"));
        group.bench_function("seal", |b| b.iter(|| seal(black_box(&text), "uwu", &[])));
        group.bench_function("unmask", |b| b.iter(|| unmask(black_box(&text))));
        group.bench_function("uwuify", |b| {
            b.iter(|| uwuify(black_box(&text), None, false, &[]))
        });
        group.finish();
    }
}

criterion_group!(benches, chat);
criterion_main!(benches);
