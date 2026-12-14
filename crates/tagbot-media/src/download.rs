//! Port de tagbot/media.py: descarga con yt-dlp y selección local de formatos.
use crate::{
    DOWNLOAD_TRIES, FFMPEG, JOB_TIMEOUT, MAX_DOWNLOAD_DURATION, io_error,
    process::{Failure, NODE, execute, which},
    py::g,
    ytpick,
};
use std::{
    env,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tagbot_core::{Result, TagError};
use tokio::{
    fs,
    time::{sleep, timeout},
};

pub fn ytdlp_message(detail: &str) -> &'static str {
    let text = detail.to_lowercase();
    let any = |patterns: &[&str]| patterns.iter().any(|p| text.contains(p));
    if any(&["unsupported url", "no suitable extractor"]) {
        "No sé descargar de esa página."
    } else if any(&["private", "login", "sign in", "cookies"]) {
        "Ese contenido es privado o pide iniciar sesión."
    } else if any(&["not available", "removed", "404", "does not exist"]) {
        "Ese contenido ya no existe o no está disponible."
    } else if any(&["no video", "no media"]) {
        "Ahí no hay ningún vídeo ni audio que descargar."
    } else if any(&["larger than max-filesize", "file is larger"]) {
        "Pesa demasiado."
    } else if text.contains("does not pass filter") {
        "Es un directo o dura demasiado."
    } else {
        "No pude descargarlo."
    }
}
#[derive(Debug, Clone, Copy)]
pub struct FetchOptions<'a> {
    pub audio: bool,
    pub limit: u64,
    pub max_duration: f64,
    pub max_size: &'a str,
}
impl FetchOptions<'_> {
    pub fn new(limit: u64) -> Self {
        Self {
            audio: false,
            limit,
            max_duration: MAX_DOWNLOAD_DURATION,
            max_size: "300M",
        }
    }
}

#[derive(Default, Clone, Debug)]
pub struct Downloader {
    pub executable: Option<PathBuf>,
    pub cache_dir: Option<PathBuf>,
    cache_failed: Arc<AtomicBool>,
}
impl Downloader {
    pub fn new(cache_dir: Option<PathBuf>) -> Self {
        Self {
            cache_dir,
            ..Self::default()
        }
    }
    fn resolve(&self) -> Option<String> {
        if let Some(path) = self.executable.clone().or_else(|| {
            env::var_os("YTDLP")
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
        }) {
            return which(path.to_str()?);
        }
        let local = |dir: &Path| which(dir.join("bin/yt-dlp").to_str()?);
        if let Some(found) = env::var_os("VIRTUAL_ENV").and_then(|s| local(Path::new(&s))) {
            return Some(found);
        }
        let data = self.cache_dir.as_deref().and_then(Path::parent);
        let exe = env::current_exe().ok();
        for root in [
            data,
            data.and_then(Path::parent),
            exe.as_deref().and_then(Path::parent),
            Some(Path::new(".")),
        ]
        .into_iter()
        .flatten()
        {
            for name in [".venv", "venv"] {
                if let Some(found) = local(&root.join(name)) {
                    return Some(found);
                }
            }
        }
        which("yt-dlp")
    }
    async fn program(&self) -> Option<String> {
        let this = self.clone();
        tokio::task::spawn_blocking(move || this.resolve())
            .await
            .ok()
            .flatten()
    }
    pub async fn available(&self) -> bool {
        self.program().await.is_some()
    }
    pub async fn cache_args(&self) -> Vec<String> {
        if let Some(dir) = &self.cache_dir
            && !self.cache_failed.load(Ordering::Relaxed)
        {
            match fs::create_dir_all(dir).await {
                Ok(()) => return args!["--cache-dir", dir.display()],
                Err(error) => {
                    self.cache_failed.store(true, Ordering::Relaxed);
                    tracing::warn!(
                        "No se puede usar la caché de yt-dlp en {}: {error}",
                        dir.display()
                    );
                }
            }
        }
        args!["--no-cache-dir"]
    }
    async fn arguments(&self, program: &str, folder: &Path, opts: FetchOptions<'_>) -> Vec<String> {
        let mut args = args![program, "--ignore-config"];
        args.extend(self.cache_args().await);
        // Sin el extractor genérico, que abriría cualquier URL. Cuatro fragmentos HLS/DASH a la vez.
        args.extend(arg_array![
            "--no-playlist",
            "--no-progress",
            "--no-warnings",
            "--quiet",
            "--no-part",
            "--no-mtime",
            "--use-extractors",
            "default,-generic",
            "--socket-timeout",
            "20",
            "--retries",
            "2",
            "--concurrent-fragments",
            "4",
            "--max-filesize",
            opts.max_size,
            "--match-filter",
            format!("!is_live & duration <=? {}", g(opts.max_duration)),
            "--restrict-filenames",
            "--trim-filenames",
            "80",
            "-o",
            folder.join("%(title).60B [%(id)s].%(ext)s").display(),
            "--print",
            "after_move:filepath"
        ]);
        if let Some(node) = NODE.as_ref() {
            args.extend(arg_array!["--js-runtimes", format!("node:{node}")])
        }
        if let Some(dir) = Path::new(&*FFMPEG).parent() {
            args.extend(arg_array!["--ffmpeg-location", dir.display()])
        }
        if opts.audio {
            args.extend(arg_array![
                "-f",
                "ba/b",
                "-x",
                "--audio-format",
                "mp3",
                "--audio-quality",
                "160K"
            ])
        } else {
            args.extend(arg_array!["--merge-output-format", "mp4"])
        }
        args
    }
    pub async fn fetch(&self, url: &str, work: &Path, opts: FetchOptions<'_>) -> Result<PathBuf> {
        let program = self
            .program()
            .await
            .ok_or_else(|| TagError::media("Falta yt-dlp en el servidor del bot."))?;
        let folder = work.join("dl");
        fs::create_dir_all(&folder).await.map_err(io_error)?;
        crate::process::warm_paths().await?;
        let args = self.arguments(&program, &folder, opts).await;
        for left in (0..DOWNLOAD_TRIES).rev() {
            // Las dos invocaciones y la medición comparten el plazo del proceso original.
            let attempt = timeout(
                Duration::from_secs(JOB_TIMEOUT),
                download(&args, url, work, opts),
            )
            .await;
            match attempt {
                Ok(Ok(output)) => return find_download(&folder, &output).await,
                // TikTok lo dice al azar en un tercio de las peticiones; a la siguiente funciona.
                Ok(Err(e))
                    if left > 0 && e.detail.to_lowercase().contains("ip address is blocked") =>
                {
                    sleep(Duration::from_millis(500)).await
                }
                Ok(Err(e)) => return Err(TagError::media(ytdlp_message(&e.detail))),
                Err(_) => break,
            }
        }
        Err(TagError::media(ytdlp_message("")))
    }
}
async fn download(
    base: &[String],
    url: &str,
    work: &Path,
    opts: FetchOptions<'_>,
) -> Result<String, Failure> {
    let mut args = base.to_owned();
    if opts.audio {
        args.extend(arg_array!["--", url]);
        return execute(&args, JOB_TIMEOUT, None, true).await;
    }
    // --print after_move activa las descargas por defecto; en esta fase solo queremos los datos.
    args.extend(arg_array![
        "-J",
        "--simulate",
        "-f",
        "bv*+ba/b/bv/ba",
        "--",
        url
    ]);
    let raw = execute(&args, JOB_TIMEOUT, None, true).await?;
    if raw.trim().is_empty() {
        return Ok(String::new());
    }
    let mut data =
        tokio::task::spawn_blocking(move || serde_json::from_str::<serde_json::Value>(&raw))
            .await
            .map_err(io_error)?
            .map_err(io_error)?;
    let entries = if let Some(entries) = data
        .get_mut("entries")
        .and_then(serde_json::Value::as_array_mut)
    {
        std::mem::take(entries)
    } else {
        vec![data]
    };
    let path = work.join("yt-info.json");
    let mut output = String::new();
    for mut info in entries.into_iter().filter(|v| v.is_object()) {
        let selector = ytpick::select(&mut info, opts.limit).await;
        let bytes = tokio::task::spawn_blocking(move || serde_json::to_vec(&info))
            .await
            .map_err(io_error)?
            .map_err(io_error)?;
        fs::write(&path, bytes).await.map_err(io_error)?;
        let mut args = base.to_owned();
        args.extend(arg_array![
            "--load-info-json",
            path.display(),
            "-f",
            selector
        ]);
        let result = execute(&args, JOB_TIMEOUT, None, true).await;
        let _ = fs::remove_file(&path).await;
        let result = result?;
        if output.len() + result.len() + 1 > crate::process::MAX_STDOUT {
            return Err(crate::failed().into());
        }
        output.push_str(&result);
        output.push('\n');
    }
    Ok(output)
}
async fn find_download(folder: &Path, output: &str) -> Result<PathBuf> {
    for line in output
        .lines()
        .rev()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let path = Path::new(line);
        if fs::try_exists(path).await.unwrap_or(false) {
            return Ok(path.to_owned());
        }
    }
    let mut files = fs::read_dir(folder).await.map_err(io_error)?;
    let mut largest = None;
    let mut size = 0;
    while let Some(entry) = files.next_entry().await.map_err(io_error)? {
        if let Ok(meta) = entry.metadata().await
            && meta.is_file()
            && meta.len() >= size
        {
            largest = Some(entry.path());
            size = meta.len();
        }
    }
    largest.ok_or_else(|| {
        TagError::media(
            "No encontré nada que descargar ahí (¿es muy largo, un directo o pesa más de 300 MB?).",
        )
    })
}
