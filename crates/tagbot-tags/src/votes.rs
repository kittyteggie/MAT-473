//! Votos sin estado por mensaje de tagbot/votes.py.
use super::*;
use parking_lot::Mutex;
use std::collections::HashMap;
use tagbot_core::{Store, StoreError};
use tagbot_discord::{
    messages::failure,
    ui::{button, row},
};
use tokio::sync::Mutex as AsyncMutex;

// Solo durante clics solapados. El último envío exitoso permite agrupar
// refrescos sin perder los avisos privados de cada votante.
type Score = Arc<AsyncMutex<Option<Vec<Value>>>>;
#[derive(Default)]
struct Refreshes(Mutex<HashMap<u64, (usize, Score)>>);
struct Refresh<'a> {
    all: &'a Refreshes,
    mid: u64,
    score: Score,
}
impl Refreshes {
    fn start(&self, mid: u64) -> Refresh<'_> {
        let mut all = self.0.lock();
        let (count, score) = all.entry(mid).or_default();
        *count += 1;
        Refresh {
            all: self,
            mid,
            score: score.clone(),
        }
    }
}
impl Drop for Refresh<'_> {
    fn drop(&mut self) {
        let mut all = self.all.0.lock();
        if let Some((count, _)) = all.get_mut(&self.mid) {
            *count -= 1;
            if *count == 0 {
                all.remove(&self.mid);
            }
        }
    }
}
pub(super) fn buttons(store: &Store, tag: &str, owner: Option<u64>) -> Result<Value> {
    let (up, down, mine) = store.vote_summary(tag, owner.unwrap_or_default())?;
    let mine = if owner.is_none() { 0 } else { mine };
    let key = |direction: &str| {
        if owner.is_some() {
            format!("feed:{direction}")
        } else {
            format!("vote:{direction}:{tag}")
        }
    };
    let label = if up == down {
        "0".into()
    } else {
        format!("{:+}", up - down)
    };
    let mut score = button(&key("score"), &label, 2);
    score["disabled"] = json!(true);
    let arrow = |dir: &str, emoji: &str, style: u8| json!({"type":2,"custom_id":key(dir),"style":style,"emoji":{"name":emoji}});
    Ok(row(vec![
        arrow("up", "⬆️", if mine == 1 { 3 } else { 2 }),
        score,
        arrow("down", "⬇️", if mine == -1 { 4 } else { 2 }),
    ]))
}
pub(super) fn vote_view(store: &Store, tag: &str) -> Result<Vec<Value>> {
    Ok(vec![buttons(store, tag, None)?])
}
// La vista temporal y los botones persistentes deben votar por el mismo ID
// interno. get_id también admite el identificador de origen de una importación.
pub(super) fn record(
    store: &Store,
    g: u64,
    tag: &str,
    user: u64,
    value: i64,
) -> Result<Option<i64>> {
    Ok(store.transaction(|tx| match exact_tag(tx, g, tag) {
        Ok(_) => tx.vote(g, tag, user, value).map(Some),
        Err(StoreError::Tag(_)) => Ok(None),
        Err(e) => Err(e),
    })?)
}
async fn cast(c: Context) -> Result {
    let Some(g) = c.guild_id() else { return Ok(()) };
    let store = &app(&c)?.store;
    let tag = string(&c.args["tag"]);
    let (value, arrow) = if c.args["direction"] == "up" {
        (1, "⬆️")
    } else {
        (-1, "⬇️")
    };
    let Some(result) = record(store, g, tag, c.user_id(), value)? else {
        c.send_ephemeral(failure("Ese tag ya no existe.", None))
            .await;
        return Ok(());
    };
    {
        let refresh = c
            .bot
            .state::<Refreshes>()?
            .start(c.message_id().ok_or(Error::Input)?);
        let mut last = match refresh.score.try_lock() {
            Ok(guard) => guard,
            Err(_) => {
                c.defer(false).await?;
                refresh.score.lock().await
            }
        };
        let buttons = vote_view(store, tag)?;
        if last.as_ref() != Some(&buttons) {
            c.update(Out::default().components(buttons.clone())).await?;
            *last = Some(buttons);
        }
    }
    let text = if result != 0 {
        format!("{arrow} Voto registrado.")
    } else {
        "Voto retirado.".into()
    };
    c.send_ephemeral(notice(&text)).await;
    Ok(())
}
pub(super) fn install(b: &mut Builder) -> Result {
    b.state(Refreshes::default());
    b.dynamic_item(
        r"vote:(?P<direction>up|down):(?P<tag>[^\s\x1c-\x1f:]{1,80})",
        View::persistent(cast).on_error(|c, e| async move {
            tracing::error!("Error al votar: {e}");
            c.send_ephemeral(failure("No se pudo registrar el voto.", None))
                .await;
            Ok(())
        }),
    )?;
    Ok(())
}
