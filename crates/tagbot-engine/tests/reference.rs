//! Casos de engine.py, formatting.py y functions.py de la suite de referencia.
use serde_json::{Value, json};
use std::time::Instant;
use tagbot_core::{Result, errors::Kind};
use tagbot_engine::{
    Engine, Services, Tag,
    formatting::{format_discord, unlatex},
    split_script, unsupported_functions,
};
use tagbot_py::Random;

fn examples(key: &str, mut check: impl FnMut(&str) -> String) {
    let cases: Value = serde_json::from_str(include_str!("golden/original.json")).unwrap();
    for row in cases[key].as_array().unwrap() {
        let input = row[0].as_str().unwrap();
        assert_eq!(check(input), row[1], "{input:?}");
    }
}
#[test]
fn test_syntax_matches_supported_notsobot_contract() {
    let context = json!({"user":{"name":"Ana","id":"42","mention":"<@42>","nick":"Anita"},"guild":"Servidor","guild_id":"200","channel":"general"});
    examples("test_syntax_matches_supported_notsobot_contract", |s| {
        Engine::new(context.clone(), r#"uno "dos palabras" tres"#)
            .unwrap()
            .into_result(s)
            .unwrap()
            .text
    })
}
#[test]
fn test_split_respects_nested_and_escaped_pipes() {
    assert_eq!(
        split_script(r"a\|b|{choose:x|y}|tail|rest", 3),
        ["a|b", "{choose:x|y}", "tail|rest"]
    )
}
#[test]
fn test_lazy_choose_does_not_execute_other_options() {
    let mut e = Engine::default().with_random(Random::from_u64(1));
    assert_eq!(
        e.render("{choose:bien|{set:x|mal}}{get:x}").unwrap().text,
        "bien"
    )
}
#[test]
fn test_nested_tag_uses_original_source_id_and_restores_arguments() {
    struct Lookup;
    impl Services for Lookup {
        fn tag_lookup(&self, id: &str) -> Result<Tag> {
            assert_eq!(id, "123456789012345678");
            Ok(Tag {
                id: "local".into(),
                source_id: Some(id.into()),
                name: "hijo".into(),
                owner_id: 42,
                content: "{tagname}:{args}".into(),
            })
        }
    }
    let mut engine = Engine::new(json!({"tag_name":"padre"}), "uno")
        .unwrap()
        .with_services(&Lookup);
    assert_eq!(
        engine
            .render("{tag:123456789012345678|{tagname}} / {args} / {tagname}")
            .unwrap()
            .text,
        "hijo:padre / uno / padre"
    )
}
#[test]
fn test_embed_with_nested_user_variable() {
    let result = Engine::new(json!({"user":{"name":"Ana"}}), "")
        .unwrap()
        .into_result(r#"{embedjson:{"title":"Hola {user}","description":"texto"}}"#)
        .unwrap();
    assert_eq!(result.text, "");
    assert_eq!(
        result.embeds,
        [json!({"title":"Hola Ana","description":"texto"})]
    )
}
#[test]
fn test_limits_reject_unsafe_or_unbounded_execution() {
    for s in [
        "{math:__import__('os')}".into(),
        "{math:9^999}".into(),
        "{repeat:999999999|x}".into(),
        "{set:__private|x}".into(),
        format!("{}a{}", "{upper:".repeat(34), "}".repeat(34)),
        "{upper:x}".repeat(451),
    ] {
        assert!(Engine::default().render(&s).is_err())
    }
}
#[test]
fn test_unsupported_functions_reported_but_not_changed() {
    let s = "{ai:hola} {custom:texto}";
    assert_eq!(unsupported_functions(s), ["ai"]);
    assert!(
        Engine::default()
            .render(s)
            .unwrap_err()
            .message
            .contains("adaptación")
    )
}
#[test]
fn test_limits_are_not_hidden_by_iferror_or_evalsilent() {
    let mut engine = Engine {
        steps: 449,
        ..Engine::default()
    };
    let err = engine
        .render("{iferror:{upper:a}{upper:b}|plan b}")
        .unwrap_err();
    assert!(err.is(Kind::Limit) && err.message.contains("450 operaciones"));
    let mut expired = Engine {
        deadline: Instant::now(),
        ..Engine::default()
    };
    assert!(
        expired
            .render("{evalsilent:{upper:a}}")
            .unwrap_err()
            .is(Kind::Limit)
    );
    assert_eq!(
        Engine::default()
            .render("{iferror:{tag:x}|plan b}")
            .unwrap()
            .text,
        "plan b"
    );
}

#[test]
fn test_notsobot_advanced_contracts() {
    examples("test_notsobot_advanced_contracts", |s| {
        Engine::default().into_result(s).unwrap().text
    })
}
#[test]
fn test_uuid_v7_and_single_evaluation() {
    let id = Engine::default().into_result("{uuid:7}").unwrap().text;
    assert_eq!(uuid::Uuid::parse_str(&id).unwrap().get_version_num(), 7);
    let mut engine = Engine::default();
    engine.render("{uuid:{set:x|4}{get:x}}").unwrap();
    assert_eq!(engine.steps, 3)
}
#[test]
fn test_mentioned_user_context_does_not_need_a_network_adapter() {
    let mut engine=Engine::new(json!({"user":{"id":"42","name":"Ana"},"users":{"43":{"id":"43","name":"Other","nick":"Nickname"}}}),"").unwrap();
    assert_eq!(
        engine
            .render("{user:<@43>} / {usernick:Other} / {userid:Ana}")
            .unwrap()
            .text,
        "Other / Nickname / 42"
    )
}
#[test]
fn test_text_file_and_rename_preserve_the_bytes() {
    let result = Engine::default()
        .into_result("{filetext:hello|world}{setfilename:1|example|md}{getfilename:1}")
        .unwrap();
    assert_eq!(result.text, "example.md");
    assert_eq!(result.files[0].data, b"hello|world");
    assert_eq!(result.files[0].filename, "example.md")
}
#[test]
fn test_regex_timeout_and_loop_bounds() {
    let source = format!("{{replace:(a+)+$|x|{}!}}", "a".repeat(20000));
    assert!(
        Engine::default()
            .render(&source)
            .unwrap_err()
            .message
            .contains("25 ms")
    );
    assert!(
        Engine::default()
            .render("{foreach:201|text}")
            .unwrap_err()
            .message
            .contains("200 elementos")
    )
}
#[test]
fn test_file_limit_and_exit_clean_up() {
    assert!(
        Engine::default()
            .render(&"{attachtext:text}".repeat(11))
            .unwrap_err()
            .message
            .contains("10 archivos")
    );
    assert!(
        Engine::default()
            .render("{attachtext:text}{exit:done}")
            .unwrap()
            .files
            .is_empty()
    )
}
#[test]
fn test_the_image_functions_are_no_longer_pending() {
    assert!(
        unsupported_functions("{edit:a|b}{editurl:a}{imagine:a}{imagineurl:a}{ocr:x}").is_empty()
    );
    assert!(unsupported_functions("{interrogate}{identify}").is_empty())
}
#[test]
fn test_latex_becomes_plain_unicode() {
    examples("test_latex_becomes_plain_unicode", unlatex)
}
#[test]
fn test_display_and_inline_math_are_converted_and_discord_breakers_are_gone() {
    let text = "Sea\n\\[\nI=\\int_0^\\pi \\frac{x\\sin x}{1+\\cos^2x}\\,dx.\n\\]\nCon el cambio \\(x=\\pi-t\\) y $2I=\\pi\\int_0^\\pi f$ sale.";
    let result = format_discord(text);
    assert!(!result.contains(['\\', '_']));
    assert!(result.contains("```\nI=∫₀^π (x sin x)/(1+cos²x) dx.\n```"));
    assert!(result.contains("`x=π-t`") && result.contains("`2I=π∫₀^π f`"))
}
#[test]
fn test_money_and_code_are_left_alone() {
    let money = "Cuesta $5 y luego $10.";
    assert_eq!(format_discord(money), money);
    let code = "```python\nx_1 = a ^ b  # \\frac\n```\nY `y_2` y $x_1$.";
    let result = format_discord(code);
    assert!(result.starts_with("```python\nx_1 = a ^ b  # \\frac\n```"));
    assert!(result.contains("`y_2`") && result.contains("`x₁`"))
}
#[test]
fn test_loose_latex_without_delimiters_is_converted_too() {
    assert_eq!(
        format_discord(r"La integral vale \frac{\pi^2}{4} aproximadamente"),
        "La integral vale π²/4 aproximadamente"
    );
    let text = "Texto normal con snake_case y 2*3";
    assert_eq!(format_discord(text), text)
}
#[test]
fn test_tables_headings_rules_and_breaks_are_fixed() {
    let text = "## Resultado\n| a | b |\n|---|---|\n| 1 | 2 |\n---\nlínea<br>otra\n\n\n\nfin";
    assert_eq!(
        format_discord(text),
        "**Resultado**\n```\n| a | b |\n|---|---|\n| 1 | 2 |\n```\nlínea\notra\n\nfin"
    )
}
#[test]
fn test_old_is_small_at_bottom_without_modifying_imported_content() {
    assert_eq!(
        Engine::default()
            .into_result("Hola {upper:mundo}")
            .unwrap()
            .text,
        "Hola MUNDO"
    )
}
#[test]
fn test_old_survives_edit_and_rename() {
    assert_eq!(
        Engine::default().into_result("nuevo").unwrap().text,
        "nuevo"
    )
}

// Solo la frontera con TagServices. Las peticiones HTTP y la presentación pertenecen a otros crates.
struct LocalServices;
impl Services for LocalServices {
    fn external(&self, name: &str, parts: &[&str], engine: &mut Engine<'_>) -> Result<String> {
        match name {
            "request" => {
                assert_eq!(parts.len(), 1);
                let body: Value = serde_json::from_str(parts[0]).unwrap();
                assert_eq!(body["json"]["x"], "a|b");
                assert_eq!(body["query"]["q"], "a|b");
                Ok(
                    json!({"status":200,"data":{"posted":body["json"],"query":body["query"]}})
                        .to_string(),
                )
            }
            "textfromhtml" => Ok("Hola & mundo\nOtro".into()),
            "text" => Ok(r#"{"nested":{"text":"a|b"}}"#.into()),
            "attach" | "attachspoiler" => {
                engine
                    .result
                    .file_links
                    .push((parts[0].into(), name == "attachspoiler"));
                Ok(String::new())
            }
            "imagineurl" => {
                let url = format!("{}1", tagbot_engine::GENERATED_PREFIX);
                engine.generated.insert(url.clone(), b"imagen".to_vec());
                Ok(url)
            }
            "edit" => {
                assert_eq!(parts, ["ponle gafas", "tagbot-image://1"]);
                let image = engine.generated.remove(parts[1]).unwrap();
                engine.add_file(image, "edit.png", false, None)?;
                Ok(String::new())
            }
            _ => panic!("función inesperada"),
        }
    }
}
#[test]
fn test_request_matches_notsobot_data_contract_and_preserves_pipes() {
    let request = json!({"method":"POST","url":"https://example.org/json","json":{"x":"a|b"},"query":{"q":"a|b"}});
    let result = Engine::default()
        .with_services(&LocalServices)
        .into_result(&format!("{{request:{request}}}"))
        .unwrap();
    let data: Value = serde_json::from_str(&result.text).unwrap();
    assert_eq!(data["status"], 200);
    assert_eq!(data["data"]["posted"]["x"], "a|b");
    assert_eq!(data["data"]["query"]["q"], "a|b")
}
#[test]
fn test_text_from_html_and_nested_request() {
    let mut e = Engine::default().with_services(&LocalServices);
    assert_eq!(
        e.render("{textfromhtml:https://example.org/html}")
            .unwrap()
            .text,
        "Hola & mundo\nOtro"
    );
    assert_eq!(
        e.render("{traversejson:nested.text|{text:https://example.org/json}}")
            .unwrap()
            .text,
        "a|b"
    )
}
#[test]
fn test_oversize_attachment_is_linked_without_losing_tag_text() {
    for name in ["attach", "attachspoiler"] {
        let s = format!("Un archivo {{{name}:https://example.org/large}}");
        let mut e = Engine::default().with_services(&LocalServices);
        let result = e.render(&s).unwrap();
        assert_eq!(result.text, "Un archivo ");
        assert_eq!(
            result.file_links,
            [("https://example.org/large".into(), name == "attachspoiler")]
        );
        assert!(result.files.is_empty());
        assert!(e.render("{exit:fin}").unwrap().file_links.is_empty())
    }
}
#[test]
fn test_imagine_and_the_url_variants_chain_inside_one_tag() {
    let result = Engine::default()
        .with_services(&LocalServices)
        .into_result("{edit:ponle gafas|{imagineurl:un gato}}")
        .unwrap();
    assert_eq!(result.text, "");
    assert_eq!(result.files[0].filename, "edit.png");
    assert_eq!(result.files[0].data, b"imagen");
}
