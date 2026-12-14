//! Baraja, navegación y votos de tagbot/feed.py y tags.py.
use super::*;
use rand::seq::SliceRandom;
use render::{Rendered, render_tag};
use std::collections::HashMap;
use tagbot_discord::{
    messages::failure,
    ui::{button, row},
};
use tokio::sync::Mutex;

#[derive(Default)]
pub(super) struct Upcoming(parking_lot::Mutex<HashMap<(u64, u64), (String, tokio::time::Instant)>>);

pub(super) fn install(b: &mut Builder) {
    b.state(Upcoming::default());
    b.prune_channels(|bot, keep| {
        if let Some(upcoming) = bot.try_state::<Upcoming>() {
            upcoming
                .0
                .lock()
                .retain(|&(_, c), (_, when)| keep(c, *when));
        }
    });
}

struct Feed {
    ctx: Context,
    // Tanto la baraja como el historial guardan índices, nunca los archivos ni copias del texto.
    names: Vec<String>,
    deck: Vec<usize>,
    shown: Vec<usize>,
    index: usize,
    current: String,
}

impl Feed {
    fn deal(&mut self, first: Option<usize>, rng: &mut impl rand::Rng) {
        self.deck.extend(0..self.names.len());
        self.deck.shuffle(rng);
        let last = self.deck.len().saturating_sub(1);
        if let Some(i) = first.and_then(|f| self.deck.iter().position(|&x| x == f)) {
            self.deck.swap(i, last)
        } else if self.deck.len() > 1 && self.deck.last() == self.shown.last() {
            self.deck.swap(0, last)
        }
    }
    async fn render(&self, key: usize) -> Result<Option<Rendered>> {
        match render_tag(&self.ctx, &self.names[key], "", None).await {
            Ok(r) => Ok(Some(r)),
            Err(Error::Tag(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }
    async fn draw(&mut self) -> Result<Option<(usize, Rendered)>> {
        for _ in 0..12 {
            if self.deck.is_empty() {
                self.deal(None, &mut rand::rng())
            }
            let Some(key) = self.deck.pop() else {
                return Ok(None);
            };
            if let Some(rendered) = self.render(key).await? {
                if let Some(next) = self.deck.last() {
                    media::prefetch(&self.ctx, self.names[*next].clone());
                }
                return Ok(Some((key, rendered)));
            }
        }
        Ok(None)
    }
    fn controls(&self, index: usize, current: &str) -> Result<Vec<Value>> {
        let mut back = button("feed:previous", "Anterior", 2);
        back["disabled"] = json!(index == 0);
        back["emoji"] = json!({"name":"◀️"});
        let mut count = button("feed:counter", &format!("#{}", index + 1), 2);
        count["disabled"] = json!(true);
        let mut next = button("feed:another", "Otro", 1);
        next["emoji"] = json!({"name":"🔀"});
        Ok(vec![
            row(vec![back, count, next]),
            votes::buttons(&app(&self.ctx)?.store, current, Some(self.ctx.user_id()))?,
        ])
    }
    async fn cast(&self, c: &Context) -> Result {
        let value = if c.custom_id() == "feed:up" { 1 } else { -1 };
        let store = &app(c)?.store;
        let Some(result) = votes::record(store, scope(c)?, &self.current, c.user_id(), value)?
        else {
            c.send_ephemeral(failure("Ese tag ya no existe.", None))
                .await;
            return Ok(());
        };
        c.update(Out::default().components(self.controls(self.index, &self.current)?))
            .await?;
        if c.user_id() != self.ctx.user_id() {
            c.send_ephemeral(notice(if result == 0 {
                "Voto retirado."
            } else {
                "Voto registrado."
            }))
            .await
        }
        Ok(())
    }
    async fn advance(&mut self, target: usize) -> Result<Option<(usize, Rendered)>> {
        if let Some(&key) = self.shown.get(target) {
            Ok(self.render(key).await?.map(|r| (key, r)))
        } else {
            self.draw().await
        }
    }
    async fn step(&mut self, c: &Context) -> Result {
        let target = if c.custom_id() == "feed:previous" {
            self.index.saturating_sub(1)
        } else {
            self.index + 1
        };
        let new = target >= self.shown.len();
        let next = {
            let work = self.advance(target);
            tokio::pin!(work);
            tokio::select! {
                r=&mut work=>r?,
                _=tokio::time::sleep(QUICK)=>{
                    c.defer(false).await?;
                    work.await?
                }
            }
        };
        let Some((key, rendered)) = next else {
            if new {
                c.send_ephemeral(failure("No encontré más tags que se puedan mostrar.", None))
                    .await;
            } else {
                let index = if target < self.index {
                    self.index - 1
                } else {
                    self.index
                };
                c.update(Out::default().components(self.controls(index, &self.current)?))
                    .await?;
                self.shown.remove(target);
                self.index = index;
                c.send_ephemeral(failure("Ese tag ya no se puede mostrar.", None))
                    .await;
            }
            return Ok(());
        };
        let current = &rendered.used[0].id;
        let mut out = rendered.out.components(self.controls(target, current)?);
        if out.body["embeds"].is_null() {
            out.body["embeds"] = json!([])
        }
        out.body["attachments"] = json!([]);
        // Solo publicar el nuevo índice tras la edición. Si falla, volver a ofrecer el tag.
        if let Err(e) = c.update(out).await {
            if new {
                self.deck.push(key);
            }
            return Err(e);
        }
        if new {
            self.shown.push(key);
        }
        self.index = target;
        self.current.clone_from(current);
        used(c, &rendered.used)
    }
    fn view(self) -> View {
        let owner = self.ctx.user_id();
        let guild = self.ctx.guild_id();
        let feed = Arc::new(Mutex::new(self));
        let timeout = feed.clone();
        let mut view = View::new(Duration::from_secs(300))
            .interaction_check(move |c| async move {
                if c.guild_id() != guild {
                    return Ok(false);
                }
                if c.user_id() == owner || matches!(c.custom_id(), "feed:up" | "feed:down") {
                    return Ok(true);
                }
                c.send_ephemeral(notice(&format!(
                    "Este feed es de otra persona. Abre el tuyo con {}t random.",
                    c.bot.prefix()
                )))
                .await;
                Ok(false)
            })
            .on_error(|c, e| async move {
                tracing::error!("Error en ,t random: {e}");
                c.send_ephemeral(failure(
                    &format!(
                        "No se pudo cambiar de tag. Abre otro feed con {}t random.",
                        c.bot.prefix()
                    ),
                    None,
                ))
                .await;
                Ok(())
            })
            .on_timeout(move |_, m| {
                let feed = timeout.clone();
                async move {
                    let feed = feed.lock().await;
                    let ctx = &feed.ctx;
                    let rows = votes::vote_view(&app(ctx)?.store, &feed.current)?;
                    ctx.edit(ctx.channel_id(), m, Out::default().components(rows))
                        .await?;
                    Ok(())
                }
            });
        for id in ["feed:previous", "feed:another", "feed:up", "feed:down"] {
            let feed = feed.clone();
            view = view.item(id, move |c| {
                let feed = feed.clone();
                async move {
                    let mut feed = feed.lock().await;
                    if matches!(id, "feed:up" | "feed:down") {
                        feed.cast(&c).await
                    } else {
                        feed.step(&c).await
                    }
                }
            });
        }
        view
    }
}
pub(super) async fn random_tag(ctx: Context) -> Result {
    let slot = (scope(&ctx)?, ctx.channel_id());
    let store = app(&ctx)?.store.clone();
    let nsfw = render::is_nsfw(&ctx);
    let names = spawn_blocking(move || store.shuffle_names(slot.0, nsfw)).await??;
    if names.is_empty() {
        return Err(TagError::new("No hay tags disponibles para este canal.").into());
    }
    let upcoming = ctx.bot.state::<Upcoming>()?;
    let ready = upcoming.0.lock().remove(&slot);
    let first = ready.and_then(|(name, _)| names.iter().position(|n| *n == name));
    let mut feed = Feed {
        ctx: ctx.clone(),
        names,
        deck: vec![],
        shown: vec![],
        index: 0,
        current: String::new(),
    };
    feed.deal(first, &mut rand::rng());
    let Some((key, rendered)) = feed.draw().await? else {
        return Err(TagError::new("No encontré un tag que se pueda mostrar.").into());
    };
    feed.shown.push(key);
    feed.current.clone_from(&rendered.used[0].id);
    let out = rendered.out.components(feed.controls(0, &feed.current)?);
    let next = feed.names[rand::random_range(0..feed.names.len())].clone();
    reply_view(&ctx, out, feed.view()).await?;
    used(&ctx, &rendered.used)?;
    upcoming
        .0
        .lock()
        .insert(slot, (next.clone(), tokio::time::Instant::now()));
    media::prefetch(&ctx, next);
    Ok(())
}

pub(super) async fn expired(c: Context) -> Result {
    c.send_ephemeral(notice(&format!(
        "Este feed ha caducado. Abre otro con {}t random.",
        c.bot.prefix()
    )))
    .await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tagbot_discord::testkit::message;
    #[tokio::test]
    async fn upcoming_is_consumed_per_channel() -> anyhow::Result<()> {
        let app = App::memory(Default::default())?;
        for name in ["uno", "dos", "tres"] {
            app.store.create(200, name, name, 42, None, false)?;
        }
        let mut b = app.builder();
        crate::install(&mut b, &app)?;
        let (bot, rest) = b.test()?;
        bot.dispatch("MESSAGE_CREATE", message(",t rs")).await;
        let upcoming = &bot.state::<Upcoming>()?.0;
        let next = upcoming.lock()[&(200, 300)].0.clone();
        let mut m = message(",t random");
        m["channel_id"] = json!("301");
        bot.dispatch("MESSAGE_CREATE", m).await;
        assert_eq!(upcoming.lock()[&(200, 300)].0, next);
        bot.dispatch("MESSAGE_CREATE", message(",t random")).await;
        assert_eq!(
            rest.take()[2].data()["content"],
            format!("Mostrando tag: `{next}`\n{next}")
        );
        bot.dispatch("GUILD_CREATE", tagbot_discord::testkit::guild(200))
            .await;
        bot.dispatch("THREAD_DELETE", json!({"guild_id":200,"id":301}))
            .await;
        assert!(upcoming.lock().contains_key(&(200, 300)));
        assert!(!upcoming.lock().contains_key(&(200, 301)));
        bot.dispatch("CHANNEL_DELETE", json!({"guild_id":200,"id":300}))
            .await;
        assert!(upcoming.lock().is_empty());
        bot.shutdown().await;
        Ok(())
    }
}
