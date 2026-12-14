//! tagbot/aiadmin.py: administración principal y delegada.
use std::sync::Arc;
use tagbot_app::{App, app, find_person, ports::AgentControl};
use tagbot_discord::{
    Builder, Command, Context, Error, Out, Result, Value, id, json,
    messages::{code, discord_time, notice, success},
};

pub fn install(b: &mut Builder) -> Result {
    for name in [
        "aiban",
        "aiunban",
        "aibans",
        "admin",
        "admin add",
        "admin remove",
        "admin list",
        "admins",
    ] {
        let mut cmd = Command::port(name, move |ctx| admin(ctx, name))?;
        // No revelar el comando por un error de comillas antes del control de administrador.
        if let Some(target) = cmd.meta.params.first_mut() {
            target.backtrack = true;
        }
        b.command(cmd);
    }
    Ok(())
}

pub(crate) fn titled(title: &str, body: &str) -> Value {
    let mut embed = notice(body);
    embed["title"] = json!(title);
    embed
}

async fn admin(ctx: Context, name: &'static str) -> Result {
    let state = app(&ctx)?;
    let owner = ctx.user_id();
    if !state.config.ai_admins.contains(&owner) {
        return Ok(());
    }
    let prefix = ctx.bot.prefix();
    let cmd = |s: &str| code(&format!("{prefix}{s}"));
    let store = &state.store;
    let embed = match name {
        "admin" => titled(
            "Admins del bot",
            &format!(
                "{} la hace admin del bot (puede usar {}).\n{} se lo quita.\n{} enseña quién lo es.",
                cmd("admin add @persona"),
                cmd("uwulock"),
                cmd("admin remove @persona"),
                cmd("admin list")
            ),
        ),
        "admin list" | "admins" | "aibans" => {
            let state = state.clone();
            tokio::task::spawn_blocking(move || listing(&state, name)).await??
        }
        _ => {
            let target = ctx.args["target"].as_str().unwrap_or_default();
            let Some(person) = find_person(&ctx, target, name).await? else {
                return Ok(());
            };
            let user = id(&person["id"]).ok_or(Error::Input)?;
            let bot = person["bot"] == true;
            let principal = state.config.ai_admins.contains(&user);
            match name {
                "aiban" if principal => {
                    notice("No puedes quitarle la IA a un administrador de la IA.")
                }
                "aiban" if bot => notice("Los bots no usan la IA."),
                "aiban" => {
                    let reason = ctx.args["reason"].as_str().unwrap_or_default().trim();
                    let new = store.ai_ban(user, owner, reason)?;
                    ctx.bot
                        .state::<Arc<dyn AgentControl>>()?
                        .interrupt_user(user)
                        .await;
                    tracing::info!("IA quitada a {user} por {owner}");
                    let mut detail =
                        format!("<@{user}> ya no puede usar la IA en ningún servidor.");
                    if !new {
                        detail =
                            format!("<@{user}> ya no tenía acceso a la IA (motivo actualizado).")
                    } else if !reason.is_empty() {
                        detail.push_str("\nMotivo: ");
                        detail.extend(reason.chars().take(300))
                    }
                    success("IA bloqueada", &detail)
                }
                "aiunban" if store.ai_unban(user)? => {
                    tracing::info!("IA devuelta a {user} por {owner}");
                    success(
                        "IA desbloqueada",
                        &format!("<@{user}> puede volver a usar la IA."),
                    )
                }
                "aiunban" => notice(&format!("<@{user}> no estaba bloqueado.")),
                "admin add" if bot => notice("Un bot no puede ser admin."),
                "admin add" if principal => notice(&format!("<@{user}> ya es admin principal.")),
                "admin add" if !store.bot_admin_add(user, owner)? => {
                    notice(&format!("<@{user}> ya era admin del bot."))
                }
                "admin add" => {
                    tracing::info!("Admin del bot: {user} (por {owner})");
                    success(
                        "Admin añadido",
                        &format!("<@{user}> ya puede usar {}.", cmd("uwulock")),
                    )
                }
                "admin remove" if store.bot_admin_remove(user)? => {
                    tracing::info!("Ya no es admin del bot: {user} (por {owner})");
                    success(
                        "Admin quitado",
                        &format!("<@{user}> ya no es admin del bot."),
                    )
                }
                _ => notice(&format!("<@{user}> no era admin del bot.")),
            }
        }
    };
    ctx.reply(Out::embed(embed)).await?;
    Ok(())
}

fn listing(state: &App, name: &str) -> Result<Value> {
    if name != "aibans" {
        let mut lines = state
            .config
            .ai_admins
            .iter()
            .map(|u| format!("<@{u}> · principal"))
            .collect::<Vec<_>>();
        for r in state.store.bot_admins()? {
            lines.push(format!(
                "<@{}> · desde {}",
                r.user_id,
                discord_time(&r.created, "R")
            ));
        }
        let title = format!("Admins del bot ({})", lines.len());
        return Ok(titled(
            &title,
            &if lines.is_empty() {
                "Nadie.".into()
            } else {
                lines.join("\n")
            },
        ));
    }
    let rows = state.store.ai_bans()?;
    if rows.is_empty() {
        return Ok(titled("Bloqueos de IA", "Nadie tiene la IA bloqueada."));
    }
    let mut lines = vec![];
    for r in rows.iter().take(50) {
        let mut line = format!("<@{}> · {}", r.user_id, discord_time(&r.created, "R"));
        if !r.reason.is_empty() {
            line.push_str(" · ");
            line.extend(r.reason.chars().take(80))
        }
        lines.push(line);
    }
    if rows.len() > 50 {
        lines.push(format!("…y {} más.", rows.len() - 50));
    }
    let footer = code(&format!("{}aiunban @persona", state.config.prefix));
    Ok(titled(
        &format!("Bloqueos de IA ({})", rows.len()),
        &format!("{}\n\n{footer} lo quita.", lines.join("\n")),
    ))
}
