//! tagbot/__main__.py y bot.py: entorno, registro, señales y cierre del proceso.
use anyhow::Result;
use std::{process::ExitCode, sync::Arc};
use tagbot_app::App;
use tagbot_bot::{assemble, settings, verify, web_enabled};
use tagbot_core::config::Env;
use tagbot_discord::{Builder, CancellationToken, Error};
use tokio::task::JoinHandle;
use tracing_subscriber::{
    filter::Targets,
    fmt::{format::Writer, time::FormatTime},
    prelude::*,
};

#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

struct LocalTime;
impl FormatTime for LocalTime {
    fn format_time(&self, w: &mut Writer<'_>) -> std::fmt::Result {
        write!(
            w,
            "{}",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S,%3f")
        )
    }
}
fn log_targets() -> Targets {
    // Las rutas de twilight_http incluyen los tokens de interacciones y webhooks.
    Targets::new().with_target("tagbot", tracing::Level::INFO)
}

fn main() -> ExitCode {
    tracing_subscriber::registry()
        .with(log_targets())
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(std::io::stderr)
                .with_timer(LocalTime)
                .with_ansi(false),
        )
        .init();
    exit_code(start())
}

fn exit_code(result: Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e:#}");
            ExitCode::FAILURE
        }
    }
}

fn start() -> Result<()> {
    let mut env = Env::from_process();
    if let Ok(values) = dotenvy::dotenv_iter() {
        for (key, value) in values.flatten() {
            if std::env::var_os(&key).is_none() {
                env.set(key, value);
            }
        }
    }
    let (token, config) = settings(&env)?;
    // «--check»: valida el .env sin abrir la base de datos ni conectar con Discord.
    if std::env::args().any(|arg| arg == "--check") {
        println!(
            "Configuración válida: prefijo «{}», base {}, chat {} ({}), agente {} ({}), imágenes {}, web {}.",
            config.prefix,
            config.database_path,
            if config.chat.enabled() {
                "activo"
            } else {
                "apagado"
            },
            config.chat.provider,
            if config.agent.enabled {
                "activo"
            } else {
                "apagado"
            },
            config.agent.provider,
            if config.images.enabled() {
                "activas"
            } else {
                "apagadas"
            },
            if config.web.enabled && config.web.guild_id.is_some() {
                "activa"
            } else {
                "apagada"
            },
        );
        return Ok(());
    }
    let state = App::open(config)?;
    let runtime = tokio::runtime::Runtime::new()?;
    let guild = state.config.guild_id;
    let result = runtime.block_on(run(state.clone(), |builder, stop| {
        builder.run(token, guild, stop)
    }));
    state.store.close()?;
    result
}

#[cfg(unix)]
fn signals(stop: CancellationToken) -> Result<JoinHandle<()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    Ok(tokio::spawn(async move {
        tokio::select! {_=interrupt.recv()=>{},_=terminate.recv()=>{},_=stop.cancelled()=>return}
        stop.cancel();
    }))
}
#[cfg(not(unix))]
fn signals(stop: CancellationToken) -> Result<JoinHandle<()>> {
    Ok(tokio::spawn(async move {
        tokio::select! {_=tokio::signal::ctrl_c()=>stop.cancel(),_=stop.cancelled()=>{}}
    }))
}

fn website(b: &mut Builder, stop: CancellationToken) -> JoinHandle<Result<()>> {
    use anyhow::Context;
    use parking_lot::Mutex;
    use tokio::sync::oneshot;
    let (tx, rx) = oneshot::channel();
    let first = Mutex::new(Some(tx));
    b.listen("READY", move |ctx| {
        if let Some(tx) = first.lock().take() {
            let _ = tx.send(ctx.bot);
        }
        async { Ok(()) }
    });
    tokio::spawn(async move {
        let bot = tokio::select! {
            biased;
            _=stop.cancelled()=>return Ok(()),
            bot=rx=>match bot{Ok(bot)=>bot,Err(_)=>return Ok(())},
        };
        // Si el puerto falla, detener también el gateway y devolver el error a main.
        let _guard = stop.clone().drop_guard();
        let server = tagbot_site::start(bot, stop.clone())
            .await
            .context("No se pudo iniciar la web")?;
        server.await??;
        anyhow::ensure!(
            stop.is_cancelled(),
            "El servidor web se detuvo inesperadamente."
        );
        Ok(())
    })
}

fn gateway_error(err: Error, close: Option<u16>) -> anyhow::Error {
    match (err, close) {
        (_, Some(4014)) => {
            anyhow::anyhow!("Activa Message Content Intent en Discord Developer Portal > Bot.")
        }
        (Error::Http(401, _), _) | (_, Some(4004)) => {
            anyhow::anyhow!("Discord rechazó el token. Revisa DISCORD_TOKEN en tu archivo .env.")
        }
        (other, _) => other.into(),
    }
}

// El ensayo sustituye solo el transporte del gateway. Conserva señales, web y copias.
async fn run<F>(
    state: Arc<App>,
    gateway: impl FnOnce(Builder, CancellationToken) -> F,
) -> Result<()>
where
    F: Future<Output = tagbot_discord::Result>,
{
    // Builder::test y Builder::run consumen el builder. Ambos se montan con el mismo App.
    let web = web_enabled(&state);
    let app = state.clone();
    let mut b = tokio::task::spawn_blocking(move || -> Result<_> {
        let (offline, _) = assemble(&app)?.test()?;
        verify(&offline, web)?;
        drop(offline);
        Ok(assemble(&app)?)
    })
    .await??;
    let stop = CancellationToken::new();
    let signal = signals(stop.clone())?;
    let backup = tokio::spawn(state.clone().backup_loop(stop.clone()));
    let site = web.then(|| website(&mut b, stop.clone()));
    let close = b.watch_gateway_close();
    let result = gateway(b, stop.clone()).await;
    stop.cancel();
    let (signal, backup) = tokio::join!(signal, backup);
    if let Some(site) = site {
        site.await??;
    }
    signal?;
    backup?;
    result.map_err(|err| gateway_error(err, *close.borrow()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_errors_and_logs() {
        let mut env = Env::new();
        env.set("COMMAND_PREFIX", "demasiado largo");
        assert_eq!(
            settings(&env).err().unwrap().to_string(),
            "Falta DISCORD_TOKEN. Copia .env.example a .env y configura el token del bot."
        );
        env.set("DISCORD_TOKEN", "fake");
        assert_eq!(
            settings(&env).err().unwrap().to_string(),
            "COMMAND_PREFIX debe tener entre 1 y 10 caracteres."
        );
        assert_eq!(
            gateway_error(Error::Http(401, 0), None).to_string(),
            "Discord rechazó el token. Revisa DISCORD_TOKEN en tu archivo .env."
        );
        assert_eq!(
            gateway_error(Error::Check, Some(4004)).to_string(),
            gateway_error(Error::Http(401, 0), None).to_string()
        );
        assert_eq!(
            gateway_error(Error::Check, Some(4014)).to_string(),
            "Activa Message Content Intent en Discord Developer Portal > Bot."
        );
        assert!(log_targets().would_enable("tagbot_discord::gateway", &tracing::Level::INFO));
        assert!(!log_targets().would_enable("twilight_http::request", &tracing::Level::ERROR));
        assert!(!log_targets().would_enable("reqwest::connect", &tracing::Level::INFO));
    }
    #[tokio::test]
    async fn signal_waiter_drains_after_failure() -> Result<()> {
        let stop = CancellationToken::new();
        let handle = signals(stop.clone())?;
        stop.cancel();
        handle.await?;
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod lifecycle;
