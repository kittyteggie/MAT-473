//! tagbot/__main__.py: solo el subproceso de prueba recibe SIGTERM.
use super::*;
use tagbot_discord::{json, testkit::*};
use tokio::{
    net::TcpListener,
    time::{Duration, timeout},
};

#[tokio::test]
async fn process_exit_and_sigterm() -> Result<()> {
    const SCENARIO: &str = "TAGBOT_LIFECYCLE_SUBPROCESS";
    if let Ok(scenario) = std::env::var(SCENARIO) {
        let code = exit_code(timeout(Duration::from_secs(15), exercise(scenario == "bind")).await?);
        // El arnés de libtest sustituye los códigos de salida de main.
        if code == ExitCode::FAILURE {
            std::process::exit(1)
        }
        return Ok(());
    }
    for (scenario, expected) in [("bind", 1), ("term", 0)] {
        let dir = tempfile::tempdir()?;
        let out = tokio::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "lifecycle::process_exit_and_sigterm",
                "--nocapture",
            ])
            .current_dir(dir.path())
            .env(SCENARIO, scenario)
            .output()
            .await?;
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(expected), "{scenario} {err}");
        assert!(err.contains("SQLite cerrado"), "{err}");
        if scenario == "bind" {
            assert!(err.contains("No se pudo iniciar la web"), "{err}");
        } else {
            assert!(err.contains("consulta cancelada"), "{err}");
            assert_eq!(std::fs::read_dir(dir.path().join("backups"))?.count(), 1);
        }
    }
    Ok(())
}

async fn exercise(conflict: bool) -> Result<()> {
    let occupied = TcpListener::bind("127.0.0.1:0").await?;
    let addr = occupied.local_addr()?;
    if !conflict {
        drop(occupied)
    }
    let provider = TcpListener::bind("127.0.0.1:0").await?;
    let mut cfg = tagbot_app::Config {
        database_path: "tags.sqlite3".into(),
        ..Default::default()
    };
    cfg.web.enabled = true;
    cfg.web.guild_id = Some(200);
    cfg.web.port = addr.port();
    cfg.chat.api_key = "local".into();
    cfg.chat.base_url = format!("http://{}", provider.local_addr()?);
    let app = App::open(cfg)?;
    let result = run(app.clone(), |builder, stop| async move {
        let (bot, rest) = builder.test()?;
        for event in ["READY", "RESUMED", "READY"] {
            bot.dispatch(event, json!({"user":user(999,"Bot"),"guilds":[]}))
                .await;
            if event == "READY" {
                bot.dispatch("GUILD_CREATE", guild(200)).await
            }
        }
        if !conflict {
            while tokio::net::TcpStream::connect(addr).await.is_err() {
                assert!(!stop.is_cancelled());
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            rest.take();
            bot.submit("MESSAGE_CREATE", message(",ask hola"));
            // Abrir la conexión pero no responder hasta que se pare el bot.
            let (_pending, _) = provider.accept().await.unwrap();
            assert!(!stop.is_cancelled());
            let status = tokio::process::Command::new("kill")
                .args(["-TERM", &std::process::id().to_string()])
                .status()
                .await
                .unwrap();
            assert!(status.success());
            stop.cancelled().await;
            bot.shutdown().await;
            assert!(
                !rest
                    .calls()
                    .iter()
                    .any(|c| c.path == "channels/300/messages")
            );
            eprintln!("consulta cancelada");
        } else {
            stop.cancelled().await;
            bot.shutdown().await;
        }
        Ok(())
    })
    .await;
    app.store.close()?;
    eprintln!("SQLite cerrado");
    result
}
