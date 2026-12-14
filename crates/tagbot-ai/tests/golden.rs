//! Pruebas diferenciales contra python-ref/tagbot/chat.
use chrono::{DateTime, Utc};
use serde_json::{Value as V, json};
use tagbot_ai::{calc::*, text::*, tools::*, web};
use tagbot_py::Random;
fn corpus(name: &str) -> V {
    serde_json::from_slice(&std::fs::read(format!("tests/golden/{name}.json")).unwrap()).unwrap()
}
fn st(v: &V) -> &str {
    v.as_str().unwrap()
}
fn moment(t: &V) -> DateTime<Utc> {
    st(t).parse().unwrap()
}
fn now() -> DateTime<Utc> {
    "2026-12-14T02:30:00Z".parse().unwrap()
}
fn output(r: tagbot_core::Result<String>) -> String {
    r.unwrap_or_else(|e| e.to_string())
}

#[test]
fn golden_text() {
    let data = corpus("text");
    for (i, v) in as_list(&data["text"]).iter().enumerate() {
        let t = st(&v[0]);
        let limit = v[1].as_u64().unwrap() as usize;
        let actual = json!([
            t,
            limit,
            split_message(t, limit),
            clean_answer(t),
            scrub(t),
            defang_mentions(t),
            thin_miau(t, 0.25, Some(false)),
            thin_miau(t, 0.25, Some(true)),
            drop_orphan_citations(t),
            needs_reasoning(t, false),
            needs_search(t),
            trim(t, limit),
            clean_name(t),
            speaker_line(t, "hola", i % 2 != 0),
            worth_noting(t),
            INJECTION.is_match(t),
            FACT_BLOCK.is_match(t)
        ]);
        for (j, item) in as_list(v).iter().enumerate() {
            assert_eq!(&actual[j], item, "{i} {j} {t:?}")
        }
    }
}
#[test]
fn golden_facts_embeds_ages() {
    let data = corpus("text");
    let known = ["uno".into(), "dos".into(), "tres".into()];
    for v in as_list(&data["facts"]) {
        assert_eq!(json!(parse_facts(st(&v[0]), &known)), v[1], "{}", v[0])
    }
    for v in as_list(&data["embeds"]) {
        let m = &v[1];
        assert_eq!(embed_text(&v[0]), v[2]);
        assert_eq!(bot_embeds(m), v[3]);
        assert_eq!(attachment_note(m), v[4]);
        assert_eq!(is_notice(m), v[5]);
    }
    for v in as_list(&data["ages"]) {
        let m = Some(moment(&v[0]));
        assert_eq!(ago(st(&v[0]), Some(now())), v[1]);
        assert_eq!(short_age(m, Some(now())), v[2]);
        assert_eq!(when_at(m, now()), v[3])
    }
}
#[test]
fn golden_calculate() {
    let data = corpus("calc");
    let mut errors = Vec::new();
    for v in as_list(&data["calc"]) {
        let got = output(calculate(st(&v[0])));
        if got != v[1] {
            errors.push(format!("{}: {:?} != {}", v[0], got, v[1]))
        }
    }
    assert!(
        errors.is_empty(),
        "{} diferencias:\n{}",
        errors.len(),
        errors.join("\n")
    );
    for v in as_list(&data["ints"]) {
        assert_eq!(describe_integer(&st(&v[0]).parse().unwrap()), v[1])
    }
}
#[test]
fn golden_dates() {
    let data = corpus("calc");
    for v in as_list(&data["dates"]) {
        assert_eq!(output(date_math_at(&v[0], now())), v[1], "{}", v[0])
    }
    for (i, v) in as_list(&data["stamps"]).iter().enumerate() {
        let zone = st(&v[1]).parse::<chrono_tz::Tz>().unwrap();
        assert_eq!(
            stamp(moment(&v[0]).with_timezone(&zone), i % 2 != 0, i % 3 != 0),
            v[2],
            "{v}"
        )
    }
}
#[test]
fn golden_tools() {
    let data = corpus("tools");
    for v in as_list(&data["units"]) {
        let unit = find_unit(st(&v[0]));
        match unit {
            Some((kind, f)) => {
                assert_eq!(kind, v[1][0]);
                assert_eq!(f, v[1][1].as_f64().unwrap())
            }
            None => assert!(v[1].is_null(), "{v}"),
        };
    }
    for v in as_list(&data["numbers"]) {
        assert_eq!(number_text(v[0].as_f64().unwrap()), v[1], "{v}")
    }
    for v in as_list(&data["convert"]) {
        assert_eq!(output(convert_units(&v[0])), v[1], "{v}")
    }
    for v in as_list(&data["pick"]) {
        let mut rng = Random::from_u64(v[1].as_u64().unwrap());
        assert_eq!(output(random_pick(&v[0], Some(&mut rng))), v[2], "{v}")
    }
}
#[test]
fn golden_web() {
    let data = corpus("web");
    for v in as_list(&data["pages"]) {
        let html = std::fs::read_to_string(format!("tests/html/{}", st(&v[0]))).unwrap();
        let reader = web::Reader::parse(&html);
        assert_eq!(reader.title, v[5]);
        assert_eq!(json!(reader.meta), v[6]);
        assert_eq!(json!(reader.ld), v[7]);
        assert_eq!(reader.text(), v[8], "{}", v[0]);
        let response = web::Download {
            data: html.into_bytes(),
            url: "https://ejemplo.org/p".into(),
            status: v[1].as_u64().unwrap() as u16,
            content_type: "text/html".into(),
            ..Default::default()
        };
        let (page, score) = web::parse(&response);
        assert_eq!(json!(page), v[2]);
        assert_eq!(score, v[3]);
        assert_eq!(json!([40, 200, 6000].map(|n| page.render(n))), v[4])
    }
    for v in as_list(&data["links"]) {
        assert_eq!(json!(web::media_links(st(&v[0]))), v[1], "{}", v[0])
    }
}

use tagbot_ai::{api, chat_settings, claude, prompt};
use tagbot_core::config::Env;
fn env(v: &V) -> Env {
    Env::from_pairs(v.as_object().unwrap().iter().map(|(k, v)| (k, st(v))))
}
// El orden también importa: comparar Value por sí solo no lo comprueba.
fn ordered(got: V, want: &V) {
    assert_eq!(got.to_string(), want.to_string())
}
#[test]
fn golden_config_prompt() {
    let data = corpus("providers");
    for v in as_list(&data["config"]) {
        let got = match chat_settings(&env(&v[0])) {
            Ok(s) => json!(s),
            Err(e) => json!(e.to_string()),
        };
        assert_eq!(got, v[1], "{}", v[0])
    }
    assert_eq!(
        json!([
            prompt::NOTES_PROMPT,
            prompt::RULES,
            prompt::CONTEXT_RULES,
            prompt::EXAMPLES
        ]),
        data["rules"][0]
    );
    for v in as_list(&data["prompts"]) {
        let s = chat_settings(&env(&v[0])).unwrap();
        assert_eq!(prompt::system_prompt(&s), v[1]);
        assert_eq!(prompt::rules(&s), v[2])
    }
    for v in as_list(&data["tools"]) {
        let b = &v[0];
        ordered(
            V::Array(prompt::tool_definitions(
                b[0] == true,
                b[1] == true,
                b[2] == true,
            )),
            &v[1],
        )
    }
}
#[test]
fn golden_requests() {
    let data = corpus("providers");
    for v in as_list(&data["users"]) {
        ordered(V::Array(claude::user_blocks(&v[0])), &v[1])
    }
    for v in as_list(&data["requests"]) {
        ordered(api::to_responses(&v[0]), &v[1]);
        ordered(claude::to_messages(&v[0]), &v[2]);
        ordered(
            V::Array(claude::tool_definitions(as_list(&v[0]["tools"]))),
            &v[3],
        )
    }
    for v in as_list(&data["wire"]) {
        let body =
            claude::request_body(claude::to_messages(&v[0]), v[1] == "stream", v[1] == "warm");
        assert_eq!(v[2], "/v1/messages");
        assert_eq!(v[3], claude::ANTHROPIC_VERSION);
        assert_eq!(
            v[4],
            json!((v[1] != "warm").then_some(claude::FALLBACK_BETA))
        );
        ordered(body, &v[5])
    }
}
#[test]
fn golden_responses() {
    let data = corpus("providers");
    for v in as_list(&data["responses"]) {
        ordered(api::from_responses(&v[0], &Default::default()), &v[1])
    }
    let settings = chat_settings(&Env::from_pairs([("CHAT_PROVIDER", "anthropic")])).unwrap();
    for v in as_list(&data["messages"]) {
        let mut usage = json!({});
        let searches = claude::add_usage(&mut usage, &v[0]["usage"]);
        let got = claude::from_message(&v[0], &settings, searches, &usage)
            .unwrap_or_else(|e| json!(e.to_string()));
        ordered(got, &v[1])
    }
}

#[test]
fn golden_streamed_prefixes() {
    let data = corpus("text");
    let mut buffer = AnswerBuffer::default();
    for v in as_list(&data["text"]) {
        let t = st(&v[0]);
        buffer.clear();
        for part in t.split_inclusive(['\n', ' ', '>', '<', ':']) {
            buffer.push(part)
        }
        assert_eq!(buffer.text(), v[3], "{t:?}");
    }
    for t in [
        " a\nb antml: marca\n\nc",
        "antes<think>privado\nfin</think> sí",
        "<think>oculto</think>antml:xx\nsale",
        "a\nx<think>\nantml:</think>\ny</think> z",
        "<thi<think>abc</think>nk>otro",
        "¡Miau!</THINK><THINK>x</THINK>",
        "<think>oculto</think>visible\nabcantml:ok\nantml: no",
    ] {
        buffer.clear();
        for (i, c) in t.char_indices() {
            let end = i + c.len_utf8();
            buffer.push(&t[i..end]);
            assert_eq!(buffer.text(), clean_answer(&t[..end]), "{:?}", &t[..end])
        }
    }
}

#[test]
fn golden_sdk_roundtrip() {
    let data = corpus("providers");
    let cases = as_list(&data["roundtrip"]);
    assert!(!cases.is_empty());
    for v in cases {
        let response = claude::from_message(&v[0], &Default::default(), 0, &json!({})).unwrap();
        let p = json!({"model":v[0]["model"],"messages":[{"role":"user","content":"hola"},response["choices"][0]["message"],{"role":"tool","tool_call_id":"t2","content":"ok"}]});
        ordered(
            claude::request_body(claude::to_messages(&p), false, false),
            &v[1],
        );
    }
}
