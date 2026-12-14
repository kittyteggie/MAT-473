//! Port de tagbot/media.py: ejecución con prioridad baja, plazo y cancelación del grupo.
use crate::{JOB_TIMEOUT, failed, io_error};
use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use std::{
    env, os::unix::fs::PermissionsExt, path::Path, process::Stdio, sync::LazyLock, time::Duration,
};
use tagbot_core::{Result, TagError};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
    time::timeout,
};

pub(crate) fn which(name: &str) -> Option<String> {
    let path = Path::new(name);
    let executable = |p: &Path| {
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if path.components().count() > 1 {
        return executable(path).then(|| name.into());
    }
    env::split_paths(&env::var_os("PATH")?)
        .map(|d| d.join(name))
        .find(|p| executable(p))
        .map(|p| p.display().to_string())
}
pub static FFMPEG: LazyLock<String> = LazyLock::new(|| which("ffmpeg").unwrap_or_default());
pub static FFPROBE: LazyLock<String> = LazyLock::new(|| which("ffprobe").unwrap_or_default());
pub static MAGICK: LazyLock<String> = LazyLock::new(|| {
    which("magick")
        .or_else(|| which("convert"))
        .unwrap_or_default()
});
pub(crate) static NODE: LazyLock<Option<String>> =
    LazyLock::new(|| which("node").or_else(|| which("/usr/local/bin/node")));
static NICE: LazyLock<Option<String>> = LazyLock::new(|| which("nice"));
// os.cpu_count cuenta las CPU en línea, incluso si el proceso tiene afinidad restringida.
pub(crate) static CPUS: LazyLock<usize> = LazyLock::new(|| {
    nix::unistd::sysconf(nix::unistd::SysconfVar::_NPROCESSORS_ONLN)
        .ok()
        .flatten()
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(4)
});
// Dos trabajos simultáneos: la mitad de los núcleos para cada ffmpeg.
pub static THREADS: LazyLock<usize> = LazyLock::new(|| (*CPUS / 2).clamp(2, 8));

// La primera consulta de PATH puede tocar discos lentos. Compartir el
// calentamiento entre trabajos y conservar la API síncrona para el arranque.
pub(crate) async fn warm_paths() -> Result<()> {
    static READY: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();
    READY
        .get_or_try_init(|| async {
            tokio::task::spawn_blocking(|| {
                LazyLock::force(&FFMPEG);
                LazyLock::force(&FFPROBE);
                LazyLock::force(&MAGICK);
                LazyLock::force(&NODE);
                LazyLock::force(&NICE);
            })
            .await
            .map_err(io_error)
        })
        .await
        .map(|_| ())
}

pub async fn require_async() -> Result<()> {
    warm_paths().await?;
    require()
}

pub fn available() -> bool {
    !FFMPEG.is_empty() && !FFPROBE.is_empty()
}
pub fn require() -> Result<()> {
    if available() {
        Ok(())
    } else {
        Err(TagError::media(
            "Falta ffmpeg en el servidor del bot; los comandos de medios no funcionan.",
        ))
    }
}

struct Group(Option<Pid>);
impl Drop for Group {
    fn drop(&mut self) {
        if let Some(pid) = self.0.take() {
            let _ = killpg(pid, Signal::SIGKILL);
        }
    }
}

pub(crate) struct Failure {
    pub error: TagError,
    pub detail: String,
}
impl From<TagError> for Failure {
    fn from(error: TagError) -> Self {
        Self {
            error,
            detail: String::new(),
        }
    }
}
fn tail(s: &str, n: usize) -> &str {
    s.char_indices()
        .rev()
        .nth(n - 1)
        .map_or(s, |(i, _)| &s[i..])
}

// yt-dlp -J y ffprobe necesitan el JSON entero. Nunca interpretar un prefijo.
// Seguir vaciando ambas tuberías hasta EOF para no bloquear al grupo.
pub(crate) const MAX_STDOUT: usize = 16 * 1024 * 1024;
const STDERR_TAIL: usize = 16 * 1024;

async fn stdout_limited(mut r: impl AsyncRead + Unpin) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    (&mut r)
        .take(MAX_STDOUT as u64)
        .read_to_end(&mut out)
        .await?;
    if out.len() == MAX_STDOUT && tokio::io::copy(&mut r, &mut tokio::io::sink()).await? != 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Salida demasiado grande",
        ));
    }
    Ok(out)
}

async fn stderr_tail(mut r: impl AsyncRead + Unpin) -> std::io::Result<Vec<u8>> {
    let mut tail = std::collections::VecDeque::new();
    let mut chunk = [0; 8192];
    loop {
        let n = r.read(&mut chunk).await?;
        if n == 0 {
            return Ok(tail.into());
        }
        let excess = (tail.len() + n).saturating_sub(STDERR_TAIL);
        tail.drain(..excess);
        tail.extend(&chunk[..n]);
    }
}

pub(crate) async fn execute(
    args: &[String],
    seconds: u64,
    cwd: Option<&Path>,
    nice: bool,
) -> Result<String, Failure> {
    let program = args.first().ok_or_else(failed)?;
    warm_paths().await?;
    let mut cmd = if let Some(nice) = NICE.as_ref().filter(|_| nice) {
        let mut cmd = Command::new(nice);
        cmd.args(["-n", "10", program]);
        cmd
    } else {
        Command::new(program)
    };
    if let Some(cwd) = cwd {
        cmd.current_dir(cwd);
    }
    let mut child = cmd
        .args(&args[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .map_err(io_error)?;
    // El guardia sigue vivo aunque el líder termine y sus hijos conserven las tuberías.
    let mut group = Group(child.id().map(|id| Pid::from_raw(id as i32)));
    let stdout = child.stdout.take().ok_or_else(failed)?;
    let stderr = child.stderr.take().ok_or_else(failed)?;
    let result = timeout(Duration::from_secs(seconds), async {
        tokio::try_join!(child.wait(), stdout_limited(stdout), stderr_tail(stderr))
    })
    .await;
    let (status, out, err) = match result {
        Ok(result) => result.map_err(io_error)?,
        Err(_) => {
            drop(group);
            let _ = child.wait().await;
            return Err(TagError::media(
                "Tardaba demasiado y lo he parado. Prueba con algo más corto.",
            )
            .into());
        }
    };
    group.0 = None;
    if !status.success() {
        let raw = String::from_utf8_lossy(&err);
        let message = raw.trim();
        let name = Path::new(program)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        tracing::info!("Falló {name}: {}", tail(message, 600));
        return Err(Failure {
            error: failed(),
            detail: tail(message, 2000).into(),
        });
    }
    Ok(String::from_utf8(out)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
}

pub async fn run(args: &[String], seconds: u64, cwd: Option<&Path>) -> Result<String> {
    #[cfg(test)]
    if let Some(result) = crate::golden::intercept(args, seconds) {
        return result;
    }
    execute(args, seconds, cwd, true).await.map_err(|e| e.error)
}
pub(crate) async fn job(args: &[String]) -> Result<()> {
    run(args, JOB_TIMEOUT, None).await.map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn pipes_drain_beyond_the_limit_and_preserve_diagnostics() {
        let bytes = vec![b'a'; MAX_STDOUT + 17];
        let mut r = bytes.as_slice();
        assert!(stdout_limited(&mut r).await.is_err());
        assert!(r.is_empty());
        let mut log = vec![b'a'; 3 * STDERR_TAIL];
        log.extend_from_slice("diagnóstico final".as_bytes());
        assert_eq!(
            stderr_tail(&log[..]).await.unwrap(),
            &log[log.len() - STDERR_TAIL..]
        );
    }
}
