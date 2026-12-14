//! Rondas para adivinar el autor, de tagbot/guess.py y tags.py.
use super::*;
use rand::RngExt;
use tagbot_core::storage::GuessCandidate;
use tagbot_discord::{
    messages::failure,
    ui::{button, row},
};

struct Round {
    player: u64,
    tag: GuessCandidate,
    by_target: bool,
    target_name: String,
}
impl Round {
    fn controls(&self, answer: Option<bool>, expired: bool) -> Vec<Value> {
        let label = format!("Fue {}", self.target_name);
        let mut target = button("guess:target", shorten(&label, 80), 1);
        target["emoji"] = json!({"name":"🧑"});
        let mut other = button("guess:other", "Fue otra persona", 2);
        other["emoji"] = json!({"name":"👥"});
        for (b, choice) in [(&mut target, true), (&mut other, false)] {
            b["disabled"] = json!(expired || answer.is_some());
            if let Some(guess) = answer {
                if choice == self.by_target {
                    b["style"] = json!(3)
                } else if choice == guess {
                    b["style"] = json!(4)
                }
            }
        }
        vec![row(vec![target, other])]
    }
    fn result_embed(&self, correct: bool, won: i64, total: i64, prefix: &str) -> Value {
        let owner = format!("<@{}>", self.tag.owner_id);
        let who = if self.by_target {
            format!("Lo creó {} ({owner}).", self.target_name)
        } else {
            format!("No lo creó {}: lo creó {owner}.", self.target_name)
        };
        let mut e = notice(&format!(
            "{who}\nTag: {} · creado {}",
            code(&self.tag.name),
            discord_time(&self.tag.created, "R")
        ));
        e["title"] = json!(if correct {
            "✅ ¡Correcto!"
        } else {
            "❌ Fallaste"
        });
        e["color"] = json!(if correct { 0x57f287 } else { 0xed4245 });
        let percent = if total == 0 {
            0
        } else {
            (100. * won as f64 / total as f64).round_ties_even() as i64
        };
        e["footer"] = json!({"text":format!("Tus aciertos: {won}/{total} ({percent} %) · {prefix}guess para otra ronda")});
        e
    }
    async fn answer(&self, c: Context) -> Result {
        let choice = c.custom_id() == "guess:target";
        let correct = choice == self.by_target;
        let m = c.message_id().ok_or(Error::Input)?;
        let g = scope(&c)?;
        let (won, total) = app(&c)?.store.transaction(|tx| {
            tx.guess_record(g, self.player, correct)?;
            tx.guess_stats(g, self.player)
        })?;
        // La vista serializa los clics y descarta los que esperaban al detenerla.
        c.bot.stop_view(m);
        let result = self.result_embed(correct, won, total, c.bot.prefix());
        let buttons = Out::default().components(self.controls(Some(choice), false));
        let (sent, edited) = tokio::join!(
            c.send(Out::embed(result)),
            c.edit(c.channel_id(), m, buttons)
        );
        if let Err(e) = edited {
            tracing::debug!("No se pudieron colorear los botones de ,guess: {e}")
        }
        sent?;
        Ok(())
    }
    fn view(self, ctx: &Context) -> View {
        let owner = self.player;
        let guild = ctx.guild_id();
        let original = ctx.clone();
        let round = Arc::new(self);
        let timeout = round.clone();
        let mut view = View::new(Duration::from_secs(120))
            .interaction_check(move |c| async move {
                if c.guild_id() != guild {
                    return Ok(false);
                }
                if c.user_id() == owner {
                    return Ok(true);
                }
                c.send_ephemeral(notice(&format!(
                    "Esta ronda es de otra persona. Usa {}.",
                    code(&format!("{}guess", c.bot.prefix()))
                )))
                .await;
                Ok(false)
            })
            .on_timeout(move |_, m| {
                let ctx = original.clone();
                let buttons = timeout.controls(None, true);
                async move {
                    ctx.edit(ctx.channel_id(), m, Out::default().components(buttons))
                        .await?;
                    Ok(())
                }
            })
            .on_error(|c, e| async move {
                tracing::error!("Error en ,guess: {e}");
                c.send_ephemeral(failure(
                    "No se pudo registrar la respuesta. Empieza otra ronda con el comando.",
                    None,
                ))
                .await;
                Ok(())
            });
        for id in ["guess:target", "guess:other"] {
            let round = round.clone();
            view = view.item(id, move |c| {
                let round = round.clone();
                async move { round.answer(c).await }
            })
        }
        view
    }
}

fn draw(pools: &mut [Vec<GuessCandidate>; 2], rng: &mut impl rand::Rng) -> Option<GuessCandidate> {
    let mut side = usize::from(rng.random::<bool>());
    if pools[side].is_empty() {
        side = 1 - side
    }
    let pool = &mut pools[side];
    if pool.is_empty() {
        return None;
    }
    Some(pool.swap_remove(rng.random_range(0..pool.len())))
}
pub(super) async fn guess(ctx: Context) -> Result {
    let g = scope(&ctx)?;
    let state = app(&ctx)?;
    let target = state
        .config
        .guess_user_id
        .ok_or_else(|| TagError::new("El juego no está activado en este bot."))?
        .to_string();
    let target_name = &state.config.guess_name;
    let nsfw = render::is_nsfw(&ctx);
    let store = state.store.clone();
    let rows = spawn_blocking(move || store.guess_candidates(g)).await??;
    let (own, others) = rows
        .into_iter()
        .filter(|t| nsfw || !t.nsfw)
        .partition::<Vec<_>, _>(|t| t.owner_id == target);
    if own.is_empty() || others.is_empty() {
        return Err(TagError::new(format!(
            "Para jugar hacen falta tags de {target_name} y de otras personas en este canal."
        ))
        .into());
    }
    let mut pools = [own, others];
    let lead = format!("🎲 ¿Quién creó este tag? ¿Fue {target_name} u otra persona?");
    for _ in 0..8 {
        let Some(tag) = draw(&mut pools, &mut rand::rng()) else {
            break;
        };
        let rendered = match render::render_tag(&ctx, &tag.name, "", Some(&lead)).await {
            Ok(r) => r,
            Err(Error::Tag(_)) => continue,
            Err(e) => return Err(e),
        };
        let round = Round {
            player: ctx.user_id(),
            by_target: tag.owner_id == target,
            tag,
            target_name: target_name.clone(),
        };
        let out = rendered.out.components(round.controls(None, false));
        return reply_view(&ctx, out, round.view(&ctx)).await;
    }
    Err(
        TagError::new("No encontré un tag que se pueda mostrar para jugar. Prueba otra vez.")
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;

    #[test]
    fn test_guess_picks_kerts_tags_half_the_time() {
        let mut rng = rand::rngs::StdRng::seed_from_u64(42);
        let mut pools = [
            vec![GuessCandidate {
                owner_id: "Kert".into(),
                ..Default::default()
            }],
            vec![GuessCandidate::default(); 31],
        ];
        let mut won = 0;
        for _ in 0..1024 {
            let tag = draw(&mut pools, &mut rng).unwrap();
            let target = tag.owner_id == "Kert";
            won += usize::from(target);
            pools[usize::from(!target)].push(tag);
        }
        assert!((450..575).contains(&won));
    }
}
