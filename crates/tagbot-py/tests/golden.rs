use serde_json::Value;
use tagbot_py::{Random, float_repr};

fn golden() -> Value {
    serde_json::from_str(include_str!("golden.json")).unwrap()
}

#[test]
fn random_matches_cpython() {
    for row in golden()["seeds"].as_array().unwrap() {
        let mut rng = match &row["seed"] {
            Value::String(text) => Random::from_bytes(text.as_bytes()),
            number => Random::from_u64(number.as_u64().unwrap()),
        };
        let seed = &row["seed"];
        for want in row["random"].as_array().unwrap() {
            assert_eq!(rng.random(), want.as_f64().unwrap(), "random, seed {seed}");
        }
        for pair in row["bits"].as_array().unwrap() {
            let k = pair[0].as_u64().unwrap() as u32;
            assert_eq!(
                rng.getrandbits(k),
                pair[1].as_u64().unwrap(),
                "getrandbits({k}), seed {seed}"
            );
        }
        for want in row["randint"].as_array().unwrap() {
            assert_eq!(
                rng.randint(-5, 1000),
                want.as_i64().unwrap(),
                "randint, seed {seed}"
            );
        }
        for (n, want) in [1usize, 2, 3, 7, 100, 1000]
            .into_iter()
            .zip(row["choice"].as_array().unwrap())
        {
            assert_eq!(
                rng.choice_index(n) as u64,
                want.as_u64().unwrap(),
                "choice, seed {seed}"
            );
        }
        assert_eq!(rng.uniform(0.0, 72.0), row["uniform"].as_f64().unwrap());
        let mut items: Vec<u64> = (0..20).collect();
        rng.shuffle(&mut items);
        let want: Vec<u64> = row["shuffle"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap())
            .collect();
        assert_eq!(items, want, "shuffle, seed {seed}");
        for ((n, k), want) in [(10, 3), (30, 6), (200, 6), (500, 40), (22, 22)]
            .into_iter()
            .zip(row["sample"].as_array().unwrap())
        {
            let want: Vec<usize> = want
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_u64().unwrap() as usize)
                .collect();
            assert_eq!(
                rng.sample_indices(n, k),
                want,
                "sample({n}, {k}), seed {seed}"
            );
        }
        let mut last = 0.0;
        for _ in 0..700 {
            last = rng.random();
        }
        assert_eq!(last, row["after"].as_f64().unwrap(), "after, seed {seed}");
    }
}

#[test]
fn float_repr_matches_cpython() {
    for pair in golden()["floats"].as_array().unwrap() {
        assert_eq!(
            float_repr(pair[0].as_f64().unwrap()),
            pair[1].as_str().unwrap()
        );
    }
    assert_eq!(float_repr(f64::NAN), "nan");
    assert_eq!(float_repr(f64::INFINITY), "inf");
    assert_eq!(float_repr(-0.0), "-0.0");
}

#[test]
fn float_repr_matches_cpython_on_raw_bits() {
    let rows: Vec<(String, String)> =
        serde_json::from_str(include_str!("float_bits.json")).unwrap();
    assert!(rows.len() > 20_000);
    for (bits, want) in rows {
        let x = f64::from_bits(bits.parse().unwrap());
        assert_eq!(float_repr(x), want, "bits {bits}");
    }
}
