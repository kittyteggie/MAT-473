//! Casos de test_presentation.py.
use tagbot_app::message_options;
use tagbot_core::{Store, import_tags};
use tagbot_discord::{Value, json};
use tagbot_engine::{Engine, File, RenderResult};

#[test]
fn presentation_reference() {
    let data: Value = serde_json::from_str(include_str!("../golden/reference.json")).unwrap();
    for v in data["presentation"].as_array().unwrap() {
        let result = RenderResult {
            text: v[0].as_str().unwrap().into(),
            embeds: v[3].as_array().unwrap().clone(),
            file_links: serde_json::from_value(v[4].clone()).unwrap(),
            ..Default::default()
        };
        let out = message_options(
            &result,
            v[2].as_bool().unwrap(),
            v[1].as_str(),
            v[5].as_str(),
        )
        .unwrap();
        assert_eq!(out.body["content"], v[6], "{v}");
        assert_eq!(
            out.body["embeds"].as_array().cloned().unwrap_or_default(),
            *v[7].as_array().unwrap()
        );
        assert_eq!(out.body["allowed_mentions"]["parse"], json!([]));
    }
}
#[test]
fn test_old_is_small_at_bottom_without_modifying_imported_content() -> anyhow::Result<()> {
    let store = Store::memory()?;
    import_tags(&store, br#"{"a":"Hola {upper:mundo}"}"#, 1, 42, false)?;
    let tag = store.get(1, "a")?;
    let result = Engine::default().into_result(&tag.content)?;
    let options = message_options(&result, tag.imported, None, None)?;
    assert_eq!(options.body["content"], "Hola MUNDO\n-# old");
    assert_eq!(result.text, "Hola MUNDO");
    assert_eq!(store.get(1, "a")?.content, "Hola {upper:mundo}");
    store.edit(1, "a", "nuevo", 42, false)?;
    store.rename(1, "a", "b", 42, false)?;
    let tag = store.get(1, "b")?;
    assert_eq!(
        message_options(
            &Engine::default().into_result(&tag.content)?,
            tag.imported,
            None,
            None
        )?
        .body["content"],
        "nuevo\n-# old"
    );
    Ok(())
}
#[test]
fn test_embed_old_footer_preserves_existing_footer_and_image() {
    let result = RenderResult {
        embeds: vec![
            json!({"title":"uno"}),
            json!({"title":"Imagen","image":{"url":"https://e.es/a.png"},"footer":{"text":"Autor","icon_url":"https://e.es/i.png"}}),
        ],
        ..Default::default()
    };
    let out = message_options(&result, true, None, None).unwrap();
    let e = &out.body["embeds"];
    assert_eq!(e[0]["footer"], Value::Null);
    assert_eq!(e[1]["footer"]["text"], "Autor · old");
    assert_eq!(
        e[1]["footer"]["icon_url"],
        result.embeds[1]["footer"]["icon_url"]
    );
    assert_eq!(e[1]["image"], result.embeds[1]["image"]);
    assert_eq!(result.embeds[1]["footer"]["text"], "Autor");
}
#[test]
fn test_name_retained_when_combined_output_exceeds_discord_limit() {
    for text in ["x".repeat(1985), "😀".repeat(995), "texto".repeat(1000)] {
        let result = RenderResult {
            text: text.clone(),
            ..Default::default()
        };
        let options = message_options(&result, true, Some("Mi tag"), None).unwrap();
        assert_eq!(
            options.body["content"],
            "Mostrando tag: `Mi tag`\nResultado adjunto.\n-# old"
        );
        assert_eq!(&*options.files[0].data, text.as_bytes());
        assert_eq!(result.text, text);
    }
}
#[test]
fn test_invalid_embeds_raise_user_error() {
    for e in [
        json!({"title":"x".repeat(257)}),
        json!({"description":"x".repeat(4097)}),
        json!({"fields":[{}]}),
        json!({"author":{"name":"x".repeat(257)}}),
        json!({"footer":{"text":"x".repeat(2048)}}),
        json!({"fields":[{"name":"x","value":"x".repeat(1025)}]}),
        json!({"color":"azul"}),
        Value::Null,
    ] {
        let result = RenderResult {
            embeds: vec![e],
            ..Default::default()
        };
        assert!(message_options(&result, true, None, None).is_err());
    }
    for embeds in [
        vec![json!({}); 11],
        vec![json!({"description":"a".repeat(3001)}); 2],
    ] {
        let result = RenderResult {
            embeds,
            ..Default::default()
        };
        assert!(message_options(&result, false, None, None).is_err());
    }
}
#[test]
fn test_name_is_visible_for_text_embed_and_files_without_changing_result() {
    let result = RenderResult {
        files: vec![File {
            filename: "image.png".into(),
            data: b"original".to_vec(),
            description: Some("foto".into()),
            spoiler: true,
        }],
        ..Default::default()
    };
    let out = message_options(&result, true, Some("**hola** @everyone"), None).unwrap();
    assert_eq!(
        out.body["content"],
        "Mostrando tag: `**hola** @everyone`\n-# old"
    );
    assert_eq!(out.files[0].filename, "SPOILER_image.png");
    assert_eq!(&*out.files[0].data, b"original");
    assert_eq!(out.files[0].description.as_deref(), Some("foto"));
    let result = RenderResult {
        files: vec![result.files[0].clone(); 10],
        text: "😀".repeat(1100),
        ..Default::default()
    };
    assert!(message_options(&result, true, None, None).is_err());
}
#[test]
fn test_empty_imported_tag_and_long_output() {
    let mut result = RenderResult::default();
    assert_eq!(
        message_options(&result, true, None, None).unwrap().body["content"],
        "-# old"
    );
    result.text = "😀".repeat(1100);
    let out = message_options(&result, true, None, None).unwrap();
    assert_eq!(out.body["content"], "Resultado adjunto.\n-# old");
    assert_eq!(&*out.files[0].data, result.text.as_bytes());
    result
        .file_links
        .push((format!("https://e.es/{}", "x".repeat(2000)), true));
    let out = message_options(&result, true, None, None).unwrap();
    assert_eq!(out.files[0].filename, "SPOILER_tag.txt");
    assert!(out.files[0].data.ends_with(b">||"));
}
