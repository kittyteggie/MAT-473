//! Comandos de imágenes con IA y de medios (imagecmds.py, mediacmds.py).
mod images;
mod input;
mod media;

use std::sync::Arc;
use tagbot_app::App;
use tagbot_discord::{Builder, Context, Result};

// El mismo respaldo por canal que el gancho de envío para eventos parciales.
fn drawing_mode(app: &App, ctx: &Context) -> Option<&'static str> {
    let guild = ctx
        .guild_id()
        .or_else(|| ctx.bot.cache().channel_guild(ctx.channel_id()));
    app.uwu_mode(guild, ctx.user_id())
}

pub fn install(b: &mut Builder, state: &Arc<App>) -> Result {
    images::install(b, state)?;
    media::install(b, state)
}
