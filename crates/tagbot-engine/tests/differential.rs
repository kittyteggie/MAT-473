//! Reproduce el oráculo de engine.py, functions.py y formatting.py sin red ni base de datos.
use serde_json::{Map, Value, json};
use std::{collections::HashMap, sync::Mutex};
use tagbot_core::{Result, TagError, errors::Kind};
use tagbot_engine::{
    Engine, Services, Tag, argument_list, formatting::*, needs_services, unsupported_functions,
};
use tagbot_py::Random;

type Store = HashMap<(String, String, u64), Map<String, Value>>;
struct Fake<'a> {
    child: &'a str,
    calls: Mutex<Vec<Value>>,
    store: Mutex<Store>,
}
impl Services for Fake<'_> {
    fn tag_lookup(&self, key: &str) -> Result<Tag> {
        self.calls.lock().unwrap().push(json!(["tag", key]));
        if key == "missing" {
            return Err(TagError::new("No existe."));
        }
        Ok(Tag {
            id: "child".into(),
            source_id: Some(key.into()),
            owner_id: 43,
            name: "hijo".into(),
            content: if key == "loop" {
                "{tag:loop}"
            } else {
                self.child
            }
            .into(),
        })
    }
    fn storage(
        &self,
        tag: &str,
        scope: &str,
        id: u64,
        action: &str,
        key: &str,
        value: Option<&str>,
    ) -> Result<Option<String>> {
        self.calls.lock().unwrap().push(json!([
            "storage",
            tag,
            scope,
            id.to_string(),
            action,
            key,
            value
        ]));
        let mut store = self.store.lock().unwrap();
        let data = store.entry((tag.into(), scope.into(), id)).or_default();
        match action {
            "set" => {
                data.insert(key.into(), json!(value));
            }
            "get" => return Ok(data.get(key).and_then(Value::as_str).map(String::from)),
            "delete" => {
                data.shift_remove(key);
            }
            "variables" => return Ok(Some(serde_json::to_string(data).unwrap())),
            _ => panic!("acción desconocida"),
        }
        Ok(None)
    }
    fn external(&self, name: &str, p: &[&str], engine: &mut Engine<'_>) -> Result<String> {
        self.calls
            .lock()
            .unwrap()
            .push(json!(["external", name, p]));
        if p[0] == "fail" {
            return Err(TagError::new("Error de prueba."));
        }
        match name {
            "attach" | "attachspoiler" => {
                engine.add_file(
                    b"abc".to_vec(),
                    p.get(1).copied().unwrap_or("image.png"),
                    name.ends_with("spoiler"),
                    p.get(2).map(|v| (*v).to_owned()),
                )?;
                Ok(String::new())
            }
            "text" => Ok(r#"{"nested":{"text":"a|b"}}"#.into()),
            _ => Ok(format!("svc:{name}")),
        }
    }
}
#[test]
fn scripts() {
    let data: Value = serde_json::from_str(include_str!("golden/scripts.json")).unwrap();
    assert!(data["cases"].as_array().unwrap().len() >= 5000);
    check_scripts(&data);
}

#[test]
#[ignore = "requiere el oráculo generado por engine_fuzz.py o engine_fuzz_boundaries.py"]
fn fuzz() {
    let path = std::env::var("ENGINE_FUZZ").unwrap();
    let data: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    if data.is_array() {
        check_boundaries(&data);
    } else {
        check_scripts(&data);
    }
}

#[test]
fn boundaries() {
    check_boundaries(&serde_json::from_str(include_str!("golden/boundaries.json")).unwrap());
}

fn check_boundaries(data: &Value) {
    let mut failures = 0;
    for row in data.as_array().unwrap() {
        let input = row[0].as_str().unwrap();
        let result = match row[1].as_str() {
            Some(source) => tagbot_engine::regex_replace(input, "[$&]", source),
            None => tagbot_engine::safe_math(input),
        };
        let actual = match result {
            Ok(value) => json!(value),
            Err(err) => json!({"error": err.message}),
        };
        if actual != row[2] {
            failures += 1;
            if failures <= 60 {
                eprintln!(
                    "{input:?} {:?} esperado {} obtenido {actual}",
                    row[1], row[2]
                );
            }
        }
    }
    assert_eq!(failures, 0);
}

fn check_scripts(data: &Value) {
    let mut failures = 0;
    let cases = data["cases"].as_array().unwrap();
    for (i, row) in cases.iter().enumerate() {
        let source = row[0].as_str().unwrap();
        let fake = Fake {
            child: data["child"].as_str().unwrap(),
            calls: Mutex::default(),
            store: Mutex::default(),
        };
        let mut engine = Engine::new(data["context"].clone(), data["arguments"].as_str().unwrap())
            .unwrap()
            .with_services(&fake)
            .with_random(Random::from_u64(data["seed"].as_u64().unwrap()));
        engine.now = data["now"].as_f64();
        let result = match engine.render(source) {
            Ok(r) => json!(r),
            Err(e) => json!({"error":e.message,"limit":e.kind==Kind::Limit}),
        };
        let calls = fake.calls.lock().unwrap();
        let missing = unsupported_functions(source);
        // Única divergencia intencional: Python deja activo el contexto del hijo
        // si falla el análisis de argumentos antes de entrar al try/finally.
        // Conservar el oráculo original y comprobar el resto de la fila sin cambios.
        let mut expected = row[1].clone();
        if source == r#"{iferror:{tag:key|"}|{tagname}}"# {
            assert_eq!(expected["text"], "hijo");
            expected["text"] = data["context"]["tag_name"].clone();
        }
        if result != expected
            || json!(*calls) != row[2]
            || engine.steps != row[3]
            || json!(missing) != row[4]
            || (!calls.is_empty() && !needs_services(source))
        {
            failures += 1;
            if failures <= 60 {
                eprintln!(
                    "#{i} {:.140?} esperado {:.250} {:?} {} {:?} obtenido {:.250} {:?} {} {:?} scan={}",
                    source.chars().take(140).collect::<String>(),
                    row[1],
                    row[2],
                    row[3],
                    row[4],
                    result,
                    calls,
                    engine.steps,
                    missing,
                    needs_services(source)
                )
            }
        }
    }
    assert_eq!(failures, 0);
}
#[test]
fn formatting() {
    let cases: Vec<[String; 5]> =
        serde_json::from_str(include_str!("golden/formatting.json")).unwrap();
    let mut failures = 0;
    for [src, formatted, tidied, math, plain] in cases {
        for (actual, expected) in [
            (format_discord(&src), formatted),
            (tidy(&src), tidied),
            (math_to_text(&src), math),
            (unlatex(&src), plain),
        ] {
            if actual != expected {
                failures += 1;
                if failures <= 25 {
                    eprintln!("{src:?} esperado {expected:?} obtenido {actual:?}")
                }
            }
        }
    }
    assert_eq!(failures, 0)
}
#[test]
fn arguments() {
    let cases: Vec<(String, Value)> =
        serde_json::from_str(include_str!("golden/arguments.json")).unwrap();
    for (s, v) in cases {
        let result = match argument_list(&s) {
            Ok(words) => json!(words),
            Err(e) => json!(e.message),
        };
        assert_eq!(result, v, "{s:?}")
    }
}
