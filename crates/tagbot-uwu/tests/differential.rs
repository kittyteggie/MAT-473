//! uwu.py: reproducción de los resultados de CPython 3.13.
use tagbot_py::Random;
use tagbot_uwu::{mock, seal, seal_short, speak, unmask, uwuify};

#[test]
fn differential() {
    let data = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/golden/chat.json"
    ))
    .unwrap();
    let rows: Vec<[String; 15]> = serde_json::from_slice(&data).unwrap();
    let links = ["https://mika.onl/a", "https://x.com/AbC"];
    let mut errors = 0;
    for (i, row) in rows.iter().enumerate() {
        let s = &row[0];
        let mut first = Random::from_u64(i as u64);
        let mut second = Random::from_u64(i as u64);
        let results = [
            unmask(s).into_owned(),
            speak(s, false, None),
            speak(s, true, None),
            uwuify(s, None, false, &[]),
            mock(s, false, &[]),
            seal(s, "uwu", &[]),
            seal(s, "mock", &[]),
            seal_short(s, "uwu"),
            seal_short(s, "mock"),
            uwuify(s, Some(&mut first), true, &links),
            speak(s, true, Some(&mut second)),
            mock(s, true, &links),
            // El siguiente entero verifica también las tiradas que no alteraron la salida.
            first.getrandbits(32).to_string(),
            second.getrandbits(32).to_string(),
        ];
        for (col, (got, want)) in results.iter().zip(&row[1..]).enumerate() {
            if got != want {
                errors += 1;
                if errors <= 10 {
                    eprintln!(
                        "fila {i}, columna {} para {s:.120?}\nRust {got:.160?}\nPython {want:.160?}",
                        col + 1
                    );
                }
            }
        }
    }
    assert!(rows.len() * 12 >= 30000);
    assert_eq!(errors, 0);
}
