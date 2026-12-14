//! Port de `tagbot/web/__init__.py` y `tagbot/web/store.py`: configuración y datos de mika.onl.
mod py;
pub mod settings;
pub mod store;

pub use settings::{WebSettings, web_settings};
pub use store::WebStore;
