//! Políticas compartidas de bot.py, points.py, chat/cog.py e imagecmds.py.
use crate::App;
use std::collections::BTreeSet;
use tagbot_core::{Store, StoreResult, TagError};

pub const DEFAULT_GOAL: u16 = 10;
pub fn parse_goal(value: &str) -> Option<u16> {
    if value.len() > 3 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok().filter(|n| (1..=500).contains(n))
}

impl App {
    pub fn ai_allowed(&self, guild: impl Into<Option<u64>>) -> bool {
        self.config.ai_guilds.is_empty()
            || guild
                .into()
                .is_some_and(|g| self.config.ai_guilds.contains(&g))
    }
    pub fn ai_banned(&self, user: impl Into<Option<u64>>) -> StoreResult<bool> {
        user.into().map_or(Ok(false), |u| self.store.ai_banned(u))
    }
    pub fn is_bot_admin(&self, user: impl Into<Option<u64>>) -> StoreResult<bool> {
        let Some(u) = user.into() else {
            return Ok(false);
        };
        Ok(self.config.ai_admins.contains(&u) || self.store.bot_admin(u)?)
    }
    pub fn goal(&self, g: u64) -> StoreResult<u16> {
        Ok(parse_goal(&self.store.setting(g, "streak_goal", "10")?).unwrap_or(DEFAULT_GOAL))
    }
    pub fn guild_enabled(&self, g: u64) -> StoreResult<bool> {
        Ok(self.store.setting(g, "chat", "on")? != "off")
    }
    pub fn allowed_channels(&self, g: u64) -> StoreResult<BTreeSet<u64>> {
        Ok(self
            .store
            .setting(g, "chat_channels", "")?
            .split(',')
            .map(str::trim)
            .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
            .filter_map(|s| s.parse().ok())
            .collect())
    }
    pub fn channel_allowed(&self, g: u64, c: u64, parent: Option<u64>) -> StoreResult<bool> {
        let allowed = self.allowed_channels(g)?;
        Ok(allowed.is_empty()
            || allowed.contains(&c)
            || parent.is_some_and(|p| allowed.contains(&p)))
    }
    pub fn images_enabled_in(&self, g: u64) -> StoreResult<bool> {
        Ok(self.ai_allowed(g) && self.store.setting(g, "images", "on")? != "off")
    }
    pub fn check_images_ready(&self, g: u64, u: u64) -> StoreResult<()> {
        if !self.ai_allowed(g) {
            return Err(TagError::image("La IA no está disponible en este servidor.").into());
        }
        if self.ai_banned(u)? {
            return Err(TagError::image("No puedes usar las funciones de IA.").into());
        }
        if !self.config.images.enabled() {
            return Err(TagError::image(
                "Las imágenes con IA no están configuradas (falta la clave de OpenAI).",
            )
            .into());
        }
        if !self.images_enabled_in(g)? {
            return Err(TagError::image(
                "Las imágenes con IA están desactivadas en este servidor.",
            )
            .into());
        }
        Ok(())
    }
    pub fn reserve_images(
        &self,
        g: u64,
        u: u64,
        images: u32,
        describes: u32,
    ) -> StoreResult<ImageReservation> {
        if !self.ai_allowed(g) {
            return Err(TagError::image("La IA no está disponible en este servidor.").into());
        }
        let (images, describes) = (i64::from(images), i64::from(describes));
        let day = self.store.transaction(|tx| {
            if tx.ai_banned(u)? {
                return Err(TagError::image("No puedes usar las funciones de IA.").into());
            }
            let day = tx.utc_day();
            let used = tx.image_usage_on(day, g, u)?;
            let user = self.config.images.user_daily_limit;
            let guild = self.config.images.guild_daily_limit;
            if user != 0 && used.images.saturating_add(images) as u64 > user {
                let message = format!(
                    "Llegaste al límite de {user} imágenes de IA por día. Se reinicia a medianoche (UTC)."
                );
                return Err(TagError::image(message).into());
            }
            if guild != 0 && used.guild_images.saturating_add(images) as u64 > guild {
                let message = format!(
                    "Este servidor llegó al límite de {guild} imágenes de IA por día. Se reinicia a medianoche (UTC)."
                );
                return Err(TagError::image(message).into());
            }
            if user != 0 && used.describes.saturating_add(describes) as u64 > user.saturating_mul(5) {
                return Err(TagError::image("Llegaste al límite diario de descripciones de imágenes.").into());
            }
            tx.image_record_on(day, g, u, images, describes, 0.)?;
            Ok(day)
        })?;
        Ok(ImageReservation {
            store: self.store.clone(),
            day,
            g,
            u,
            images,
            describes,
            charged: false,
        })
    }
}

#[must_use = "Mantener hasta terminar la petición y cobrar con charge"]
pub struct ImageReservation {
    store: Store,
    day: chrono::NaiveDate,
    g: u64,
    u: u64,
    images: i64,
    describes: i64,
    charged: bool,
}
impl ImageReservation {
    pub fn charge(mut self, cost: f64) -> StoreResult<()> {
        self.charged = true;
        self.store
            .image_record_on(self.day, self.g, self.u, 0, 0, cost)
    }
}
impl Drop for ImageReservation {
    fn drop(&mut self) {
        if !self.charged
            && let Err(e) = self.store.image_record_on(
                self.day,
                self.g,
                self.u,
                -self.images,
                -self.describes,
                0.,
            )
        {
            tracing::error!("No se pudo devolver el cupo de imágenes: {e}")
        }
    }
}
