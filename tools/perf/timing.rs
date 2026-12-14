//! Medición común de los ensayos sin red.
use std::time::{Duration, Instant};
pub fn stats(name: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let mean = times.iter().sum::<Duration>().as_secs_f64() * 1e6 / times.len() as f64;
    let n = times.len();
    println!(
        "{name:28} n={n:5} mean={mean:10.2} p50={:10.2} p95={:10.2} max={:10.2} us",
        times[n / 2].as_secs_f64() * 1e6,
        times[95 * n / 100].as_secs_f64() * 1e6,
        times[n - 1].as_secs_f64() * 1e6
    );
}
pub fn measure(name: &str, n: usize, mut f: impl FnMut()) {
    let mut times = Vec::with_capacity(n);
    for _ in 0..n {
        let t = Instant::now();
        f();
        times.push(t.elapsed());
    }
    stats(name, times);
}
