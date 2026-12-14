//! Port de tagbot/chat/tools.py y de las herramientas locales de chat/service.py.
use crate::{
    Request, first,
    history::{aged, display},
    id, list,
    media::ToolImages,
    service::Input,
    string,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{DateTime, Utc};
use regex::Regex;
use std::{
    cmp::Reverse,
    sync::{Arc, LazyLock},
};
use tagbot_ai::{
    ChatReply, calc,
    text::{speaker_line, trim},
    tools::{convert_units, random_pick, when},
};
use tagbot_app::ports::{Help, Images};
use tagbot_core::{Store, StoreResult};
use tagbot_discord::{Error, Permissions, Result, Value, messages::snowflake_time};
use tagbot_imaging::{
    SourceImage,
    images::{is_gif, sniff_image},
};

fn folded(s: &str) -> String {
    unicase::UniCase::new(s).to_folded_case()
}
fn limit(value: &Value, default: i64, min: i64, max: i64) -> usize {
    let n = match value {
        Value::Bool(true) => Some(1),
        Value::String(s) => s.trim().parse().ok(),
        _ => value.as_f64().filter(|v| *v != 0.).map(|n| n as i64),
    };
    n.unwrap_or(default).clamp(min, max) as usize
}
fn get_tag(store: &Store, g: u64, name: &str, nsfw: bool) -> StoreResult<String> {
    let tag = store.get(g, name)?;
    let chain = store.chain(&tag)?;
    let target = chain.last().unwrap_or(&tag);
    if !nsfw && chain.iter().any(|t| t.nsfw) {
        return Ok("Ese tag es NSFW y este canal no lo es: no puedo mostrarlo aquí.".into());
    }
    let (ups, downs, _) = store.vote_summary(&target.id, 0)?;
    let alias = if target.id != tag.id {
        format!(" (alias de {})", target.name)
    } else {
        String::new()
    };
    let imported = if target.imported {
        " · importado de NotSoBot"
    } else {
        ""
    };
    Ok(format!(
        "Tag: {}{alias}\nAutor: <@{}> · usos: {} · votos: {:+} ({ups}⬆️ {downs}⬇️)\nCreado: {}{imported}\nContenido (script sin ejecutar):\n{}",
        tag.name,
        target.owner_id,
        target.uses,
        ups - downs,
        first(&target.created, 10),
        trim(&target.content, 3000)
    ))
}
fn tag_rankings(store: &Store, g: u64, kind: &str, nsfw: bool) -> StoreResult<String> {
    Ok(match kind {
        "stats" => {
            let d = store.stats(g)?;
            format!(
                "Tags: {} (alias: {}, importados: {}, bloqueados: {}) · usos en total: {} · autores: {}",
                d.tags, d.aliases, d.imported, d.locked, d.uses, d.authors
            )
        }
        "most_used" => {
            let rows = store.top(g, 15)?;
            if rows.is_empty() {
                "Sin usos.".into()
            } else {
                rows.into_iter()
                    .map(|r| format!("{}: {} usos", r.name, r.uses))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        "worst_rated" | "best_rated" => {
            let rows = store.vote_ranking(g, kind == "worst_rated", nsfw)?;
            if rows.is_empty() {
                "Sin votos.".into()
            } else {
                rows.into_iter()
                    .take(15)
                    .map(|r| format!("{}: {}", r.name, r.note))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        _ => "Error: kind debe ser most_used, best_rated, worst_rated o stats.".into(),
    })
}
fn date(v: &Value) -> Option<DateTime<Utc>> {
    string(v).parse().ok()
}
impl Request<'_> {
    pub(crate) async fn run_tool(
        &self,
        name: &str,
        arguments: &str,
        input: &Input,
        reply: &mut ChatReply,
        images: &mut ToolImages,
    ) -> Result<String> {
        let Ok(args @ Value::Object(_)) = serde_json::from_str(if arguments.is_empty() {
            "{}"
        } else {
            arguments
        }) else {
            return Ok("Error: los argumentos no son un objeto JSON válido.".into());
        };
        match self.execute(name, &args, input, reply, images).await {
            Err(Error::Tag(e)) => Ok(format!("Error: {e}")),
            r => r,
        }
    }
    async fn execute(
        &self,
        name: &str,
        args: &Value,
        input: &Input,
        reply: &mut ChatReply,
        images: &mut ToolImages,
    ) -> Result<String> {
        let (app, g, nsfw) = (&self.chat.app, self.g, self.nsfw());
        Ok(match name {
            "calculator" => calc::calculate(string(&args["expression"]))?,
            "date_math" => calc::date_math(args)?,
            "current_time" => calc::current_time(string(&args["timezone"]), Utc::now()),
            "search_tags" => {
                let query = string(&args["query"]).to_owned();
                let app = app.clone();
                let hits =
                    tokio::task::spawn_blocking(move || app.store.search_tags(g, &query, nsfw, 10))
                        .await??;
                if hits.is_empty() {
                    "No hay tags que coincidan.".into()
                } else {
                    hits.iter()
                        .map(|t| format!("{}: {}", t.name, trim(&t.content, 120)))
                        .collect::<Vec<_>>()
                        .join("\n")
                }
            }
            "get_tag" => get_tag(&app.store, g, string(&args["name"]), nsfw)?,
            "tag_rankings" => {
                let kind = string(&args["kind"]).to_owned();
                let app = app.clone();
                tokio::task::spawn_blocking(move || tag_rankings(&app.store, g, &kind, nsfw))
                    .await??
            }
            "fetch_url" => {
                self.fetch_local(
                    string(&args["url"]).trim(),
                    limit(&args["max_chars"], 6000, 500, 12000),
                    reply,
                    images,
                )
                .await?
            }
            "bot_help" => self
                .ctx
                .bot
                .state::<Arc<dyn Help>>()?
                .commands_text(&self.ctx.bot, g)?,
            "convert_units" => convert_units(args)?,
            "random_pick" => random_pick(args, None)?,
            "server_info" => self.server_info(),
            "user_info" => self.user_info(string(&args["user"])).await,
            "read_channel" => self.read_channel(args).await?,
            "generate_image" => self.generate_image(args, input, reply).await?,
            _ => format!("Error: herramienta desconocida «{name}»."),
        })
    }
    fn server_info(&self) -> String {
        let Some(g) = &self.guild else {
            return "Error: esta herramienta no está disponible aquí.".into();
        };
        let info = g.info();
        let count = info["member_count"]
            .as_u64()
            .filter(|n| *n > 0)
            .map_or_else(|| "?".to_owned(), |n| n.to_string());
        let mut lines = vec![
            format!("Servidor: {}", string(&info["name"])),
            format!("Miembros: {count}"),
            format!("Creado: {}", when(Some(snowflake_time(self.g)))),
        ];
        if let Some(owner) = id(&info["owner_id"]) {
            lines.push(format!("Dueño: <@{owner}>"))
        }
        if let Some(boosts) = info["premium_subscription_count"].as_u64() {
            lines.push(format!(
                "Mejoras (boosts): {boosts} · nivel {}",
                info["premium_tier"].as_u64().unwrap_or_default()
            ))
        }
        let channels = g.channels();
        for (label, n) in [
            (
                "Canales de texto",
                channels
                    .iter()
                    .filter(|c| matches!(c["type"].as_u64(), Some(0 | 5)))
                    .count(),
            ),
            (
                "Canales de voz",
                channels.iter().filter(|c| c["type"] == 2).count(),
            ),
            ("Roles", g.role_count()),
            ("Emojis", list(&info["emojis"]).len()),
            ("Stickers", list(&info["stickers"]).len()),
        ] {
            lines.push(format!("{label}: {n}"))
        }
        if let Some(desc) = info["description"].as_str().filter(|s| !s.is_empty()) {
            lines.push(format!("Descripción: {}", first(desc, 300)))
        }
        if let Some(room) = self.room() {
            let mut line = format!("Canal actual: #{}", room["name"].as_str().unwrap_or("?"));
            if let Some(topic) = room["topic"].as_str().filter(|s| !s.is_empty()) {
                line.push_str(&format!(" — {}", first(topic, 300)))
            }
            lines.push(line)
        }
        lines.join("\n")
    }
    fn member_text(&self, user: &Value, member: &Value) -> String {
        let mut roles: Vec<_> = list(&member["roles"])
            .iter()
            .filter_map(id)
            .filter(|i| *i != self.g)
            .filter_map(|i| self.guild.as_ref()?.role(i))
            .collect();
        roles.sort_by_key(|r| {
            (
                Reverse(r["position"].as_i64().unwrap_or_default()),
                Reverse(id(&r["id"])),
            )
        });
        let mut lines = vec![
            format!(
                "Nombre: {} (usuario {}){}",
                display(user, member),
                string(&user["username"]),
                if user["bot"] == true {
                    " — es un bot"
                } else {
                    ""
                }
            ),
            format!(
                "Cuenta creada: {}",
                when(id(&user["id"]).map(snowflake_time))
            ),
        ];
        if let Some(t) = date(&member["joined_at"]) {
            lines.push(format!("Entró al servidor: {}", when(Some(t))))
        }
        if !roles.is_empty() {
            lines.push(format!(
                "Roles: {}",
                roles
                    .iter()
                    .take(10)
                    .map(|r| string(&r["name"]))
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        }
        if let Some(t) = date(&member["premium_since"]) {
            lines.push(format!("Mejora el servidor desde: {}", when(Some(t))))
        }
        lines.join("\n")
    }
    async fn user_info(&self, query: &str) -> String {
        static USER: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^(?:<@!?(\d+)>|(\d{15,21}))$").expect("patrón fijo"));
        let query = query.trim();
        if matches!(
            query.to_lowercase().as_str(),
            "" | "yo" | "me" | "mí" | "mi" | "self"
        ) {
            return self.member_text(self.ctx.author(), &self.ctx.raw["member"]);
        }
        let member = if let Some(m) = USER.captures(query) {
            if let Some(u) = m
                .get(1)
                .or_else(|| m.get(2))
                .and_then(|x| x.as_str().parse().ok())
            {
                self.ctx.bot.find_member(self.g, u).await.ok().flatten()
            } else {
                None
            }
        } else {
            let name = query.trim_start_matches('@');
            let mut found = self
                .ctx
                .bot
                .query_members(self.g, name, 5)
                .await
                .unwrap_or_default();
            let target = folded(name);
            let i = found
                .iter()
                .position(|m| {
                    folded(string(&m["user"]["username"])) == target
                        || folded(display(&m["user"], m)) == target
                })
                .unwrap_or_default();
            (!found.is_empty()).then(|| found.swap_remove(i))
        };
        match member {
            Some(m) => self.member_text(&m["user"], &m),
            None => format!(
                "No encontré a nadie llamado «{}» en el servidor.",
                first(query, 40)
            ),
        }
    }
    async fn read_channel(&self, args: &Value) -> Result<String> {
        let n = limit(&args["limit"], 40, 1, 100);
        let wanted = string(&args["channel"]).trim();
        let mut channel = self.ctx.channel_id();
        let mut room = self.room();
        if !wanted.is_empty() {
            let Some(g) = &self.guild else {
                return Ok(
                    "No tengo permiso (o no lo tiene quien pregunta) para leer ese canal.".into(),
                );
            };
            room = if let Some(key) = wanted
                .strip_prefix("<#")
                .and_then(|s| s.strip_suffix('>'))
                .and_then(|s| s.parse().ok())
            {
                g.channel(key)
                    .filter(|r| matches!(r["type"].as_u64(), Some(0 | 2 | 5 | 13)))
            } else {
                let target = folded(wanted.strip_prefix('#').unwrap_or(wanted).trim());
                g.channels()
                    .into_iter()
                    .filter(|r| {
                        matches!(r["type"].as_u64(), Some(0 | 5))
                            && folded(string(&r["name"])) == target
                    })
                    .min_by_key(|r| (r["position"].as_i64().unwrap_or_default(), id(&r["id"])))
            };
            let Some(key) = room.as_ref().and_then(|r| id(&r["id"])) else {
                return Ok(format!("No encontré el canal «{}».", first(wanted, 40)));
            };
            channel = key;
            let required = Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY;
            if !g
                .permissions(self.u, &self.ctx.raw["member"], Some(key))
                .contains(required)
                || !self.ctx.bot.bot_permissions(self.g, key).contains(required)
            {
                return Ok(
                    "No tengo permiso (o no lo tiene quien pregunta) para leer ese canal.".into(),
                );
            }
            if g.is_nsfw(key) && !self.nsfw() {
                return Ok("Ese canal es NSFW y este no: no puedo traer sus mensajes aquí.".into());
            }
        }
        let user = folded(string(&args["user"]).trim().trim_start_matches('@'));
        let contains = folded(string(&args["contains"]).trim());
        let mut remaining = if !user.is_empty() || !contains.is_empty() {
            400
        } else {
            n + 5
        };
        let mut before = if channel == self.ctx.channel_id() {
            self.ctx.message_id()
        } else {
            None
        };
        let mut lines = vec![];
        'pages: while remaining > 0 {
            let count = remaining.min(100);
            let Ok(rows) = self
                .ctx
                .bot
                .rest()
                .history(channel, count as u8, before, None)
                .await
            else {
                return Ok("No pude leer el historial de ese canal.".into());
            };
            for m in &rows {
                let Some(d) = self.describe(m)? else { continue };
                if !user.is_empty()
                    && !folded(&d.who).contains(&user)
                    && !folded(string(&m["author"]["username"])).contains(&user)
                {
                    continue;
                }
                if !contains.is_empty() && !folded(&d.text).contains(&contains) {
                    continue;
                }
                lines.push(aged(m, speaker_line(&d.who, &trim(&d.text, 300), d.bot)));
                if lines.len() >= n {
                    break 'pages;
                }
            }
            before = rows.last().and_then(|m| id(&m["id"]));
            if rows.len() < count || before.is_none() {
                break;
            }
            remaining -= count;
        }
        if lines.is_empty() {
            return Ok("No encontré mensajes que coincidan.".into());
        }
        lines.reverse();
        let name = room
            .as_ref()
            .and_then(|r| r["name"].as_str())
            .unwrap_or("?");
        Ok(format!(
            "#{name}, del más antiguo al más reciente:\n{}",
            lines.join("\n")
        ))
    }
    async fn generate_image(
        &self,
        args: &Value,
        input: &Input,
        reply: &mut ChatReply,
    ) -> Result<String> {
        let Some(cog) = self.ctx.bot.try_state::<Arc<dyn Images>>() else {
            return Ok("Error: las imágenes con IA no están activas.".into());
        };
        if !reply.files.is_empty() {
            return Ok(
                "Error: ya generaste una imagen para este mensaje (una por mensaje).".into(),
            );
        }
        let mut sources = vec![];
        if args["edit"] == true {
            // Una cuadrícula animada no sirve como original para editar.
            let urls: Vec<_> = input
                .images
                .iter()
                .enumerate()
                .filter(|(i, _)| input.notes.get(*i).is_none_or(String::is_empty))
                .map(|(i, url)| (i + 1, url.clone()))
                .collect();
            sources = tokio::task::spawn_blocking(move || {
                urls.into_iter()
                    .filter_map(|(number, url)| {
                        let data = STANDARD.decode(url.split_once(',')?.1).ok()?;
                        let mime = sniff_image(&data)?;
                        if is_gif(&data) {
                            return None;
                        }
                        let name = format!("imagen{number}.{}", mime.split_once('/')?.1);
                        Some(SourceImage {
                            data: data.into(),
                            name,
                            mime: mime.into(),
                        })
                    })
                    .take(3)
                    .collect()
            })
            .await?;
            if sources.is_empty() {
                return Ok("Error: no hay imágenes PNG, JPG o WebP adjuntas que editar.".into());
            }
        }
        let image = cog
            .chat_image(self.ctx, string(&args["prompt"]), sources)
            .await?;
        reply.files.push(("imagen.png".into(), image.data.into()));
        reply.notes.push(format!("imagen≈${:.3}", image.cost));
        Ok("Imagen generada: irá adjunta a tu respuesta.".into())
    }
}
