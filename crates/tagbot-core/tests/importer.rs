//! Port de tests/test_importer.py de tagbot/importer.py.
use serde_json::{Value, json};
use tagbot_core::{ImportReport, Store, StoreResult, import_tags, importer::MAX_IMPORT_BYTES};
type Result = std::result::Result<(), Box<dyn std::error::Error>>;
const ID: &str = "123456789012345678";
fn regular() -> Value {
    json!({"id":ID,"name":"saludo","content":"Hola {user}","user":{"id":"42","username":"autor"},
        "created":"2024-01-02T00:00:00Z","edited":null,"uses":12,"locked":false,"nsfw":false,
        "reference_tag":null,"server_id":"100","global":false,"is_command":false,"is_on_directory":false})
}
fn alias(name: &str, target: &str, id: &str) -> Value {
    let mut a = regular();
    a["id"] = json!(id);
    a["name"] = json!(name);
    a["content"] = json!("");
    a["reference_tag"] = regular();
    a["reference_tag"]["id"] = json!(target);
    a["reference_tag"]["content"] = json!("");
    a
}
fn hola() -> Value {
    alias("hola", ID, "234567890123456789")
}
fn payload(tags: Vec<Value>) -> Vec<u8> {
    json!({"serverId":"100","timestamp":1700000000000_i64,"tags":tags})
        .to_string()
        .into_bytes()
}
fn import(db: &Store, tags: Vec<Value>, replace: bool) -> StoreResult<ImportReport> {
    import_tags(db, &payload(tags), 200, 99, replace)
}
fn external() -> Value {
    let mut a = alias("hola", "outside", "234567890123456789");
    a["reference_tag"]["content"] = json!("texto externo");
    a
}

#[test]
fn test_official_export_preserves_metadata_and_forward_alias() -> Result {
    let db = Store::memory()?;
    let mut source = regular();
    source["future_metadata"] = json!({"value":"conservar"});
    let r = import(&db, vec![hola(), source.clone()], false)?;
    assert_eq!((r.created, r.updated, r.skipped), (2, 0, 0));
    let t = db.get(200, "SALUDO")?;
    assert_eq!(t.content, "Hola {user}");
    assert_eq!(t.owner_id, "42");
    assert_eq!(t.uses, 12);
    assert_eq!(t.created, source["created"]);
    assert!(t.imported);
    assert_eq!(
        serde_json::from_str::<Value>(&t.source_json)?["future_metadata"],
        json!({"value":"conservar"})
    );
    assert_eq!(db.resolve(&db.get(200, "hola")?)?.id, t.id);
    assert_eq!(db.get_id(200, ID)?.id, t.id);
    Ok(())
}
#[test]
fn test_export_roundtrip_preserves_content_and_aliases() -> Result {
    let db = Store::memory()?;
    import(&db, vec![regular(), hola()], false)?;
    let backup = db.export(200)?;
    let data: Value = serde_json::from_slice(&backup)?;
    assert_eq!(data["serverId"], "200");
    assert_eq!(data["tags"][1]["content"], "Hola {user}");
    assert_eq!(import_tags(&db, &backup, 300, 99, false)?.created, 2);
    assert_eq!(db.resolve(&db.get(300, "hola")?)?.content, "Hola {user}");
    Ok(())
}
#[test]
fn test_reimport_skips_existing_and_replace_updates_without_breaking_alias() -> Result {
    let db = Store::memory()?;
    import(&db, vec![regular(), hola()], false)?;
    let id = db.get(200, "saludo")?.id;
    let mut updated = regular();
    updated["content"] = json!("nuevo");
    assert_eq!(import(&db, vec![updated.clone()], false)?.skipped, 1);
    assert_eq!(db.get(200, "saludo")?.content, "Hola {user}");
    assert_eq!(import(&db, vec![updated], true)?.updated, 1);
    assert_eq!(db.get(200, "saludo")?.id, id);
    assert_eq!(db.resolve(&db.get(200, "hola")?)?.content, "nuevo");
    Ok(())
}
#[test]
fn test_skip_existing_target_still_resolves_new_alias() -> Result {
    let db = Store::memory()?;
    db.create(200, "saludo", "versión local", 99, None, false)?;
    let r = import(&db, vec![regular(), hola()], false)?;
    assert_eq!((r.created, r.skipped), (1, 1));
    assert_eq!(db.resolve(&db.get(200, "hola")?)?.content, "versión local");
    Ok(())
}
#[test]
fn test_invalid_import_is_atomic() -> Result {
    let db = Store::memory()?;
    let mut bad = vec![
        b"not JSON".to_vec(),
        vec![255],
        br#"["solo un nombre"]"#.to_vec(),
    ];
    for value in [
        json!({"name":"incompleto"}),
        json!({"name":"SALUDO","id":"otro-id","content":"a"}),
        json!({"name":"otro","id":ID,"content":"a"}),
        json!({"name":"malo","content":1}),
    ] {
        bad.push(payload(vec![regular(), value]));
    }
    for (k, v) in [
        ("uses", json!(-1)),
        ("locked", json!("false")),
        ("user", json!("invalid")),
        ("created", json!(123)),
    ] {
        let mut other = json!({"name":"otro","id":"otro-id","content":"text"});
        other[k] = v;
        bad.push(payload(vec![regular(), other]));
    }
    for data in bad {
        assert!(import_tags(&db, &data, 200, 99, false).is_err());
        assert!(db.all(200)?.is_empty());
    }
    Ok(())
}
#[test]
fn test_cycles_roll_back_including_replacements() -> Result {
    let db = Store::memory()?;
    import(&db, vec![regular()], false)?;
    let before = db.get(200, "saludo")?;
    let cyclic = vec![alias("saludo", "2", ID), alias("b", ID, "2")];
    assert!(
        import(&db, cyclic, true)
            .unwrap_err()
            .to_string()
            .contains("revirtió")
    );
    assert_eq!(db.all(200)?, [before]);
    Ok(())
}
#[test]
fn test_missing_alias_and_dependents_reported() -> Result {
    let db = Store::memory()?;
    let r = import(
        &db,
        vec![
            alias("hijo", "2", "3"),
            alias("padre", "missing", "2"),
            regular(),
        ],
        false,
    )?;
    assert_eq!((r.created, r.skipped, r.warnings.len()), (1, 2, 2));
    Ok(())
}
#[test]
fn test_external_alias_with_content_is_materialized() -> Result {
    let db = Store::memory()?;
    let r = import(&db, vec![external()], false)?;
    let t = db.get(200, "hola")?;
    assert_eq!(t.content, "texto externo");
    assert!(t.alias_of.is_none());
    assert_eq!(r.created, 1);
    assert!(!r.warnings.is_empty());
    Ok(())
}
#[test]
fn test_external_alias_retains_referenced_nsfw_flag() -> Result {
    let db = Store::memory()?;
    let mut source = external();
    source["reference_tag"]["nsfw"] = json!(true);
    import(&db, vec![source], false)?;
    assert!(db.get(200, "hola")?.nsfw);
    Ok(())
}
#[test]
fn test_external_alias_does_not_bind_to_unrelated_name() -> Result {
    let db = Store::memory()?;
    db.create(200, "saludo", "otro contenido", 99, None, false)?;
    assert_eq!(
        import(&db, vec![alias("hola", "outside", "2")], false)?.skipped,
        1
    );
    assert_eq!(db.all(200)?.len(), 1);
    Ok(())
}
#[test]
fn test_additional_formats_and_bom() -> Result {
    for data in [
        json!({"saludo":"Hola"}),
        json!([{"name":"saludo","content":"Hola"}]),
        json!({"tags":{"saludo":"Hola"}}),
    ] {
        let db = Store::memory()?;
        let bytes = format!("\u{feff}{data}");
        assert_eq!(
            import_tags(&db, bytes.as_bytes(), 200, 99, false)?.created,
            1
        );
        let t = db.get(200, "saludo")?;
        assert_eq!(t.owner_id, "99");
        assert!(t.imported);
    }
    Ok(())
}
#[test]
fn test_max_file_size() -> Result {
    let db = Store::memory()?;
    assert!(
        import_tags(&db, &vec![b' '; MAX_IMPORT_BYTES + 1], 200, 99, false)
            .unwrap_err()
            .to_string()
            .contains("8 MiB")
    );
    Ok(())
}
#[test]
fn test_guild_isolation_and_persistence() -> Result {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("data/persist.sqlite3");
    let db = Store::open(&path)?;
    import(&db, vec![regular()], false)?;
    let mut other = regular();
    other["content"] = json!("otro servidor");
    import_tags(&db, &payload(vec![other]), 300, 99, false)?;
    db.close()?;
    let db = Store::open(path)?;
    assert_eq!(db.get(200, "saludo")?.content, "Hola {user}");
    assert_eq!(db.get(300, "saludo")?.content, "otro servidor");
    assert!(db.get(200, "saludo")?.imported);
    Ok(())
}
#[test]
fn test_source_id_conflict_rejected_without_writes() -> Result {
    let db = Store::memory()?;
    import(&db, vec![regular()], false)?;
    let mut source = regular();
    source["name"] = json!("renombrado");
    assert!(
        import(&db, vec![source], false)
            .unwrap_err()
            .to_string()
            .contains("otro nombre")
    );
    assert_eq!(db.all(200)?.len(), 1);
    Ok(())
}
#[test]
fn test_null_author_can_be_exported_and_reimported() -> Result {
    let db = Store::memory()?;
    let mut source = regular();
    source["user"] = Value::Null;
    import(&db, vec![source], false)?;
    import_tags(&db, &db.export(200)?, 300, 10, false)?;
    assert_eq!(db.get(300, "saludo")?.owner_id, "99");
    Ok(())
}
#[test]
fn test_invalid_author_is_not_silently_replaced() -> Result {
    let db = Store::memory()?;
    for author in [json!(false), json!([]), json!(0), json!("")] {
        let mut source = regular();
        source["user"] = author;
        assert!(
            import(&db, vec![source], false)
                .unwrap_err()
                .to_string()
                .contains("user")
        );
    }
    Ok(())
}
#[test]
fn test_long_missing_alias_chain_does_not_drop_existing_targets() -> Result {
    let db = Store::memory()?;
    db.create(200, "t500", "local", 42, None, false)?;
    let mut items: Vec<_> = (500..1500)
        .map(|i| alias(&format!("t{i}"), &(i + 1).to_string(), &i.to_string()))
        .collect();
    items.push(alias("local", "500", "2000"));
    assert_eq!(import(&db, items, true)?.skipped, 1000);
    assert_eq!(db.resolve(&db.get(200, "local")?)?.content, "local");
    Ok(())
}
#[test]
fn test_unpaired_unicode_surrogates_are_reported_as_bad_json() -> Result {
    let db = Store::memory()?;
    assert!(import_tags(&db, br#"{"a":"ok","b":"\ud800"}"#, 200, 99, false).is_err());
    assert!(db.all(200)?.is_empty());
    Ok(())
}

#[test]
fn import_count_limit_and_id_length() -> Result {
    let db = Store::memory()?;
    let too_many = payload(vec![json!({}); 5001]);
    assert_eq!(
        import_tags(&db, &too_many, 200, 99, false)
            .unwrap_err()
            .to_string(),
        "Solo se permiten 5,000 tags por archivo."
    );
    let mut record = regular();
    record["id"] = json!("😺".repeat(129));
    assert_eq!(
        import(&db, vec![record.clone()], false)
            .unwrap_err()
            .to_string(),
        "Tag 1: ID vacío o demasiado largo. No se importó ningún tag."
    );
    record["id"] = json!("😺".repeat(128));
    record["user"]["id"] = json!("sin Discord");
    assert_eq!(import(&db, vec![record], false)?.created, 1);
    assert_eq!(db.get_id(200, &"😺".repeat(128))?.owner_id, "sin Discord");
    Ok(())
}

#[test]
fn replace_alias_with_literal_and_back() -> Result {
    let db = Store::memory()?;
    import(&db, vec![hola(), regular()], false)?;
    let mut plain = hola();
    plain["reference_tag"] = Value::Null;
    plain["content"] = json!("literal");
    import(&db, vec![plain], true)?;
    let literal = db.get(200, "hola")?;
    assert_eq!(literal.alias_of, None);
    assert_eq!(literal.content, "literal");
    import(&db, vec![hola()], true)?;
    let again = db.get(200, "hola")?;
    assert_eq!(again.id, literal.id);
    assert_eq!(again.alias_of, Some(db.get(200, "saludo")?.id));
    Ok(())
}
