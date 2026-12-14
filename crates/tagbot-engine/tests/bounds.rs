//! Límites y frontera síncrona de engine.py y functions.py.
use serde_json::json;
use std::sync::atomic::Ordering;
use tagbot_core::{Result, TagError, errors::Kind};
use tagbot_engine::{
    Engine, RENDER_TIMEOUT, SERVICE_TIMEOUT, Services, needs_services, regex_replace,
    regex_replace_python, render_timeout_error, safe_filename, service_timeout_error,
};

#[test]
fn scan_skips_literals_and_sees_nested_and_dynamic_services() {
    for s in [
        "texto",
        r"\{attach:x\}",
        "{ignore:{attach:x}}",
        "{note:{text:x}}",
        "{user}",
        "{user:}",
        "{args}",
        "{json.user}",
        "{channel}",
        "{math:1+1}",
        "{filetext:a}",
        "{userstatus}",
        "{upper:{get:x|a}}",
    ] {
        assert!(!needs_services(s), "{s:?}")
    }
    for s in [
        "{attach:https://example.org/a.png}",
        "{ AtTACh:abc }",
        "{file:x}",
        "{text:a}",
        "{randomuser}{download:x}",
        "{if:1|=|1|then:{getserver:abc}}",
        "{eval:{args}}",
        "{evalsilent:{arg}}",
        "{tag:otra}",
        "{user:x}",
        "{channel:x}",
        "{unknown:{channeljson:x}}",
        "{userstatus:Ana}",
        r"\\{setglobal:x|v}",
    ] {
        assert!(needs_services(s), "{s:?}")
    }
}
#[test]
fn disconnected_errors() {
    for (s, expected) in [
        ("{tag:x}", "No hay un repositorio de tags disponible."),
        (
            "{getserver:x}",
            "Las variables persistentes necesitan el repositorio del bot.",
        ),
        (
            "{file:x}",
            "{attach} necesita ejecutarse desde el bot conectado.",
        ),
        (
            "{user:Ana}",
            "{user} necesita ejecutarse desde el bot conectado.",
        ),
        (
            "{channeljson:42}",
            "{json.channel} necesita ejecutarse desde el bot conectado.",
        ),
    ] {
        assert_eq!(
            Engine::default().render(s).unwrap_err(),
            TagError::new(expected)
        )
    }
}

#[test]
fn timeout_and_cancellation_cannot_be_hidden() {
    assert_eq!(RENDER_TIMEOUT.as_secs(), 180);
    assert_eq!(SERVICE_TIMEOUT.as_secs(), 150);
    assert_eq!(
        render_timeout_error().message,
        "El tag superó 180 segundos de ejecución."
    );
    assert_eq!(
        service_timeout_error().message,
        "La operación del tag tardó demasiado."
    );
    struct Cancel;
    impl Services for Cancel {
        fn external(&self, _: &str, _: &[&str], engine: &mut Engine<'_>) -> Result<String> {
            engine.cancellation_flag().store(true, Ordering::Relaxed);
            Ok("ignorado".into())
        }
    }
    let mut engine = Engine::default().with_services(&Cancel);
    let flag = engine.cancellation_flag();
    let err = engine.render("{iferror:{attach:x}|plan b}").unwrap_err();
    assert!(flag.load(Ordering::Relaxed));
    assert!(err.is(Kind::Limit));
    assert_eq!(err.message, "Se agotó el tiempo de ejecución del tag.");
    assert!(engine.render("literal").unwrap_err().is(Kind::Limit));
}

#[test]
fn malformed_nested_arguments_leave_the_callers_context_intact() {
    struct Lookup;
    impl Services for Lookup {
        fn tag_lookup(&self, _: &str) -> Result<tagbot_engine::Tag> {
            Ok(tagbot_engine::Tag {
                id: "child".into(),
                source_id: None,
                name: "child".into(),
                owner_id: 77,
                content: String::new(),
            })
        }
    }
    let ctx = json!({"tag_name":"parent", "storage_tag_id":"parent"});
    let mut engine = Engine::new(ctx.clone(), "original")
        .unwrap()
        .with_services(&Lookup);
    let rendered = engine.render("{iferror:{tag:child|'}|{tagname}}").unwrap();
    assert_eq!(rendered.text, "parent");
    assert_eq!(engine.context, ctx);
    assert_eq!(engine.arguments, "original");
    assert_eq!(engine.args, ["original"]);
}

#[test]
fn output_boundaries_use_code_points() {
    assert_eq!(
        Engine::default()
            .render("{repeat:100000|😀}")
            .unwrap()
            .text
            .chars()
            .count(),
        100000
    );
    assert_eq!(
        Engine::default()
            .render(&"😀".repeat(100000))
            .unwrap()
            .text
            .chars()
            .count(),
        100000
    );
    assert!(
        Engine::default()
            .render(&"😀".repeat(100001))
            .unwrap_err()
            .is(Kind::Limit)
    );
    let mut e = Engine::default();
    e.render(&"{upper:a}".repeat(450)).unwrap();
    assert_eq!(
        e.render("{note}").unwrap_err().message,
        "El tag supera el límite de 450 operaciones."
    )
}

#[test]
fn files_use_bytes_and_clean_posix_names() {
    assert_eq!(safe_filename("..\\dir/file:?*<>.png/."), "file.png");
    assert_eq!(safe_filename(" . . "), "attachment.bin");
    assert_eq!(safe_filename(&"💬".repeat(201)), "💬".repeat(200));
    let mut e = Engine::new(json!({"max_file_size":4}), "").unwrap();
    e.render("{attachtext:😀}").unwrap();
    assert_eq!(
        e.render("{attachtext:😀a}").unwrap_err().message,
        "El archivo supera el tamaño permitido en este servidor."
    );
    let mut e = Engine::default();
    for _ in 0..5 {
        e.add_file(vec![0; 10 * 1024 * 1024], "x", false, None)
            .unwrap()
    }
    assert_eq!(
        e.add_file(vec![0], "x", false, None).unwrap_err().message,
        "Los archivos superan 50 MiB en total."
    )
}

#[test]
fn python_and_notsobot_templates_have_distinct_escapes() {
    let pattern = r"(?P<word>uno) (dos)";
    let replacement = r"\g<word>-\2-\1-$1";
    assert_eq!(
        regex_replace_python(pattern, replacement, "UNO dos").unwrap(),
        "UNO-dos-UNO-$1"
    );
    assert_eq!(
        regex_replace(pattern, replacement, "UNO dos").unwrap(),
        r"\g<word>-\2-\1-UNO"
    );
    for pat in [
        "(?V1)a",
        "(?r)a",
        "(?|a|b)",
        r"\X",
        "(?:abc){e<=1}",
        r"\L<lista>",
    ] {
        assert_eq!(
            regex_replace(pat, "", "abc").unwrap_err().message,
            "La expresión de replace es inválida o agotó 25 ms."
        )
    }
}
