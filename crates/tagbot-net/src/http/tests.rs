//! services.py — transporte real de tests/conftest.py y test_adaptation.py.
use super::*;
use crate::{HTMLText, PRIVATE_ADDRESS, is_public_address};
use axum::{
    Json, Router,
    body::Body,
    extract::{Query, State},
    http::{StatusCode, Uri},
    response::{IntoResponse, Response},
};
use futures::{StreamExt, stream};
use parking_lot::Mutex;
use serde_json::json;
use std::{
    convert::Infallible,
    io::Write,
    net::{IpAddr, Ipv4Addr},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
};
use tokio::net::TcpListener;

const PAYLOAD: &[u8] = b"\x89PNG\r\n\x1a\nfixture-image";
const LOCAL: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

#[derive(Clone, Default)]
struct Server {
    hits: Arc<Mutex<Vec<(Method, String)>>>,
    base: String,
}

fn local_resolver() -> PublicResolver {
    let mut resolver = PublicResolver::default();
    resolver.allow = Some(LOCAL);
    resolver
}

async fn http_server() -> (Server, HTTPClient) {
    let listener = TcpListener::bind((LOCAL, 0)).await.unwrap();
    let server = Server {
        base: format!("http://{}", listener.local_addr().unwrap()),
        ..Server::default()
    };
    let app = Router::new().fallback(handle).with_state(server.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (
        server,
        HTTPClient::build(Duration::from_secs(3), local_resolver()).unwrap(),
    )
}

fn redirect(status: u16, location: &str) -> Response {
    (
        StatusCode::from_u16(status).unwrap(),
        [(header::LOCATION, location.to_owned())],
    )
        .into_response()
}

async fn handle(
    State(server): State<Server>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let path = uri.path();
    server.hits.lock().push((method.clone(), path.to_owned()));
    match path {
        "/image.png" => ([(header::CONTENT_TYPE, "image/png")], PAYLOAD).into_response(),
        "/redirect" => redirect(302, "/image.png"),
        "/private-redirect" => redirect(302, "http://169.254.169.254/latest/meta-data/"),
        "/chain" => redirect(301, "/step"),
        "/step" => redirect(307, "private-redirect"),
        "/bad-scheme" => redirect(302, "file:///etc/hosts"),
        "/bad-user" => redirect(302, "//user:pass@127.0.0.1/"),
        "/bad-empty-user" => redirect(302, "//@127.0.0.1/"),
        "/no-location" => StatusCode::FOUND.into_response(),
        "/other-host" => redirect(302, &format!("{}/json", server.base)),
        "/json" => {
            let request_headers = headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_str().unwrap()))
                .collect::<HashMap<_, _>>();
            Json(json!({
                "nested": {"text": "a|b"},
                "query": query,
                "posted": serde_json::from_slice::<Value>(&body).ok(),
                "method": method.as_str(),
                "headers": request_headers,
            }))
            .into_response()
        }
        "/html" => {
            axum::response::Html("<p>Hola &amp; mundo</p><script>secret()</script><div>Otro</div>")
                .into_response()
        }
        "/large" => vec![b'x'; 5000].into_response(),
        "/chunked" => {
            Body::from_stream(stream::iter([Ok::<_, Infallible>("abc"), Ok("def")])).into_response()
        }
        "/open" => {
            Body::from_stream(stream::iter([Ok::<_, Infallible>("abcd")]).chain(stream::pending()))
                .into_response()
        }
        "/slow" => std::future::pending().await,
        "/gzip" => {
            let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            enc.write_all(&[b'a'; 10000]).unwrap();
            ([(header::CONTENT_ENCODING, "gzip")], enc.finish().unwrap()).into_response()
        }
        "/latin" => Response::builder()
            .header(header::CONTENT_TYPE, "TeXt/PlAiN; charset=\"ISO-8859-1\"")
            .header(header::SET_COOKIE, "a=uno; HttpOnly")
            .header(header::SET_COOKIE, "b=\"dos;tres\"; Path=/")
            .body(Body::from(&b"ni\xf1o\x80"[..]))
            .unwrap(),
        "/raw" => Response::new(Body::from("x")),
        _ if path.starts_with("/hop/") => {
            let n: u16 = path[5..].parse().unwrap();
            if n == 1 {
                redirect(302, "/image.png")
            } else {
                redirect(302, &format!("/hop/{}", n - 1))
            }
        }
        _ if path.starts_with("/status/") => redirect(path[8..].parse().unwrap(), "/json?second=1"),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

impl Server {
    async fn fetch(
        &self,
        client: &HTTPClient,
        path: &str,
        options: FetchOptions,
    ) -> Result<Download> {
        client.fetch(&format!("{}{path}", self.base), options).await
    }
    async fn get(&self, client: &HTTPClient, path: &str) -> Result<Download> {
        self.fetch(client, path, FetchOptions::default()).await
    }
}

#[test]
fn test_public_http_does_not_expose_the_host_or_private_network() {
    for ip in [
        "127.0.0.1",
        "10.0.0.1",
        "100.81.172.1",
        "169.254.169.254",
        "::1",
        "::ffff:127.0.0.1",
        "fc00::1",
        "224.0.0.1",
    ] {
        assert!(!is_public_address(ip));
    }
}

#[tokio::test]
async fn test_private_url_rejected_without_making_a_request() {
    let client = HTTPClient::new().unwrap();
    for host in [
        "127.0.0.1",
        "127.1",
        "127.0.1",
        "0177.0.0.1",
        "0x7f.0.0.1",
        "0x7f000001",
        "2130706433",
        "0",
        "%31%32%37.0.0.1",
        "127.0.0.1.",
        "[::ffff:127.0.0.1]",
        "[::ffff:7f00:1]",
        "[::1]",
        "[fe80::1]",
        "LOCALHOST.",
        "localhost",
        "10.0.0.1",
        "100.64.1.1",
        "169.254.169.254",
        "[ff02::1]",
    ] {
        let error = client
            .fetch(&format!("http://{host}/secret"), FetchOptions::default())
            .await
            .unwrap_err();
        assert_eq!(error.message, PRIVATE_ADDRESS, "{host}");
    }
}

#[tokio::test]
async fn rejects_invalid_urls_and_userinfo_and_preserves_valid_inputs() {
    let client = HTTPClient::new().unwrap();
    for url in [
        "mailto:test@example.org",
        "ftp://8.8.8.8",
        "data:,xyz",
        "file:///x",
        "gopher://8.8.8.8",
        "http:8.8.8.8",
        "http:///8.8.8.8",
        "http://",
        "https://user@8.8.8.8",
        "http://a:b@8.8.8.8",
        "http://@8.8.8.8",
        "http://8.8.8.8:65536/",
        "http://[::1",
        "http://8.8.8.8:a",
    ] {
        assert_eq!(
            client.check_url(url).await.unwrap_err().message,
            INVALID_URL,
            "{url}"
        );
    }
    for url in [
        "HTTP://8.8.8.8:0/test",
        "https://8.8.4.4:65535/a?b=c",
        "http://[2606:4700:4700::1111]:1234/",
    ] {
        assert_eq!(client.check_url(&format!(" <{url}>\n")).await.unwrap(), url);
    }
}

#[tokio::test]
async fn rejects_mixed_dns_and_uses_validated_socket_addresses() {
    let mut resolver = PublicResolver::default();
    resolver.lookup = Some(Arc::new(|_| {
        vec![
            "8.8.8.8".parse().unwrap(),
            "::ffff:10.0.0.1".parse().unwrap(),
        ]
    }));
    let client = HTTPClient::build(Duration::from_secs(1), resolver).unwrap();
    assert_eq!(
        client
            .fetch("http://mixed.test/", FetchOptions::default())
            .await
            .unwrap_err()
            .message,
        PRIVATE_ADDRESS
    );

    let (server, _) = http_server().await;
    let calls = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&calls);
    let mut resolver = local_resolver();
    resolver.lookup = Some(Arc::new(move |host| {
        assert_eq!(host, "fixture.test");
        if count.fetch_add(1, SeqCst) == 0 {
            vec![LOCAL]
        } else {
            vec!["10.0.0.1".parse().unwrap()]
        }
    }));
    let client = HTTPClient::build(Duration::from_secs(2), resolver.clone()).unwrap();
    let url = server.base.replace("127.0.0.1", "fixture.test") + "/redirect";
    client.check_url(&url).await.unwrap();
    assert_eq!(
        client
            .fetch(&url, FetchOptions::default())
            .await
            .unwrap()
            .data,
        PAYLOAD
    );
    assert_eq!(calls.load(SeqCst), 1);
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(301)).await;
    assert_eq!(
        client.check_url(&url).await.unwrap_err().message,
        PRIVATE_ADDRESS
    );
    use reqwest::dns::Resolve;
    assert!(
        resolver
            .resolve("fixture.test".parse().unwrap())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn test_import_real_http_download_and_file_presentation() {
    let (s, c) = http_server().await;
    let f = s.get(&c, "/redirect").await.unwrap();
    assert_eq!(f.data, PAYLOAD);
    assert_eq!(f.content_type, "image/png");
    assert_eq!(f.url, s.base.clone() + "/image.png");
    assert_eq!(
        *s.hits.lock(),
        [
            (Method::GET, "/redirect".into()),
            (Method::GET, "/image.png".into())
        ]
    );
}

fn posted() -> FetchOptions {
    FetchOptions {
        method: Method::POST,
        query: vec![("q".into(), "a|b".into())],
        data_json: Some(json!({"x":"a|b"})),
        ..FetchOptions::default()
    }
}

#[tokio::test]
async fn test_request_matches_notsobot_data_contract_and_preserves_pipes() {
    let (s, c) = http_server().await;
    let f = s.fetch(&c, "/json", posted()).await.unwrap();
    let data: Value = serde_json::from_slice(&f.data).unwrap();
    assert_eq!(f.status, 200);
    assert_eq!(data["posted"], json!({"x":"a|b"}));
    assert_eq!(data["query"], json!({"q":"a|b"}));
    assert_eq!(data["headers"]["user-agent"], "Discord-TagBot/1.1");
    assert_eq!(data["headers"]["accept-encoding"], "gzip, deflate, br");
    assert_eq!(data["headers"]["accept"], "*/*");
    assert_eq!(data["headers"]["content-type"], "application/json");
    assert_eq!(
        s.fetch(
            &c,
            "/missing",
            FetchOptions {
                raise_for_status: false,
                ..Default::default()
            }
        )
        .await
        .unwrap()
        .status,
        404
    );
    let err = s.get(&c, "/missing").await.unwrap_err();
    assert_eq!(err.status, Some(404));
    assert_eq!(err.message, "La descarga devolvió HTTP 404 (127.0.0.1).");
}

#[tokio::test]
async fn test_text_from_html_and_nested_request() {
    let (s, c) = http_server().await;
    assert_eq!(
        HTMLText::text(&s.get(&c, "/html").await.unwrap().text()),
        "Hola & mundo\nOtro"
    );
    let data: Value = serde_json::from_slice(&s.get(&c, "/json").await.unwrap().data).unwrap();
    assert_eq!(data["nested"]["text"], "a|b");
}

#[tokio::test]
async fn test_oversize_download_with_and_without_content_length() {
    let (s, c) = http_server().await;
    for (path, limit, expected) in [
        ("/large", 4, "xxxx"),
        ("/chunked", 4, "abcd"),
        ("/open", 3, "abc"),
        ("/gzip", 100, "a".repeat(100).as_str()),
    ] {
        let error = s
            .fetch(
                &c,
                path,
                FetchOptions {
                    limit,
                    ..Default::default()
                },
            )
            .await
            .unwrap_err();
        assert_eq!(
            error,
            TagError::download_too_large(format!("{}{path}", s.base))
        );
        let file = s
            .fetch(
                &c,
                path,
                FetchOptions {
                    limit,
                    truncate: true,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(file.text(), expected);
    }
    let file = s
        .fetch(
            &c,
            "/chunked",
            FetchOptions {
                limit: 6,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(file.data, "abcdef");
    let file = s
        .fetch(
            &c,
            "/open",
            FetchOptions {
                limit: 4,
                truncate: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(file.data, "abcd");
}

#[tokio::test]
async fn test_oversize_attachment_is_linked_without_losing_tag_text() {
    let (s, c) = http_server().await;
    for path in ["/large", "/chunked"] {
        let err = s
            .fetch(
                &c,
                path,
                FetchOptions {
                    limit: 4,
                    ..Default::default()
                },
            )
            .await
            .unwrap_err();
        assert_eq!(err.url, Some(format!("{}{path}", s.base)));
    }
}

#[tokio::test]
async fn test_redirect_to_private_target_is_blocked() {
    let (s, c) = http_server().await;
    assert_eq!(
        s.get(&c, "/private-redirect").await.unwrap_err().message,
        PRIVATE_ADDRESS
    );
    assert_eq!(*s.hits.lock(), [(Method::GET, "/private-redirect".into())]);
    assert_eq!(
        s.get(&c, "/chain").await.unwrap_err().message,
        PRIVATE_ADDRESS
    );
    assert_eq!(s.hits.lock().len(), 4);
    for path in ["/bad-scheme", "/bad-user", "/bad-empty-user"] {
        assert_eq!(s.get(&c, path).await.unwrap_err().message, INVALID_URL);
    }
}

#[tokio::test]
async fn redirects_have_a_destination_and_a_limit() {
    let (s, c) = http_server().await;
    assert_eq!(
        s.get(&c, "/no-location").await.unwrap_err().message,
        "La redirección HTTP no tiene destino."
    );
    assert_eq!(s.get(&c, "/hop/5").await.unwrap().data, PAYLOAD);
    assert_eq!(
        s.get(&c, "/hop/6").await.unwrap_err().message,
        "La URL supera cinco redirecciones."
    );
    assert_eq!(s.hits.lock().len(), 13);
}

#[test]
fn redirect_credentials_are_scoped_to_scheme_host_and_port() {
    let original = Url::parse("https://fixture.test:8443/a").unwrap();
    for (other, expected) in [
        ("https://fixture.test:8443/b", true),
        ("http://fixture.test:8443/b", false),
        ("https://fixture.test/b", false),
        ("https://other.test:8443/b", false),
    ] {
        assert_eq!(
            same_origin(&original, &Url::parse(other).unwrap()),
            expected
        );
    }
}

#[tokio::test]
async fn redirects_handle_methods_query_and_sensitive_headers() {
    let (s, _) = http_server().await;
    let mut resolver = local_resolver();
    resolver.lookup = Some(Arc::new(|_| vec![LOCAL]));
    let c = HTTPClient::build(Duration::from_secs(3), resolver).unwrap();
    let mut opts = posted();
    opts.headers
        .insert(header::AUTHORIZATION, HeaderValue::from_static("secret"));
    opts.headers
        .insert(header::COOKIE, HeaderValue::from_static("id=1"));
    for status in [301, 302, 303, 307, 308] {
        let f = s
            .fetch(&c, &format!("/status/{status}"), opts.clone())
            .await
            .unwrap();
        let data: Value = serde_json::from_slice(&f.data).unwrap();
        assert_eq!(data["query"], json!({"second":"1"}));
        assert_eq!(data["headers"]["authorization"], "secret");
        assert_eq!(data["headers"]["cookie"], "id=1");
        assert_eq!(data["method"], if status < 307 { "GET" } else { "POST" });
        assert_eq!(
            data["posted"],
            if status < 307 {
                Value::Null
            } else {
                json!({"x":"a|b"})
            }
        );
    }
    let url = s.base.replace("127.0.0.1", "fixture.test") + "/other-host";
    let f = c.fetch(&url, opts).await.unwrap();
    let data: Value = serde_json::from_slice(&f.data).unwrap();
    assert!(data["headers"]["cookie"].is_null() && data["headers"]["authorization"].is_null());
}

#[tokio::test]
async fn reserved_headers_are_rejected_before_any_io() {
    let c = HTTPClient::new().unwrap();
    for name in [
        "Host",
        "cONTent-Length",
        "Transfer-Encoding",
        "Proxy-Authorization",
        "Connection",
    ] {
        let mut opts = FetchOptions::default();
        opts.headers.insert(
            header::HeaderName::from_bytes(name.as_bytes()).unwrap(),
            HeaderValue::from_static("x"),
        );
        assert_eq!(c.fetch("bad", opts).await.unwrap_err().message, RESERVED);
    }
}

#[tokio::test]
async fn decoding_cookies_content_type_timeout() {
    let (s, c) = http_server().await;
    let mut f = s.get(&c, "/latin").await.unwrap();
    assert_eq!(f.text(), "niño\u{80}");
    assert_eq!(f.content_type, "text/plain");
    assert_eq!(f.charset, "ISO-8859-1");
    assert_eq!(f.cookies["a"], "uno");
    assert_eq!(f.cookies["b"], "dos;tres");
    f.charset = "windows-1252".into();
    assert_eq!(f.text(), "niño€");
    f.charset = "unknown".into();
    assert_eq!(f.text(), "ni�o�");
    let raw = s.get(&c, "/raw").await.unwrap();
    assert_eq!(raw.content_type, "application/octet-stream");
    assert_eq!(raw.charset, "utf-8");
    let data: Value = serde_json::from_slice(&s.get(&c, "/json").await.unwrap().data).unwrap();
    assert!(data["headers"]["cookie"].is_null());
    let c = HTTPClient::build(Duration::from_millis(100), local_resolver()).unwrap();
    assert_eq!(s.get(&c, "/slow").await.unwrap_err().message, NETWORK_ERROR);
}

#[test]
fn json_body_matches_aiohttp() {
    let data = json!({"a":[1,true,"ñ🎯\n"],"n":1.25e-7});
    assert_eq!(
        py::dumps(&data).unwrap(),
        r#"{"a": [1, true, "\u00f1\ud83c\udfaf\n"], "n": 1.25e-07}"#
    );
}

#[test]
fn content_type_parameters_can_include_semicolons() {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(r#"TEXT/plain; x="foo;charset=bad"; charset=gbk"#),
    );
    assert_eq!(content_type(&headers), ("text/plain".into(), "gbk".into()));
}
