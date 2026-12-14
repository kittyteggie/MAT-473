//! tagbot/bot.py y __main__.py: montaje determinista y comprobación previa a sincronizar.
use std::sync::Arc;
use tagbot_app::{App, Config, load_config};
use tagbot_core::config::Env;
use tagbot_discord::{Bot, Builder, COMMANDS, Error, Result, SLASH};

pub fn settings(env: &Env) -> anyhow::Result<(String, Config)> {
    let token = env.text("DISCORD_TOKEN", "");
    anyhow::ensure!(
        !token.is_empty(),
        "Falta DISCORD_TOKEN. Copia .env.example a .env y configura el token del bot."
    );
    Ok((token, load_config(env)?))
}

pub fn web_enabled(state: &App) -> bool {
    state.config.web.enabled && state.config.web.guild_id.is_some()
}

pub fn assemble(state: &Arc<App>) -> Result<Builder> {
    let mut b = state.builder();
    tagbot_tags::install(&mut b, state)?;
    tagbot_chat::install(&mut b, state)?;
    tagbot_visual::install(&mut b, state)?;
    tagbot_agent::install(&mut b, state)?;
    tagbot_uwulock::install(&mut b, state)?;
    tagbot_community::install(&mut b, state)?;
    if web_enabled(state) {
        tagbot_site::install(&mut b, state)?;
    }
    Ok(b)
}

// Un catálogo incompleto borraría comandos remotos al sincronizar. Comprobar también los
// comandos que solo se usan con prefijo y las interfaces de las demás funciones.
pub fn verify(bot: &Bot, web: bool) -> Result {
    tagbot_app::check_features(bot)?;
    let mut count = 0;
    for expected in COMMANDS.iter().filter(|m| web || m.name != "web") {
        count += 1;
        let name = &expected.name;
        let cmd = bot
            .get_command(name)
            .ok_or_else(|| Error::internal(format!("Falta el comando {name}")))?;
        let m = &cmd.meta;
        if m.name != *name
            || m.cog != expected.cog
            || m.aliases != expected.aliases
            || m.hidden != expected.hidden
            || m.guild_only != (expected.guild_only || expected.cog == "Media")
            || m.manage_guild != expected.manage_guild
            || m.cooldown != expected.cooldown
            || m.dynamic != expected.dynamic
            || m.signature != expected.signature
        {
            return Err(Error::internal(format!(
                "No coincide la definición de {name}"
            )));
        }
        for alias in &m.aliases {
            let alias = match name.split_once(' ') {
                Some((group, _)) => format!("{group} {alias}"),
                None => alias.clone(),
            };
            if bot
                .get_command(&alias)
                .is_none_or(|other| other.meta.name != *name)
            {
                return Err(Error::internal(format!("No coincide el alias {alias}")));
            }
        }
    }
    if bot.commands().count() != count
        || !bot
            .slash_json()
            .iter()
            .eq(SLASH.iter().filter(|s| web || s["name"] != "web"))
    {
        return Err(Error::internal(
            "El catálogo de comandos de Discord está incompleto.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tagbot_discord::testkit::*;
    #[tokio::test]
    async fn assembly() -> anyhow::Result<()> {
        for (enabled, guild_id) in [(false, Some(200)), (true, None), (true, Some(200))] {
            let mut cfg = Config::default();
            cfg.web.enabled = enabled;
            cfg.web.guild_id = guild_id;
            cfg.agent.daily_limit = 3;
            let state = App::memory(cfg)?;
            let web = web_enabled(&state);
            let (bot, _) = assemble(&state)?.test()?;
            verify(&bot, web)?;
            assert_eq!(bot.commands().count(), COMMANDS.len() - usize::from(!web));
            assert_eq!(bot.slash_json().len(), SLASH.len() - usize::from(!web));
            {
                use tagbot_app::ports::Help;
                let help = bot
                    .state::<Arc<dyn Help>>()?
                    .help_embed(&bot, Some(200), "ia")?;
                let body = help["description"].as_str().unwrap();
                assert!(
                    body.contains(",agent tarea") && body.contains("3 tareas del agente"),
                    "{body}"
                );
                assert!(tagbot_discord::messages::embed_len(&help) <= 6000);
            }
            bot.shutdown().await;
        }
        Ok(())
    }

    #[tokio::test]
    async fn partial_build_cannot_sync() -> anyhow::Result<()> {
        let state = App::memory(Config::default())?;
        let mut builder = state.builder();
        tagbot_agent::install(&mut builder, &state)?;
        let (bot, rest) = builder.test()?;
        assert!(verify(&bot, false).is_err());
        bot.dispatch("MESSAGE_CREATE", message(",agent consulta"))
            .await;
        assert!(
            rest.take()[0]
                .body
                .to_string()
                .contains("ANTHROPIC_API_KEY")
        );
        Ok(())
    }

    #[tokio::test]
    async fn global_ban_reaches_chat_images_and_agent() -> anyhow::Result<()> {
        use tagbot_discord::json;
        const PERSON: u64 = 555555555555555555;
        let state = App::memory(Config {
            ai_admins: [42].into(),
            ..Default::default()
        })?;
        let (bot, rest) = assemble(&state)?.test()?;
        let mut ban = message(&format!(",aiban <@{PERSON}> prueba"));
        ban["mentions"] = json!([user(PERSON, "Luz")]);
        bot.dispatch("MESSAGE_CREATE", ban).await;
        assert!(state.ai_banned(PERSON)?);
        rest.take();
        for command in [",ask hola", ",imagine gato", ",agent hola"] {
            let mut m = message(command);
            m["author"] = user(PERSON, "Luz");
            m["guild_id"] = json!("201");
            bot.dispatch("MESSAGE_CREATE", m).await;
            let calls = rest.take();
            assert!(
                calls.iter().any(|c| c.data()["embeds"][0]["description"]
                    == "No puedes usar las funciones de IA."),
                "{command} {calls:?}"
            );
        }
        assert!(state.reserve_images(201, PERSON, 1, 0).is_err());
        assert_eq!(state.store.agent_today(201, PERSON)?.runs, 0);
        bot.shutdown().await;
        Ok(())
    }
}
