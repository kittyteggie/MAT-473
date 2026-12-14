//! web/server.py: frontera HTTP, sesiones y rutas.
use super::*;
use axum::{
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, header::*},
    response::{IntoResponse, Response},
};
use feed::editable;
use flate2::{
    Compression,
    write::{GzEncoder, ZlibEncoder},
};
use py::field;
use render::traits;
use std::io::Write;
use tagbot_core::storage::RESERVED_NAMES;
const CSP: &str = "default-src 'self'; img-src * data: blob:; media-src * blob:; frame-src https://www.youtube-nocookie.com; style-src 'self'; script-src 'self'; connect-src 'self'; manifest-src 'self'; worker-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";
pub(super) struct Query(pub HashMap<String, String>);
impl Query {
    pub fn get(&self, k: &str) -> &str {
        self.or(k, "")
    }
    pub fn or<'a>(&'a self, k: &str, default: &'a str) -> &'a str {
        self.0.get(k).map_or(default, String::as_str)
    }
}
pub fn number(s: &str) -> Result<i64> {
    if s.is_empty() {
        return Ok(0);
    }
    let n = s.trim();
    let digits = n.strip_prefix(['-', '+']).unwrap_or(n);
    if digits.is_empty()
        || digits.starts_with('_')
        || digits.ends_with('_')
        || digits.contains("__")
        || !digits.bytes().all(|b| b.is_ascii_digit() || b == b'_')
    {
        return Err(fail(400, "Número inválido."));
    }
    if n.starts_with('-') {
        return Ok(0);
    }
    Ok(digits
        .replace('_', "")
        .parse::<i64>()
        .unwrap_or(i64::MAX)
        .min(i32::MAX.into()))
}
pub fn header<'a>(h: &'a HeaderMap, k: &str) -> &'a str {
    h.get(k).and_then(|v| v.to_str().ok()).unwrap_or_default()
}
pub(super) async fn body(body: Body) -> Result<Value> {
    let bytes = to_bytes(body, 65536)
        .await
        .map_err(|_| fail(413, "Demasiado grande."))?;
    serde_json::from_slice::<Value>(&bytes)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| fail(400, "JSON inválido."))
}
fn encoding(accept: &str) -> Option<&'static str> {
    // aiohttp elige deflate primero. Respetar también una exclusión explícita (q=0).
    ["deflate", "gzip"].into_iter().find(|coding| {
        accept.split(',').any(|v| {
            let mut parts = v.split(';');
            parts
                .next()
                .is_some_and(|s| s.trim().eq_ignore_ascii_case(coding))
                && !parts.any(|s| {
                    s.trim()
                        .strip_prefix("q=")
                        .and_then(|s| s.parse::<f32>().ok())
                        == Some(0.)
                })
        })
    })
}
fn json_response(data: Value, status: StatusCode, coding: Option<&'static str>) -> Response {
    let mut bytes = serde_json::to_vec(&data).unwrap_or_default();
    let coding = coding.filter(|_| bytes.len() > 1024);
    if let Some(coding) = coding {
        let compressed = if coding == "gzip" {
            let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
            enc.write_all(&bytes).and_then(|()| enc.finish())
        } else {
            let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
            enc.write_all(&bytes).and_then(|()| enc.finish())
        };
        bytes = match compressed {
            Ok(bytes) => bytes,
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        };
    }
    let mut r = Response::new(Body::from(bytes));
    *r.status_mut() = status;
    r.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    if let Some(coding) = coding {
        r.headers_mut()
            .insert(CONTENT_ENCODING, HeaderValue::from_static(coding));
        r.headers_mut()
            .insert(VARY, HeaderValue::from_static("Accept-Encoding"));
    }
    r
}
fn netloc(s: &str) -> Option<&str> {
    s.split_once("//")?
        .1
        .split(['/', '?', '#'])
        .next()
        .filter(|s| !s.is_empty())
}
fn user_id(s: &str) -> Result<u64> {
    s.parse()
        .ok()
        .filter(|_| s.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(|| fail(404, "Esa persona no existe."))
}
fn allowed(method: &str, p: &[&str]) -> bool {
    match method {
        "GET" => matches!(
            p,
            ["me"
                | "online"
                | "activity"
                | "feed"
                | "people"
                | "collections"
                | "search"
                | "explore"
                | "guess"
                | "prefs"]
                | ["tags" | "name" | "users" | "collections", _]
                | ["tags", _, "source" | "render" | "comments"]
                | ["guess", "top"]
        ),
        "POST" => matches!(
            p,
            ["login"
                | "logout"
                | "login-link"
                | "tags"
                | "preview"
                | "upload"
                | "collections"
                | "prefs"]
                | ["activity", "seen"]
                | ["tags", _, "vote" | "react" | "view" | "broken" | "comments"]
                | ["users", _, "follow"]
                | ["collections", _, "items"]
                | ["guess", _]
        ),
        "DELETE" => matches!(p, ["tags" | "comments" | "collections", _]),
        "PUT" => matches!(p, ["tags", _]),
        _ => false,
    }
}
pub(super) async fn handle(State(site): State<Shared>, request: Request) -> Response {
    // Registrar antes de consultar stop. Así close espera también al manejador
    // que estaba a punto de lanzar un trabajador cuando venció el plazo HTTP.
    let _request = site.tasks.token();
    let path = request.uri().path().to_owned();
    let api = path.starts_with("/api/");
    let secure = site.app.config.web.url.starts_with("https://");
    let head = request.method() == "HEAD";
    let coding = encoding(header(request.headers(), "accept-encoding"));
    let token = header(request.headers(), "cookie")
        .split(';')
        .filter_map(|s| s.trim().strip_prefix("mika_session="))
        .next()
        .unwrap_or_default()
        .trim_matches('"')
        .to_string();
    let mut renew = false;
    let response = tokio::select! {
        biased;
        _=site.stop.cancelled()=>Err(fail(503,"El bot se está desconectando.")),
        result=site.route(request,&path,&token,&mut renew,coding)=>result,
    };
    let mut r = response
        .unwrap_or_else(|Fail(status, msg)| json_response(json!({"error":msg}), status, coding));
    let h = r.headers_mut();
    h.entry(CONTENT_SECURITY_POLICY)
        .or_insert(HeaderValue::from_static(CSP));
    h.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert(
        "permissions-policy",
        HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
    );
    if secure {
        h.insert(
            STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=15552000"),
        );
    }
    if api {
        h.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    if renew {
        site.cookie(&mut r, &token)
    }
    if head {
        use axum::body::HttpBody;
        if let Some(len) = r.body().size_hint().exact() {
            r.headers_mut().entry(CONTENT_LENGTH).or_insert(len.into());
        }
        *r.body_mut() = Body::empty()
    }
    r
}
impl Site {
    fn cookie(&self, r: &mut Response, token: &str) {
        let secure = if self.app.config.web.url.starts_with("https://") {
            "; Secure"
        } else {
            ""
        };
        if let Ok(v) = HeaderValue::from_str(&format!(
            "mika_session={token}; HttpOnly; Max-Age={}; Path=/; SameSite=Lax{secure}",
            store::SESSION_DAYS * 86400
        )) {
            r.headers_mut().insert(SET_COOKIE, v);
        }
    }
    async fn route(
        self: &Shared,
        request: Request,
        path: &str,
        token: &str,
        renew: &mut bool,
        coding: Option<&'static str>,
    ) -> Result<Response> {
        let h = request.headers();
        let method = match request.method().as_str() {
            "HEAD" => "GET",
            s => s,
        }
        .to_owned();
        let mime = header(h, "content-type")
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if method != "GET" {
            let origin = netloc(header(h, "origin"));
            if origin.is_none()
                || origin != netloc(&self.app.config.web.url) && origin != Some(header(h, "host"))
            {
                return Err(fail(403, "Origen no permitido."));
            }
            if path != "/api/upload" && mime != "application/json" && method != "DELETE" {
                return Err(fail(415, "Se esperaba JSON."));
            }
        }
        let mut q = Query(HashMap::new());
        for (k, v) in
            url::form_urlencoded::parse(request.uri().query().unwrap_or_default().as_bytes())
        {
            q.0.entry(k.into_owned()).or_insert_with(|| v.into_owned());
        }
        let parts: Vec<_> = path
            .split('/')
            .skip(1)
            .map(|s| percent_encoding::percent_decode_str(s).decode_utf8_lossy())
            .collect();
        let parts: Vec<_> = parts.iter().map(|s| s.as_ref()).collect();
        if path.starts_with("/api/")
            && let ["api", p @ ..] = parts.as_slice()
            && p.iter().all(|s| !s.is_empty())
            && allowed(&method, p)
        {
            let body_bytes = request.into_body();
            let ok = |data| json_response(data, StatusCode::OK, coding);
            match p {
                ["login"] => {
                    let data = body(body_bytes).await?;
                    let Some((g, uid)) = self
                        .db
                        .redeem_login(prefix(string(&data["token"]), 200))?
                        .filter(|(g, _)| *g == self.gid)
                    else {
                        return Err(fail(
                            400,
                            "El enlace caducó o ya se usó. Pide otro con ,web.",
                        ));
                    };
                    self.guild()?;
                    if self.checked_member(uid).await?.is_none() {
                        return Err(fail(403, "No estás en el servidor."));
                    }
                    let mut r = ok(json!({"ok":true}));
                    // La creación también purga sesiones vencidas sin índice de caducidad.
                    let session = self.scan(move |s| Ok(s.db.create_session(g, uid)?)).await?;
                    self.cookie(&mut r, &session);
                    return Ok(r);
                }
                ["logout"] => {
                    self.db.end_session(token)?;
                    let mut r = ok(json!({"ok":true}));
                    r.headers_mut().insert(SET_COOKIE,HeaderValue::from_static("mika_session=\"\"; expires=Thu, 01 Jan 1970 00:00:00 GMT; Max-Age=0; Path=/"));
                    return Ok(r);
                }
                ["me"] => return Ok(ok(self.me(token, renew).await?)),
                _ => (),
            }
            let v = self.viewer(token, renew).await?;
            let data = if method == "GET" {
                self.read(p, q, &v).await?
            } else {
                self.write(&method, p, &v, &mime, body_bytes).await?
            };
            return Ok(ok(data));
        }
        if method != "GET" {
            return Ok((StatusCode::METHOD_NOT_ALLOWED, "405: Method Not Allowed").into_response());
        }
        if let ["m", file] = parts.as_slice() {
            return Ok(self.media(file, request).await);
        }
        Ok(assets::page(&parts, &q, h, coding))
    }
    fn online_count(&self) -> usize {
        let mut online = self.online.lock();
        online.retain(|_, t| t.elapsed() < Duration::from_secs(75));
        online.len()
    }
    async fn me(self: &Shared, token: &str, renew: &mut bool) -> Result<Value> {
        let g = self.guild()?.info();
        let icon = g["icon"].as_str().map(|hash| {
            format!(
                "https://cdn.discordapp.com/icons/{}/{hash}.{}?size=1024",
                self.gid,
                if hash.starts_with("a_") { "gif" } else { "png" }
            )
        });
        let stats = self.scan(|s| Ok(s.db.stats(s.gid)?)).await?;
        let mut result = json!({"guild":merge(json!({"id":self.gid.to_string(),"name":g["name"],"icon":icon,"members":g["member_count"].as_u64().unwrap_or_default()}),json!(stats)),
        "prefix":self.app.config.prefix,"reactions":store::REACTIONS,"version":VERSION,"user":null});
        let uid = match self.viewer(token, renew).await {
            Err(Fail(StatusCode::UNAUTHORIZED, _)) => return Ok(result),
            Err(e) => return Err(e),
            Ok(v) => {
                result["user"] = self.person(&v.uid.to_string(), true).await;
                result["user"]["manager"] = v.manager.into();
                v.uid
            }
        };
        result["user"]["unread"] = self
            .scan(move |s| Ok(s.db.unread(s.gid, uid)?))
            .await?
            .into();
        result["online"] = self.online_count().into();
        Ok(result)
    }
    fn prefs(&self, uid: u64) -> Result<Value> {
        let mut prefs = json!({});
        for key in PREFS {
            prefs[key] = json!(self.db.pref(self.gid, uid, key, "on")? == "on")
        }
        Ok(prefs)
    }
    async fn read(self: &Shared, p: &[&str], q: Query, v: &Viewer) -> Result<Value> {
        let u = v.uid;
        match p {
            ["online"] => Ok(json!({"online":self.online_count()})),
            ["prefs"] => self.prefs(u),
            ["activity"] => self.activity(v).await,
            ["feed"] => self.feed(v, q).await,
            ["tags", id] => self.tag_json(&self.row(u, id, false)?, v).await,
            ["tags", id, "source"] => {
                let r = self.row(u, id, true)?;
                if r.tag.nsfw != 0 {
                    return Err(fail(404, "Ese tag no existe."));
                }
                Ok(
                    json!({"id":r.tag.id,"name":r.tag.name,"content":r.tag.content,"editable":editable(&r,v)}),
                )
            }
            ["tags", id, "render"] => {
                self.render_api(self.row(u, id, false)?, v, q.get("args"))
                    .await
            }
            ["tags", id, "comments"] => self.comments(self.row(u, id, false)?.tag.id, v).await,
            ["name", name] => {
                let db = &self.app.store;
                let missing = || fail(404, "Ese tag no existe.");
                let chain = db
                    .get(self.gid, name)
                    .and_then(|t| db.chain(&t))
                    .map_err(|_| missing())?;
                if chain.iter().any(|t| t.nsfw) {
                    return Err(missing());
                }
                self.tag_json(
                    &self.row(u, &chain.last().ok_or_else(missing)?.id, false)?,
                    v,
                )
                .await
            }
            ["people" | "search"] => self.search(u, q.get("q"), p[0] == "people").await,
            ["users", id] => self.profile(user_id(id)?, u).await,
            ["collections"] => self.collections(u, q).await,
            ["collections", id] => Ok(self
                .collection_json(&self.collection(number(id)?)?, u)
                .await),
            ["explore"] => self.explore(v, q.or("tab", "trending")).await,
            ["guess"] => self.guess(v).await,
            ["guess", "top"] => self.guess_top().await,
            _ => Err(fail(404, "404: Not Found")),
        }
    }
    async fn write(
        self: &Shared,
        method: &str,
        p: &[&str],
        v: &Viewer,
        mime: &str,
        input: Body,
    ) -> Result<Value> {
        let u = v.uid;
        let g = self.gid;
        let db = &self.db;
        match p {
            ["login-link"] => {
                self.limit(u, "login-link", 10000)?;
                let link = self.scan(move |s| Ok(s.db.create_login(g, u)?)).await?;
                Ok(json!({"url":self.link(&format!("/#login={link}"))}))
            }
            ["activity", "seen"] => {
                let data = body(input).await?;
                self.scan(move |s| {
                    s.db.mark_read(g, u, prefix(string(&data["until"]), 40))?;
                    Ok(json!({"unread":s.db.unread(g,u)?}))
                })
                .await
            }
            ["prefs"] => {
                let d = body(input).await?;
                let key = string(&d["key"]);
                if !PREFS.contains(&key) {
                    return Err(fail(400, "Preferencia desconocida."));
                }
                db.set_pref(g, u, key, if truth(&d["value"]) { "on" } else { "off" })?;
                self.prefs(u)
            }
            ["upload"] => self.upload(u, mime, input).await,
            ["preview"] => self.preview(v, body(input).await?).await,
            ["tags"] | ["tags", _] => {
                let data = if method == "DELETE" {
                    None
                } else {
                    self.unlocked(u)?;
                    Some(body(input).await?)
                };
                let tag_id = p.get(1).map(|s| s.to_string());
                let viewer = v.clone();
                self.scan(move |s| s.mutate_tag(&viewer, tag_id, data))
                    .await
            }
            ["tags", id, action] => {
                if *action == "comments" {
                    self.unlocked(u)?
                }
                if *action == "broken" {
                    self.limit(u, "broken", 2000)?
                }
                // La visibilidad y la autoría pueden cambiar mientras llega el cuerpo.
                let data = match *action {
                    "vote" | "react" | "comments" => body(input).await?,
                    _ => Value::Null,
                };
                let r = self.row(u, id, false)?;
                let t = &r.tag;
                match *action {
                    "broken" => self.broken(&r, v).await,
                    "vote" => self.vote(t, v, &data["value"]).await,
                    "view" => {
                        db.view(g, &t.id, u)?;
                        Ok(json!({"views":db.views(&t.id)?}))
                    }
                    "react" => {
                        db.react(g, &t.id, u, &field(&data, "emoji"))?;
                        let (counts, mine) = db.reactions(&t.id, u)?;
                        Ok(json!({"reactions":counts,"reacted":mine}))
                    }
                    "comments" => self.comment(t, u, &field(&data, "content")).await,
                    _ => Err(fail(404, "404: Not Found")),
                }
            }
            ["comments", id] => {
                let c = if let Ok(id) = id.parse() {
                    db.comment(id)?
                } else {
                    None
                };
                let c = c
                    .filter(|c| c.guild_id == g)
                    .ok_or_else(|| fail(404, "Ese comentario no existe."))?;
                if c.comment.user_id != u && !v.manager {
                    return Err(fail(403, "Solo puedes borrar tus comentarios."));
                }
                db.delete_comment(c.comment.id)?;
                Ok(json!({"ok":true}))
            }
            ["users", id, "follow"] => {
                let other = user_id(id)?;
                let data = body(input).await?;
                let on = data.get("on").is_none_or(truth);
                self.limit(u, "follow", 1000)?;
                db.follow(g, u, other, on)?;
                if on {
                    self.notify(other, cog::Notice::Follow(u))
                }
                Ok(json!(db.follow_info(g, other, u)?))
            }
            ["collections"] => {
                self.unlocked(u)?;
                let data = body(input).await?;
                let item = self
                    .scan(move |s| {
                        s.publish(u, || {
                            let tag = if truth(&data["tag"]) {
                                Some(s.row(u, &field(&data, "tag"), false)?)
                            } else {
                                None
                            };
                            let cid = s.db.create_collection(g, u, &field(&data, "name"))?;
                            if let Some(row) = tag {
                                s.db.toggle_item(cid, &row.tag.id)?;
                            }
                            s.collection(cid)
                        })
                    })
                    .await?;
                Ok(self.collection_json(&item, u).await)
            }
            ["collections", id] => {
                let cid = number(id)?;
                self.scan(move |s| {
                    let _guard = s.collection_changes.lock();
                    s.own_collection(cid, u)?;
                    s.db.delete_collection(cid)?;
                    Ok(json!({"ok":true}))
                })
                .await
            }
            ["collections", id, "items"] => {
                let cid = number(id)?;
                self.own_collection(cid, u)?;
                let tag = field(&body(input).await?, "tag");
                self.scan(move |s| {
                    // Eliminar sigue siendo posible durante un lock o si el tag se ocultó.
                    let _guard = s.collection_changes.lock();
                    s.own_collection(cid, u)?;
                    if s.db.has_item(cid, &tag)? {
                        return Ok(json!({"has":s.db.toggle_item(cid,&tag)?}));
                    }
                    s.publish(u, || {
                        let row = s.row(u, &tag, false)?;
                        Ok(json!({"has":s.db.toggle_item(cid,&row.tag.id)?}))
                    })
                })
                .await
            }
            ["guess", key] => self.answer(v, key, input).await,
            _ => Err(fail(404, "404: Not Found")),
        }
    }
    fn mutate_tag(&self, v: &Viewer, id: Option<String>, data: Option<Value>) -> Result<Value> {
        let g = self.gid;
        let u = v.uid;
        let db = &self.app.store;
        let Some(d) = data else {
            let r = self.row(u, id.as_deref().unwrap_or_default(), true)?;
            if !editable(&r, v) {
                return Err(fail(403, "Solo puedes borrar tus tags."));
            }
            db.transaction(|tx| {
                let current = tx.get_id(g, &r.tag.id)?;
                tx.remove(g, &current.name, u, v.manager)
            })?;
            self.changed();
            return Ok(json!({"ok":true}));
        };
        self.unlocked(u)?;
        let content = field(&d, "content");
        let check = || {
            if content.trim_matches(py::whitespace).is_empty() {
                Err(fail(400, "El tag está vacío."))
            } else {
                Ok(())
            }
        };
        let result = if let Some(id) = id {
            let row = self.row(u, &id, true)?;
            self.limit(u, "edit", 2000)?;
            if !editable(&row, v) {
                return Err(fail(
                    403,
                    "Solo puedes editar tus tags (y no si están bloqueados).",
                ));
            }
            check()?;
            let new_name = if d.get("name").is_none() {
                row.tag.name
            } else {
                field(&d, "name").trim().into()
            };
            // Resolver el nombre por ID dentro de la misma transacción que valida el guard.
            db.transaction(|tx| {
                let current = tx.get_id(g, &id)?;
                tx.edit(g, &current.name, &content, u, v.manager)?;
                if !new_name.is_empty() && new_name != current.name {
                    tx.rename(g, &current.name, &new_name, u, v.manager)?
                }
                Ok(())
            })?;
            let t = self.row(u, &id, true)?.tag;
            json!({"id":t.id,"name":t.name,"web":!traits(&content).discord})
        } else {
            self.limit(u, "create", 3000)?;
            check()?;
            let t =
                db.transaction(|tx| tx.create(g, &field(&d, "name"), &content, u, None, false))?;
            let note = RESERVED_NAMES
                .contains(&casefold(&t.name).as_ref())
                .then(|| {
                    format!(
                        "Se llama como un subcomando: en Discord úsalo con ,tag show {}.",
                        t.name
                    )
                });
            json!({"id":t.id,"name":t.name,"note":note,"web":!traits(&content).discord})
        };
        self.changed();
        Ok(result)
    }
    async fn preview(self: &Shared, v: &Viewer, d: Value) -> Result<Value> {
        self.limit(v.uid, "preview", 1000)?;
        let content = prefix(&field(&d, "content"), 20000).to_string();
        let tr = traits(&content);
        if tr.discord {
            return Ok(
                json!({"error":"Usa funciones que solo van en Discord: no saldrá en la web.","discord_only":true}),
            );
        }
        let fake = Tag {
            id: "preview".into(),
            guild_id: self.gid,
            name: if truth(&d["name"]) {
                field(&d, "name")
            } else {
                "preview".into()
            },
            name_key: String::new(),
            content,
            owner_id: OwnerId::Discord(v.uid),
            alias_of: None,
            created: String::new(),
            edited: None,
            last_used: None,
            uses: 0,
            locked: 0,
            nsfw: 0,
            imported: 0,
            source_id: None,
            source_json: String::new(),
        };
        let mut result = self
            .render(&fake, v, prefix(&field(&d, "args"), 300), false)
            .await;
        if result.get("error").is_none() {
            result["random"] = tr.random.into();
            result["args"] = tr.args.into()
        }
        Ok(result)
    }
}
