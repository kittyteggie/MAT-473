//! tagbot/storage.py: TEGCpoints, movimientos, rachas y topes diarios.
use super::*;
use rusqlite::{ToSql, params_from_iter};

pub const TEGC_FIELDS: [&str; 9] = [
    "balance",
    "earned",
    "streak",
    "best",
    "last_day",
    "freezes",
    "shields",
    "title",
    "boost_until",
];

fn log(
    db: &Connection,
    g: &str,
    u: &str,
    delta: i64,
    reason: &str,
    stamp: String,
) -> StoreResult<()> {
    exec(
        db,
        "INSERT INTO tegc_log (guild_id, user_id, delta, reason, created)
         VALUES (?,?,?,?,?)",
        params![
            g,
            u,
            delta,
            reason.chars().take(200).collect::<String>(),
            stamp
        ],
    )?;
    Ok(())
}

impl<C: Access> Store<C> {
    pub fn tegc(&self, guild_id: u64, user_id: u64) -> StoreResult<Tegc> {
        Ok(one(
            &*self.connection()?,
            "SELECT guild_id, user_id, balance, earned, streak, best, last_day, freezes,
             shields, title, boost_until FROM tegc_points
             WHERE guild_id=? AND user_id=?",
            [guild_id.to_string(), user_id.to_string()],
            Tegc::read,
        )?
        .unwrap_or_else(|| Tegc {
            guild_id,
            user_id,
            ..Default::default()
        }))
    }

    pub fn tegc_add(
        &self,
        guild_id: u64,
        user_id: u64,
        delta: i64,
        reason: &str,
    ) -> StoreResult<i64> {
        Ok(self.tegc_adjust(guild_id, user_id, delta, reason)?.0)
    }

    pub fn tegc_adjust(
        &self,
        guild_id: u64,
        user_id: u64,
        delta: i64,
        reason: &str,
    ) -> StoreResult<(i64, i64)> {
        let (g, u) = (guild_id.to_string(), user_id.to_string());
        self.transaction(|tx| {
            exec(
                tx.conn,
                "INSERT OR IGNORE INTO tegc_points (guild_id,user_id) VALUES (?,?)",
                [&g, &u],
            )?;
            let balance = tx.tegc(guild_id, user_id)?.balance;
            let delta = delta.max(balance.saturating_neg());
            let new = balance
                .checked_add(delta)
                .ok_or(rusqlite::Error::IntegralValueOutOfRange(0, balance))?;
            exec(
                tx.conn,
                "UPDATE tegc_points SET balance=balance+?, earned=earned+MAX(0,?)
                 WHERE guild_id=? AND user_id=?",
                params![delta, delta, g, u],
            )?;
            log(tx.conn, &g, &u, delta, reason, self.stamp())?;
            Ok((new, delta))
        })
    }

    pub fn tegc_spend(
        &self,
        guild_id: u64,
        user_id: u64,
        amount: i64,
        reason: &str,
    ) -> StoreResult<bool> {
        if amount <= 0 {
            return Ok(false);
        }
        let (g, u) = (guild_id.to_string(), user_id.to_string());
        self.transaction(|tx| {
            let charged = exec(
                tx.conn,
                "UPDATE tegc_points SET balance=balance-?
                 WHERE guild_id=? AND user_id=? AND balance>=?",
                params![amount, g, u, amount],
            )? > 0;
            if charged {
                log(tx.conn, &g, &u, -amount, reason, self.stamp())?;
            }
            Ok(charged)
        })
    }

    pub fn tegc_transfer(
        &self,
        guild_id: u64,
        sender: u64,
        receiver: u64,
        amount: i64,
    ) -> StoreResult<bool> {
        if sender == receiver {
            return Ok(false);
        }
        self.transaction(|tx| {
            if !tx.tegc_spend(guild_id, sender, amount, &format!("pago a {receiver}"))? {
                return Ok(false);
            }
            let (g, u) = (guild_id.to_string(), receiver.to_string());
            exec(
                tx.conn,
                "INSERT OR IGNORE INTO tegc_points (guild_id,user_id) VALUES (?,?)",
                [&g, &u],
            )?;
            exec(
                tx.conn,
                "UPDATE tegc_points SET balance=balance+? WHERE guild_id=? AND user_id=?",
                params![amount, g, u],
            )?;
            log(
                tx.conn,
                &g,
                &u,
                amount,
                &format!("pago de {sender}"),
                self.stamp(),
            )?;
            Ok(true)
        })
    }

    /// Solo los nombres de la lista cerrada pasan al SQL; los valores siempre se enlazan.
    pub fn tegc_set(
        &self,
        guild_id: u64,
        user_id: u64,
        values: &[(&str, &dyn ToSql)],
    ) -> StoreResult<()> {
        let mut assignments = String::new();
        let mut unknown = Vec::new();
        for &(field, _) in values {
            if !TEGC_FIELDS.contains(&field) {
                unknown.push(format!("'{field}'"));
                continue;
            }
            if !assignments.is_empty() {
                assignments.push(',');
            }
            assignments.push_str(field);
            assignments.push_str("=?");
        }
        if !unknown.is_empty() {
            return Err(StoreError::UnknownFields(format!(
                "{{{}}}",
                unknown.join(", ")
            )));
        }
        let sql = format!("UPDATE tegc_points SET {assignments} WHERE guild_id=? AND user_id=?");
        let (g, u) = (guild_id.to_string(), user_id.to_string());
        self.transaction(|tx| {
            exec(
                tx.conn,
                "INSERT OR IGNORE INTO tegc_points (guild_id,user_id) VALUES (?,?)",
                [&g, &u],
            )?;
            let args = values
                .iter()
                .map(|pair| pair.1)
                .chain([&g as &dyn ToSql, &u]);
            exec(tx.conn, &sql, params_from_iter(args))?;
            Ok(())
        })
    }

    /// Solo los primeros cap mensajes dan puntos, incluso con la bonificación doble.
    pub fn tegc_message(
        &self,
        guild_id: u64,
        user_id: u64,
        day: &str,
        points: i64,
        cap: i64,
    ) -> StoreResult<(i64, i64)> {
        let (g, u) = (guild_id.to_string(), user_id.to_string());
        self.transaction(|tx| {
            exec(
                tx.conn,
                "INSERT INTO tegc_days (guild_id, user_id, day) VALUES (?,?,?)
                 ON CONFLICT(guild_id, user_id, day) DO NOTHING",
                params![g, u, day],
            )?;
            let messages: i64 = tx
                .conn
                .prepare_cached(
                    "SELECT messages FROM tegc_days WHERE guild_id=? AND user_id=? AND day=?",
                )?
                .query_row(params![g, u, day], first)?;
            let given = if messages < cap { points.max(0) } else { 0 };
            exec(
                tx.conn,
                "UPDATE tegc_days SET messages=messages+1, points=points+?
                 WHERE guild_id=? AND user_id=? AND day=?",
                params![given, g, u, day],
            )?;
            if given > 0 {
                exec(
                    tx.conn,
                    "INSERT OR IGNORE INTO tegc_points (guild_id,user_id) VALUES (?,?)",
                    [&g, &u],
                )?;
                exec(
                    tx.conn,
                    "UPDATE tegc_points SET balance=balance+?, earned=earned+?
                     WHERE guild_id=? AND user_id=?",
                    params![given, given, g, u],
                )?;
            }
            Ok((
                messages
                    .checked_add(1)
                    .ok_or(rusqlite::Error::IntegralValueOutOfRange(0, messages))?,
                given,
            ))
        })
    }

    pub fn tegc_today(&self, guild_id: u64, user_id: u64, day: &str) -> StoreResult<i64> {
        Ok(one(
            &*self.connection()?,
            "SELECT messages FROM tegc_days WHERE guild_id=? AND user_id=? AND day=?",
            params![guild_id.to_string(), user_id.to_string(), day],
            first,
        )?
        .unwrap_or(0))
    }

    pub fn tegc_all(&self, guild_id: u64) -> StoreResult<Vec<Tegc>> {
        rows(
            &*self.scan()?,
            "SELECT guild_id, user_id, balance, earned, streak, best, last_day, freezes,
             shields, title, boost_until FROM tegc_points WHERE guild_id=?",
            [guild_id.to_string()],
            Tegc::read,
        )
    }
}
