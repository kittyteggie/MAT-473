//! Comandos de tagbot/tags.py y registro de sus vistas.
mod feed;
mod guess;
mod info;
mod lists;
mod media;
mod render;
mod votes;
mod write;

use std::{sync::Arc, time::Duration};
use tagbot_app::{App, TagServices, app, ports::Help, views::is_manager};
use tagbot_core::{Tag, importer::MAX_IMPORT_BYTES};
use tagbot_discord::{
    Builder, Command, Context, Error, File, Out, Result, TagError, Value, id, json,
    messages::{self, code, discord_time, notice, success, user_data},
    ui::View,
};
use tagbot_engine::{Engine, unsupported_functions};
use tokio::task::spawn_blocking;

const QUICK: Duration = Duration::from_millis(1500);

pub fn install(b: &mut Builder, state: &Arc<App>) -> Result {
    b.command(Command::port("tag", show)?);
    b.command(Command::port("tag show", show)?.autocomplete(lists::autocomplete));
    b.command(Command::port("tag create", write::create)?);
    b.command(Command::port("tag edit", write::edit)?.autocomplete(lists::autocomplete));
    b.command(Command::port("tag append", write::append)?);
    b.command(Command::port("tag remove", write::remove)?.autocomplete(lists::autocomplete));
    b.command(Command::port("tag raw", info::raw)?.autocomplete(lists::autocomplete));
    // La consulta a Discord del autor ausente y los recorridos de SQLite pueden
    // superar el plazo. La primera confirmación fija la visibilidad del resultado.
    for mut cmd in [
        Command::port("tag info", info::info)?.autocomplete(lists::autocomplete),
        Command::port("tag list", lists::list_tags)?,
        Command::port("tag search", lists::search)?,
        Command::port("tag export", export_file)?,
    ] {
        cmd.defer_ephemeral = false;
        b.command(cmd);
    }
    b.command(Command::port("tag import", import_file)?);
    b.command(Command::port("about", about)?);
    b.command(Command::port("Guardar como tag", write::save_as_tag)?);
    for mut cmd in [
        Command::port("tag random", feed::random_tag)?,
        Command::port("guess", guess::guess)?,
    ] {
        cmd.defer_after = QUICK;
        cmd.defer_ephemeral = false;
        b.command(cmd);
    }
    feed::install(b);
    votes::install(b)?;
    b.dynamic_item(
        r"feed:(previous|another|up|down)",
        View::persistent(feed::expired),
    )?;
    if state.config.database_path != ":memory:" {
        media::install(b);
    }
    Ok(())
}

// Una vista ya tiene el ID interno. No sustituir un tag borrado por otro
// que coincida solo por el identificador de origen de una importación.
fn exact_tag(
    store: &tagbot_core::Store<impl tagbot_core::storage::Access>,
    guild: u64,
    id: &str,
) -> tagbot_core::StoreResult<Tag> {
    let tag = store.get_id(guild, id)?;
    if tag.id != id {
        return Err(TagError::new("Ese tag ya no existe.").into());
    }
    Ok(tag)
}
fn scope(ctx: &Context) -> Result<u64> {
    ctx.guild_id().ok_or(Error::GuildOnly)
}
fn name(ctx: &Context) -> Result<&str> {
    ctx.args["name"].as_str().ok_or(Error::Input)
}
fn string(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn selected(ctx: &Context) -> Result<&str> {
    ctx.values()
        .first()
        .and_then(Value::as_str)
        .ok_or(Error::Input)
}
fn shorten(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or(s, |(i, _)| &s[..i])
}
fn number(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut s = String::new();
    if n < 0 {
        s.push('-')
    }
    for (i, c) in digits.chars().enumerate() {
        if i != 0 && (digits.len() - i).is_multiple_of(3) {
            s.push(',')
        }
        s.push(c)
    }
    s
}
fn information(rows: &[(&str, String)], title: &str) -> String {
    messages::information(
        &rows
            .iter()
            .map(|(k, v)| (*k, v.as_str()))
            .collect::<Vec<_>>(),
        title,
    )
}
async fn reply_view(ctx: &Context, out: Out, view: View) -> Result {
    let sent = ctx.reply(out).await?;
    ctx.bot
        .attach(id(&sent["id"]).ok_or(Error::Http(0, 0))?, view);
    Ok(())
}
fn used(ctx: &Context, tags: &[Tag]) -> Result {
    let store = &app(ctx)?.store;
    if let [tag] = tags {
        store.used(&[tag])?;
    } else {
        store.used(&tags.iter().collect::<Vec<_>>())?;
    }
    Ok(())
}
async fn show(ctx: Context) -> Result {
    let Some(name) = ctx.args["name"].as_str() else {
        let help = ctx.bot.state::<Arc<dyn Help>>()?;
        ctx.reply(Out::embed(help.help_embed(
            &ctx.bot,
            ctx.guild_id(),
            "tags",
        )?))
        .await?;
        return Ok(());
    };
    let rendered = render::render_tag(&ctx, name, string(&ctx.args["arguments"]), None).await?;
    let controls = votes::vote_view(&app(&ctx)?.store, &rendered.target)?;
    ctx.reply(rendered.out.components(controls)).await?;
    used(&ctx, &rendered.used)
}

async fn about(ctx: Context) -> Result {
    let state = app(&ctx)?;
    let latency = ctx.bot.latency();
    let chat = &state.config.chat;
    let mut rows = vec![
        ("Versión", code(env!("CARGO_PKG_VERSION"))),
        (
            "Latencia",
            if latency.is_zero() {
                "—".into()
            } else {
                format!("{:.0} ms", latency.as_secs_f64() * 1000.)
            },
        ),
        (
            "Activo desde",
            discord_time(&state.started_at.to_rfc3339(), "R"),
        ),
        ("Prefijo", code(ctx.bot.prefix())),
        ("Servidores", number(ctx.bot.cache().guilds().len() as i64)),
        (
            "Chat IA",
            if chat.enabled() {
                code(&chat.model) + if chat.web_search { " · buscador" } else { "" }
            } else {
                "sin configurar".into()
            },
        ),
    ];
    if let Some(g) = ctx.guild_id() {
        let store = state.store.clone();
        let stats = spawn_blocking(move || store.stats(g)).await??;
        rows.extend([
            ("Tags aquí", number(stats.tags)),
            ("Usos aquí", number(stats.uses)),
        ]);
    }
    rows.push(("Librerías", "Twilight 0.18 · Rust".into()));
    let mut embed = notice(&information(&rows, "Bot"));
    embed["title"] = json!("Sistema de tags");
    let me = user_data(&ctx.bot.cache().me(), &Value::Null, None);
    embed["author"] = json!({"name":me["tag"],"icon_url":me["avatar"]});
    ctx.reply(Out::embed(embed)).await?;
    Ok(())
}
fn require_manager(ctx: &Context) -> Result<u64> {
    let g = scope(ctx)?;
    if !is_manager(ctx) {
        return Err(Error::MissingPermissions);
    }
    Ok(g)
}
async fn import_file(ctx: Context) -> Result {
    let g = require_manager(&ctx)?;
    let file = &ctx.args["file"];
    if file["size"].as_u64().unwrap_or_default() > MAX_IMPORT_BYTES as u64 {
        return Err(TagError::new("El archivo supera el límite de 8 MiB.").into());
    }
    ctx.defer(true).await?;
    let url = file["url"].as_str().ok_or(Error::MissingAttachment)?;
    let bytes = TagServices::new(&ctx)?
        .download(url, &mut Engine::default(), MAX_IMPORT_BYTES)
        .await
        .map_err(|e| {
            if e.kind == tagbot_core::errors::Kind::DownloadTooLarge {
                TagError::new("El archivo supera el límite de 8 MiB.")
            } else {
                e
            }
        })?;
    let state = app(&ctx)?.clone();
    let user = ctx.user_id();
    let replace = ctx.args["replace"] == true;
    let out = spawn_blocking(move || -> Result<Out> {
        let mut report = state.import_tags(&bytes.data, g, user, replace)?;
        for tag in state.store.all(g)?.into_iter().filter(|t| t.imported) {
            let pending = unsupported_functions(&tag.content);
            if !pending.is_empty() {
                report.warnings.push(format!(
                    "«{}»: funciones pendientes de adaptación: {}",
                    tag.name,
                    pending.join(", ")
                ));
            }
        }
        let mut text = report.summary() + " Los tags importados mostrarán «old» al pie.";
        let mut out = Out::default().ephemeral();
        if !report.warnings.is_empty() {
            text.push_str(
                "\nRevisa el informe adjunto para los alias omitidos y la compatibilidad.",
            );
            out = out.file(File::new(
                "informe-importacion.txt",
                report.warnings.join("\n").into_bytes(),
            ));
        }
        out.body["embeds"] = json!([success("Importación terminada", &text)]);
        Ok(out)
    })
    .await??;
    ctx.reply(out).await?;
    Ok(())
}
async fn export_file(ctx: Context) -> Result {
    let g = require_manager(&ctx)?;
    let store = app(&ctx)?.store.clone();
    let file = spawn_blocking(move || -> Result<_> {
        Ok(File::new(
            format!("tags-exported-{g}.json"),
            store.export(g)?,
        ))
    })
    .await??;
    ctx.reply(Out::default().file(file)).await?;
    Ok(())
}
