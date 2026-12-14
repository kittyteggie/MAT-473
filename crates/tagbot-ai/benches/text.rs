//! Mediciones de tagbot/chat/text.py con respuestas largas en español.
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use tagbot_ai::text::*;
fn bench(c: &mut Criterion) {
    let answer = "Ana: ¿qué tal? 😺 Calcula el 15% de 80. ¡Gracias!\n".repeat(80);
    let thought = format!("<think>oculto</think>\n{answer}");
    let control = answer.replace("Ana", "A\u{200b}na");
    c.bench_function("split_message", |b| {
        b.iter(|| split_message(black_box(&answer), CHUNK))
    });
    c.bench_function("clean_answer", |b| {
        b.iter(|| clean_answer(black_box(&thought)))
    });
    c.bench_function("scrub", |b| b.iter(|| scrub(black_box(&control))));
    c.bench_function("defang_mentions", |b| {
        b.iter(|| defang_mentions(black_box(&answer)))
    });
}
criterion_group!(benches, bench);
criterion_main!(benches);
