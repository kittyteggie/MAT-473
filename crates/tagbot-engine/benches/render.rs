//! Microbenchmarks de engine.py, con servicios locales sin latencia.
use criterion::{Criterion, criterion_group, criterion_main};
use std::{hint::black_box, time::Duration};
use tagbot_core::Result;
use tagbot_engine::{Engine, Services, needs_services};

struct Local;
impl Services for Local {
    fn external(&self, _: &str, _: &[&str], _: &mut Engine<'_>) -> Result<String> {
        Ok(String::new())
    }
    fn storage(
        &self,
        _: &str,
        _: &str,
        _: u64,
        _: &str,
        _: &str,
        _: Option<&str>,
    ) -> Result<Option<String>> {
        Ok(None)
    }
}
fn render(c: &mut Criterion) {
    let scripts: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("inputs.json")).unwrap();
    for (name, script) in scripts {
        let source = script.as_str().unwrap();
        c.bench_function(&name, |b| {
            b.iter(|| {
                Engine::default()
                    .with_services(&Local)
                    .into_result(black_box(source))
                    .unwrap()
            })
        });
        if name == "typical" || name.starts_with("test-") {
            c.bench_function(&format!("{name}-uncached"), |b| {
                b.iter(|| {
                    let mut e = Engine::default().with_services(&Local);
                    e.cache_scripts = false;
                    e.into_result(black_box(source)).unwrap()
                })
            });
        }
        c.bench_function(&format!("{name}-scan"), |b| {
            b.iter(|| needs_services(black_box(source)))
        });
    }
}
criterion_group! {name=benches;config=Criterion::default().sample_size(30).warm_up_time(Duration::from_millis(300)).measurement_time(Duration::from_secs(1));targets=render}
criterion_main!(benches);
