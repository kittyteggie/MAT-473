//! Port de tagbot/media.py y tagbot/ytpick.py. Un directorio de trabajo por petición.
use tagbot_core::TagError;

macro_rules! arg_array {
    ($($arg:expr),* $(,)?) => { [$(($arg).to_string()),*] };
}
macro_rules! args {
    ($($arg:expr),* $(,)?) => { Vec::from(arg_array![$($arg),*]) };
}

mod download;
mod effects;
mod fit;
mod info;
mod output;
mod process;
mod py;
pub mod text;
pub mod ytpick;

pub use download::*;
pub use effects::*;
pub use fit::*;
pub use info::*;
pub use output::*;
pub use process::{FFMPEG, FFPROBE, MAGICK, THREADS, available, require, require_async, run};

pub const MAX_INPUT_BYTES: u64 = 100 * 1024 * 1024;
pub const MAX_DURATION: f64 = 600.;
pub const MAX_DOWNLOAD_DURATION: f64 = 10800.;
pub const DOWNLOAD_TRIES: usize = 4;
pub const JOB_TIMEOUT: u64 = 240;
pub const GIF_WIDTH: u32 = 640;
pub const VIDEO_WIDTH: u32 = 1280;
pub const MAGICK_SIDE: u32 = 640;
pub const MAGICK_FRAMES: u64 = 150;
const MAX_PIXELS: u64 = 50_000_000;

fn failed() -> TagError {
    TagError::media("No pude procesar el archivo.")
}
fn io_error(error: impl std::fmt::Display) -> TagError {
    tracing::info!("No pude procesar el archivo: {error}");
    failed()
}

#[cfg(test)]
mod golden;
