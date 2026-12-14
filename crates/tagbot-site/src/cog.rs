//! web/__init__.py: enlace privado, avisos y resumen semanal.
use super::*;
use chrono::{DateTime, Datelike, Timelike, Utc, Weekday};
use tagbot_discord::ui;
use tagbot_discord::{Context, Error, Out, TagError};
pub(super) enum Notice {
    Follow(u64),
    Milestone {
        tag: String,
        score: i64,
    },
    Comment {
        author: u64,
        tag: String,
        content: String,
        mention: bool,
    },
}
const WEEKLY_KEY: &str = "web_weekly_channel";
const WEEKLY_DONE: &str = "web_weekly_done";
const OFF: [&str; 4] = ["off", "no", "desactivar", "apagar"];
fn link(embed: Value, url: &str, label: &str, emoji: &str) -> Out {
    let mut button = ui::link(url, label);
    button["emoji"] = json!({"name":emoji});
    Out::embed(embed).components(vec![ui::row(vec![button])])
}
fn escape(s: &str) -> String {
    static MARKDOWN: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r#"(?m)(<[^: >]+:/[^ >]+>|(?:https?|steam)://[^\s<]+[^<.,:;"'\]\s])|[_\\~|*`]|^>(?:>>)?\s|\[.+\]\(.+\)|^#{1,3}|^\s*-"#,
        )
    });
    MARKDOWN
        .replace_all(s, |c: &regex::Captures<'_>| {
            if c.get(1).is_some() {
                c[0].to_owned()
            } else {
                format!("\\{}", &c[0])
            }
        })
        .into_owned()
}
fn notifications(
    db: &WebStore,
    g: u64,
    u: u64,
    value: &str,
    prefix: &str,
) -> tagbot_discord::Result<Value> {
    let words: Vec<_> = value.split_whitespace().collect();
    let invalid = || {
        TagError::new(format!(
            "Usa {prefix}web avisos on/off para todos, o elige un tipo: {prefix}web avisos comentarios/menciones/votos/seguidores on/off."
        ))
    };
    let kind = match words.as_slice() {
        [_] => "notify_all",
        ["comentarios" | "comentario", _] => "notify_comments",
        ["menciones" | "mencion" | "mención", _] => "notify_mentions",
        ["votos" | "puntos", _] => "notify_votes",
        ["seguidores" | "seguidor", _] => "notify_follows",
        _ => return Err(invalid().into()),
    };
    let state = match words.last().copied() {
        Some("on" | "si" | "sí" | "activar" | "activo" | "yes") => "on",
        Some(k) if OFF.contains(&k) => "off",
        _ => return Err(invalid().into()),
    };
    let set = |k, s| db.set_pref(g, u, k, s).map_err(Error::internal);
    let enabled = |k| {
        db.pref(g, u, k, "on")
            .map(|s| s == "on")
            .map_err(Error::internal)
    };
    set(kind, state)?;
    if state == "on" && kind != "notify_all" {
        set("notify_all", "on")?
    }
    let labels = ["comentarios", "menciones", "votos", "seguidores"];
    let mut active = vec![];
    for (&key, label) in PREFS[1..].iter().zip(labels) {
        if enabled(key)? {
            active.push(label)
        }
    }
    if kind == "notify_all" && state == "on" && active.is_empty() {
        for key in &PREFS[1..] {
            set(key, "on")?
        }
        active = labels.to_vec();
    }
    let text = if !enabled("notify_all")? || active.is_empty() {
        "No te mandaré avisos de la web por MD.".into()
    } else {
        format!("Te avisaré por MD de: {}.", active.join(", "))
    };
    Ok(messages::success("Avisos de mika.onl", &text))
}
// El tracker no impide nuevos trabajos al cerrarse. Registrar primero el
// permiso para que la comprobación y la entrada no dejen un hueco al cierre.
async fn session_work<T: Send + 'static>(
    ctx: &Context,
    f: impl FnOnce() -> store::Result<T> + Send + 'static,
) -> tagbot_discord::Result<T> {
    let tasks = &ctx.bot.state::<CommandWorkers>()?.0;
    let worker = tasks.token();
    if tasks.is_closed() {
        return Err(TagError::new("El bot se está desconectando.").into());
    }
    tokio::task::spawn_blocking(move || {
        let _worker = worker;
        f()
    })
    .await?
    .map_err(Error::internal)
}

pub(super) async fn web(ctx: Context) -> tagbot_discord::Result {
    let app = tagbot_app::app(&ctx)?;
    let cfg = &app.config.web;
    let g = ctx.guild_id().ok_or(Error::GuildOnly)?;
    let u = ctx.user_id();
    if Some(g) != cfg.guild_id {
        return Err(TagError::new("La web solo está conectada al servidor principal.").into());
    }
    let db = ctx.bot.state::<WebStore>()?;
    let value = string(&ctx.args["value"]).trim();
    let out = match string(&ctx.args["action"]).to_lowercase().as_str() {
        "salir" | "logout" | "cerrar" => {
            let db = db.clone();
            let n = session_work(&ctx, move || db.end_sessions(g, u)).await?;
            Out::embed(messages::success(
                "Sesiones cerradas",
                &format!("Se cerraron {n} sesiones."),
            ))
            .ephemeral()
        }
        "avisos" | "notificaciones" => Out::embed(notifications(
            db,
            g,
            u,
            &value.to_lowercase(),
            &app.config.prefix,
        )?)
        .ephemeral(),
        "semanal" | "weekly" => {
            if !ctx.guild_permissions().contains(Permissions::MANAGE_GUILD) {
                return Err(TagError::new("Necesitas el permiso «Gestionar servidor».").into());
            }
            if OFF.contains(&value.to_lowercase().as_str()) {
                app.store.set_setting(g, WEEKLY_KEY, "")?;
                Out::embed(messages::success("Resumen semanal desactivado", ""))
            } else {
                static CHANNEL: LazyLock<Regex> = LazyLock::new(|| pattern(r"<#([0-9]+)>"));
                let guild = ctx.bot.cache().guild(g).ok_or(Error::GuildOnly)?;
                let channel = CHANNEL
                    .captures_iter(string(&ctx.message()["content"]))
                    .filter_map(|m| m[1].parse().ok())
                    .chain(value.trim_matches(['<', '#', '>']).parse::<u64>().ok())
                    .find(|&id| guild.channel(id).is_some())
                    .unwrap_or(ctx.channel_id());
                app.store.set_setting(g, WEEKLY_KEY, &channel.to_string())?;
                Out::embed(messages::success(
                    "Resumen semanal activado",
                    &format!(
                        "Cada lunes a las 18:00 UTC publicaré en <#{channel}> los 5 reels con más actividad de la semana. El primero gana la insignia 🏆."
                    ),
                ))
            }
        }
        _ => {
            let db = db.clone();
            let token = session_work(&ctx, move || db.create_login(g, u)).await?;
            let url = format!("{}/#login={token}", cfg.url.trim_end_matches('/'));
            let embed = messages::notice(&format!(
                "Tu enlace para entrar en {}. Es personal, de un solo uso y caduca en {} minutos: no lo compartas.",
                cfg.url.rsplit("//").next().unwrap_or_default(),
                store::LOGIN_MINUTES
            ));
            let private = link(embed, &url, "Entrar en mika.onl", "🎞️");
            if ctx.is_interaction() {
                private.ephemeral()
            } else {
                ctx.dm(u,private).await.map_err(|_|TagError::new("No te puedo escribir por MD. Ábrelos o usa /web (la respuesta solo la ves tú)."))?;
                Out::embed(messages::notice("Te mandé el enlace por MD. 📬"))
            }
        }
    };
    ctx.send(out).await?;
    Ok(())
}
impl Site {
    pub(super) fn notify(self: &Shared, owner: u64, notice: Notice) {
        let site = self.clone();
        self.spawn(async move {
            if let Err(e) = site.send_notice(owner, notice).await {
                tracing::debug!("No se pudo enviar un aviso de la web a {owner}: {e}")
            }
        })
    }
    async fn send_notice(&self, owner: u64, n: Notice) -> anyhow::Result<()> {
        let (pref, key) = match &n {
            Notice::Comment { tag, mention, .. } => (
                if *mention {
                    "notify_mentions"
                } else {
                    "notify_comments"
                },
                tag.clone(),
            ),
            Notice::Milestone { tag, .. } => ("notify_votes", tag.clone()),
            Notice::Follow(u) => ("notify_follows", u.to_string()),
        };
        for k in ["notify_all", pref] {
            if self.db.pref(self.gid, owner, k, "on")? == "off" {
                return Ok(());
            }
        }
        {
            let mut recent = self.recent.lock();
            let key = (owner, format!("{pref}:{key}"));
            if recent.get(&key).is_some_and(|t| *t > Instant::now()) {
                return Ok(());
            }
            if recent.len() > 5000 {
                recent.clear()
            }
            recent.insert(key, Instant::now() + Duration::from_secs(600));
        }
        if self.guild().is_err() || self.member(owner).await.is_none() {
            return Ok(());
        }
        let (title, text, url, label) = match n {
            Notice::Comment {
                author,
                tag,
                content,
                mention,
            } => {
                let author = self.person(&author.to_string(), true).await;
                let verb = if mention {
                    "te mencionó en el tag"
                } else {
                    "comentó en tu tag"
                };
                let text = if content.chars().nth(300).is_some() {
                    format!("{}…", prefix(&content, 299))
                } else {
                    content
                };
                (
                    format!("💬 {} {verb} {tag}", string(&author["name"])),
                    format!("«{text}»"),
                    self.tag_link(&tag),
                    "Ver el comentario",
                )
            }
            Notice::Follow(author) => {
                let p = self.person(&author.to_string(), true).await;
                (
                    "👤 Nuevo seguidor".into(),
                    format!("{} empezó a seguirte en mika.onl.", string(&p["name"])),
                    self.link(&format!("/u/{author}")),
                    "Ver su perfil",
                )
            }
            Notice::Milestone { tag, score } => (
                "⭐ ¡Tu tag está gustando!".into(),
                format!(
                    "Tu tag **{}** llegó a **{score}** puntos en mika.onl. 🎉",
                    escape(&tag)
                ),
                self.tag_link(&tag),
                "Ver el tag",
            ),
        };
        let mut embed = messages::notice(&text);
        embed["title"] = title.into();
        embed["footer"] = json!({"text":format!("Elige qué avisos recibes en mika.onl → Ajustes o con {}web avisos",self.app.config.prefix)});
        self.bot
            .context("WEB", json!({}))
            .dm(owner, link(embed, &url, label, "🔗"))
            .await?;
        Ok(())
    }
    pub(super) async fn weekly_loop(self: Shared) {
        loop {
            if let Err(e) = self.weekly(Utc::now()).await {
                tracing::warn!("No se pudo publicar el resumen semanal: {e:?}")
            }
            sleep(Duration::from_secs(1800)).await;
        }
    }
    pub(super) async fn weekly(self: &Shared, now: DateTime<Utc>) -> Result<()> {
        if now.weekday() != Weekday::Mon || now.hour() < 18 {
            return Ok(());
        }
        let Ok(guild) = self.guild() else {
            return Ok(());
        };
        let week = now.format("%G-W%V").to_string();
        let store = &self.app.store;
        if store.setting(self.gid, WEEKLY_DONE, "")? == week {
            return Ok(());
        }
        let Ok(channel) = store.setting(self.gid, WEEKLY_KEY, "")?.parse() else {
            return Ok(());
        };
        if guild.channel(channel).is_none() {
            return Ok(());
        }
        let rows: Vec<_> = self
            .scan(|s| {
                let ids = s.db.trending(s.gid, 7, 40, 0, "")?;
                Ok(s.db
                    .tags(s.gid, &ids, 0)?
                    .into_iter()
                    .filter(feed::shown)
                    .take(5)
                    .collect())
            })
            .await?;
        let Some(first) = rows.first() else {
            return Ok(());
        };
        let lines = join_all(rows.iter().zip(["🥇", "🥈", "🥉", "4.", "5."]).map(
            |(r, medal)| async move {
                let p = self.person(&r.tag.owner_id.to_string(), true).await;
                format!(
                    "{medal} [{}]({}) de {} · {:+} puntos",
                    escape(&r.tag.name),
                    self.tag_link(&r.tag.name),
                    string(&p["name"]),
                    r.ups - r.downs
                )
            },
        ))
        .await;
        let mut embed = messages::notice(&lines.join("\n"));
        embed["title"] = json!("🏆 Los reels de la semana en mika.onl");
        embed["footer"] = json!({"text":"Vota y comenta en mika.onl · entra con ,web"});
        self.bot
            .context("WEB", json!({}))
            .channel_send(
                channel,
                link(embed, &self.app.config.web.url, "Abrir mika.onl", "🎞️"),
            )
            .await
            .map_err(internal)?;
        if let OwnerId::Discord(owner) = first.tag.owner_id {
            self.db.award(self.gid, &week, owner, &first.tag.id)?;
        }
        store.set_setting(self.gid, WEEKLY_DONE, &week)?;
        Ok(())
    }
}
