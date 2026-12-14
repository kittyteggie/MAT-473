//! Precarga de adjuntos y renovación de firmas de tagbot/tags.py y services.py.
use super::*;
use futures::future::join_all;
use regex::Regex;
use std::{
    collections::HashSet,
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use tagbot_app::Refresh;
use tagbot_discord::Bot;
use tagbot_net::{REFRESH_PAUSE, discord_media_key, refresh_urls};

const URL_REFRESH_EVERY: Duration = Duration::from_secs(12 * 3600);
static ATTACH_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\{attach(?:spoiler)?:[\s\x1c-\x1f]*(https://(?:cdn\.discordapp\.com|media\.discordapp\.net)/attachments/[^\s\x1c-\x1f|{}]+)").expect("patrón de adjuntos")
});
static DISCORD_FILE_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"https://(?:cdn\.discordapp\.com|media\.discordapp\.net)/attachments/[^\s\x1c-\x1f|{}<>"']+"#).expect("patrón de URL")
});

fn urls(source: &str) -> Vec<String> {
    ATTACH_URL
        .captures_iter(source)
        .take(10)
        .filter_map(|c| Some(c.get(1)?.as_str().to_owned()))
        .collect()
}
async fn download_all(ctx: &Context, urls: Vec<String>) {
    let mut seen = HashSet::new();
    let limit = render::upload_limit(ctx);
    let Ok(services) = TagServices::new(ctx) else {
        return;
    };
    join_all(
        urls.iter()
            .filter(|url| seen.insert(*url))
            .map(|url| async {
                if let Err(e) = services.download(url, &mut Engine::default(), limit).await {
                    tracing::debug!("No se pudo adelantar la descarga: {e}");
                }
            }),
    )
    .await;
}
pub(super) fn prefetch_multiple(ctx: &Context, source: &str) {
    let files = urls(source);
    if files.len() > 1 {
        let c = ctx.clone();
        ctx.bot.spawn(async move { download_all(&c, files).await });
    }
}
pub(super) fn prefetch(ctx: &Context, name: String) {
    let c = ctx.clone();
    ctx.bot.spawn(async move {
        let files = (|| -> Result<_> {
            let store = &app(&c)?.store;
            let tag = store.get(scope(&c)?, &name)?;
            if tag.alias_of.is_none() {
                render::check_nsfw(&c, std::slice::from_ref(&tag))?;
                Ok(urls(&tag.content))
            } else {
                let chain = store.chain(&tag)?;
                render::check_nsfw(&c, &chain)?;
                Ok(urls(&chain.last().ok_or(Error::Input)?.content))
            }
        })();
        match files {
            Ok(files) if !files.is_empty() => download_all(&c, files).await,
            Err(e) => tracing::debug!("No se pudo adelantar la descarga de {name}: {e}"),
            _ => {}
        }
    });
}
fn pending(state: &App) -> Result<Vec<String>> {
    // Soltar SQLite antes de recorrer todos los textos con la expresión regular.
    let contents = {
        let db = state.store.db();
        let conn = db.lock();
        let mut stmt = conn
            .prepare_cached("SELECT content FROM tags WHERE alias_of IS NULL ORDER BY uses DESC")
            .map_err(Error::internal)?;
        stmt.query_map([], |row| row.get::<_, String>(0))
            .map_err(Error::internal)?
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Error::internal)?
    };
    let mut seen = HashSet::new();
    let mut pending = vec![];
    for source in contents {
        for m in DISCORD_FILE_URL.find_iter(&source) {
            let url = m.as_str();
            if let Some(key) = discord_media_key(url)
                && !seen.contains(key.as_ref())
                && !state
                    .media_cache
                    .fresh_for(&key, URL_REFRESH_EVERY.as_secs_f64() + 3600.)
            {
                seen.insert(key.into_owned());
                pending.push(url.to_owned());
            }
        }
    }
    Ok(pending)
}
async fn refresh_tag_urls(bot: &Bot) -> Result<usize> {
    let state = bot.state::<Arc<App>>()?;
    let app = state.clone();
    let urls = spawn_blocking(move || pending(&app)).await??;
    Ok(refresh_urls(
        &Refresh(bot.rest()),
        &state.media_cache,
        &urls,
        REFRESH_PAUSE,
    )
    .await)
}
pub(super) fn install(b: &mut Builder) {
    let started = AtomicBool::new(false);
    b.listen("READY", move |c| {
        let first = !started.swap(true, Ordering::Relaxed);
        async move {
            if first {
                let bot = c.bot.clone();
                c.bot.background(async move {
                    loop {
                        let start = Instant::now();
                        match refresh_tag_urls(&bot).await {
                            Ok(n) => tracing::info!(
                                "URLs de archivos renovadas: {n} en {:.0} s",
                                start.elapsed().as_secs_f64()
                            ),
                            Err(e) => {
                                tracing::error!("No se pudieron renovar las URLs de los tags: {e}")
                            }
                        }
                        tokio::time::sleep(URL_REFRESH_EVERY).await;
                    }
                });
            }
            Ok(())
        }
    });
}
