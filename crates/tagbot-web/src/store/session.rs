//! Port de tagbot/web/store.py: enlaces de un solo uso y sesiones de 30 días.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};

fn token() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

impl WebStore {
    pub fn create_login(&self, guild_id: u64, user_id: u64) -> Result<String> {
        let token = token()?;
        let now = self.now();
        let mut db = self.db.lock();
        let tx = db.transaction()?;
        tx.prepare_cached("DELETE FROM web_logins WHERE expires<?")?
            .execute([stamp(now)])?;
        tx.prepare_cached(
            "INSERT INTO web_logins (token_hash,guild_id,user_id,expires) VALUES (?,?,?,?)",
        )?
        .execute([
            digest(&token),
            guild_id.to_string(),
            user_id.to_string(),
            later(now, TimeDelta::minutes(LOGIN_MINUTES))?,
        ])?;
        tx.commit()?;
        Ok(token)
    }

    pub fn redeem_login(&self, token: &str) -> Result<Option<(u64, u64)>> {
        // DELETE RETURNING gasta el enlace de forma atómica, aunque esté caducado.
        let found = self.optional(
            "DELETE FROM web_logins WHERE token_hash=? RETURNING guild_id,user_id,expires",
            [digest(token)],
            |r| Ok((snowflake(r, 0)?, snowflake(r, 1)?, r.get::<_, String>(2)?)),
        )?;
        Ok(found.and_then(|(g, u, expires)| (expires >= stamp(self.now())).then_some((g, u))))
    }

    pub fn create_session(&self, guild_id: u64, user_id: u64) -> Result<String> {
        let token = token()?;
        let now = self.now();
        let created = stamp(now);
        let mut db = self.db.lock();
        let tx = db.transaction()?;
        tx.prepare_cached("DELETE FROM web_sessions WHERE expires<?")?
            .execute([&created])?;
        tx.prepare_cached(
            "INSERT INTO web_sessions (token_hash,guild_id,user_id,created,expires)
            VALUES (?,?,?,?,?)",
        )?
        .execute([
            digest(&token),
            guild_id.to_string(),
            user_id.to_string(),
            created,
            later(now, TimeDelta::days(SESSION_DAYS))?,
        ])?;
        tx.commit()?;
        Ok(token)
    }

    pub fn session(&self, token: &str) -> Result<Option<(u64, u64)>> {
        Ok(self.session_info(token)?.map(|(g, u, _)| (g, u)))
    }

    /// Servidor, usuario y si ya toca alargar la sesión. Se renueva como mucho una vez al día.
    pub fn session_info(&self, token: &str) -> Result<Option<(u64, u64, bool)>> {
        if token.is_empty() {
            return Ok(None);
        }
        let Some((g, u, expires)) = self.optional(
            "SELECT guild_id,user_id,expires FROM web_sessions WHERE token_hash=?",
            [digest(token)],
            |r| Ok((snowflake(r, 0)?, snowflake(r, 1)?, r.get::<_, String>(2)?)),
        )?
        else {
            return Ok(None);
        };
        let now = self.now();
        if expires < stamp(now) {
            return Ok(None);
        }
        Ok(Some((
            g,
            u,
            expires < later(now, TimeDelta::days(SESSION_DAYS - SESSION_RENEW_DAYS))?,
        )))
    }

    pub fn renew_session(&self, token: &str) -> Result<()> {
        self.renew_if_active(token).map(|_| ())
    }

    /// Mientras Discord confirma la pertenencia, la sesión puede vencer o cerrarse.
    pub fn renew_if_active(&self, token: &str) -> Result<bool> {
        let now = self.now();
        Ok(self.execute(
            "UPDATE web_sessions SET expires=? WHERE token_hash=? AND expires>=?",
            [
                later(now, TimeDelta::days(SESSION_DAYS))?,
                digest(token),
                stamp(now),
            ],
        )? != 0)
    }

    pub fn end_session(&self, token: &str) -> Result<()> {
        self.execute(
            "DELETE FROM web_sessions WHERE token_hash=?",
            [digest(token)],
        )?;
        Ok(())
    }

    /// Cierra todas las sesiones y anula también los enlaces pendientes.
    pub fn end_sessions(&self, guild_id: u64, user_id: u64) -> Result<usize> {
        let ids = [guild_id.to_string(), user_id.to_string()];
        let mut db = self.db.lock();
        let tx = db.transaction()?;
        let count = tx
            .prepare_cached("DELETE FROM web_sessions WHERE guild_id=? AND user_id=?")?
            .execute(ids.each_ref())?;
        tx.prepare_cached("DELETE FROM web_logins WHERE guild_id=? AND user_id=?")?
            .execute(ids.each_ref())?;
        tx.commit()?;
        Ok(count)
    }
}
