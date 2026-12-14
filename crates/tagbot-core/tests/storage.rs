//! Port de tests/test_storage.py de tagbot/storage.py.
use std::{fs, path::Path};
use tagbot_core::{
    Store,
    storage::{Listing, Stats},
};
use tempfile::tempdir;
type Result = std::result::Result<(), Box<dyn std::error::Error>>;
fn names(list: Vec<Listing>) -> Vec<String> {
    list.into_iter().map(|r| r.name).collect()
}
fn frozen(db: &Store, day: u32) {
    let time = format!("2026-01-{day:02}T00:00:00+00:00").parse().unwrap();
    db.set_clock(move || time);
}
fn scalar(db: &Store, sql: &str) -> i64 {
    db.db()
        .lock()
        .prepare_cached(sql)
        .unwrap()
        .query_row([], |r| r.get(0))
        .unwrap()
}
fn check_copy(path: &Path) {
    let db = rusqlite::Connection::open(path).unwrap();
    let mut stmt = db.prepare_cached("SELECT name FROM tags").unwrap();
    assert_eq!(
        stmt.query_one([], |r| r.get::<_, String>(0)).unwrap(),
        "hola"
    );
}

#[test]
fn test_ownership_locked_and_manager() -> Result {
    let db = Store::memory()?;
    db.create(1, "hola", "original", 10, None, false)?;
    assert!(db.edit(1, "hola", "otro", 20, false).is_err());
    db.edit(1, "hola", "del autor", 10, false)?;
    db.set_locked(1, "hola", true)?;
    assert!(db.edit(1, "hola", "bloqueado", 10, false).is_err());
    db.edit(1, "hola", "del admin", 20, true)?;
    assert_eq!(db.get(1, "hola")?.content, "del admin");
    Ok(())
}

#[test]
fn test_rename_keeps_alias_and_delete_requires_no_references() -> Result {
    let db = Store::memory()?;
    let tag = db.create(1, "hola", "texto", 10, None, false)?;
    db.create(1, "alias", "", 10, Some(&tag.id), false)?;
    db.rename(1, "hola", "saludo", 10, false)?;
    assert_eq!(db.resolve(&db.get(1, "alias")?)?.name, "saludo");
    assert!(
        db.remove(1, "saludo", 10, false)
            .unwrap_err()
            .to_string()
            .contains("alias")
    );
    db.remove(1, "alias", 10, false)?;
    db.remove(1, "saludo", 10, false)?;
    assert!(db.all(1)?.is_empty());
    Ok(())
}

#[test]
fn test_native_tags_do_not_get_old_and_usage_is_deduplicated() -> Result {
    let db = Store::memory()?;
    let t = db.create(1, "normal", "texto", 10, None, false)?;
    db.used(&[&t, &t])?;
    let t = db.get(1, "normal")?;
    assert_eq!(t.uses, 1);
    assert!(!t.imported);
    Ok(())
}

#[test]
fn test_listing_searches_literals_including_percent_underscore_and_unicode() -> Result {
    let db = Store::memory()?;
    for n in ["Hola", "straße", "100% real", "uno_dos", "unoxdos"] {
        db.create(1, n, "script", 10, None, false)?;
    }
    db.create(2, "100% ajeno", "script", 10, None, false)?;
    for (query, expected) in [("%", "100% real"), ("_", "uno_dos"), ("STRASSE", "straße")] {
        assert_eq!(names(db.listing(1, query, None, None, false)?), [expected]);
    }
    Ok(())
}

#[test]
fn test_edit_history_and_restore() -> Result {
    let db = Store::memory()?;
    db.create(1, "hola", "v1", 10, None, false)?;
    db.edit(1, "hola", "v2", 10, false)?;
    for _ in 0..2 {
        db.edit(1, "hola", "v3", 20, true)?;
    }
    let entries = db.history(1, "hola")?;
    assert_eq!(
        entries
            .iter()
            .map(|r| r.content.as_str())
            .collect::<Vec<_>>(),
        ["v2", "v1"]
    );
    assert_eq!(entries[0].editor_id, 20);
    db.restore(1, "hola", 2, 10, false)?;
    assert_eq!(db.get(1, "hola")?.content, "v1");
    assert_eq!(db.history(1, "hola")?[0].content, "v3");
    assert!(
        db.restore(1, "hola", 9, 10, false)
            .unwrap_err()
            .to_string()
            .contains("entre 1 y")
    );
    assert!(db.restore(1, "hola", 1, 30, false).is_err());
    Ok(())
}

#[test]
fn test_history_is_limited_and_removed_with_the_tag() -> Result {
    let db = Store::memory()?;
    db.create(1, "hola", "0", 10, None, false)?;
    for i in 1..16 {
        db.edit(1, "hola", &i.to_string(), 10, false)?;
    }
    let entries = db.history(1, "hola")?;
    assert_eq!(entries.len(), 10);
    assert_eq!(entries[0].content, "14");
    db.remove(1, "hola", 10, false)?;
    assert_eq!(scalar(&db, "SELECT COUNT(*) FROM tag_history"), 0);
    Ok(())
}

#[test]
fn test_lock_nsfw_transfer_and_copy() -> Result {
    let db = Store::memory()?;
    let t = db.create(1, "hola", "texto", 10, None, false)?;
    db.set_locked(1, "hola", true)?;
    assert!(db.set_nsfw(1, "hola", true, 10, false).is_err());
    db.set_nsfw(1, "hola", true, 99, true)?;
    assert!(db.get(1, "hola")?.nsfw);
    db.set_locked(1, "hola", false)?;
    db.transfer(1, "hola", 20, 10, false)?;
    assert_eq!(db.get(1, "hola")?.owner_id, "20");
    assert!(db.transfer(1, "hola", 10, 10, false).is_err());
    db.create(1, "alias", "", 10, Some(&t.id), false)?;
    let c = db.copy(1, "alias", "copia", 30)?;
    assert_eq!(
        (c.content.as_str(), c.owner_id.as_str(), c.alias_of),
        ("texto", "30", None)
    );
    Ok(())
}

#[test]
fn test_owner_listing_top_and_stats() -> Result {
    let db = Store::memory()?;
    let t = db.create(1, "uno", "a", 10, None, false)?;
    db.create(1, "dos", "b", 20, None, false)?;
    db.create(1, "alias", "", 10, Some(&t.id), false)?;
    db.create(2, "otro", "c", 10, None, false)?;
    db.used(&[&t, &t])?;
    assert_eq!(
        names(db.listing(1, "", None, Some(10), false)?),
        ["alias", "uno"]
    );
    let top = db.top(1, 10)?;
    assert_eq!(top.len(), 1);
    assert_eq!((top[0].name.as_str(), top[0].uses), ("uno", 1));
    assert_eq!(
        db.stats(1)?,
        Stats {
            tags: 3,
            aliases: 1,
            uses: 1,
            authors: 2,
            imported: 0,
            locked: 0
        }
    );
    assert_eq!(db.alias_count(&t.id)?, 1);
    Ok(())
}

#[test]
fn test_backup_is_consistent_and_rotated() -> Result {
    let tmp = tempdir()?;
    let dir = tmp.path().join("backups");
    fs::create_dir(&dir)?;
    let db = Store::memory()?;
    db.create(1, "hola", "texto", 10, None, false)?;
    for d in ["01", "02"] {
        fs::write(dir.join(format!("tags-202001{d}-000000.sqlite3")), b"viejo")?;
    }
    let target = db.backup(&dir, 2)?.unwrap();
    assert_eq!(fs::read_dir(&dir)?.count(), 2);
    assert!(dir.join("tags-20200102-000000.sqlite3").exists());
    check_copy(&target);
    assert_eq!(db.backup(&dir, 0)?, None);
    Ok(())
}

#[test]
fn test_trash_keeps_removed_tags_and_undelete_restores_everything() -> Result {
    let db = Store::memory()?;
    let t = db.create(1, "Hola", "texto", 10, None, false)?;
    for _ in 0..2 {
        db.used(&[&t])?;
    }
    db.edit(1, "Hola", "nuevo texto", 10, false)?;
    db.remove(1, "hola", 10, false)?;
    assert_eq!(db.trash(1, 25)?[0].name, "Hola");
    assert!(db.trash(2, 25)?.is_empty());
    assert!(
        db.undelete(1, "hola", 99, false)
            .unwrap_err()
            .to_string()
            .contains("Solo su autor")
    );
    db.create(1, "Hola", "otro", 20, None, false)?;
    assert!(
        db.undelete(1, "hola", 10, false)
            .unwrap_err()
            .to_string()
            .contains("Ya existe")
    );
    db.remove(1, "hola", 20, false)?;
    assert_eq!(db.undelete(1, "HOLA", 20, false)?.content, "otro");
    db.remove(1, "hola", 20, false)?;
    db.db()
        .lock()
        .prepare_cached("DELETE FROM tag_trash WHERE content='otro'")?
        .execute([])?;
    let r = db.undelete(1, "HOLA", 10, false)?;
    assert_eq!((r.id, r.uses, r.owner_id.as_str()), (t.id, 2, "10"));
    assert_eq!(r.content, "nuevo texto");
    assert!(
        db.undelete(1, "nunca-existio", 10, true)
            .unwrap_err()
            .to_string()
            .contains("No hay un tag eliminado")
    );
    Ok(())
}

#[test]
fn test_trash_is_pruned_and_failed_removal_is_not_trashed() -> Result {
    let db = Store::memory()?;
    let t = db.create(1, "destino", "x", 10, None, false)?;
    db.create(1, "alias", "", 10, Some(&t.id), false)?;
    assert!(db.remove(1, "destino", 10, false).is_err());
    assert!(db.trash(1, 25)?.is_empty());
    db.remove(1, "alias", 10, false)?;
    assert!(db.undelete(1, "alias", 99, false).is_err());
    for i in 0..55 {
        let name = format!("t{i}");
        db.create(1, &name, "x", 10, None, false)?;
        db.remove(1, &name, 10, false)?;
    }
    assert_eq!(db.trash(1, 100)?.len(), 50);
    Ok(())
}

#[test]
fn test_undelete_alias_needs_its_target() -> Result {
    let db = Store::memory()?;
    let t = db.create(1, "destino", "x", 10, None, false)?;
    db.create(1, "alias", "", 10, Some(&t.id), false)?;
    for n in ["alias", "destino"] {
        db.remove(1, n, 10, false)?;
    }
    assert!(
        db.undelete(1, "alias", 10, false)
            .unwrap_err()
            .to_string()
            .contains("destino ya no existe")
    );
    db.undelete(1, "destino", 10, false)?;
    assert_eq!(
        db.resolve(&db.undelete(1, "alias", 10, false)?)?.name,
        "destino"
    );
    Ok(())
}

#[test]
fn test_recent_find_and_append() -> Result {
    let db = Store::memory()?;
    frozen(&db, 1);
    let t = db.create(1, "uno", "Hola Mundo", 10, None, false)?;
    frozen(&db, 2);
    db.create(1, "dos", "adiós", 10, None, false)?;
    frozen(&db, 3);
    assert!(
        db.create(1, "tres", "", 10, Some(&t.id), false)?
            .alias_of
            .is_some()
    );
    assert_eq!(
        db.recent(1, 2)?.iter().map(|r| &r.name).collect::<Vec<_>>(),
        ["tres", "dos"]
    );
    assert_eq!(names(db.find(1, "MUNDO", 500)?), ["uno"]);
    assert!(db.find(1, "no está", 500)?.is_empty());
    assert_eq!(
        db.append(1, "uno", "otra línea", 10, false)?.content,
        "Hola Mundo\notra línea"
    );
    assert_eq!(db.history(1, "uno")?[0].content, "Hola Mundo");
    assert!(db.append(1, "tres", "x", 10, false).is_err());
    assert!(db.append(1, "uno", "x", 99, false).is_err());
    Ok(())
}

#[test]
fn test_listing_can_order_by_creation_date_newest_first() -> Result {
    let db = Store::memory()?;
    for (day, n) in [(1, "b"), (2, "c"), (3, "a"), (3, "0")] {
        frozen(&db, day);
        db.create(1, n, "x", 10, None, false)?;
    }
    assert_eq!(
        names(db.listing(1, "", None, None, false)?),
        ["0", "a", "b", "c"]
    );
    assert_eq!(
        names(db.listing(1, "", None, None, true)?),
        ["0", "a", "c", "b"]
    );
    assert_eq!(names(db.listing(1, "a", Some(1), None, true)?), ["a"]);
    Ok(())
}

#[test]
fn test_storage_guess_candidates_scores_and_ranking() -> Result {
    let db = Store::memory()?;
    let kert = 100000000000000001;
    let t = db.create(1, "a", "x", kert, None, false)?;
    db.create(1, "b", "x", 20, None, false)?;
    db.create(1, "alias", "", kert, Some(&t.id), false)?;
    db.create(2, "ajeno", "x", kert, None, false)?;
    let mut candidates = db.guess_candidates(1)?;
    candidates.sort_by_key(|r| r.name.clone());
    assert_eq!(
        candidates.iter().map(|r| &r.name).collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert!(
        candidates
            .iter()
            .all(|r| serde_json::json!(r).get("content").is_none())
    );
    assert_eq!(db.guess_stats(1, 5)?, (0, 0));
    for correct in [true, false, true] {
        db.guess_record(1, 5, correct)?;
    }
    db.guess_record(1, 6, true)?;
    db.guess_record(2, 5, true)?;
    assert_eq!(db.guess_stats(1, 5)?, (2, 3));
    assert_eq!(db.guess_stats(2, 5)?, (1, 1));
    assert_eq!(
        db.guess_top(1, 10)?
            .iter()
            .map(|r| (r.user_id, r.correct, r.total))
            .collect::<Vec<_>>(),
        [(5, 2, 3), (6, 1, 1)]
    );
    Ok(())
}

#[test]
fn test_backups_in_the_same_second_keep_the_latest() -> Result {
    let tmp = tempdir()?;
    let db = Store::memory()?;
    frozen(&db, 1);
    db.backup(tmp.path(), 1)?;
    db.create(1, "hola", "texto", 10, None, false)?;
    let newest = db.backup(tmp.path(), 1)?.unwrap();
    assert_eq!(
        newest.file_name().unwrap(),
        "tags-20260101-000000-000000.sqlite3"
    );
    assert_eq!(fs::read_dir(tmp.path())?.count(), 1);
    check_copy(&newest);
    Ok(())
}

#[test]
fn test_failed_backup_never_publishes_a_partial_file() -> Result {
    let tmp = tempdir()?;
    let good = tmp.path().join("tags-20200101-000000.sqlite3");
    fs::write(&good, b"anterior")?;
    let db = Store::memory()?;
    // Una transacción de escritura abierta impide iniciar la copia en la misma conexión.
    db.db()
        .lock()
        .execute_batch("BEGIN IMMEDIATE; INSERT INTO bot_state VALUES('a','b')")?;
    assert!(db.backup(tmp.path(), 1).is_err());
    assert_eq!(fs::read_dir(tmp.path())?.count(), 1);
    assert_eq!(fs::read(good)?, b"anterior");
    Ok(())
}

#[test]
fn test_copy_keeps_nsfw_from_intermediate_alias() -> Result {
    let db = Store::memory()?;
    let source = db.create(1, "uno", "texto", 10, None, false)?;
    let alias = db.create(1, "dos", "", 10, Some(&source.id), false)?;
    db.set_nsfw(1, "dos", true, 10, false)?;
    db.create(1, "tres", "", 10, Some(&alias.id), false)?;
    assert!(db.copy(1, "tres", "copia", 30)?.nsfw);
    assert!(!db.copy(1, "uno", "copia2", 30)?.nsfw);
    Ok(())
}
