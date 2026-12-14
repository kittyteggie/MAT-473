//! tests/test_site.py: peticiones contra el mismo router, Store y despachador que en producción.
use super::*;
use axum::{
    body::{Body, to_bytes},
    http::{HeaderMap, Request},
};
use futures::future::BoxFuture;
use std::io::Read;
use tagbot_app::Config;
use tagbot_discord::{Error, TagError, testkit::*};
use tagbot_net::{Download, FetchOptions};
use tower::ServiceExt;
const G: u64 = 200;
const A: u64 = 42;
const B: u64 = 333333333333333333;
const C: u64 = 555555555555555555;
const ORIGIN: &str = "https://mika.onl";
const OLD: &str = "https://cdn.discordapp.com/attachments/1/2/a.png?ex=1&is=1&hm=2";
const FRESH: &str = "https://cdn.discordapp.com/attachments/1/2/a.png?ex=ffffffff&is=1&hm=2";
const REFRESH: &str = "attachments/refresh-urls";
#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<String>>,
    release: Notify,
}
impl TagHttp for Fake {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        opts: FetchOptions,
    ) -> BoxFuture<'a, tagbot_core::Result<Download>> {
        Box::pin(async move {
            self.calls.lock().push(url.to_string());
            if url.contains("slow") {
                self.release.notified().await
            }
            if url.contains("down") || url.contains("tenor.com") {
                return Err(TagError::new("No se pudo descargar."));
            }
            let status = if url.contains("youtube.com") {
                503
            } else if url.contains("forbidden") {
                403
            } else if url.contains("gone")
                || url.ends_with("/x.png")
                || url.contains("discordapp.com")
            {
                404
            } else {
                200
            };
            if opts.limit == 1024 {
                assert_eq!(opts.headers["range"], "bytes=0-1023")
            }
            let data = if url.contains("fxtwitter") {
                match url.rsplit('/').next().unwrap(){
                "123"=>json!({"tweet":{"media":{"all":[{"type":"video","url":"https://video.twimg.com/a.mp4"}]}}}),
                "456"=>json!({"tweet":{"text":"solo texto","author":{"screen_name":"ana"}}}),
                _=>json!({"code":404})
            }.to_string()
            } else if url.contains("tiktok") {
                "<title>Just a moment...</title>".into()
            } else if url.contains("card") {
                "<meta property='og:video' content='https://media.tenor.com/a.mp4'>".into()
            } else {
                "hola".into()
            };
            Ok(Download::new(
                data,
                url,
                status,
                if url.contains("slow") {
                    "text/plain"
                } else {
                    "text/html"
                },
            ))
        })
    }
}
struct T {
    site: Shared,
    rest: Recorder,
    http: Arc<Fake>,
    session: String,
    _tmp: tempfile::TempDir,
}
struct Reply {
    status: u16,
    h: HeaderMap,
    bytes: Vec<u8>,
}
impl Reply {
    fn value(&self) -> Value {
        serde_json::from_slice(&self.bytes).unwrap()
    }
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
}
fn guild_data() -> Value {
    let mut g = guild(G);
    g["name"] = json!("Kert House");
    g["member_count"] = json!(3);
    g["owner_id"] = json!(B.to_string());
    for (u, n, nick) in [(A, "ana", "Ana"), (B, "bea", "Bea"), (C, "cleo", "Cleo")] {
        let mut m = member(user(u, n));
        m["nick"] = json!(nick);
        g["members"].as_array_mut().unwrap().push(m);
    }
    g
}
impl T {
    async fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let mut cfg = Config::default();
        cfg.web.enabled = true;
        cfg.web.guild_id = Some(G);
        cfg.web.port = 0;
        cfg.database_path = tmp
            .path()
            .join("tags.sqlite3")
            .to_string_lossy()
            .into_owned();
        let app = App::open(cfg).unwrap();
        let mut b = app.builder();
        install(&mut b, &app).unwrap();
        let http = Arc::new(Fake::default());
        b.state::<Arc<dyn TagHttp>>(http.clone());
        let (bot, rest) = b.test().unwrap();
        bot.dispatch("READY", json!({"user":user(999,"mika")}))
            .await;
        bot.dispatch("GUILD_CREATE", guild_data()).await;
        rest.take();
        let site = Site::new(bot).unwrap();
        let session = site.db.create_session(G, A).unwrap();
        Self {
            site,
            rest,
            http,
            session,
            _tmp: tmp,
        }
    }
    fn create(&self, n: &str, c: &str, u: u64) -> String {
        self.store().create(G, n, c, u, None, false).unwrap().id
    }
    fn tag(&self, n: &str, c: &str) -> String {
        self.create(n, c, A)
    }
    fn alias(&self, n: &str, id: &str) -> String {
        self.store()
            .create(G, n, "", A, Some(id), false)
            .unwrap()
            .id
    }
    fn store(&self) -> &tagbot_core::Store {
        &self.site.app.store
    }
    fn db(&self) -> &WebStore {
        &self.site.db
    }
    fn sql(&self, query: &str) {
        self.store().db().lock().execute_batch(query).unwrap()
    }
    fn index(&self, id: &str) -> store::IndexEntry {
        self.db().index_get(id).unwrap().unwrap()
    }
    fn viewer(&self) -> Viewer {
        Viewer {
            uid: A,
            manager: false,
            member: self.site.guild().unwrap().member(A).unwrap(),
        }
    }
    async fn classify(&self) {
        self.site.classify_missing().await.unwrap();
    }
    async fn verify(&self, id: &str) -> String {
        self.site
            .verify(&self.site.row(A, id, true).unwrap().tag, &self.viewer())
            .await
            .unwrap()
    }
    async fn raw(
        &self,
        method: &str,
        path: &str,
        data: impl Into<Body>,
        mime: &str,
        origin: &str,
        session: &str,
    ) -> Reply {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "mika.onl")
            .header("cookie", format!("mika_session={session}"))
            .header("content-type", mime);
        if !origin.is_empty() {
            req = req.header("origin", origin)
        }
        if mime == "gzip" {
            req = req.header("accept-encoding", "gzip")
        }
        let r = self
            .site
            .router()
            .oneshot(req.body(data.into()).unwrap())
            .await
            .unwrap();
        let (head, b) = r.into_parts();
        Reply {
            status: head.status.as_u16(),
            h: head.headers,
            bytes: to_bytes(b, 30 * 1024 * 1024).await.unwrap().to_vec(),
        }
    }
    async fn request(&self, method: &str, path: &str, d: Value) -> Reply {
        self.site.throttle.lock().clear();
        self.raw(
            method,
            path,
            d.to_string(),
            "application/json",
            ORIGIN,
            &self.session,
        )
        .await
    }
    async fn status(&self, method: &str, path: &str, d: Value) -> u16 {
        self.request(method, path, d).await.status
    }
    async fn api(&self, method: &str, path: &str, d: Value) -> Value {
        let r = self.request(method, path, d).await;
        assert_eq!(r.status, 200, "{method} {path} {}", r.text());
        r.value()
    }
    async fn post(&self, p: &str, d: Value) -> Value {
        self.api("POST", p, d).await
    }
    async fn get(&self, p: &str) -> Value {
        self.api("GET", p, Value::Null).await
    }
    async fn render(&self, id: &str) -> Value {
        self.get(&format!("/api/tags/{id}/render")).await
    }
    async fn names(&self, query: &str) -> Vec<String> {
        list(&self.get(&format!("/api/feed?{query}")).await["items"])
            .iter()
            .map(|i| string(&i["name"]).into())
            .collect()
    }
    async fn command(&self, cmd: &str) -> Vec<Call> {
        self.site.bot.dispatch("MESSAGE_CREATE", message(cmd)).await;
        self.rest.take()
    }
    async fn notices(&self) -> Vec<Value> {
        for _ in 0..8 {
            tokio::task::yield_now().await
        }
        self.rest
            .take()
            .into_iter()
            .filter(|c| c.path.ends_with("/messages"))
            .map(|c| c.data()["embeds"][0].clone())
            .collect()
    }
}
macro_rules! case{
 ($name:ident,$t:ident,$body:block)=>{
    #[tokio::test] async fn $name(){let $t=T::new().await;$body
    $t.site.close().await;$t.site.bot.shutdown().await;}
 }
}
#[test]
fn python_golden() {
    let data: Value = serde_json::from_str(include_str!("../tests/golden/site.json")).unwrap();
    assert_eq!(VERSION, data["version"]);
    for c in list(&data["texts"]) {
        let tr = render::traits(string(&c[0]));
        assert_eq!(
            json!([c[0],{"args":tr.args,"random":tr.random},tr.dynamic,!tr.discord]),
            *c
        )
    }
    for c in list(&data["urls"]) {
        let url = string(&c[0]);
        let mut item = render::classify(url);
        assert_eq!(json!(item), c[1], "{url}");
        let thumb =
            render::proxy(url, "format=webp&width=360&height=480").unwrap_or_else(|| url.into());
        assert_eq!(thumb, c[2]);
        assert_eq!(json!(render::reel_image(url)), c[3]);
        let mut items = vec![];
        if let Some(m) = &mut item {
            m["src"] = m["url"].clone();
            items.push(m.clone())
        }
        assert_eq!(json!(render::cover(&json!({"media":items}))), c[4], "{url}");
    }
    let rows: Vec<_> = (0..54)
        .map(|i| store::DeckTag {
            id: i.to_string(),
            owner_id: OwnerId::Discord((i / 3 % 7) as u64),
            score: i % 9 - 3,
            uses: i * i,
            kind: if i % 2 == 0 {
                "image".into()
            } else {
                "text".into()
            },
            content: String::new(),
        })
        .collect();
    let seen = [1, 3, 8, 10, 13, 14, 39]
        .map(|n| n.to_string())
        .into_iter()
        .collect();
    for c in list(&data["decks"]) {
        assert_eq!(
            json!(
                feed::shuffle(&rows, string(&c[1]), c[0].as_i64().unwrap(), &seen)
                    .iter()
                    .map(|&i| &rows[i].id)
                    .collect::<Vec<_>>()
            ),
            c[2]
        )
    }
}
// Tabla de web/server.py, sin los tres puntos públicos me/login/logout.
case!(
    all_private_routes_require_a_viewer_and_send_the_python_headers,
    t,
    {
        for (method, path) in [
            ("POST", "/api/login-link"),
            ("GET", "/api/online"),
            ("GET", "/api/activity"),
            ("POST", "/api/activity/seen"),
            ("GET", "/api/feed"),
            ("POST", "/api/tags"),
            ("POST", "/api/preview"),
            ("POST", "/api/upload"),
            ("GET", "/api/tags/1"),
            ("PUT", "/api/tags/1"),
            ("DELETE", "/api/tags/1"),
            ("GET", "/api/tags/1/source"),
            ("GET", "/api/tags/1/render"),
            ("POST", "/api/tags/1/vote"),
            ("POST", "/api/tags/1/react"),
            ("POST", "/api/tags/1/view"),
            ("POST", "/api/tags/1/broken"),
            ("GET", "/api/tags/1/comments"),
            ("POST", "/api/tags/1/comments"),
            ("DELETE", "/api/comments/1"),
            ("GET", "/api/name/1"),
            ("GET", "/api/people"),
            ("GET", "/api/users/1"),
            ("POST", "/api/users/1/follow"),
            ("GET", "/api/collections"),
            ("POST", "/api/collections"),
            ("GET", "/api/collections/1"),
            ("DELETE", "/api/collections/1"),
            ("POST", "/api/collections/1/items"),
            ("GET", "/api/search"),
            ("GET", "/api/explore"),
            ("GET", "/api/guess"),
            ("GET", "/api/guess/top"),
            ("POST", "/api/guess/1"),
            ("GET", "/api/prefs"),
            ("POST", "/api/prefs"),
        ] {
            let reply = t
                .raw(method, path, "{}", "application/json", ORIGIN, "")
                .await;
            assert_eq!(reply.status, 401, "{method} {path}");
            for (name, value) in [
                ("cache-control", "no-store"),
                (
                    "content-security-policy",
                    "default-src 'self'; img-src * data: blob:; media-src * blob:; frame-src https://www.youtube-nocookie.com; style-src 'self'; script-src 'self'; connect-src 'self'; manifest-src 'self'; worker-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'",
                ),
                ("x-content-type-options", "nosniff"),
                ("referrer-policy", "no-referrer"),
                (
                    "permissions-policy",
                    "camera=(), microphone=(), geolocation=()",
                ),
                ("strict-transport-security", "max-age=15552000"),
            ] {
                assert_eq!(reply.h[name], value, "{method} {path}");
            }
            if method != "GET" {
                let denied = t
                    .raw(method, path, "{}", "application/json", "", &t.session)
                    .await;
                assert_eq!(denied.status, 403, "{method} {path}");
            }
        }
    }
);
case!(test_needs_login, t, {
    let reply = t.raw("GET", "/api/feed", "", "", "", "").await;
    assert_eq!(reply.status, 401);
    let me = t.raw("GET", "/api/me", "", "", "", "").await.value();
    assert_eq!(me["user"], Value::Null);
    assert_eq!(me["guild"]["name"], "Kert House");
});
case!(concurrent_redemption_issues_only_one_session, t, {
    let token = t.db().create_login(G, A).unwrap();
    let data = json!({"token":token}).to_string();
    let redeem = || {
        t.raw(
            "POST",
            "/api/login",
            data.clone(),
            "application/json",
            ORIGIN,
            "",
        )
    };
    let (a, b) = tokio::join!(redeem(), redeem());
    let mut results = [a, b];
    results.sort_by_key(|r| r.status);
    assert_eq!([results[0].status, results[1].status], [200, 400]);
    assert!(results[0].h.contains_key("set-cookie"));
    assert!(!results[1].h.contains_key("set-cookie"));
    assert_eq!(t.db().end_sessions(G, A).unwrap(), 2); // Incluye la sesión inicial.
});
case!(test_login_link_is_single_use, t, {
    let token = t.db().create_login(G, A).unwrap();
    let d = json!({"token":token});
    let r = t.request("POST", "/api/login", d.clone()).await;
    assert_eq!(r.status, 200);
    let cookie = r.h["set-cookie"].to_str().unwrap();
    for attr in [
        "Secure",
        "HttpOnly",
        "Max-Age=2592000",
        "SameSite=Lax",
        "Path=/",
    ] {
        assert!(cookie.contains(attr))
    }
    assert_eq!(t.status("POST", "/api/login", d).await, 400);
});
case!(test_login_rejects_people_outside_the_server, t, {
    for (g, u, status) in [(G, 66, 403), (100, A, 400)] {
        let token = t.db().create_login(g, u).unwrap();
        assert_eq!(
            t.status("POST", "/api/login", json!({"token":token})).await,
            status
        )
    }
});
case!(test_posts_need_same_origin, t, {
    for origin in ["", "https://evil.example"] {
        assert_eq!(
            t.raw(
                "POST",
                "/api/tags",
                "{}",
                "application/json",
                origin,
                &t.session
            )
            .await
            .status,
            403
        )
    }
    assert_eq!(
        t.raw("POST", "/api/tags", "{}", "text/plain", ORIGIN, &t.session)
            .await
            .status,
        415
    );
});
case!(user_feed_matches_imported_owner_as_text, t, {
    t.tag("actual", "x");
    t.tag("antiguo", "x");
    t.tag("ceros", "x");
    t.sql(
        "UPDATE tags SET owner_id='legacy-a' WHERE name='antiguo';
           UPDATE tags SET owner_id='0042' WHERE name='ceros';",
    );
    assert_eq!(t.names("mode=user&user=42").await, ["actual"]);
    assert_eq!(t.names("mode=user&user=0042").await, ["ceros"]);
    let data = t.get("/api/feed?mode=user&user=legacy-a").await;
    assert_eq!(list(&data["items"]).len(), 1);
    assert_eq!(data["items"][0]["owner"]["id"], "legacy-a");
    assert_eq!(data["items"][0]["name"], "antiguo");
});
case!(test_feed_skips_nsfw_and_aliases, t, {
    t.tag("uno", "uno");
    let two = t.create("dos", "dos", B);
    t.alias("alias", &two);
    t.store().create(G, "picante", "x", A, None, true).unwrap();
    let feed = t.get("/api/feed?mode=random&seed=5").await;
    let items = list(&feed["items"]);
    assert_eq!(items.len(), 2);
    assert!(feed["next"].is_null());
    assert_eq!(
        items.iter().find(|i| i["name"] == "dos").unwrap()["owner"]["name"],
        "Bea"
    );
});
case!(test_render_text_media_and_user, t, {
    let tag = t.tag("gato", "hola {user}\nhttps://example.com/gato.png");
    let data = t.render(&tag).await;
    assert_eq!(data["text"], "hola ana");
    assert_eq!(
        data["media"],
        json!([{"type":"image","url":"https://example.com/gato.png","src":"https://example.com/gato.png"}])
    );
});
case!(test_render_attach_becomes_media_without_download, t, {
    let id = t.tag("clip", "{attach:https://example.com/v.mp4}");
    assert_eq!(t.render(&id).await["media"][0]["type"], "video");
    assert!(t.http.calls.lock().is_empty());
});
case!(test_discord_only_tags_are_left_out, t, {
    t.tag("normal", "hola");
    let ai = t.tag("ia", "{imagine:gato}");
    t.tag("lattach", "{lattach}");
    assert_eq!(t.names("mode=new").await, ["normal"]);
    t.classify().await;
    for q in ["mode=random", "mode=search&q=a", "mode=new"] {
        assert_eq!(t.names(q).await, ["normal"])
    }
    for p in [format!("/api/tags/{ai}/render"), "/api/name/ia".into()] {
        assert_eq!(t.status("GET", &p, json!({})).await, 404)
    }
    assert_eq!(t.get("/api/users/42").await["tags"], 1);
});
case!(test_tags_that_fail_at_runtime_are_dropped, t, {
    let id = t.tag("vacio", "{exitsilent:}");
    assert_eq!(t.render(&id).await, json!({"skip":true}));
    assert!(t.names("render=1").await.is_empty());
    for status in ["ok", "ok", "empty"] {
        assert_eq!(t.verify(&id).await, status)
    }
    assert!(t.names("mode=new").await.is_empty());
});
case!(test_render_does_not_write_variables, t, {
    let id = t.tag("contador", "{setglobal:n|5}{getglobal:n}");
    t.render(&id).await;
    assert!(
        t.store()
            .variable(&id, "global", 0, "get", "n", None)
            .unwrap()
            .is_none()
    );
});
case!(tag_actions_check_visibility_after_reading_the_body, t, {
    for action in ["vote", "react", "comments"] {
        let id = t.tag(action, "x");
        let store = t.store().clone();
        let stream = futures::stream::once(async move {
            store.set_nsfw(G, action, true, A, false).unwrap();
            Ok::<_, std::io::Error>(json!({"value":1, "emoji":"😂", "content":"x"}).to_string())
        });
        let r = t
            .raw(
                "POST",
                &format!("/api/tags/{id}/{action}"),
                Body::from_stream(stream),
                "application/json",
                ORIGIN,
                &t.session,
            )
            .await;
        assert_eq!(r.status, 404, "{action}");
        assert_eq!(t.store().vote_summary(&id, A).unwrap(), (0, 0, 0));
        assert!(t.db().reactions(&id, A).unwrap().0.is_empty());
        assert!(t.db().comments(&id, 1).unwrap().is_empty());
    }
});
case!(test_votes_are_shared_with_the_bot, t, {
    let id = t.create("voto", "x", B);
    let r = t
        .post(&format!("/api/tags/{id}/vote"), json!({"value":1}))
        .await;
    assert_eq!(r["score"], 1);
    assert_eq!(r["vote"], 1);
    assert_eq!(t.store().vote_summary(&id, A).unwrap(), (1, 0, 1));
});
case!(test_comments_and_permissions, t, {
    let id = t.create("charla", "x", B);
    let p = format!("/api/tags/{id}/comments");
    let r = t.post(&p, json!({"content":" buenísimo "})).await;
    assert_eq!(r["content"], "buenísimo");
    assert_eq!(r["mine"], true);
    let other = t.db().add_comment(G, &id, B, "gracias").unwrap();
    assert_eq!(
        t.status("DELETE", &format!("/api/comments/{}", other.id), json!({}))
            .await,
        403
    );
    t.api("DELETE", &format!("/api/comments/{}", r["id"]), json!({}))
        .await;
    let items = t.get(&p).await;
    assert_eq!(list(&items["items"]).len(), 1);
    assert_eq!(items["items"][0]["content"], "gracias");
});
case!(test_name_lookup_follows_aliases_and_profile, t, {
    let id = t.tag("Original", "x");
    t.alias("atajo", &id);
    assert_eq!(t.get("/api/name/ATAJO").await["id"], id);
    let p = t.get("/api/users/42").await;
    assert_eq!(p["tags"], 1);
    assert_eq!(p["name"], "Ana");
    assert_eq!(t.names("mode=search&q=orig").await, ["Original"]);
});
case!(
    expired_member_is_rechecked_even_if_the_gateway_still_has_it,
    t,
    {
        // La ficha recibida en GUILD_CREATE ya venció antes de la primera visita.
        t.site.people.members.lock().get_mut(&A).unwrap().0 = Instant::now();
        let path = format!("guilds/{G}/members/{A}");
        t.rest.reply(&path, Err(Error::Http(503, 0)));
        assert_eq!(t.status("GET", "/api/online", json!({})).await, 503);
        assert_eq!(t.db().session(&t.session).unwrap(), Some((G, A)));
        t.rest.reply(&path, Err(Error::Http(404, 0)));
        assert_eq!(t.status("GET", "/api/online", json!({})).await, 403);
        assert!(t.db().session(&t.session).unwrap().is_none());
    }
);
case!(test_leaving_the_server_ends_sessions, t, {
    assert_eq!(t.get("/api/me").await["user"]["name"], "Ana");
    t.site
        .bot
        .dispatch(
            "GUILD_MEMBER_REMOVE",
            json!({"guild_id":"200","user":user(A,"ana")}),
        )
        .await;
    assert_eq!(t.status("GET", "/api/feed", json!({})).await, 403);
    assert_eq!(t.db().end_sessions(G, A).unwrap(), 0);
});
case!(test_index_and_static_files, t, {
    let r = t.request("GET", "/t/whatever", json!({})).await;
    assert!(r.text().contains("app.js"));
    assert!(
        r.h["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("style-src 'self'")
    );
    assert_eq!(t.status("GET", "/static/app.js", json!({})).await, 200);
    assert_eq!(
        t.status("GET", "/static/..%2Fserver.py", json!({})).await,
        404
    );
});
case!(test_a_tag_that_always_errors_is_hidden_at_once, t, {
    let id = t.tag("roto", "{attach:esto no es una url}");
    assert_eq!(t.render(&id).await, json!({"skip":true}));
    assert_eq!(t.index(&id).status, "error");
});
case!(test_report_broken_checks_media_on_the_server, t, {
    for (n, broken) in [("x", true), ("y", false)] {
        let id = t.tag(n, &format!("https://example.com/{n}.png"));
        assert_eq!(
            t.post(&format!("/api/tags/{id}/broken"), json!({})).await["broken"],
            broken
        )
    }
    assert_eq!(t.names("mode=new").await, ["y"]);
});
case!(test_follow_and_following_feed, t, {
    t.create("de-bea", "hola", B);
    t.tag("de-ana", "hola");
    let r = t
        .post(&format!("/api/users/{B}/follow"), json!({"on":true}))
        .await;
    assert_eq!(r, json!({"followers":1,"following":0,"followed":true}));
    assert_eq!(t.names("mode=following").await, ["de-bea"]);
    assert_eq!(t.notices().await[0]["title"], "👤 Nuevo seguidor");
    assert_eq!(
        t.status("POST", "/api/users/42/follow", json!({})).await,
        400
    );
});
case!(test_reactions_toggle, t, {
    let p = format!("/api/tags/{}/react", t.tag("risa", "jaja"));
    assert_eq!(
        t.post(&p, json!({"emoji":"😂"})).await,
        json!({"reactions":{"😂":1},"reacted":["😂"]})
    );
    assert_eq!(
        t.post(&p, json!({"emoji":"😂"})).await,
        json!({"reactions":{},"reacted":[]})
    );
    assert_eq!(t.status("POST", &p, json!({"emoji":"🍕"})).await, 400);
});
case!(test_collections, t, {
    let id = t.tag("guardame", "x");
    let c = t
        .post("/api/collections", json!({"name":" Favs ","tag":id}))
        .await;
    assert_eq!(c["name"], "Favs");
    assert_eq!(c["size"], 1);
    assert_eq!(
        t.get(&format!("/api/collections?tag={id}")).await["items"][0]["has"],
        true
    );
    assert_eq!(
        t.names(&format!("mode=collection&collection={}", c["id"]))
            .await,
        ["guardame"]
    );
    assert_eq!(
        t.post(
            &format!("/api/collections/{}/items", c["id"]),
            json!({"tag":id})
        )
        .await,
        json!({"has":false})
    );
});
case!(test_views_and_trending, t, {
    let id = t.create("visto", "x", B);
    for _ in 0..2 {
        assert_eq!(
            t.post(&format!("/api/tags/{id}/view"), json!({})).await["views"],
            1
        )
    }
    assert_eq!(t.get("/api/explore").await["items"][0]["name"], "visto");
    let totals = t.get("/api/explore?tab=totals").await;
    assert_eq!(totals["views"], 1);
    assert_eq!(totals["tags"], 1);
    assert_eq!(
        t.get("/api/explore?tab=creators").await["items"][0]["person"]["name"],
        "Bea"
    );
});
case!(test_create_edit_delete_from_the_web, t, {
    let r = t
        .post("/api/tags", json!({"name":"nuevo","content":"hola {user}"}))
        .await;
    assert_eq!(r["web"], true);
    assert_eq!(t.store().get(G, "nuevo").unwrap().owner_id, A.to_string());
    let p = format!("/api/tags/{}", r["id"].as_str().unwrap());
    t.api("PUT", &p, json!({"name":"renombrado","content":"adiós"}))
        .await;
    assert_eq!(t.store().get(G, "renombrado").unwrap().content, "adiós");
    let other = format!("/api/tags/{}", t.create("ajeno", "x", B));
    assert_eq!(t.status("PUT", &other, json!({"content":"y"})).await, 403);
    assert_eq!(t.status("DELETE", &other, json!({})).await, 403);
    t.api("DELETE", &p, json!({})).await;
    let source = t.get(&format!("{other}/source")).await;
    assert_eq!(source["editable"], false);
    assert_eq!(source["content"], "x");
});
case!(test_preview, t, {
    assert_eq!(
        t.post("/api/preview", json!({"content":"hola {user}"}))
            .await["text"],
        "hola ana"
    );
    assert_eq!(
        t.post("/api/preview", json!({"content":"{imagine:gato}"}))
            .await["discord_only"],
        true
    );
});
case!(test_upload_and_serve, t, {
    let png = b"\x89PNG\r\n\x1a\n".to_vec();
    let r = t
        .raw(
            "POST",
            "/api/upload",
            png.clone(),
            "image/png",
            ORIGIN,
            &t.session,
        )
        .await;
    assert_eq!(r.status, 200);
    let data = r.value();
    assert_eq!(data["type"], "image");
    let path = string(&data["url"]).strip_prefix(ORIGIN).unwrap();
    let media = t.raw("GET", path, "", "", "", "").await;
    assert_eq!(media.bytes, png);
    assert_eq!(media.h["content-type"], "image/png");
    assert_eq!(
        media.h["content-security-policy"],
        "default-src 'none'; sandbox"
    );
    assert_eq!(
        t.raw(
            "POST",
            "/api/upload",
            "<html>",
            "image/png",
            ORIGIN,
            &t.session
        )
        .await
        .status,
        415
    );
    for path in ["/m/..%2Ftags.sqlite3", "/m/abc.html"] {
        assert_eq!(t.status("GET", path, json!({})).await, 404)
    }
});
case!(only_a_valid_answer_from_the_player_consumes_a_round, t, {
    for owner in [A, B, C, 67] {
        for n in 0..3 {
            t.create(&format!("{owner}-{n}"), "tag", owner);
        }
    }
    let data = t.get("/api/guess").await;
    let path = format!("/api/guess/{}", string(&data["round"]));
    let other = t.db().create_session(G, B).unwrap();
    for (session, input, status) in [(&other, "{}", 404), (&t.session, "[", 400)] {
        assert_eq!(
            t.raw("POST", &path, input, "application/json", ORIGIN, session)
                .await
                .status,
            status
        );
    }
    assert_eq!(t.status("POST", &path, json!({})).await, 200);
    assert_eq!(t.status("POST", &path, json!({})).await, 404);
});
case!(test_guess_round, t, {
    for owner in [A, B, C, 67, 69] {
        for n in 0..3 {
            t.create(&format!("{owner}-{n}"), "tag", owner);
        }
    }
    let data = t.get("/api/guess").await;
    assert_eq!(list(&data["options"]).len(), 4);
    let key = string(&data["round"]);
    let answer = t.site.rounds.lock()[key].answer.to_string();
    let path = format!("/api/guess/{key}");
    let r = t.post(&path, json!({"choice":answer})).await;
    assert_eq!(r["correct"], true);
    assert_eq!(r["stats"]["streak"], 1);
    assert_eq!(t.status("POST", &path, json!({"choice":answer})).await, 404);
    assert_eq!(t.get("/api/guess/top").await["items"][0]["correct"], 1);
});
case!(test_comment_and_milestone_notifications, t, {
    let id = t.create("popular", "x", B);
    for n in 90..94 {
        t.store().vote(G, &id, n, 1).unwrap();
    }
    t.post(
        &format!("/api/tags/{id}/comments"),
        json!({"content":"top"}),
    )
    .await;
    let p = format!("/api/tags/{id}/vote");
    for _ in 0..3 {
        t.post(&p, json!({"value":1})).await;
    }
    let notices = t.notices().await;
    assert_eq!(notices.len(), 2);
    assert!(notices.iter().any(|n| n["description"] == "«top»"));
    assert!(
        notices
            .iter()
            .any(|n| string(&n["description"]).contains("**5**"))
    );
});
case!(test_prefs_and_profile_badges, t, {
    for i in 0..10 {
        t.tag(&format!("t{i}"), "x");
    }
    let prefs = t.get("/api/prefs").await;
    for key in PREFS {
        assert_eq!(prefs[key], true)
    }
    assert_eq!(
        t.post("/api/prefs", json!({"key":"notify_votes","value":false}))
            .await["notify_votes"],
        false
    );
    assert_eq!(
        t.get("/api/users/42").await["badges"][0]["label"],
        "10 tags"
    );
});
case!(test_refresher_batches_discord_urls, t, {
    t.rest.reply(
        REFRESH,
        Ok(json!({"refreshed_urls":[{"original":OLD,"refreshed":FRESH}]})),
    );
    let hits = join_all((0..10).map(|_| t.site.resolve(OLD))).await;
    assert!(hits.iter().all(|(url, ok)| url == FRESH && *ok));
    assert_eq!(t.rest.calls().len(), 1);
    assert_eq!(t.rest.calls()[0].body["attachment_urls"], json!([OLD]));
});
case!(
    test_index_classifies_kind_and_thumbnail_without_network,
    t,
    {
        let id = t.tag("foto", FRESH);
        t.tag("frase", "hola");
        t.tag("video", "https://example.com/v.mp4");
        t.classify().await;
        assert!(t.http.calls.lock().is_empty());
        let i = t.index(&id);
        assert_eq!(i.kind, "image");
        assert_eq!(i.thumb, FRESH);
        assert_eq!(i.verified, 0);
        assert!(
            string(&t.get("/api/name/foto").await["thumb"])
                .contains("format=webp&width=360&height=480")
        );
        assert_eq!(t.names("mode=new&kind=text").await, ["frase"]);
        assert_eq!(
            t.get("/api/explore?tab=totals").await["kinds"],
            json!({"image":1,"text":1,"video":1})
        );
    }
);
case!(test_feed_can_bring_tags_already_rendered, t, {
    t.tag("saludo", "hola {user}");
    t.tag("vacio", "{exitsilent:}");
    let f = t.get("/api/feed?mode=new&render=1").await;
    assert_eq!(list(&f["items"]).len(), 1);
    assert_eq!(f["items"][0]["render"]["text"], "hola ana");
    assert!(
        t.get("/api/feed?mode=new").await["items"][0]
            .get("render")
            .is_none()
    );
});
case!(test_files_that_are_not_media_become_a_download_card, t, {
    let id = t.tag(
        "libro",
        &format!("{{attach:{}}}", OLD.replace("a.png", "libro.pdf")),
    );
    let r = t.render(&id).await;
    assert_eq!(r["media"][0]["type"], "file");
    assert_eq!(r["media"][0]["name"], "libro.pdf");
});
case!(test_notsobot_proxy_links_use_the_original_image, t, {
    let id = t.tag(
        "viejo",
        "{attach:https://proxy.notsobot.com/google-images?url=https%3A%2F%2Fexample.com%2Fa.jpg}",
    );
    assert_eq!(
        t.render(&id).await["media"][0]["url"],
        "https://example.com/a.jpg"
    );
});
case!(test_spoiler_files_are_covered, t, {
    let id = t.tag("final", &OLD.replace("a.png", "SPOILER_final.png"));
    assert_eq!(t.render(&id).await["media"][0]["spoiler"], true);
});
case!(test_a_dead_page_hides_the_tag_only_once_confirmed, t, {
    let id = t.tag("reel", "https://www.kkinstagram.com/gone/");
    assert_eq!(t.render(&id).await, json!({"skip":true}));
    assert_eq!(t.index(&id).status, "ok");
    assert_eq!(t.verify(&id).await, "ok");
    assert_eq!(t.verify(&id).await, "dead");
    for url in [
        "https://tenor.com/view/gato-gif-1",
        "https://vxtiktok.com/@a/video/1",
    ] {
        let tag = t.tag(url, url);
        assert_eq!(t.render(&tag).await, json!({"retry":true}));
        for _ in 0..3 {
            assert_eq!(t.verify(&tag).await, "ok")
        }
        assert!(t.db().unfurl(&format!("media:{url}")).unwrap().is_none());
    }
});
case!(test_page_media_is_cached_in_the_database, t, {
    let url = "https://example.com/card";
    let m = t.site.unfurl(url, true, false).await;
    assert_eq!(m[0]["url"], "https://media.tenor.com/a.mp4");
    let second = Site::new(t.site.bot.clone()).unwrap();
    assert_eq!(second.unfurl(url, true, false).await, m);
    second.close().await;
    assert_eq!(t.http.calls.lock().len(), 1);
});
case!(test_x_posts_show_their_video_or_their_text, t, {
    let m = t
        .site
        .unfurl("https://fixupx.com/i/status/123", true, false)
        .await;
    assert_eq!(
        m,
        json!([{"type":"video","url":"https://video.twimg.com/a.mp4","poster":null}])
    );
    let m = t
        .site
        .unfurl("https://x.com/ana/status/456", true, false)
        .await;
    assert_eq!(m[0]["text"], "solo texto");
    assert_eq!(
        t.site
            .unfurl("https://x.com/ana/status/789", true, false)
            .await,
        json!([])
    );
});
case!(
    test_verification_hides_dead_media_and_edit_brings_the_tag_back,
    t,
    {
        let id = t.tag("roto", "https://example.com/x.png");
        t.classify().await;
        assert!(t.site.verify_due().await.unwrap());
        assert_eq!(t.index(&id).status, "dead");
        assert!(t.names("mode=new").await.is_empty());
        t.api(
            "PUT",
            &format!("/api/tags/{id}"),
            json!({"content":"ya funciona"}),
        )
        .await;
        assert_eq!(t.names("mode=new").await, ["roto"]);
    }
);
case!(test_verification_keeps_the_tag_when_it_cannot_tell, t, {
    for url in [OLD, "https://example.com/forbidden.png"] {
        let id = t.tag(url, url);
        t.classify().await;
        assert_eq!(t.verify(&id).await, "ok");
        assert_eq!(t.index(&id).verified, 0);
    }
    assert!(!t.http.calls.lock().iter().any(|s| s == OLD));
});
case!(test_for_you_shows_unseen_tags_first, t, {
    for i in 0..8 {
        let id = t.create(&format!("tag{i}"), "hola", B);
        if i < 5 {
            t.db().view(G, &id, A).unwrap()
        }
    }
    let mut names = t.names("mode=random&seed=9").await;
    assert_eq!(names.len(), 8);
    names[..3].sort();
    assert_eq!(&names[..3], ["tag5", "tag6", "tag7"]);
});
#[test]
fn test_spread_separates_tags_by_the_same_person() {
    let rows: Vec<_> = "aaabab"
        .chars()
        .map(|ch| store::DeckTag {
            id: String::new(),
            owner_id: OwnerId::Imported(ch.to_string()),
            uses: 0,
            score: 0,
            content: String::new(),
            kind: String::new(),
        })
        .collect();
    let mut refs: Vec<_> = (0..rows.len()).collect();
    feed::spread(&rows, &mut refs);
    assert_eq!(
        refs.iter()
            .take(4)
            .map(|&i| rows[i].owner_id.to_string())
            .collect::<String>(),
        "abab"
    );
}
case!(test_tags_with_arguments_and_randomness_say_so, t, {
    let id = t.tag("eco", "dijiste: {args}");
    t.tag("dado", "{range:1|6}");
    let info = t.get("/api/name/eco").await;
    assert_eq!(info["args"], true);
    assert_eq!(info["random"], false);
    assert_eq!(t.get("/api/name/dado").await["random"], true);
    assert_eq!(
        t.get(&format!("/api/tags/{id}/render?args=hola")).await["text"],
        "dijiste: hola"
    );
});
case!(test_liked_feed_and_content_search, t, {
    let one = t.create("uno", "el gato dormilón", B);
    t.create("dos", "otra cosa", B);
    t.classify().await;
    t.store().vote(G, &one, A, 1).unwrap();
    assert_eq!(t.names("mode=liked").await, ["uno"]);
    assert_eq!(t.names("mode=search&q=dormil").await, ["uno"]);
    assert_eq!(t.names("mode=search&q=do").await, ["dos", "uno"]);
});
case!(test_activity_inbox, t, {
    let id = t.tag("mio", "x");
    t.db().add_comment(G, &id, B, "hola").unwrap();
    t.db().follow(G, B, A, true).unwrap();
    t.store().vote(G, &id, B, 1).unwrap();
    assert_eq!(t.get("/api/me").await["user"]["unread"], 3);
    let data = t.get("/api/activity").await;
    assert_eq!(data["unread"], 3);
    let items = list(&data["items"]);
    assert!(items.iter().any(|e| e["type"] == "comment"
        && e["actor"]["name"] == "Bea"
        && e["tag"]["name"] == "mio"));
    assert!(
        items
            .iter()
            .any(|e| e["type"] == "vote" && e["actor"].is_null() && e["count"] == 1)
    );
    assert_eq!(t.post("/api/activity/seen", json!({})).await["unread"], 0);
    assert_eq!(t.get("/api/activity").await["unread"], 0);
});
case!(test_sessions_in_use_do_not_expire, t, {
    assert!(
        !t.request("GET", "/api/feed", json!({}))
            .await
            .h
            .contains_key("set-cookie")
    );
    t.sql("UPDATE web_sessions SET expires=datetime('now','+3 day')");
    let r = t.request("GET", "/api/feed", json!({})).await;
    assert!(r.h.contains_key("set-cookie"));
    assert!(!t.db().session_info(&t.session).unwrap().unwrap().2);
    t.sql("UPDATE web_sessions SET expires='2000-01-01'");
    assert_eq!(t.status("GET", "/api/feed", json!({})).await, 401);
});
case!(test_login_link_for_another_device, t, {
    let data = t.post("/api/login-link", json!({})).await;
    let token = string(&data["url"])
        .strip_prefix("https://mika.onl/#login=")
        .unwrap();
    assert_eq!(t.db().redeem_login(token).unwrap(), Some((G, A)));
});
case!(test_page_assets_carry_a_content_fingerprint, t, {
    for file in ["/", "/sw.js"] {
        let r = t.request("GET", file, json!({})).await;
        assert!(!r.text().contains("__V__"));
        assert!(r.text().contains(VERSION));
        assert_eq!(r.h["cache-control"], "no-cache")
    }
    for (v, immutable) in [(VERSION, true), ("viejo", false)] {
        let r = t
            .request("GET", &format!("/static/app.js?v={v}"), json!({}))
            .await;
        assert_eq!(
            r.h["cache-control"].to_str().unwrap().contains("immutable"),
            immutable
        )
    }
});
case!(test_mentions_in_comments, t, {
    let id = t.create("debate", "x", B);
    t.create("cleo", "x", C);
    assert_eq!(t.get("/api/people?q=cl").await["items"][0]["name"], "Cleo");
    assert!(
        !list(&t.get("/api/people").await["items"])
            .iter()
            .any(|p| p["name"] == "Ana")
    );
    let r = t
        .post(
            &format!("/api/tags/{id}/comments"),
            json!({"content":format!("hola <@{C}> <@!{C}> <@{B}>")}),
        )
        .await;
    assert_eq!(r["mentions"][C.to_string()], "Cleo");
    let m = t.notices().await;
    assert_eq!(m.len(), 2);
    assert!(
        m.iter()
            .all(|e| string(&e["description"]).contains("@Cleo"))
    );
    assert_eq!(t.db().activity(G, C, 60).unwrap()[0].kind, "mention");
});
case!(
    test_dm_notices_follow_the_general_switch_and_each_kind,
    t,
    {
        for k in ["notify_all", "notify_follows"] {
            t.db().set_pref(G, B, k, "off").unwrap();
            t.site.notify(B, cog::Notice::Follow(A));
            assert!(t.notices().await.is_empty());
            t.db().set_pref(G, B, k, "on").unwrap()
        }
        for _ in 0..2 {
            t.site.notify(B, cog::Notice::Follow(A))
        }
        assert_eq!(t.notices().await.len(), 1);
    }
);
case!(test_web_avisos_command_by_kind, t, {
    let calls = t.command(",web avisos menciones off").await;
    let desc = string(&calls[0].data()["embeds"][0]["description"]);
    assert!(!desc.contains("menciones") && desc.contains("comentarios"));
    assert_eq!(t.db().pref(G, A, "notify_mentions", "on").unwrap(), "off");
    t.command(",web avisos off").await;
    assert_eq!(t.db().pref(G, A, "notify_all", "on").unwrap(), "off");
    t.command(",web avisos votos on").await;
    assert_eq!(t.db().pref(G, A, "notify_all", "off").unwrap(), "on");
});
case!(test_one_malformed_tag_does_not_stall_the_index, t, {
    let bad = t.tag("raro", "mira http://[::1 y ya");
    let good = t.tag("bueno", "hola");
    t.classify().await;
    assert_eq!(t.index(&bad).status, "ok");
    assert_eq!(t.index(&good).kind, "text");
});
case!(test_tags_that_need_arguments_stay_visible, t, {
    let id = t.tag("eco", "{args}");
    t.classify().await;
    assert_eq!(t.verify(&id).await, "ok");
    assert_eq!(t.render(&id).await["ask"], true);
    let data = t
        .get(&format!(
            "/api/tags/{id}/render?args=https://example.com/a.png"
        ))
        .await;
    assert_eq!(data["media"][0]["type"], "image");
    assert_eq!(t.index(&id).thumb, "");
});
case!(
    test_stale_results_do_not_overwrite_a_newer_classification,
    t,
    {
        let id = t.tag("cambia", "antes");
        let old = t.site.row(A, &id, true).unwrap();
        t.store()
            .edit(G, "cambia", "https://example.com/a.png", A, false)
            .unwrap();
        t.classify().await;
        t.db()
            .index_put(&id, old.tag.stamp(), "dead", Default::default())
            .unwrap();
        assert_eq!(t.index(&id).kind, "image");
    }
);
case!(test_spoilers_and_signed_urls_are_not_used_as_covers, t, {
    let tag = t.tag("tapado", &format!("{{attachspoiler:{OLD}}}"));
    t.classify().await;
    assert_eq!(t.index(&tag).kind, "image");
    assert!(t.index(&tag).thumb.is_empty());
    assert_eq!(
        render::cover(
            &json!({"media":[{"type":"image","url":"https://scontent.cdninstagram.com/a.jpg?oe=6A000000"}]})
        ),
        ("image", String::new(), 1)
    );
});
case!(test_verification_probes_image_only_embeds_and_youtube, t, {
    let tag = t.tag(
        "embed",
        r#"{embedjson:{"image":{"url":"https://example.com/x.png"}}}"#,
    );
    let video = t.tag("yt", "https://youtu.be/abcdefghijk");
    t.classify().await;
    assert_eq!(t.verify(&tag).await, "dead");
    assert_eq!(t.verify(&video).await, "ok");
    assert_eq!(t.index(&video).verified, 0);
});
case!(test_runtime_discord_only_tags_are_rechecked, t, {
    t.tag("hijo", "hola");
    let parent = t.tag("padre", "{tag:hijo}");
    t.store().set_nsfw(G, "hijo", true, A, true).unwrap();
    t.classify().await;
    assert_eq!(t.verify(&parent).await, "discord");
    t.store().set_nsfw(G, "hijo", false, A, true).unwrap();
    assert!(
        !t.db()
            .index_due(G, 40)
            .unwrap()
            .iter()
            .any(|r| r.tag.id == parent)
    );
    t.sql("UPDATE web_index SET next='2000-01-01'");
    t.site.verify_due().await.unwrap();
    assert_eq!(t.index(&parent).status, "ok");
});
case!(test_logout_everywhere_also_cancels_unused_login_links, t, {
    let url = t.post("/api/login-link", json!({})).await;
    t.command(",web salir").await;
    assert!(
        t.db()
            .redeem_login(string(&url["url"]).split_once("#login=").unwrap().1)
            .unwrap()
            .is_none()
    );
    assert!(t.db().session(&t.session).unwrap().is_none());
});
case!(test_kind_filter_applies_to_every_feed, t, {
    let txt = t.create("texto", "hola", B);
    let img = t.create("foto", "https://example.com/a.png", B);
    t.classify().await;
    let cid = t.db().create_collection(G, A, "c").unwrap();
    t.db().follow(G, A, B, true).unwrap();
    for id in [&txt, &img] {
        t.store().vote(G, id, A, 1).unwrap();
        t.db().toggle_item(cid, id).unwrap();
    }
    for mode in [
        "liked",
        "following",
        "random",
        "new",
        "top",
        "uses",
        "trending",
        &format!("collection&collection={cid}"),
    ] {
        assert_eq!(
            t.names(&format!("mode={mode}&kind=text")).await,
            ["texto"],
            "{mode}"
        );
    }
});
case!(test_collections_count_and_release_hidden_tags, t, {
    let keep = t.tag("sigue", "hola");
    let lost = t.tag("oculto", "adiós");
    let cid = t.db().create_collection(G, A, "c").unwrap();
    for id in [&keep, &lost] {
        t.db().toggle_item(cid, id).unwrap();
    }
    t.store().set_nsfw(G, "oculto", true, A, true).unwrap();
    assert_eq!(t.get("/api/collections").await["items"][0]["size"], 1);
    let path = format!("/api/collections/{cid}/items");
    assert_eq!(t.post(&path, json!({"tag":lost})).await["has"], false);
    assert_eq!(t.status("POST", &path, json!({"tag":lost})).await, 404);
});
case!(test_long_preview_keys_and_gifv_links, t, {
    let long = format!("media:https://example.com/{}", "a".repeat(2000));
    let data = json!([{"type":"image","url":"https://example.com/1.png"}]);
    t.db().save_unfurl(&long, &data, 9e12).unwrap();
    assert_eq!(t.db().unfurl(&long).unwrap().unwrap().1, data);
    assert!(t.db().unfurl(&(long + "b")).unwrap().is_none());
    assert_eq!(
        render::classify("https://i.imgur.com/abc.gifv?ref=1").unwrap(),
        json!({"type":"video","url":"https://i.imgur.com/abc.mp4?ref=1"})
    );
});
case!(test_activity_counter_matches_the_inbox, t, {
    let visible = t.tag("visible", "x");
    let hidden = t.tag("oculto", "x");
    for id in [&visible, &hidden] {
        t.db().add_comment(G, id, B, "uno").unwrap();
    }
    t.store().set_nsfw(G, "oculto", true, A, true).unwrap();
    let data = t.get("/api/activity").await;
    assert_eq!(data["unread"], 1);
    assert_eq!(t.get("/api/me").await["user"]["unread"], 1);
    t.db().add_comment(G, &visible, B, "tres").unwrap();
    assert_eq!(
        t.post(
            "/api/activity/seen",
            json!({"until":data["items"][0]["created"]})
        )
        .await["unread"],
        1
    );
});
const SLOW: &str = "{text:https://example.com/slow}";
case!(test_feed_reuses_a_render_already_running, t, {
    t.tag("lento", SLOW);
    let (a, b) = tokio::join!(
        t.get("/api/feed?mode=new&render=1"),
        t.get("/api/feed?mode=new&render=1")
    );
    for f in [a, b] {
        assert!(f["items"][0].get("render").is_none())
    }
    assert_eq!(t.http.calls.lock().len(), 1);
    t.http.release.notify_waiters();
});
case!(test_a_website_that_is_down_is_not_the_tags_fault, t, {
    let tag = t.tag("lee", "{text:https://example.com/down}");
    t.classify().await;
    assert!(t.http.calls.lock().is_empty());
    assert_eq!(t.index(&tag).status, "ok");
    assert_eq!(t.render(&tag).await, json!({"retry":true}));
    for _ in 0..4 {
        assert_eq!(t.verify(&tag).await, "ok")
    }
});
case!(test_live_counter_of_people_on_the_site, t, {
    let other = t.db().create_session(G, B).unwrap();
    t.raw("GET", "/api/online", "", "", "", &other).await;
    assert_eq!(t.get("/api/me").await["online"], 2);
    t.site
        .online
        .lock()
        .insert(B, Instant::now() - Duration::from_secs(600));
    assert_eq!(t.get("/api/online").await["online"], 1);
    assert_eq!(
        t.request("GET", "/static/geist-1.woff2", json!({})).await.h["content-type"],
        "font/woff2"
    );
});
case!(test_feed_waits_only_for_the_reels_in_view, t, {
    t.tag("tres", SLOW);
    t.tag("dos", "dos");
    t.tag("uno", "uno");
    let f = timeout(
        Duration::from_millis(800),
        t.get("/api/feed?mode=new&render=1"),
    )
    .await
    .unwrap();
    assert_eq!(
        list(&f["items"])
            .iter()
            .map(|t| t.get("render").is_some())
            .collect::<Vec<_>>(),
        [true, true, false]
    );
    let next = timeout(
        Duration::from_millis(800),
        t.get("/api/feed?mode=new&offset=1&render=1"),
    )
    .await
    .unwrap();
    assert_eq!(list(&next["items"]).len(), 2);
    t.http.release.notify_waiters();
});
case!(
    test_render_waits_for_the_feed_instead_of_running_again,
    t,
    {
        let id = t.tag("lento", SLOW);
        let f = t.get("/api/feed?mode=new&render=1").await;
        assert!(f["items"][0].get("render").is_none());
        let (r, _) = tokio::join!(t.render(&id), async {
            sleep(Duration::from_millis(20)).await;
            t.http.release.notify_waiters()
        });
        assert_eq!(r["text"], "hola");
        assert_eq!(t.http.calls.lock().len(), 1);
    }
);
case!(test_fixed_tags_are_rendered_once_for_everyone, t, {
    let fixed = t.tag("fijo", "hola a todos");
    let personal = t.tag("tuyo", "hola {user}");
    let stale = t.tag("caduca", &format!("{{attach:{OLD}}}"));
    let other = t.db().create_session(G, B).unwrap();
    for id in [&fixed, &personal, &stale] {
        let first = t.render(id).await;
        let r = t
            .raw("GET", &format!("/api/tags/{id}/render"), "", "", "", &other)
            .await
            .value();
        if id == &personal {
            assert_eq!(first["text"], "hola ana");
            assert_eq!(r["text"], "hola bea")
        }
        assert_eq!(
            t.site
                .cached(&feed::revision(&t.site.row(A, id, false).unwrap().tag))
                .is_some(),
            id == &fixed
        );
    }
});
#[test]
fn test_render_expiry_follows_the_first_discord_url_to_expire() {
    let soon = now() as u64 + 1500;
    let url = format!("https://cdn.discordapp.com/attachments/1/2/a.png?ex={soon:x}&is=1&hm=2");
    assert_eq!(
        feed::render_expiry(&json!({"media":[{"url":url,"src":OLD}]})),
        soon as f64 - 600.
    );
    assert!(feed::render_expiry(&json!({"text":"hola"})) > now() + 1200.);
}
case!(test_grids_only_refresh_thumbnails, t, {
    t.tag("foto", &format!("{{attach:{OLD}}}"));
    t.get("/api/feed?mode=new").await;
    sleep(Duration::from_millis(45)).await;
    assert!(t.rest.calls().is_empty());
    t.get("/api/feed?mode=new&render=1").await;
    assert_eq!(t.rest.calls()[0].path, REFRESH);
});
case!(
    test_refresher_sends_batches_at_once_and_shares_the_bot_cache,
    t,
    {
        let key = tagbot_net::discord_media_key(OLD).unwrap();
        t.site.app.media_cache.remember_url(&key, FRESH);
        assert_eq!(t.site.resolve(OLD).await.0, FRESH);
        assert!(t.rest.calls().is_empty());
        let urls: Vec<_> = (0..120)
            .map(|n| OLD.replace("a.png", &format!("{n}.png")))
            .collect();
        for batch in urls.chunks(50) {
            t.rest.reply(REFRESH,Ok(json!({"refreshed_urls":batch.iter().map(|url|json!({"original":url,"refreshed":url.replace("ex=1","ex=ffffffff")})).collect::<Vec<_>>()})))
        }
        let results = join_all(urls.iter().map(|u| t.site.resolve(u))).await;
        assert!(results.iter().all(|(_, fresh)| *fresh));
        let mut sizes: Vec<_> = t
            .rest
            .calls()
            .iter()
            .map(|c| list(&c.body["attachment_urls"]).len())
            .collect();
        sizes.sort();
        assert_eq!(sizes, [20, 50, 50]);
        assert!(
            t.site
                .app
                .media_cache
                .refreshed(&tagbot_net::discord_media_key(&urls[7]).unwrap())
                .is_some()
        );
    }
);
case!(test_url_refreshes_survive_a_new_guild_object, t, {
    t.rest.reply(
        REFRESH,
        Ok(json!({"refreshed_urls":[{"original":OLD,"refreshed":FRESH}]})),
    );
    t.site.resolve(OLD).await;
    let old = t.site.guild().unwrap();
    t.site.bot.dispatch("GUILD_CREATE", guild_data()).await;
    assert!(!Arc::ptr_eq(&old, &t.site.guild().unwrap()));
    assert_eq!(t.site.resolve(OLD).await.0, FRESH);
    assert_eq!(t.rest.calls().len(), 1);
});
case!(
    test_search_and_mentions_do_not_ask_discord_for_everyone,
    t,
    {
        t.create("ajeno", "x", 66);
        t.create("propio", "x", B);
        let r = t.get("/api/search?q=be").await;
        assert_eq!(list(&r["people"]).len(), 1);
        assert_eq!(r["people"][0]["name"], "Bea");
        t.get("/api/people").await;
        assert!(t.rest.calls().is_empty());
    }
);
case!(test_people_lookups_are_limited_and_misses_remembered, t, {
    for _ in 0..2 {
        let p = t
            .site
            .people((70..82).map(|u| u.to_string()).collect(), true)
            .await;
        assert_eq!(p[0]["name"], "ID 70");
        assert_eq!(t.rest.calls().len(), 12)
    }
});
case!(test_json_is_compressed_and_keeps_accents, t, {
    for i in 0..12 {
        t.tag(&format!("piñata-{i}"), "canción");
    }
    let r = t
        .raw("GET", "/api/feed?mode=new", "", "gzip", "", &t.session)
        .await;
    assert_eq!(r.h["content-encoding"], "gzip");
    let mut s = String::new();
    flate2::read::GzDecoder::new(r.bytes.as_slice())
        .read_to_string(&mut s)
        .unwrap();
    assert!(s.contains("piñata"));
    assert!(
        !t.raw("GET", "/api/online", "", "gzip", "", &t.session)
            .await
            .h
            .contains_key("content-encoding")
    );
    assert_eq!(
        t.raw("GET", "/static/reels.js", "", "gzip", "", "").await.h["content-encoding"],
        "gzip"
    );
});
case!(test_still_images_are_served_reduced_but_gifs_are_not, t, {
    let png = t.tag("foto", FRESH);
    let gif = t.tag("gif", &FRESH.replace("a.png", "a.gif"));
    let r = t.render(&png).await;
    assert_eq!(r["media"][0]["url"], FRESH);
    assert!(string(&r["media"][0]["view"]).ends_with("&format=webp&width=1280"));
    assert!(t.render(&gif).await["media"][0].get("view").is_none());
});
case!(test_rename_conflict_rolls_back_content_and_history, t, {
    let id = t.tag("uno", "original");
    t.create("dos", "otro", B);
    assert_eq!(
        t.status(
            "PUT",
            &format!("/api/tags/{id}"),
            json!({"name":"dos","content":"nuevo"})
        )
        .await,
        400
    );
    assert_eq!(t.store().get(G, "uno").unwrap().content, "original");
    assert!(t.store().history(G, "uno").unwrap().is_empty());
});
case!(test_render_during_edit_uses_the_new_revision, t, {
    let id = t.tag("uno", SLOW);
    let (first, second) = tokio::join!(t.render(&id), async {
        while t.http.calls.lock().is_empty() {
            tokio::task::yield_now().await
        }
        t.store().edit(G, "uno", "nuevo", A, false).unwrap();
        let r = t.render(&id).await;
        t.http.release.notify_waiters();
        r
    });
    assert_eq!(second["text"], "nuevo");
    assert_eq!(first["text"], "hola");
    assert_eq!(
        t.index(&id).stamp,
        t.store().get(G, "uno").unwrap().edited.unwrap()
    );
});
impl T {
    fn replace(&self, content: &str) -> String {
        let data = json!([{"name":"uno","content":content,"created":"2020-01-01","edited":""}]);
        self.site
            .app
            .import_tags(data.to_string().as_bytes(), G, A, true)
            .unwrap();
        self.store().get(G, "uno").unwrap().id
    }
}
case!(
    test_reimport_with_same_timestamp_does_not_reuse_cached_text,
    t,
    {
        let old = t.replace("original");
        assert_eq!(t.render(&old).await["text"], "original");
        let new = t.replace("nuevo");
        assert_eq!(t.render(&new).await["text"], "nuevo");
    }
);
case!(test_web_alias_lookup_checks_the_entire_chain, t, {
    let base = t.tag("base", "texto");
    let middle = t.alias("medio", &base);
    t.alias("atajo", &middle);
    assert_eq!(t.get("/api/name/atajo").await["id"], base);
    t.store().set_nsfw(G, "medio", true, A, false).unwrap();
    for name in ["medio", "atajo"] {
        assert_eq!(
            t.status("GET", &format!("/api/name/{name}"), json!({}))
                .await,
            404
        )
    }
    assert_eq!(t.get("/api/name/base").await["id"], base);
});
case!(test_index_handles_empty_edit_dates_and_reimports, t, {
    let id = t.replace("anterior");
    let old = t.site.row(A, &id, true).unwrap();
    let put = || {
        t.db()
            .index_put(
                &id,
                old.tag.stamp(),
                "dead",
                store::IndexOptions {
                    content: Some(&old.tag.content),
                    ..Default::default()
                },
            )
            .unwrap()
    };
    put();
    assert!(t.db().index_missing(G, 500).unwrap().is_empty());
    let new = t.replace("nuevo");
    put();
    assert!(t.db().index_get(&id).unwrap().is_none());
    timeout(Duration::from_secs(2), t.classify()).await.unwrap();
    assert_eq!(t.index(&new).status, "ok");
});
case!(
    test_weekly_summary_retries_failure_and_awards_only_once,
    t,
    {
        let now = "2026-12-14T18:00:00Z".parse().unwrap();
        let id = t.tag("uno", "hola");
        t.db().view(G, &id, B).unwrap();
        t.site.weekly(now).await.unwrap();
        assert!(t.rest.calls().is_empty());
        t.store()
            .set_setting(G, "web_weekly_channel", "300")
            .unwrap();
        t.rest
            .reply("channels/300/messages", Err(Error::Http(403, 0)));
        assert!(t.site.weekly(now).await.is_err());
        assert_eq!(t.db().awards(G, A).unwrap(), 0);
        for _ in 0..2 {
            t.site.weekly(now).await.unwrap()
        }
        assert_eq!(
            t.store().setting(G, "web_weekly_done", "").unwrap(),
            "2026-W51"
        );
        assert_eq!(t.db().awards(G, A).unwrap(), 1);
        assert_eq!(t.rest.calls().len(), 2);
    }
);

case!(web_links_are_private_and_redeemable, t, {
    let calls = t.command(",mika").await;
    assert_eq!(calls[0].path, "users/@me/channels");
    assert_eq!(calls[0].body["recipient_id"], "42");
    let link = string(&calls[1].data()["components"][0]["components"][0]["url"]);
    assert_eq!(
        t.db()
            .redeem_login(link.strip_prefix("https://mika.onl/#login=").unwrap())
            .unwrap(),
        Some((G, A))
    );
    assert_eq!(calls[2].path, "channels/300/messages");
    assert!(!calls[2].body.to_string().contains("#login="));
    t.site
        .bot
        .dispatch("INTERACTION_CREATE", slash("web", vec![]))
        .await;
    let calls = t.rest.take();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].ephemeral());
    assert!(calls[0].body.to_string().contains("#login="));
    t.rest.reply("users/@me/channels", Err(Error::Http(403, 0)));
    let failed = t.command(",web").await;
    assert!(
        !failed
            .iter()
            .any(|c| c.body.to_string().contains("#login="))
    );
    assert!(
        failed
            .last()
            .unwrap()
            .body
            .to_string()
            .contains("No te puedo escribir por MD")
    );
});
case!(weekly_requires_manage_guild, t, {
    let r = t.command(",web semanal").await;
    assert!(r[0].body.to_string().contains("Gestionar servidor"));
    assert!(
        t.store()
            .setting(G, "web_weekly_channel", "")
            .unwrap()
            .is_empty()
    );
    let mut m = message(",web semanal <#300>");
    m["author"] = user(B, "bea");
    t.site.bot.dispatch("MESSAGE_CREATE", m).await;
    assert_eq!(
        t.store().setting(G, "web_weekly_channel", "").unwrap(),
        "300"
    );
});
case!(locked_users_cannot_publish, t, {
    let id = t.tag("mio", "antes");
    let cid = t.db().create_collection(G, A, "favs").unwrap();
    t.site.app.put_lock(G, A, B, None, "mock", false).unwrap();
    for (method, path) in [
        ("POST", "/api/tags".to_string()),
        ("PUT", format!("/api/tags/{id}")),
        ("POST", format!("/api/tags/{id}/comments")),
        ("POST", "/api/collections".into()),
        ("POST", format!("/api/collections/{cid}/items")),
    ] {
        let r = t
            .request(
                method,
                &path,
                json!({"name":"nuevo","content":"prohibido","tag":id}),
            )
            .await;
        assert_eq!(r.status, 403, "{path}");
        assert_eq!(
            r.value()["error"],
            "Con uwulock no puedes publicar en la web."
        );
    }
    assert_eq!(
        t.raw(
            "POST",
            "/api/upload",
            b"\x89PNG".to_vec(),
            "image/png",
            ORIGIN,
            &t.session
        )
        .await
        .status,
        403
    );
    assert_eq!(t.store().get(G, "mio").unwrap().content, "antes");
    assert!(t.db().comments(&id, 200).unwrap().is_empty());
    assert!(
        t.site
            .app
            .with_unlocked(G, A, || panic!("No puede publicar"))
            .is_none()
    );
    assert_eq!(t.db().upload_usage(G, A).unwrap(), (0, 0));
});
case!(
    wrong_guild_sessions_and_cross_guild_writes_are_rejected,
    t,
    {
        let other = t.db().create_session(201, A).unwrap();
        for url in [
            "/api/tags",
            "/api/collections",
            "/api/login-link",
            "/api/upload",
            "/api/prefs",
        ] {
            assert_eq!(
                t.raw("POST", url, "{}", "application/json", ORIGIN, &other)
                    .await
                    .status,
                401
            );
        }
        let foreign = t.store().create(201, "otro", "x", A, None, false).unwrap();
        let c = t.db().add_comment(201, &foreign.id, A, "saludos").unwrap();
        let cid = t.db().create_collection(201, A, "privada").unwrap();
        for path in [
            format!("/api/comments/{}", c.id),
            format!("/api/tags/{}", foreign.id),
            format!("/api/collections/{cid}"),
        ] {
            assert_eq!(t.status("DELETE", &path, json!({})).await, 404);
        }
        let cid = t.db().create_collection(G, B, "ajena").unwrap();
        assert_eq!(
            t.status("DELETE", &format!("/api/collections/{cid}"), json!({}))
                .await,
            403
        );
        assert_eq!(
            t.status("POST", &format!("/api/collections/{cid}/items"), json!({}))
                .await,
            403
        );
    }
);
#[cfg(unix)]
case!(media_rejects_symlinks_in_the_directory_and_file, t, {
    use std::os::unix::fs::symlink;
    let dir = t._tmp.path().join("web-media");
    let other = t._tmp.path().join("otro");
    let name = "abcdefghijklmnop.png";
    let path = format!("/m/{name}");
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join(name), b"\x89PNG").unwrap();
    symlink(&other, &dir).unwrap();
    assert_eq!(t.status("GET", &path, json!({})).await, 404);
    let reply = t
        .raw(
            "POST",
            "/api/upload",
            b"\x89PNG".to_vec(),
            "image/png",
            ORIGIN,
            &t.session,
        )
        .await;
    assert_eq!(reply.status, 503);
    assert_eq!(t.db().upload_usage(G, A).unwrap(), (0, 0));
    std::fs::remove_file(&dir).unwrap();
    std::fs::create_dir(&dir).unwrap();
    symlink(other.join(name), dir.join(name)).unwrap();
    assert_eq!(t.status("GET", &path, json!({})).await, 404);
});
case!(upload_limits_and_ranges, t, {
    let reply = t
        .raw(
            "POST",
            "/api/upload",
            b"1234ftyp5678".to_vec(),
            "video/mp4",
            ORIGIN,
            &t.session,
        )
        .await;
    let url = reply.value();
    let path = string(&url["url"]).strip_prefix(ORIGIN).unwrap();
    let req = Request::builder()
        .uri(path)
        .header("Range", "bytes=4-7")
        .body(Body::empty())
        .unwrap();
    let reply = t.site.router().oneshot(req).await.unwrap();
    assert_eq!(reply.status(), 206);
    assert_eq!(&to_bytes(reply.into_body(), 16).await.unwrap()[..], b"ftyp");
    for (mime, data, status) in [
        ("image/webp", "RIFF1234fake", 415),
        ("text/html", "<a>", 415),
        ("image/png", "", 413),
    ] {
        assert_eq!(
            t.raw("POST", "/api/upload", data, mime, ORIGIN, &t.session)
                .await
                .status,
            status
        )
    }
    t.db().add_upload("old", G, A, 300 * 1024 * 1024).unwrap();
    assert_eq!(
        t.raw(
            "POST",
            "/api/upload",
            "GIF87a",
            "image/gif",
            ORIGIN,
            &t.session
        )
        .await
        .status,
        429
    );
    assert_eq!(
        t.raw(
            "POST",
            "/api/tags",
            "a".repeat(65537),
            "application/json",
            ORIGIN,
            &t.session
        )
        .await
        .status,
        413
    );
});
case!(report_requires_a_fresh_discord_url_before_hiding, t, {
    let id = t.tag("adjunto", OLD);
    t.classify().await;
    t.rest.reply(
        REFRESH,
        Ok(json!({"refreshed_urls":[{"original":OLD,"refreshed":FRESH}]})),
    );
    assert_eq!(t.verify(&id).await, "dead");
    assert_eq!(t.http.calls.lock().as_slice(), [FRESH]);
    assert_eq!(t.index(&id).verified, 1);
});
#[tokio::test]
async fn lifecycle_binds_once_and_drains() {
    let occupied = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = occupied.local_addr().unwrap();
    let mut cfg = Config::default();
    cfg.web.enabled = true;
    cfg.web.guild_id = Some(G);
    cfg.web.port = addr.port();
    let app = App::memory(cfg).unwrap();
    let mut b = app.builder();
    install(&mut b, &app).unwrap();
    let (bot, _) = b.test().unwrap();
    let stop = CancellationToken::new();
    assert!(start(bot.clone(), stop.clone()).await.is_err());
    drop(occupied);
    bot.dispatch("GUILD_CREATE", guild_data()).await;
    let handle = start(bot.clone(), stop.clone()).await.unwrap();
    let reply = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .get(format!("http://{addr}/api/me"))
        .send()
        .await
        .unwrap();
    assert_eq!(reply.status(), 200);
    stop.cancel();
    timeout(Duration::from_secs(3), handle)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(tokio::net::TcpListener::bind(addr).await.is_ok());
    bot.shutdown().await;
}

case!(assets_conditional_requests_and_deflate, t, {
    let request = |encoding: &str| {
        Request::builder()
            .uri("/static/app.js")
            .header("accept-encoding", encoding)
    };
    let r = t
        .site
        .router()
        .oneshot(request("gzip, deflate").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(r.headers()["content-encoding"], "deflate");
    let etag = r.headers()["etag"].clone();
    let bytes = to_bytes(r.into_body(), 1 << 20).await.unwrap();
    let mut js = vec![];
    flate2::read::ZlibDecoder::new(&bytes[..])
        .read_to_end(&mut js)
        .unwrap();
    assert_eq!(js, include_bytes!("../static/app.js"));
    let r = t
        .site
        .router()
        .oneshot(
            request("gzip, deflate")
                .header("if-none-match", etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), 304);
    let r = t
        .site
        .router()
        .oneshot(
            request("gzip;q=0")
                .method("HEAD")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(!r.headers().contains_key("content-encoding"));
    assert_eq!(r.headers()["content-length"], js.len().to_string());
});
case!(store_guard_runs_inside_web_tag_writes, t, {
    let id = t.tag("uno", "original");
    t.store()
        .set_write_guard(Some(Arc::new(|_, _| Err(TagError::new("bloqueado")))));
    for (method, path) in [
        ("POST", "/api/tags".into()),
        ("PUT", format!("/api/tags/{id}")),
    ] {
        let r = t
            .request(method, &path, json!({"name":"otro","content":"edición"}))
            .await;
        assert_eq!(r.status, 400);
        assert_eq!(r.value()["error"], "bloqueado");
    }
    assert!(t.store().get(G, "otro").is_err());
    assert_eq!(t.store().get(G, "uno").unwrap().content, "original");
});
case!(classify_offline_in_batches, t, {
    let start = Instant::now();
    t.store()
        .transaction(|tx| {
            for i in 0..2000 {
                let content = match i % 4 {
                    0 => "hola {user}",
                    1 => "{attach:https://example.com/v.mp4}",
                    2 => "hola",
                    _ => OLD,
                };
                tx.create(G, &format!("n{i}"), content, A, None, false)?;
            }
            Ok(())
        })
        .unwrap();
    let loaded = start.elapsed();
    assert_eq!(t.site.classify_missing().await.unwrap(), 2000);
    eprintln!(
        "Clasificación de 2000 tags: {:?}, creación: {loaded:?}",
        start.elapsed() - loaded
    );
    assert!(t.http.calls.lock().is_empty());
    assert!(t.rest.calls().is_empty());
    assert_eq!(t.db().index_summary(G).unwrap()["ok?"], 2000);
});

#[tokio::test]
async fn web_deadline_starts_only_when_cancelled() {
    let stop = CancellationToken::new();
    let server = drain(std::future::pending(), &stop);
    tokio::pin!(server);
    assert!(
        timeout(Duration::from_millis(10), &mut server)
            .await
            .is_err()
    );
    stop.cancel();
    timeout(Duration::from_secs(7), server)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn cancelled_scan_finishes_before_site_closes() {
    let t = T::new().await;
    let (started, running) = tokio::sync::oneshot::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let s = t.site.clone();
    let task = tokio::spawn(async move {
        s.scan(move |s| {
            started.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
            s.app.store.set_setting(G, "drained", "ok")?;
            Ok(())
        })
        .await
    });
    running.await.unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(
        timeout(Duration::from_millis(20), t.site.close())
            .await
            .is_err()
    );
    release.send(()).unwrap();
    t.site.close().await;
    assert_eq!(t.store().setting(G, "drained", "").unwrap(), "ok");
    t.site.bot.shutdown().await;
}
