//! uwulock.py: comandos ocultos y plazos.
use crate::{cog, py::decimal, s, space};
use chrono::{Duration, Utc};
use regex::Regex;
use std::sync::LazyLock;
use tagbot_app::{LockChange, app, find_person};
use tagbot_discord::{
    Context, Error, Out, Permissions, Result, Value, id, json,
    messages::{self, code, notice, success},
};

pub fn parse_duration(input: &str) -> Option<i64> {
    static PART: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"([0-9]+(?:[.,][0-9]+)?)\s*([a-zA-Záí]+)").expect("patrón fijo")
    });
    let text = input
        .trim_matches(space)
        .to_lowercase()
        .replace(" y ", " ")
        .chars()
        .map(|c| if space(c) { ' ' } else { decimal(c) })
        .collect::<String>();
    let (mut pos, mut total) = (0, 0.);
    for c in PART.captures_iter(&text) {
        let m = c.get_match();
        if !text[pos..m.start()].trim().is_empty() {
            return None;
        }
        let unit = match &c[2] {
            "s" | "seg" | "segs" | "segundo" | "segundos" | "sec" => 1,
            "m" | "min" | "mins" | "minuto" | "minutos" => 60,
            "h" | "hr" | "hrs" | "hora" | "horas" => 3600,
            "d" | "dia" | "dias" | "día" | "días" => 86400,
            "w" | "sem" | "semana" | "semanas" => 604800,
            _ => return None,
        };
        total += c[1].replace(',', ".").parse::<f64>().ok()? * unit as f64;
        pos = m.end();
    }
    (total >= 1. && text[pos..].trim().is_empty()).then(|| total.min(365. * 86400.) as i64)
}
async fn reply(ctx: &Context, e: Value) -> Result {
    ctx.reply(Out::embed(e)).await?;
    Ok(())
}
pub async fn change(ctx: Context) -> Result {
    let Some(g) = ctx.guild_id() else {
        return Ok(());
    };
    let state = app(&ctx)?;
    let admin = ctx.user_id();
    if !state.is_bot_admin(admin)? {
        return Ok(());
    }
    let name = ctx.command.as_ref().ok_or(Error::Input)?.meta.name.as_str();
    let Some(person) = find_person(&ctx, s(&ctx.args["target"]), name).await? else {
        return Ok(());
    };
    let u = id(&person["id"]).ok_or(Error::Input)?;
    let main = &state.config.ai_admins;
    let own = u == admin && !main.contains(&admin);
    if name == "uwuunlock" {
        let (status, _) = state.lock_transaction(g, u, |_, old| {
            Ok(if own && old.is_some() {
                (None, LockChange::Keep)
            } else {
                (Some(old.is_some()), LockChange::Remove)
            })
        })?;
        let embed = match status {
            None => notice("Nyo puedes quitawte tu pwopio uwulock."),
            Some(true) => {
                tracing::info!("uwulock quitado a {u} en {g} por {admin}");
                success(
                    "uwulock quitado",
                    &format!("<@{u}> vuelve a escribir normal."),
                )
            }
            Some(false) => notice(&format!("<@{u}> no tenía uwulock.")),
        };
        return reply(&ctx, embed).await;
    }
    if person["bot"] == true {
        return reply(&ctx, notice("Los bots no escriben aquí.")).await;
    }
    if main.contains(&u) && !main.contains(&admin) {
        return reply(
            &ctx,
            notice("No puedes hacerle uwulock a un admin principal."),
        )
        .await;
    }
    let duration = s(&ctx.args["duration"]).trim_matches(space);
    let seconds = parse_duration(duration);
    // Comprobar el lock propio y reemplazarlo en la misma transacción que usa la tienda.
    let (new, lock) = state.lock_transaction(g, u, |_, old| {
        if own && old.is_some() {
            return Ok((None, LockChange::Keep));
        }
        let change = if !duration.is_empty() && seconds.is_none() {
            LockChange::Keep
        } else {
            LockChange::Put {
                locked_by: admin,
                expires: seconds.map(|v| Utc::now() + Duration::seconds(v)),
                mode: "uwu",
                bought: false,
            }
        };
        Ok((Some(old.is_none()), change))
    })?;
    let Some(new) = new else {
        return reply(&ctx, notice("Nyo puedes cambiawte tu pwopio uwulock.")).await;
    };
    if !duration.is_empty() && seconds.is_none() {
        return reply(
            &ctx,
            notice(&format!(
                "No entiendo el tiempo {}. Ejemplos: `10m`, `2h`, `1h30m`, `3 días`, `1 semana`.",
                code(duration)
            )),
        )
        .await;
    }
    cog(&ctx)?
        .audit
        .note_names(g, u, &person, &person["member"]);
    cog(&ctx)?.audit.save_names(state).await;
    tracing::info!(
        "uwulock a {u} en {g} por {admin} ({})",
        seconds.map_or_else(|| "sin fin".into(), |v| format!("{v} s"))
    );
    let until = if let Some(exp) = lock.and_then(|l| l.expires) {
        let t = exp.timestamp();
        format!("hasta <t:{t}:f> (<t:{t}:R>)")
    } else {
        format!(
            "hasta que alguien use {}",
            code(&format!("{}uwuunlock @persona", ctx.bot.prefix()))
        )
    };
    let mut detail = format!("Todo lo que escriba <@{u}> en este servidor saldrá en uwu {until}.");
    if let Some(guild) = ctx.bot.cache().guild(g)
        && let Some(me) = id(&ctx.bot.cache().me()["id"])
        && let Some(member) = guild.member(me)
        && !guild
            .permissions(me, &member, None)
            .contains(Permissions::MANAGE_MESSAGES | Permissions::MANAGE_WEBHOOKS)
    {
        detail.push_str("\n\n⚠️ No tengo **Gestionar mensajes** y **Gestionar webhooks** en todo el servidor: solo funciona en los canales que me los den.");
    }
    reply(
        &ctx,
        success(if new { "uwulock" } else { "uwulock cambiado" }, &detail),
    )
    .await
}

pub async fn locks(ctx: Context) -> Result {
    let Some(g) = ctx.guild_id() else {
        return Ok(());
    };
    let state = app(&ctx)?.clone();
    if !state.is_bot_admin(ctx.user_id())? {
        return Ok(());
    }
    let lines = tokio::task::spawn_blocking(move || -> Result<_> {
        let mut lines = Vec::new();
        for row in state.store.uwu_locks(Some(g))? {
            let Some(lock) = state.lock(g, row.user_id)? else {
                continue;
            };
            let until = lock.expires.map_or_else(
                || "sin fin".into(),
                |exp| format!("acaba <t:{}:R>", exp.timestamp()),
            );
            let kind = if lock.mode == "mock" {
                "mocklock"
            } else {
                "uwulock"
            };
            let how = if lock.bought { "comprado por" } else { "por" };
            lines.push(format!(
                "<@{}> · {kind} · {until} · {how} <@{}>",
                row.user_id, row.locked_by
            ));
        }
        Ok(lines)
    })
    .await??;
    let mut e = if lines.is_empty() {
        messages::notice("Nadie tiene uwulock aquí.")
    } else {
        notice(&format!(
            "{}\n\n{} lo quita.",
            lines[..lines.len().min(50)].join("\n"),
            code(&format!("{}uwuunlock @persona", ctx.bot.prefix()))
        ))
    };
    e["title"] = if lines.is_empty() {
        json!("uwulocks")
    } else {
        json!(format!("uwulocks ({})", lines.len()))
    };
    reply(&ctx, e).await
}

pub async fn channels(ctx: Context) -> Result {
    let Some(g) = ctx.guild_id() else {
        return Ok(());
    };
    let state = app(&ctx)?;
    if !state.is_bot_admin(ctx.user_id())? {
        return Ok(());
    }
    let name = ctx.command.as_ref().ok_or(Error::Input)?.meta.name.as_str();
    let numbers = name == "uwudetext";
    let service = cog(&ctx)?.clone();
    let Some(c) = id(&ctx.args["channel"]["id"]) else {
        let channels = if numbers {
            service.numbers.of(g)
        } else {
            service.delisted.of(g)
        };
        let mut e = notice(&if channels.is_empty() {
            "Ningún canal.".into()
        } else {
            let lines = channels.iter().map(|c| format!("<#{c}>"));
            lines.take(50).collect::<Vec<_>>().join("\n")
        });
        e["title"] = json!(format!("{name} ({})", channels.len()));
        return reply(&ctx, e).await;
    };
    let store = state.store.clone();
    let added = tokio::task::spawn_blocking(move || {
        let list = if numbers {
            &service.numbers
        } else {
            &service.delisted
        };
        list.toggle(&store, g, c)
    })
    .await??;
    tracing::info!("{name} en {c} de {g} por {}: {added}", ctx.user_id());
    let detail = match (numbers, added) {
        (false, true) => format!("El uwulock no se aplica en <#{c}>."),
        (false, false) => format!("El uwulock vuelve a aplicarse en <#{c}>."),
        (true, true) => format!("Los números del 1 al 500 no se tocan en <#{c}>."),
        (true, false) => format!("El uwulock vuelve a cambiar los números en <#{c}>."),
    };
    reply(&ctx, success(name, &detail)).await
}
