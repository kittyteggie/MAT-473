//! tagbot/bot.py y storage.py: relevo de escritor entre los dos montajes y restauración.
use super::*;
use std::path::Path;

async fn python(file: &Path, token: Option<&str>) -> Result<Value> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let exe = std::env::var_os("TAGBOT_PYTHON").unwrap_or_else(|| "python3".into());
    let out = tokio::process::Command::new(exe)
        .current_dir(root.join("../../python-ref"))
        .env("PYTHONPATH", ".")
        .env_remove("PYTHONOPTIMIZE")
        .arg("-B")
        .arg(root.join("tests/rollback.py"))
        .arg(file)
        .args(token)
        .output()
        .await?;
    anyhow::ensure!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(serde_json::from_slice(&out.stdout)?)
}
async fn open(file: &Path) -> Result<Rig> {
    Rig::with(|c| {
        c.database_path = file.display().to_string();
        c.chat.memory = true
    })
    .await
}
async fn close(r: Rig) -> Result<()> {
    timeout(WAIT, r.bot.shutdown()).await?;
    r.app.store.close()?;
    Ok(())
}
#[tokio::test]
async fn python_rust_python_and_restore_backup() -> Result<()> {
    // Necesita el bot de Python 1.50.2, que no va en el repositorio (ver CONTRIBUTING.md).
    let reference = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../python-ref/tagbot");
    if std::env::var_os("TAGBOT_PYTHON").is_none() || !reference.is_dir() {
        eprintln!("omitida: hace falta TAGBOT_PYTHON y el bot de Python en python-ref/");
        return Ok(());
    }
    let tmp = tempfile::tempdir()?;
    let file = tmp.path().join("tags.sqlite3");
    let seed = python(&file, None).await?;
    let r = open(&file).await?;
    let s = &r.app.store;
    let old = s.get(200, "CORAZÓN")?;
    assert_eq!(s.resolve(&s.get(200, "latido")?)?.id, old.id);
    assert_eq!(s.history(200, "corazón")?[0].content, "viejo");
    assert_eq!(
        s.variable(&old.id, "server", 200, "get", "p", None)?
            .as_deref(),
        Some("🪼")
    );
    assert_eq!(s.vote_summary(&old.id, 42)?, (0, 1, -1));
    assert_eq!(s.tegc_today(200, 42, "2026-02-28")?, 1);
    assert_eq!(r.app.uwu_mode(200, 77), Some("mock"));
    assert!(s.create(200, "rechazado", "x", 77, None, false).is_err());
    assert_eq!(s.memory_recent(200, 42, 2)?[0].answer, "dos");
    assert_eq!(s.facts(200, 42)?, ["Le gusta el café."]);
    assert_eq!(s.agent_session(200, 77)?.unwrap().cost, 0.21);
    assert_eq!(s.get(200, "legado")?.content, "py");
    assert_eq!(
        r.web().session(seed["session"].as_str().unwrap())?,
        Some((200, 42))
    );
    assert_eq!(r.web().comments(&old.id, 5)?[0].content, "primero");
    for (topic, expected) in seed["pages"].as_object().unwrap() {
        let calls = r.cmd(&format!(",help {topic}")).await;
        assert_eq!(sent(&calls).data()["embeds"][0], *expected, "{topic}");
    }
    let via_alias = r.cmd(",t latido").await;
    assert!(sent(&via_alias).body.to_string().contains("de Python"));
    let site = Site::new(r.bot.clone())?;
    let session = r.web().create_session(200, 42)?;
    api(
        &site,
        &session,
        "POST",
        "/api/tags",
        json!({"name":"sitio","content":"música 🎶"}),
        200,
    )
    .await?;
    r.cmd("un mensaje corriente").await;
    for i in 0..40 {
        r.cmd(&format!(",t create lote{i} número {i}")).await;
        assert_eq!(
            s.get(200, &format!("lote{i}"))?.content,
            format!("número {i}")
        );
    }
    r.cmd(",t create flor inicial").await;
    r.cmd(",t edit flor {setserver:n|42}{getserver:n}").await;
    let tag = s.get(200, "flor")?;
    s.create(200, "rosa", "", 42, Some(&tag.id), false)?;
    assert_eq!(
        r.app
            .import_tags(br#"{"importado":"de Rust"}"#, 200, 42, false)?
            .created,
        1
    );
    let displayed = r.cmd(",t rosa").await;
    let button = &sent(&displayed).data()["components"][0]["components"][0]["custom_id"];
    r.interact(click(400, button.as_str().unwrap())).await;
    api(
        &site,
        &session,
        "POST",
        &format!("/api/tags/{}/comments", tag.id),
        json!({"content":"desde Rust"}),
        200,
    )
    .await?;
    r.provider.answer(ANSWER);
    for cmd in [",ask hola", ",agent calcula", ",imagine gato"] {
        let out = r.cmd(cmd).await;
        assert!(
            sent(&out).data()["content"] == ANSWER || !sent(&out).files.is_empty(),
            "{out:?}"
        );
    }
    locks::buy_lock(&r).await?;
    let balance = s.tegc(200, 42)?.balance;
    site.close().await;
    drop(site);
    let stop = CancellationToken::new();
    let backup = tokio::spawn(r.app.clone().backup_loop(stop.clone()));
    let copy = timeout(WAIT, async {
        loop {
            if let Ok(mut files) = std::fs::read_dir(tmp.path().join("backups"))
                && let Some(path) = files.find_map(|e| {
                    e.ok()
                        .map(|e| e.path())
                        .filter(|p| p.extension().is_some_and(|e| e == "sqlite3"))
                })
            {
                break path;
            }
            tokio::time::sleep(Duration::from_millis(10)).await
        }
    })
    .await?;
    stop.cancel();
    backup.await?;
    assert!(r.app.backup_if_due()?.is_none());
    close(r).await?;
    let restored = tmp.path().join("restaurada.sqlite3");
    std::fs::copy(copy, &restored)?;
    for db in [file, restored] {
        let changed = python(&db, Some(&session)).await?;
        let r = open(&db).await?;
        assert_eq!(r.app.store.get(200, "flor")?.content, "vuelta");
        assert_eq!(r.app.store.vote_summary(&tag.id, 42)?, (0, 1, -1));
        assert_eq!(r.app.store.tegc(200, 42)?.balance, balance + 25);
        assert_eq!(
            r.web().session(changed["session"].as_str().unwrap())?,
            Some((200, 42))
        );
        assert_eq!(r.web().comments(&tag.id, 5)?.len(), 2);
        assert!(r.app.lock(200, TARGET)?.unwrap().bought);
        let calls = r.cmd(",t rosa").await;
        assert!(sent(&calls).body.to_string().contains("vuelta"));
        close(r).await?;
    }
    Ok(())
}
