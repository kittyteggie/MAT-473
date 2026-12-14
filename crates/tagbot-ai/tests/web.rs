//! Casos del lector de test_web.py con descargas locales.
use serde_json::json;
use std::sync::Mutex;
use tagbot_ai::{claude::to_messages, web::*};
use tagbot_core::{Result, TagError, errors::Kind};
struct Fake {
    routes: Vec<(&'static str, &'static str, u16, &'static str, String)>,
    calls: Mutex<Vec<(String, String)>>,
}
impl Fetch for Fake {
    async fn fetch(&self, url: &str, o: FetchOptions) -> Result<Download> {
        let agent = o.headers[0].1;
        self.calls.lock().unwrap().push((url.into(), agent.into()));
        for (prefix, who, status, kind, body) in &self.routes {
            if url.starts_with(prefix) && agent.contains(who) {
                assert!(body.len() <= o.limit);
                assert_eq!(o.truncate, !o.raise_for_status);
                return Ok(Download {
                    url: url.into(),
                    data: body.as_bytes().to_owned(),
                    status: *status,
                    content_type: (*kind).into(),
                    ..Default::default()
                });
            }
        }
        Err(TagError::new(
            "No se pudo descargar la URL: revisa su disponibilidad y la conexión.",
        ))
    }
}
fn fake(routes: Vec<(&'static str, &'static str, u16, &'static str, String)>) -> WebReader<Fake> {
    WebReader::new(Fake {
        routes,
        calls: Mutex::new(Vec::new()),
    })
}
#[test]
fn test_media_links_finds_gifs_and_images_but_not_pages() {
    let t = "mira https://tenor.com/view/cat-dance-gif-123 y https://giphy.com/gifs/cat-abc123 o <https://i.imgur.com/x.png> https://example.com/noticia https://media.discordapp.net/attachments/1/2/a.gif?ex=1";
    assert_eq!(
        media_links(t),
        [
            "https://tenor.com/view/cat-dance-gif-123",
            "https://giphy.com/gifs/cat-abc123",
            "https://i.imgur.com/x.png",
            "https://media.discordapp.net/attachments/1/2/a.gif?ex=1"
        ]
    )
}
#[tokio::test]
async fn test_tenor_page_resolves_to_the_gif_file() {
    let reader=fake(vec![("https://tenor.com/view/","",200,"text/html",r#"<script>{"contentUrl":"https:\u002F\u002Fmedia1.tenor.com\u002Fm\u002Fab\u002Fcat.gif"}</script>"#.into()),("https://media1.tenor.com/","",200,"image/gif","GIF89a".into())]);
    assert_eq!(
        reader
            .gif_url("https://tenor.com/view/cat-gif-1")
            .await
            .unwrap()
            .unwrap(),
        "https://media1.tenor.com/m/ab/cat.gif"
    );
    assert_eq!(
        reader
            .gif_url("https://giphy.com/gifs/funny-cat-XyZ9")
            .await
            .unwrap()
            .unwrap(),
        "https://i.giphy.com/XyZ9.gif"
    );
    assert_eq!(
        reader
            .read("https://tenor.com/view/cat-gif-1")
            .await
            .unwrap()
            .image_data
            .unwrap(),
        b"GIF89a"
    )
}
#[tokio::test]
async fn test_x_posts_are_read_through_the_public_api() {
    let tweet = json!({"tweet":{"text":"hola mundo","created_at":"Tue Mar 21 20:50:14 +0000 2006","author":{"name":"Jack","screen_name":"jack"},"replies":1,"retweets":2000,"likes":3,"views":null,"media":{"photos":[{"url":"https://pbs.twimg.com/media/a.jpg"}]},"quote":{"text":"citado","author":{"name":"Ana","screen_name":"ana"}}}});
    let page = fake(vec![(
        "https://api.fxtwitter.com/status/20",
        "",
        200,
        "application/json",
        tweet.to_string(),
    )])
    .read("https://x.com/jack/status/20?s=46")
    .await
    .unwrap();
    let t = page.render(5000);
    for v in [
        "Autor: Jack (@jack)",
        "Texto: hola mundo",
        "Reposts: 2.000",
        "Cita este post:",
        "@ana",
    ] {
        assert!(t.contains(v))
    }
    assert_eq!(page.images, ["https://pbs.twimg.com/media/a.jpg"])
}
#[tokio::test]
async fn test_missing_x_post_says_so_instead_of_reading_the_login_wall() {
    let r = fake(vec![
        (
            "https://api.fxtwitter.com/",
            "",
            404,
            "application/json",
            "{}".into(),
        ),
        (
            "https://x.com/",
            "",
            200,
            "text/html",
            "<title>Inicia sesión</title>".into(),
        ),
    ]);
    assert!(
        r.read("https://twitter.com/jack/status/1")
            .await
            .unwrap_err()
            .is(Kind::Missing)
    );
    assert_eq!(r.http.calls.lock().unwrap().len(), 1)
}
#[tokio::test]
async fn test_blocked_sites_are_read_through_their_link_preview() {
    let r = fake(vec![
        (
            "https://www.example.org/",
            "Chrome",
            403,
            "text/html",
            "<title>Access denied</title>".into(),
        ),
        (
            "https://www.example.org/",
            "facebookexternalhit",
            200,
            "text/html",
            include_str!("html/preview.html").into(),
        ),
    ]);
    let p = r.read("https://www.example.org/titulo").await.unwrap();
    assert_eq!(p.title, "Película");
    assert!(p.render(1000).contains("Descripción: Nota 9,3"));
    assert_eq!(p.images, ["https://img.example/p.jpg?foo=1&b=2"]);
    let calls = r.http.calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert!(calls[0].1.starts_with("Mozilla") && calls[1].1.starts_with("facebookexternalhit"))
}
#[tokio::test]
async fn test_instagram_goes_straight_to_the_preview_identity() {
    let r = fake(vec![(
        "https://www.instagram.com/",
        FACEBOOK[0].1,
        200,
        "text/html",
        r#"<meta property="og:description" content="104M Followers">"#.into(),
    )]);
    let p = r.read("https://www.instagram.com/nasa/").await.unwrap();
    assert!(p.render(500).contains("104M Followers"));
    assert_eq!(r.http.calls.lock().unwrap().len(), 1)
}
#[tokio::test]
async fn test_youtube_videos_include_channel_views_and_description() {
    let player = json!({"videoDetails":{"title":"Vídeo","author":"Canal","lengthSeconds":"213","viewCount":"1000","shortDescription":"La descripción completa"},"microformat":{"playerMicroformatRenderer":{"publishDate":"2009-10-24T00:00:00"}}});
    let p = fake(vec![(
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        "",
        200,
        "text/html",
        format!("<script>var ytInitialPlayerResponse = {player};</script>"),
    )])
    .read("https://youtu.be/dQw4w9WgXcQ")
    .await
    .unwrap();
    let t = p.render(2000);
    assert_eq!(p.title, "Vídeo");
    for v in [
        "Canal: Canal",
        "Duración: 3:33",
        "Vistas: 1.000",
        "La descripción completa",
    ] {
        assert!(t.contains(v))
    }
    assert_eq!(
        p.images,
        ["https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg"]
    )
}
#[tokio::test]
async fn test_articles_prefer_their_paragraphs_over_menus() {
    let p = fake(vec![(
        "https://example.org/",
        "",
        200,
        "text/html",
        include_str!("html/article.html").into(),
    )])
    .read("https://example.org/gato")
    .await
    .unwrap();
    assert!(!p.text.contains("Menú"));
    assert!(p.render(5000).contains("## Gato"))
}
#[test]
fn test_tool_results_can_carry_images_for_claude() {
    let body = to_messages(
        &json!({"model":"claude-opus-5-5","messages":[{"role":"user","content":"¿qué hay en el post?"},{"role":"assistant","content":"","tool_calls":[{"id":"t1","type":"function","function":{"name":"fetch_url","arguments":"{}"}}]},{"role":"tool","tool_call_id":"t1","content":"texto","images":["data:image/jpeg;base64,QUJD"]}]}),
    );
    let r = &body["messages"][2]["content"][0];
    assert_eq!(r["type"], "tool_result");
    assert_eq!(
        r["content"],
        json!([{"type":"text","text":"texto"},{"type":"image","source":{"type":"base64","media_type":"image/jpeg","data":"QUJD"}}])
    )
}
#[tokio::test]
async fn bluesky_thread_and_profile() {
    let r=fake(vec![("https://public.api.bsky.app/xrpc/app.bsky.feed.getPostThread?uri=at%3A%2F%2Fana","",200,"application/json",json!({"thread":{"post":{"author":{"handle":"ana"},"record":{"text":"Hola"},"embed":{"media":{"images":[{"fullsize":"https://img"}]}}},"parent":{"post":{"author":{"handle":"papá"}}},"replies":[{"post":{"author":{"handle":"a"},"likeCount":2}},{"post":{"author":{"handle":"b"},"likeCount":5}}]}}).to_string()),
 ("https://public.api.bsky.app/xrpc/app.bsky.actor.getProfile","",200,"application/json",json!({"displayName":"Ana","handle":"ana"}).to_string()),
 ("https://public.api.bsky.app/xrpc/app.bsky.feed.getAuthorFeed","",200,"application/json",json!({"feed":[{"post":{"record":{"text":"hola"}}}]}).to_string())]);
    let p = r
        .read("https://bsky.app/profile/ana/post/123")
        .await
        .unwrap();
    assert!(p.text.starts_with("En respuesta a:"));
    assert!(p.text.find("Respuesta de @b").unwrap() < p.text.find("Respuesta de @a").unwrap());
    assert_eq!(p.images, ["https://img"]);
    let p = r.read("https://bsky.app/profile/ana").await.unwrap();
    assert!(p.text.contains("hola"));
    assert!(p.title.contains("Ana"))
}
#[tokio::test]
async fn oembed_and_generic() {
    let r = fake(vec![
        (
            "https://www.tiktok.com/oembed?url=https%3A%2F%2Fwww.tiktok.com%2Fa",
            "",
            200,
            "application/json",
            json!({"title":"Tik","thumbnail_url":"https://img.es","author_name":"Ana"}).to_string(),
        ),
        (
            "https://www.tiktok.com/a",
            "facebook",
            200,
            "text/html",
            include_str!("html/preview.html").into(),
        ),
        ("https://e.es/x", "", 200, "image/png", "imagen".into()),
        ("https://e.es/pdf", "", 200, "application/pdf", "pdf".into()),
        (
            "https://e.es/y",
            "",
            403,
            "text/html",
            include_str!("html/challenge.html").into(),
        ),
    ]);
    let p = r.read("https://www.tiktok.com/a").await.unwrap();
    assert!(p.text.contains("Descripción: Nota 9,3"));
    assert_eq!(p.images, ["https://img.es"]);
    assert_eq!(
        r.read("https://e.es/x").await.unwrap().image_data.unwrap(),
        b"imagen"
    );
    assert!(
        r.read("https://e.es/pdf")
            .await
            .unwrap()
            .text
            .contains("application/pdf")
    );
    assert!(
        r.read("https://e.es/y")
            .await
            .unwrap()
            .text
            .starts_with("La web bloqueó")
    )
}
