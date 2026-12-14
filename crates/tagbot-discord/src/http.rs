//! HTTP de bot.py y uwulock.py. Twilight 0.18 reintenta los 429 dentro de ResponseFuture,
//! antes de poder leer retry_after, incluso sin cabeceras. Necesitamos ver esa respuesta.
use crate::{Error, File, Method, Result, Value, json};
use bytes::Bytes;
use parking_lot::Mutex;
use reqwest::{
    Client,
    header::HeaderMap,
    multipart::{Form, Part},
};
use std::{
    collections::{HashMap, VecDeque},
    hash::{BuildHasher, RandomState},
    sync::Arc,
    time::Duration,
};
use tokio::time::{Instant, sleep, sleep_until, timeout};

const SECOND: Duration = Duration::from_secs(1);
const ATTEMPTS: u64 = 5;
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    Bot,
    Webhook,
    Interaction,
}

#[derive(Default)]
struct Global {
    sent: VecDeque<Instant>,
    blocked: Option<Instant>,
}
impl Global {
    fn reserve(&mut self, now: Instant) -> Option<Instant> {
        if let Some(t) = self.blocked.filter(|&t| t > now) {
            return Some(t);
        }
        while self.sent.front().is_some_and(|&t| t + SECOND <= now) {
            self.sent.pop_front();
        }
        if self.sent.len() >= 50 {
            return self.sent.front().map(|&t| t + SECOND);
        }
        self.sent.push_back(now);
        None
    }
}

// Los tokens no se guardan ni se registran. Agrupar por método y ruta hasta
// aprender el bucket, y siempre separar canales, servidores y webhooks.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Route {
    major: u64,
    key: u64,
}
type Gate = Arc<tokio::sync::Mutex<()>>;
#[derive(Default)]
struct Limits {
    bot: Global,
    ip: Global,
    buckets: HashMap<Route, (Route, Instant)>,
    gates: HashMap<Route, Gate>,
    blocked: HashMap<Route, Instant>,
    sweep: Option<Instant>,
}
impl Limits {
    fn global(&mut self, scope: Scope) -> Option<&mut Global> {
        match scope {
            Scope::Bot => Some(&mut self.bot),
            Scope::Webhook => Some(&mut self.ip),
            Scope::Interaction => None,
        }
    }
    fn bucket(&self, route: Route) -> Route {
        self.buckets.get(&route).map_or(route, |pair| pair.0)
    }
    fn gate(&mut self, route: Route) -> (Route, Gate) {
        let now = Instant::now();
        if self.sweep.is_none_or(|t| now >= t) {
            self.sweep = Some(now + Duration::from_secs(60));
            self.blocked.retain(|_, t| *t > now);
            self.gates.retain(|_, g| Arc::strong_count(g) > 1);
            self.buckets.retain(|_, (k, t)| {
                *t > now || self.blocked.contains_key(k) || self.gates.contains_key(k)
            });
        }
        let key = self.bucket(route);
        (key, self.gates.entry(key).or_default().clone())
    }
    fn block(&mut self, key: Route, until: Instant) {
        self.blocked
            .entry(key)
            .and_modify(|t| *t = (*t).max(until))
            .or_insert(until);
    }
}
pub(crate) struct Http {
    client: Client,
    auth: reqwest::header::HeaderValue,
    base: String,
    limits: Mutex<Limits>,
    hash: RandomState,
}
fn header<'a>(h: &'a HeaderMap, key: &str) -> Option<&'a str> {
    h.get(key)?.to_str().ok()
}
fn seconds(n: f64) -> Option<Duration> {
    // Evitar desbordamiento de Instant ante respuestas mal formadas.
    (0.0..=86400.0)
        .contains(&n)
        .then(|| Duration::from_secs_f64(n))
}
fn duration(h: &HeaderMap, key: &str) -> Option<Duration> {
    seconds(header(h, key)?.parse().ok()?)
}
impl Http {
    pub(crate) fn new(token: &str) -> Result<Self> {
        let token = token.strip_prefix("Bot ").unwrap_or(token);
        let mut auth = reqwest::header::HeaderValue::from_str(&format!("Bot {token}"))
            .map_err(|_| Error::Http(401, 0))?;
        auth.set_sensitive(true);
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!(
                "DiscordBot (https://discord.com, ",
                env!("CARGO_PKG_VERSION"),
                ")"
            ))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|_| Error::Http(0, 0))?;
        Ok(Self {
            client,
            auth,
            base: "https://discord.com/api/v10/".into(),
            limits: Mutex::default(),
            hash: RandomState::new(),
        })
    }
    fn route(&self, method: Method, path: &str) -> Route {
        let path = path.split('?').next().unwrap_or_default();
        let mut parts = path.split('/');
        let resource = parts.next().unwrap_or_default();
        let major = match resource {
            "channels" | "guilds" => self.hash.hash_one((resource, parts.next())),
            "webhooks" | "interactions" => {
                self.hash.hash_one((resource, parts.next(), parts.next()))
            }
            _ => 0,
        };
        let mut tail = smallvec::SmallVec::<[&str; 6]>::new();
        for v in parts {
            let part = if tail.last() == Some(&"reactions") {
                ":emoji"
            } else if v.parse::<u64>().is_ok() {
                ":id"
            } else {
                v
            };
            tail.push(part);
        }
        Route {
            major,
            key: self.hash.hash_one((method, resource, tail)),
        }
    }
    // Una sola petición por bucket hasta recibir las cabeceras. Al despertar,
    // comprobar si la respuesta anterior acaba de cambiar su asignación.
    async fn acquire(&self, route: Route, scope: Scope) -> tokio::sync::OwnedMutexGuard<()> {
        'remap: loop {
            let (key, gate) = self.limits.lock().gate(route);
            let guard = gate.lock_owned().await;
            // Conservar el turno durante el bloqueo evita despertar a toda
            // la cola a la vez y que se adelanten peticiones más recientes.
            loop {
                let wait = {
                    let mut limits = self.limits.lock();
                    if key != limits.bucket(route) {
                        continue 'remap;
                    }
                    let now = Instant::now();
                    limits
                        .blocked
                        .get(&key)
                        .copied()
                        .filter(|&t| t > now)
                        .or_else(|| limits.global(scope)?.reserve(now))
                };
                let Some(until) = wait else {
                    return guard;
                };
                sleep_until(until).await;
            }
        }
    }
    fn record(&self, route: Route, scope: Scope, h: &HeaderMap, retry: Option<(Duration, bool)>) {
        let now = Instant::now();
        let mut limits = self.limits.lock();
        if let Some(bucket) = header(h, "x-ratelimit-bucket") {
            let key = Route {
                major: route.major,
                key: self.hash.hash_one(bucket),
            };
            limits
                .buckets
                .insert(route, (key, now + Duration::from_secs(300)));
        }
        let key = limits.bucket(route);
        if header(h, "x-ratelimit-remaining") == Some("0")
            && let Some(d) = duration(h, "x-ratelimit-reset-after")
        {
            limits.block(key, now + d);
        }
        if let Some((delay, global)) = retry {
            let until = now + delay;
            if global && let Some(g) = limits.global(scope) {
                g.blocked = Some(g.blocked.map_or(until, |t| t.max(until)));
            } else {
                limits.block(key, until);
            }
        }
    }
    pub(crate) async fn execute(
        &self,
        method: Method,
        path: &str,
        mut body: Value,
        files: &[File],
        scope: Scope,
    ) -> Result<Value> {
        let route = self.route(method, path);
        let url = format!("{}{path}", self.base);
        // El mismo nonce en cada intento evita duplicar un mensaje si Discord
        // lo creó pero respondió con un error transitorio.
        if method == Method::Post
            && path.starts_with("channels/")
            && path.ends_with("/messages")
            && body.is_object()
            && body.get("nonce").is_none()
        {
            body["nonce"] = json!(uuid::Uuid::new_v4().as_u64_pair().0.to_string());
            body["enforce_nonce"] = json!(true);
        }
        let payload = Bytes::from(serde_json::to_vec(&body).map_err(Error::internal)?);
        let verb =
            reqwest::Method::from_bytes(method.name().as_bytes()).map_err(|_| Error::Input)?;
        for attempt in 0..ATTEMPTS {
            let mut request = self.client.request(verb.clone(), &url);
            if scope == Scope::Bot {
                request = request.header(reqwest::header::AUTHORIZATION, self.auth.clone());
            }
            if !files.is_empty() {
                let mut form = Form::new().part(
                    "payload_json",
                    Part::stream(payload.clone())
                        .mime_str("application/json")
                        .map_err(|_| Error::Input)?,
                );
                for (i, file) in files.iter().enumerate() {
                    // Compartir el Arc con el cuerpo HTTP, incluso al reintentar.
                    let bytes = Bytes::from_owner(file.data.clone());
                    form = form.part(
                        format!("files[{i}]"),
                        Part::stream(bytes)
                            .file_name(file.filename.clone())
                            .mime_str("application/octet-stream")
                            .map_err(|_| Error::Input)?,
                    );
                }
                request = request.multipart(form);
            } else if !body.is_null() {
                request = request
                    .header(reqwest::header::CONTENT_TYPE, "application/json")
                    .body(payload.clone());
            }
            let guard = self.acquire(route, scope).await;
            let response = request.send().await.map_err(|_| Error::Http(0, 0))?;
            let status = response.status().as_u16();
            let headers = response.headers().clone();
            let bytes = response.bytes().await.map_err(|_| Error::Http(status, 0))?;
            let value = if bytes.is_empty() {
                Ok(Value::Null)
            } else {
                serde_json::from_slice::<Value>(&bytes)
            };
            let retry = if status == 429 {
                let data = value.as_ref().ok();
                let delay = data
                    .and_then(|v| v["retry_after"].as_f64())
                    .and_then(seconds)
                    .or_else(|| duration(&headers, "retry-after"))
                    .or_else(|| duration(&headers, "x-ratelimit-reset-after"));
                let global = data.is_some_and(|v| v["global"] == true)
                    || header(&headers, "x-ratelimit-global") == Some("true")
                    || header(&headers, "x-ratelimit-scope") == Some("global");
                delay.map(|d| (d.max(Duration::from_millis(10)), global))
            } else {
                None
            };
            self.record(route, scope, &headers, retry);
            drop(guard);
            if (200..300).contains(&status) {
                return value.map_err(|_| Error::Http(status, 0));
            }
            if attempt + 1 < ATTEMPTS {
                if retry.is_some() {
                    continue;
                }
                if matches!(status, 500 | 502 | 504 | 524) || (status >= 500 && scope != Scope::Bot)
                {
                    sleep(Duration::from_secs(1 + 2 * attempt)).await;
                    continue;
                }
            }
            return Err(Error::Http(
                status,
                value
                    .ok()
                    .and_then(|v| v["code"].as_u64())
                    .unwrap_or_default(),
            ));
        }
        Err(Error::Timeout)
    }
}
pub(crate) async fn bounded(f: impl Future<Output = Result<Value>>) -> Result<Value> {
    timeout(Duration::from_secs(120), f)
        .await
        .map_err(|_| Error::Timeout)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    #[tokio::test(start_paused = true)]
    async fn buckets_are_scoped_and_interactions_bypass_global() -> Result {
        let h = Http::new("fake")?;
        let path = "channels/1/messages/42";
        let a = h.route(Method::Patch, path);
        let b = h.route(Method::Delete, "channels/1/messages/50");
        let c = h.route(Method::Delete, "channels/2/messages/50");
        let w = h.route(Method::Post, "webhooks/1/a?wait=true");
        let other = h.route(Method::Post, "webhooks/1/b");
        assert!(a == h.route(Method::Patch, "channels/1/messages/50?x=0"));
        assert!(w != other);
        assert!(
            h.route(Method::Put, "channels/1/messages/42/reactions/a/@me")
                == h.route(Method::Put, "channels/1/messages/44/reactions/b/@me")
        );
        let mut headers = HeaderMap::new();
        headers.insert("x-ratelimit-bucket", "same".parse().unwrap());
        h.record(b, Scope::Bot, &headers, None);
        h.record(c, Scope::Bot, &headers, None);
        headers.insert("x-ratelimit-remaining", "0".parse().unwrap());
        headers.insert("x-ratelimit-reset-after", "1.25".parse().unwrap());
        h.record(a, Scope::Bot, &headers, None);
        let t = Instant::now();
        drop(h.acquire(c, Scope::Bot).await);
        assert_eq!(t.elapsed(), Duration::ZERO);
        drop(h.acquire(b, Scope::Bot).await);
        assert!(t.elapsed() >= Duration::from_millis(1250));
        h.record(a, Scope::Bot, &HeaderMap::new(), Some((SECOND, true)));
        let start = Instant::now();
        drop(h.acquire(w, Scope::Interaction).await);
        drop(h.acquire(other, Scope::Webhook).await);
        assert_eq!(start.elapsed(), Duration::ZERO);
        drop(h.acquire(c, Scope::Bot).await);
        assert!(start.elapsed() >= SECOND);
        let start = Instant::now();
        for _ in 0..49 {
            drop(h.acquire(c, Scope::Bot).await);
        }
        assert_eq!(start.elapsed(), Duration::ZERO);
        drop(h.acquire(c, Scope::Bot).await);
        assert!(start.elapsed() >= SECOND);
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn total_timeout_includes_queueing() -> Result {
        let http = Http::new("local")?;
        let route = http.route(Method::Get, "channels/1");
        http.record(
            route,
            Scope::Bot,
            &HeaderMap::new(),
            Some((Duration::from_secs(300), false)),
        );
        let start = Instant::now();
        let result = bounded(async {
            let _guard = http.acquire(route, Scope::Bot).await;
            Ok(Value::Null)
        })
        .await;
        assert!(matches!(result, Err(Error::Timeout)));
        assert_eq!(start.elapsed(), Duration::from_secs(120));
        Ok(())
    }

    #[tokio::test]
    async fn local_discord_retries_json_and_header_429_and_bad_gateway() -> anyhow::Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let mut http = Http::new("local")?;
        http.base = format!("http://{}/api/v10/", listener.local_addr()?);
        let server = tokio::spawn(async move {
            let mut requests = Vec::new();
            for (status, headers, body) in [
                (429, "", r#"{"retry_after":0.045,"global":true}"#),
                (429, "Retry-After: 0.035\r\n", ""),
                (502, "", "bad gateway"),
                (200, "", r#"{"id":"123"}"#),
                (403, "", r#"{"code":50013}"#),
                (429, "", "invalid"),
                (503, "", "unavailable"),
            ]
            .into_iter()
            .chain([(429, "", r#"{"retry_after":0.01,"code":20028}"#); 5])
            {
                let (mut stream, _) = listener.accept().await?;
                let mut bytes = vec![];
                loop {
                    let mut buf = [0; 2048];
                    let n = stream.read(&mut buf).await?;
                    assert_ne!(n, 0);
                    bytes.extend_from_slice(&buf[..n]);
                    if let Some(pos) = bytes.windows(4).position(|b| b == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&bytes[..pos]).to_lowercase();
                        let size = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length: "))
                            .unwrap_or("0")
                            .parse::<usize>()?;
                        if bytes.len() >= pos + 4 + size {
                            break;
                        }
                    }
                }
                requests.push((Instant::now(), String::from_utf8(bytes)?));
                stream.write_all(format!("HTTP/1.1 {status} result\r\nConnection: close\r\n{headers}Content-Length: {}\r\n\r\n{body}",body.len()).as_bytes()).await?;
            }
            anyhow::Ok(requests)
        });
        let files = [File::new("foto.png", b"imagen".to_vec())];
        let result = http
            .execute(
                Method::Post,
                "channels/1/messages",
                json!({"content":"hola"}),
                &files,
                Scope::Bot,
            )
            .await?;
        assert_eq!(result["id"], "123");
        for status in [403, 429] {
            let result = http
                .execute(
                    Method::Post,
                    "webhooks/1/token",
                    json!({"content":"hola"}),
                    &[],
                    Scope::Webhook,
                )
                .await;
            assert!(matches!(result,Err(Error::Http(s,c)) if s==status && (s!=403 || c==50013)));
        }
        for result in [(503, 0), (429, 20028)] {
            let reply = http
                .execute(
                    Method::Post,
                    "channels/2/messages",
                    json!({"content":"hola"}),
                    &[],
                    Scope::Bot,
                )
                .await;
            assert!(matches!(reply, Err(Error::Http(s,c)) if result == (s,c)));
        }
        let log = timeout(Duration::from_secs(2), server).await???;
        assert_eq!(log.len(), 12);
        assert!(log[1].0 - log[0].0 >= Duration::from_millis(45));
        assert!(log[2].0 - log[1].0 >= Duration::from_millis(35));
        assert!(log[3].0 - log[2].0 >= Duration::from_secs(5));
        let nonce = log[0]
            .1
            .split("\"nonce\":")
            .nth(1)
            .unwrap()
            .split(',')
            .next()
            .unwrap();
        for (_, r) in &log[..4] {
            assert!(r.contains(nonce) && r.contains("\"enforce_nonce\":true"));
            assert!(r.contains("name=\"files[0]\"; filename=\"foto.png\"") && r.contains("imagen"));
            assert!(r.to_lowercase().contains("authorization: bot local"));
        }
        assert!(!log[4].1.to_lowercase().contains("authorization:"));
        Ok(())
    }
}
