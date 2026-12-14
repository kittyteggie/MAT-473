//! services.py — test_media_cache.py y la caché compartida de test_site.py.
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};
use tagbot_net::{
    Download, MediaCache, REFRESH_BATCH, RefreshClient, discord_media_key, refresh_urls,
    request_refresh,
};

const EXPIRED: &str = "https://cdn.discordapp.com/attachments/1/2/gato.png?ex=1&is=2&hm=abc";
const OTHER_SIGNATURE: &str =
    "https://cdn.discordapp.com/attachments/1/2/gato.png?ex=2&is=3&hm=def";
const FRESH: &str = "https://cdn.discordapp.com/attachments/1/2/gato.png?ex=ffffffff&is=1&hm=nuevo";

fn file(url: &str, size: usize) -> Download {
    Download::new(vec![0; size], url, 200, "image/png")
}

#[derive(Default)]
struct Rest {
    calls: Mutex<Vec<usize>>,
    fail_first: bool,
    running: AtomicUsize,
    peak: AtomicUsize,
}

impl RefreshClient for Rest {
    type Error = &'static str;
    async fn post(&self, path: &'static str, body: Value) -> Result<Value, Self::Error> {
        assert_eq!(path, "/attachments/refresh-urls");
        let urls = body["attachment_urls"].as_array().unwrap();
        let first = {
            let mut calls = self.calls.lock();
            calls.push(urls.len());
            calls.len() == 1
        };
        if first && self.fail_first {
            return Err("DNS");
        }
        self.peak
            .fetch_max(self.running.fetch_add(1, SeqCst) + 1, SeqCst);
        tokio::task::yield_now().await;
        self.running.fetch_sub(1, SeqCst);
        let mut response = vec![
            json!({}),
            json!({"original":"","refreshed":"a"}),
            json!({"original":"a","refreshed":null}),
        ];
        for url in urls {
            let path = url.as_str().unwrap().split('?').next().unwrap();
            response.push(
                json!({"original":url,"refreshed":format!("{path}?ex=ffffffff&is=1&hm=nuevo")}),
            );
        }
        Ok(json!({"refreshed_urls":response}))
    }
}

#[test]
fn test_the_key_ignores_the_signature_but_not_the_file() {
    assert!(matches!(discord_media_key(EXPIRED), Some(Cow::Borrowed(_))));
    assert_eq!(
        discord_media_key(EXPIRED),
        discord_media_key(OTHER_SIGNATURE)
    );
    assert_ne!(
        discord_media_key(EXPIRED),
        discord_media_key(&EXPIRED.replace("gato", "perro"))
    );
    assert_ne!(
        discord_media_key(EXPIRED),
        discord_media_key(&format!("{EXPIRED}&width=100"))
    );
    assert!(discord_media_key("https://example.com/attachments/1/2/gato.png").is_none());
}

#[tokio::test]
async fn test_the_same_discord_file_is_downloaded_once_for_every_tag() {
    let cache = MediaCache::default();
    let rest = Rest::default();
    let calls = Mutex::new(Vec::new());
    for url in [EXPIRED, OTHER_SIGNATURE, EXPIRED] {
        let result = cache
            .get_or_download(url, 10000, || async {
                let fresh = request_refresh(&rest, &[url.into()]).await?;
                calls.lock().push(fresh[url].clone());
                Ok::<_, &str>(file(&fresh[url], 30))
            })
            .await
            .unwrap();
        assert_eq!(result.data.len(), 30);
    }
    assert_eq!(*calls.lock(), [FRESH]);
    assert_eq!(*rest.calls.lock(), [1]);
    assert!(
        cache
            .get_or_download(EXPIRED, 10, || async { Err("límite") })
            .await
            .is_err()
    );
}

#[tokio::test]
async fn test_two_shows_at_once_share_one_download() {
    for budget in [100, 1000] {
        let cache = MediaCache::new(budget, Duration::from_secs(5));
        let calls = AtomicUsize::new(0);
        let fetch = || async {
            calls.fetch_add(1, SeqCst);
            tokio::task::yield_now().await;
            Ok::<_, ()>(file(FRESH, 30))
        };
        let (a, b) = tokio::join!(
            cache.get_or_download(FRESH, 10000, fetch),
            cache.get_or_download(OTHER_SIGNATURE, 10000, fetch)
        );
        assert!(Arc::ptr_eq(&a.unwrap(), &b.unwrap()));
        assert_eq!(calls.load(SeqCst), 1);
    }
}

#[tokio::test]
async fn test_other_hosts_are_never_shared() {
    let cache = MediaCache::default();
    let url = "https://api.example.com/random.png";
    for n in [1, 2] {
        let f = cache
            .get_or_download(url, 5, || async { Ok::<_, ()>(file(url, n)) })
            .await
            .unwrap();
        assert_eq!(f.data.len(), n);
    }
    assert_eq!(cache.size(), 0);
}

#[test]
fn test_the_cache_keeps_to_its_budget() {
    let cache = MediaCache::new(100, Duration::from_secs(60));
    for name in ["a", "b", "c", "d", "e", "f"] {
        cache.put(name, file(name, 20));
    }
    assert!(cache.get("a").is_none() && cache.get("b").is_some() && cache.get("f").is_some());
    assert_eq!(cache.size(), 100);
    cache.put("big", file("big", 30));
    assert!(cache.get("big").is_none());
    cache.put("g", file("g", 15));
    assert!(cache.get("c").is_none());
    cache.put("g", file("g", 10));
    assert_eq!(cache.size(), 90);
}

#[tokio::test(start_paused = true)]
async fn ttl_is_absolute_and_failed_or_cancelled_downloads_can_retry() {
    let cache = Arc::new(MediaCache::new(100, Duration::from_secs(10)));
    cache.put("key", file("a", 10));
    tokio::time::advance(Duration::from_secs(10)).await;
    assert!(cache.get("key").is_some());
    tokio::time::advance(Duration::from_secs(1)).await;
    assert!(cache.get("key").is_none());
    assert_eq!(cache.size(), 0);
    let leader = Arc::clone(&cache);
    let (started, ready) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(async move {
        leader
            .get_or_download(FRESH, 100, || async {
                let _ = started.send(());
                std::future::pending::<Result<Download, ()>>().await
            })
            .await
    });
    ready.await.unwrap();
    let follower = cache.get_or_download(EXPIRED, 100, || async { Ok::<_, ()>(file(FRESH, 10)) });
    let (_, result) = tokio::join!(
        async {
            tokio::task::yield_now().await;
            task.abort();
        },
        follower
    );
    assert_eq!(result.unwrap().data.len(), 10);
}

#[tokio::test]
async fn test_the_next_random_tag_is_ready_before_it_is_asked_for() {
    let cache = MediaCache::default();
    let calls = AtomicUsize::new(0);
    for name in ["uno", "dos", "dos", "uno"] {
        let url = FRESH.replace("gato", name);
        let d = cache
            .get_or_download(&url, 100, || async {
                calls.fetch_add(1, SeqCst);
                Ok::<_, ()>(file(&url, 30))
            })
            .await
            .unwrap();
        assert_eq!(d.url, url);
    }
    assert_eq!(calls.load(SeqCst), 2);
}

fn urls(n: usize) -> Vec<String> {
    (0..n)
        .map(|i| format!("https://cdn.discordapp.com/attachments/1/{i}/f.png?ex=1&is=1&hm=x"))
        .collect()
}

#[tokio::test(start_paused = true)]
async fn test_all_tag_urls_are_refreshed_in_batches_and_reused() {
    let cache = MediaCache::default();
    let rest = Rest::default();
    let mut urls = urls(60);
    let start = tokio::time::Instant::now();
    assert_eq!(
        refresh_urls(&rest, &cache, &urls, Duration::from_secs(1)).await,
        60
    );
    assert_eq!(start.elapsed(), Duration::from_secs(1));
    let key = discord_media_key(&urls[7]).unwrap();
    assert_eq!(
        cache.refreshed(&key).as_deref(),
        Some("https://cdn.discordapp.com/attachments/1/7/f.png?ex=ffffffff&is=1&hm=nuevo")
    );
    urls.retain(|u| !cache.fresh_for(&discord_media_key(u).unwrap(), 600.0));
    assert_eq!(refresh_urls(&rest, &cache, &urls, Duration::ZERO).await, 0);
    assert_eq!(*rest.calls.lock(), [50, 10]);
}

#[tokio::test]
async fn test_failed_cached_signature_is_renewed_once() {
    let cache = MediaCache::default();
    let rest = Rest::default();
    let stale = FRESH.replace("nuevo", "anterior");
    let key = discord_media_key(EXPIRED).unwrap();
    cache.remember_url(&key, &stale);
    assert_eq!(cache.refreshed(&key).as_deref(), Some(stale.as_str()));
    let renewed = request_refresh(&rest, &[EXPIRED.into()]).await.unwrap();
    assert_eq!(renewed.len(), 1);
    cache.remember_url(&key, &renewed[EXPIRED]);
    assert_eq!(cache.refreshed(&key).as_deref(), Some(FRESH));
    assert_eq!(*rest.calls.lock(), [1]);
    cache.remember_url(&key, EXPIRED);
    assert!(cache.refreshed(&key).is_none());
}

#[tokio::test]
async fn test_network_failure_does_not_skip_later_refresh_batches() {
    let cache = MediaCache::default();
    let rest = Rest {
        fail_first: true,
        ..Rest::default()
    };
    let mut urls = vec![OTHER_SIGNATURE.into(); REFRESH_BATCH];
    urls.push(EXPIRED.into());
    assert_eq!(refresh_urls(&rest, &cache, &urls, Duration::ZERO).await, 1);
    assert_eq!(
        cache
            .refreshed(&discord_media_key(EXPIRED).unwrap())
            .as_deref(),
        Some(FRESH)
    );
}

#[tokio::test]
async fn test_refresher_sends_batches_at_once_and_shares_the_bot_cache() {
    let cache = MediaCache::default();
    let rest = Rest::default();
    cache.remember_url(&discord_media_key(EXPIRED).unwrap(), FRESH);
    assert_eq!(
        cache
            .refreshed(&discord_media_key(OTHER_SIGNATURE).unwrap())
            .as_deref(),
        Some(FRESH)
    );
    assert!(rest.calls.lock().is_empty());
    let urls = urls(120);
    let results = futures::future::join_all(
        urls.chunks(REFRESH_BATCH)
            .map(|batch| refresh_urls(&rest, &cache, batch, Duration::ZERO)),
    )
    .await;
    assert_eq!(results, [50, 50, 20]);
    assert_eq!(rest.peak.load(SeqCst), 3);
    assert!(cache.fresh_for(&discord_media_key(&urls[7]).unwrap(), 600.0));
}

#[test]
fn refreshed_urls_use_five_minute_margin_and_insertion_order() {
    use std::time::{SystemTime, UNIX_EPOCH};
    let cache = MediaCache::default();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    cache.remember_url("expired", &format!("x?ex={:x}", now + 295));
    assert!(cache.refreshed("expired").is_none());
    cache.remember_url("margin", &format!("x?ex={:x}", now + 330));
    assert!(cache.fresh_for("margin", 10.0));
    assert!(!cache.fresh_for("margin", 40.0));
    for i in 0..30000 {
        cache.remember_url(&i.to_string(), FRESH);
    }
    assert!(cache.refreshed("margin").is_none());
    assert!(cache.refreshed("0").is_some());
    cache.remember_url("new", FRESH);
    assert!(cache.refreshed("0").is_none());
    assert!(cache.refreshed("1").is_some());
}

#[tokio::test]
async fn only_unique_discord_originals_count_and_unsigned_urls_are_not_cached() {
    let rest = Rest::default();
    let cache = MediaCache::default();
    let urls = vec![
        EXPIRED.into(),
        EXPIRED.into(),
        "https://example.com/file".into(),
    ];
    assert_eq!(refresh_urls(&rest, &cache, &urls, Duration::ZERO).await, 1);
    cache.remember_url("unknown", "https://cdn.discordapp.com/attachments/a");
    assert!(cache.refreshed("unknown").is_none());
}
