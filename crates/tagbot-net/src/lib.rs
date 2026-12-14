//! services.py — HTTP para tags, adjuntos de Discord y extracción de texto.

mod cache;
mod discord;
mod html;
mod http;
mod py;
mod resolver;
mod tables;

pub use cache::MediaCache;
pub use discord::{
    DISCORD_CDN, REFRESH_BATCH, REFRESH_PAUSE, RefreshClient, discord_media_key, refresh_urls,
    request_refresh, signature_expiry,
};
pub use html::HTMLText;
pub use http::{Download, FetchOptions, HTTPClient};
/// JSON de aiohttp (json.dumps con los separadores y escapes de Python).
pub use py::dumps as json_bytes;
pub use resolver::{PRIVATE_ADDRESS, PublicResolver, is_public_address};
