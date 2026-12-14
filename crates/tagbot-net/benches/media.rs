//! services.py — coste de una consulta a la caché y de extraer la clave.
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use tagbot_net::{Download, MediaCache, discord_media_key};

const URL: &str = "https://cdn.discordapp.com/attachments/1/2/gato.png?ex=ffffffff&is=1&hm=nuevo";

fn media(c: &mut Criterion) {
    let cache = MediaCache::default();
    let key = discord_media_key(URL).unwrap();
    cache.put(
        &key,
        Download::new(vec![0; 1024 * 1024], URL, 200, "image/png"),
    );
    c.bench_function("MediaCache::get", |b| b.iter(|| cache.get(black_box(&key))));
    c.bench_function("discord_media_key", |b| {
        b.iter(|| discord_media_key(black_box(URL)))
    });
}
criterion_group!(benches, media);
criterion_main!(benches);
