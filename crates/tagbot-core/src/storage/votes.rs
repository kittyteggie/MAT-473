//! tagbot/storage.py: votos, ranking y juego de adivinar el autor.
use super::*;

impl<C: Access> Store<C> {
    // Mantener el orden de tags_guild_source de Python aunque la web añada otro índice.
    pub fn guess_candidates(&self, guild_id: u64) -> StoreResult<Vec<GuessCandidate>> {
        rows(
            &*self.scan()?,
            "SELECT id, name, owner_id, nsfw, created FROM tags
             WHERE guild_id=? AND alias_of IS NULL ORDER BY source_id, rowid",
            [guild_id.to_string()],
            GuessCandidate::read,
        )
    }

    pub fn guess_record(&self, guild_id: u64, user_id: u64, correct: bool) -> StoreResult<()> {
        self.write(
            "INSERT INTO guess_scores (guild_id, user_id, correct, total)
             VALUES (?,?,?,1) ON CONFLICT(guild_id, user_id) DO UPDATE
             SET correct=correct+excluded.correct, total=total+1",
            params![guild_id.to_string(), user_id.to_string(), correct],
        )?;
        Ok(())
    }

    pub fn guess_stats(&self, guild_id: u64, user_id: u64) -> StoreResult<(i64, i64)> {
        Ok(one(
            &*self.connection()?,
            "SELECT correct, total FROM guess_scores WHERE guild_id=? AND user_id=?",
            [guild_id.to_string(), user_id.to_string()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?
        .unwrap_or_default())
    }

    pub fn guess_top(&self, guild_id: u64, limit: i64) -> StoreResult<Vec<GuessScore>> {
        rows(
            &*self.scan()?,
            "SELECT user_id, correct, total FROM guess_scores
             WHERE guild_id=? AND total>0
             ORDER BY correct DESC, total ASC, user_id LIMIT ?",
            params![guild_id.to_string(), limit],
            GuessScore::read,
        )
    }

    pub fn vote(&self, guild_id: u64, tag_id: &str, user_id: u64, value: i64) -> StoreResult<i64> {
        if !matches!(value, 1 | -1) {
            bail!("Un voto es +1 o -1.");
        }
        let u = user_id.to_string();
        self.transaction(|tx| {
            if one(
                tx.conn,
                "SELECT value FROM tag_votes WHERE tag_id=? AND user_id=?",
                [tag_id, &u],
                first,
            )? == Some(value)
            {
                exec(
                    tx.conn,
                    "DELETE FROM tag_votes WHERE tag_id=? AND user_id=?",
                    [tag_id, &u],
                )?;
                return Ok(0);
            }
            exec(
                tx.conn,
                "INSERT INTO tag_votes (tag_id, guild_id, user_id, value, created)
                 VALUES (?,?,?,?,?) ON CONFLICT(tag_id, user_id) DO UPDATE
                 SET value=excluded.value, created=excluded.created",
                params![tag_id, guild_id.to_string(), u, value, self.stamp()],
            )?;
            Ok(value)
        })
    }

    pub fn vote_summary(&self, tag_id: &str, user_id: u64) -> StoreResult<(i64, i64, i64)> {
        Ok(self
            .connection()?
            .prepare_cached(
                "SELECT COALESCE(SUM(value=1),0) AS ups, COALESCE(SUM(value=-1),0) AS downs,
                 COALESCE(SUM(CASE WHEN user_id=? THEN value END),0) AS mine
                 FROM tag_votes WHERE tag_id=?",
            )?
            .query_row(params![user_id.to_string(), tag_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?)
    }

    pub fn vote_ranking(
        &self,
        guild_id: u64,
        worst: bool,
        include_nsfw: bool,
    ) -> StoreResult<Vec<Ranking>> {
        let query = if worst {
            "SELECT t.name, t.name_key, t.alias_of, t.imported, t.nsfw, SUM(v.value=1) AS
             ups, SUM(v.value=-1) AS downs, SUM(v.value) AS score
             FROM tag_votes v JOIN tags t ON t.id=v.tag_id AND t.guild_id=v.guild_id
             WHERE v.guild_id=? AND (? OR t.nsfw=0) GROUP BY t.id
             ORDER BY score ASC, downs DESC, t.name_key"
        } else {
            "SELECT t.name, t.name_key, t.alias_of, t.imported, t.nsfw, SUM(v.value=1) AS
             ups, SUM(v.value=-1) AS downs, SUM(v.value) AS score
             FROM tag_votes v JOIN tags t ON t.id=v.tag_id AND t.guild_id=v.guild_id
             WHERE v.guild_id=? AND (? OR t.nsfw=0) GROUP BY t.id
             ORDER BY score DESC, ups DESC, t.name_key"
        };
        rows(
            &*self.scan()?,
            query,
            params![guild_id.to_string(), include_nsfw],
            |r| {
                let (ups, downs, score) = (r.get(5)?, r.get(6)?, r.get(7)?);
                Ok(Ranking {
                    name: r.get(0)?,
                    name_key: r.get(1)?,
                    alias_of: r.get(2)?,
                    imported: r.get(3)?,
                    nsfw: r.get(4)?,
                    ups,
                    downs,
                    score,
                    note: format!("{score:+} ({ups}⬆️ {downs}⬇️)"),
                })
            },
        )
    }

    pub fn shuffle_names(&self, guild_id: u64, include_nsfw: bool) -> StoreResult<Vec<String>> {
        let query = if include_nsfw {
            "SELECT name FROM tags WHERE guild_id=? AND alias_of IS NULL ORDER BY source_id, rowid"
        } else {
            "SELECT name FROM tags WHERE guild_id=? AND alias_of IS NULL AND nsfw=0 ORDER BY source_id, rowid"
        };
        rows(&*self.scan()?, query, [guild_id.to_string()], first)
    }
}
