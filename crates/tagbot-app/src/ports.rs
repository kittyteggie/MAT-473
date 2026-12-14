//! Colaboración entre uwulock.py, imagecmds.py, agent.py, help.py y los consumidores.
use futures::future::BoxFuture;
use tagbot_discord::{Bot, Context, Delivery, Out, Result, Value};
use tagbot_engine::Engine;
use tagbot_imaging::{GeneratedImage, SourceImage};

/// Transforma la salida. El envío lo hace Context para no repetir el gancho.
pub trait Sealer: Send + Sync {
    fn seal<'a>(
        &'a self,
        ctx: &'a Context,
        delivery: Delivery,
        out: Out,
        mode: &'static str,
        files: bool,
    ) -> BoxFuture<'a, Result<Vec<Out>>>;
}
/// El proveedor interrumpe todos los turnos de la persona, en cualquier servidor.
pub trait AgentControl: Send + Sync {
    fn interrupt_user(&self, user: u64) -> BoxFuture<'_, ()>;
}
pub trait Help: Send + Sync {
    /// Incluye las páginas y el catálogo de la tienda de chat/service.py.
    fn commands_text(&self, bot: &Bot, guild: u64) -> Result<String>;
    fn help_embed(&self, bot: &Bot, guild: Option<u64>, topic: &str) -> Result<Value>;
}
/// El motor se presta solo durante la llamada. El proveedor aplica los límites, cobra
/// y devuelve el cupo si se cancela. Ningún otro cog necesita su estado interno.
pub trait Images: Send + Sync {
    fn tag_function<'a>(
        &'a self,
        ctx: &'a Context,
        engine: &'a mut Engine<'_>,
        name: &'a str,
        prompt: &'a str,
        urls: Vec<String>,
    ) -> BoxFuture<'a, tagbot_core::Result<String>>;
    fn chat_image<'a>(
        &'a self,
        ctx: &'a Context,
        prompt: &'a str,
        sources: Vec<SourceImage>,
    ) -> BoxFuture<'a, tagbot_core::Result<GeneratedImage>>;
}
