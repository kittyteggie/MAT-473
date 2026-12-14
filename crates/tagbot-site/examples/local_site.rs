//! tests/test_site.py: un servidor de ensayo sin gateway. Solo se usa con benches/compare.py.
use tagbot_app::{App, Config};
use tagbot_discord::{json, testkit::*};
use tagbot_site::{Site, install};
use tokio::io::AsyncReadExt;

#[tokio::main(worker_threads = 2)]
async fn main() -> anyhow::Result<()> {
    let mut cfg = Config {
        database_path: std::env::args()
            .nth(1)
            .ok_or_else(|| anyhow::anyhow!("Falta el archivo temporal del ensayo"))?,
        ..Default::default()
    };
    // SITE_GUILD y SITE_USER permiten ensayar con una copia de una base real.
    let env_id = |name: &str, default: u64| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    };
    let (guild_id, user_id) = (env_id("SITE_GUILD", 200), env_id("SITE_USER", 42));
    cfg.web.guild_id = Some(guild_id);
    cfg.web.enabled = true;
    let state = App::open(cfg)?;
    let mut b = state.builder();
    install(&mut b, &state)?;
    let (bot, _) = b.test()?;
    let mut g = guild(guild_id);
    let mut m = member(user(user_id, "ana"));
    m["nick"] = json!("Ana");
    g["members"] = json!([m]);
    bot.dispatch("GUILD_CREATE", g).await;
    let site = Site::new(bot.clone())?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    println!("{}", listener.local_addr()?.port());
    axum::serve(listener, site.router())
        .with_graceful_shutdown(async {
            let _ = tokio::io::stdin().read_u8().await;
        })
        .await?;
    site.close().await;
    bot.shutdown().await;
    Ok(())
}
