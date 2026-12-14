//! Port de tagbot/web/store.py: avisos, preferencias, juego, subidas y actividad.
use super::*;

#[derive(Debug, Serialize, Default)]
pub struct GuessStats {
    pub correct: i64,
    pub total: i64,
    pub streak: i64,
    pub best: i64,
}

impl GuessStats {
    fn read(r: &Row<'_>) -> SqlResult<Self> {
        Ok(Self {
            correct: r.get(0)?,
            total: r.get(1)?,
            streak: r.get(2)?,
            best: r.get(3)?,
        })
    }
}

#[derive(Debug, Serialize)]
pub struct GuessLeader {
    #[serde(serialize_with = "as_text")]
    pub user_id: u64,
    pub correct: i64,
    pub total: i64,
    pub best: i64,
}

#[derive(Debug, Serialize)]
pub struct Activity {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(serialize_with = "actor_text")]
    pub actor: Option<u64>,
    pub tag_id: String,
    pub text: String,
    pub n: i64,
    pub created: String,
}

fn actor_text<S: Serializer>(actor: &Option<u64>, s: S) -> std::result::Result<S::Ok, S::Error> {
    match actor {
        Some(id) => s.collect_str(id),
        None => s.serialize_str(""),
    }
}

macro_rules! visible_tags {
    () => {
        concat!(
            " JOIN tags t ON t.id=e.tag_id",
            index!(),
            "WHERE ",
            shown!(),
            "AND "
        )
    };
}

// Los votos y las reacciones se agrupan por tag y día, sin revelar quiénes son.
const ACTIVITY: &str = concat!(
    "SELECT 'comment' AS type,e.user_id AS actor,e.tag_id,e.content AS text,1 AS n,e.created AS created
    FROM web_comments e", visible_tags!(),
    "e.guild_id=?1 AND t.owner_id=?2 AND e.user_id<>?2 AND e.created>=?3
    UNION ALL SELECT 'mention',e.user_id,e.tag_id,e.content,1,e.created FROM web_comments e", visible_tags!(),
    "e.guild_id=?1 AND t.owner_id<>?2 AND e.user_id<>?2 AND e.created>=?3
    AND e.content LIKE '%<@' || ?2 || '>%'
    UNION ALL SELECT 'follow',f.follower_id,'','',1,f.created FROM web_follows f
    WHERE f.guild_id=?1 AND f.followed_id=?2 AND f.created>=?3
    UNION ALL SELECT 'vote','',e.tag_id,'',COUNT(*),MAX(e.created) FROM tag_votes e", visible_tags!(),
    "e.guild_id=?1 AND t.owner_id=?2 AND e.user_id<>?2 AND e.value=1 AND e.created>=?3
    GROUP BY e.tag_id,substr(e.created,1,10)
    UNION ALL SELECT 'reaction','',e.tag_id,group_concat(DISTINCT e.emoji),COUNT(*),MAX(e.created)
    FROM web_reactions e", visible_tags!(),
    "e.guild_id=?1 AND t.owner_id=?2 AND e.user_id<>?2 AND e.created>=?3
    GROUP BY e.tag_id,substr(e.created,1,10)
    ORDER BY created DESC LIMIT ?4"
);

const PREF: &str = "SELECT value FROM web_prefs WHERE guild_id=? AND user_id=? AND key=?";
const SET_PREF: &str = "INSERT OR REPLACE INTO web_prefs VALUES (?,?,?,?)";

fn seen(db: &Connection, g: &str, u: &str) -> SqlResult<DateTime<FixedOffset>> {
    let raw: Option<String> = db
        .prepare_cached(PREF)?
        .query_row([g, u, "activity_seen"], first)
        .optional()?;
    Ok(raw.as_deref().and_then(parse_date).unwrap_or_else(|| {
        chrono::NaiveDate::from_ymd_opt(1, 1, 1)
            .expect("fecha constante válida")
            .and_time(chrono::NaiveTime::MIN)
            .and_utc()
            .fixed_offset()
    }))
}

impl WebStore {
    pub fn pref(&self, guild_id: u64, user_id: u64, key: &str, default: &str) -> Result<String> {
        Ok(self
            .optional(
                PREF,
                (guild_id.to_string(), user_id.to_string(), key),
                first,
            )?
            .unwrap_or_else(|| default.into()))
    }

    pub fn set_pref(&self, guild_id: u64, user_id: u64, key: &str, value: &str) -> Result<()> {
        self.execute(
            SET_PREF,
            (guild_id.to_string(), user_id.to_string(), key, value),
        )?;
        Ok(())
    }

    pub fn milestone(&self, tag_id: &str, value: i64) -> Result<bool> {
        Ok(self.execute(
            "INSERT OR IGNORE INTO web_milestones VALUES (?,?)",
            (tag_id, value),
        )? == 1)
    }

    pub fn award(&self, guild_id: u64, week: &str, user_id: u64, tag_id: &str) -> Result<bool> {
        Ok(self.execute(
            "INSERT OR IGNORE INTO web_awards VALUES (?,?,?,?)",
            (guild_id.to_string(), week, user_id.to_string(), tag_id),
        )? == 1)
    }

    pub fn awards(&self, guild_id: u64, user_id: u64) -> Result<i64> {
        self.one(
            "SELECT COUNT(*) FROM web_awards WHERE guild_id=? AND user_id=?",
            [guild_id.to_string(), user_id.to_string()],
            first,
        )
    }

    pub fn guess_owners(&self, guild_id: u64, minimum: i64) -> Result<Vec<OwnerId>> {
        self.scan_rows(
            concat!(
                "SELECT t.owner_id FROM tags t",
                index!(),
                "WHERE t.guild_id=? AND ",
                shown!(),
                "GROUP BY t.owner_id HAVING COUNT(*)>=? ORDER BY COUNT(*) DESC"
            ),
            (guild_id.to_string(), minimum),
            |r| OwnerId::read(r, 0),
        )
    }

    pub fn guess_result(&self, guild_id: u64, user_id: u64, correct: bool) -> Result<GuessStats> {
        // El UPSERT devuelve el marcador actualizado sin otras dos consultas por respuesta.
        self.one(
            "INSERT INTO web_guess (guild_id,user_id,correct,total,streak,best)
            VALUES (?1,?2,?3,1,?3,?3) ON CONFLICT(guild_id,user_id) DO UPDATE SET
            correct=correct+?3,total=total+1,streak=(streak+1)*?3,best=MAX(best,(streak+1)*?3)
            RETURNING correct,total,streak,best",
            (guild_id.to_string(), user_id.to_string(), correct),
            GuessStats::read,
        )
    }

    pub fn guess_stats(&self, guild_id: u64, user_id: u64) -> Result<GuessStats> {
        Ok(self
            .optional(
                "SELECT correct,total,streak,best FROM web_guess WHERE guild_id=? AND user_id=?",
                [guild_id.to_string(), user_id.to_string()],
                GuessStats::read,
            )?
            .unwrap_or_default())
    }

    pub fn guess_top(&self, guild_id: u64, limit: i64) -> Result<Vec<GuessLeader>> {
        self.scan_rows(
            "SELECT user_id,correct,total,best FROM web_guess WHERE guild_id=? AND total>0
            ORDER BY correct DESC,best DESC LIMIT ?",
            (guild_id.to_string(), limit),
            |r| {
                Ok(GuessLeader {
                    user_id: snowflake(r, 0)?,
                    correct: r.get(1)?,
                    total: r.get(2)?,
                    best: r.get(3)?,
                })
            },
        )
    }

    pub fn upload_usage(&self, guild_id: u64, user_id: u64) -> Result<(i64, i64)> {
        self.one(
            "SELECT COUNT(*),COALESCE(SUM(size),0) FROM web_uploads
            WHERE guild_id=? AND user_id=? AND created>?",
            [
                guild_id.to_string(),
                user_id.to_string(),
                later(self.now(), TimeDelta::days(-1))?,
            ],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    pub fn add_upload(&self, file: &str, guild_id: u64, user_id: u64, size: i64) -> Result<()> {
        self.execute(
            "INSERT INTO web_uploads VALUES (?,?,?,?,?)",
            (
                file,
                guild_id.to_string(),
                user_id.to_string(),
                size,
                stamp(self.now()),
            ),
        )?;
        Ok(())
    }

    pub fn activity(&self, guild_id: u64, user_id: u64, limit: i64) -> Result<Vec<Activity>> {
        self.rows(
            ACTIVITY,
            (
                guild_id.to_string(),
                user_id.to_string(),
                later(self.now(), TimeDelta::days(-60))?,
                limit,
            ),
            |r| {
                Ok(Activity {
                    kind: r.get(0)?,
                    actor: if r.get_ref(1)?.as_str()?.is_empty() {
                        None
                    } else {
                        Some(snowflake(r, 1)?)
                    },
                    tag_id: r.get(2)?,
                    text: r.get(3)?,
                    n: r.get(4)?,
                    created: r.get(5)?,
                })
            },
        )
    }

    pub fn activity_seen(&self, guild_id: u64, user_id: u64) -> Result<DateTime<FixedOffset>> {
        Ok(seen(
            &self.db.lock(),
            &guild_id.to_string(),
            &user_id.to_string(),
        )?)
    }

    pub fn unread(&self, guild_id: u64, user_id: u64) -> Result<usize> {
        let (g, u) = (guild_id.to_string(), user_id.to_string());
        let db = self.db.lock();
        let moment = seen(&db, &g, &u)?;
        // Misma ventana que la bandeja, sin copiar el texto de todos los comentarios.
        let mut stmt = db.prepare_cached(ACTIVITY)?;
        let mut rows = stmt.query((g, u, later(self.now(), TimeDelta::days(-60))?, 60))?;
        let mut count = 0;
        while let Some(r) = rows.next()? {
            count += usize::from(is_after(
                r.get_ref(5)?.as_str().map_err(rusqlite::Error::from)?,
                moment,
            ));
        }
        Ok(count)
    }

    /// No marcar como vistos los avisos recibidos mientras se leía la lista.
    pub fn mark_read(&self, guild_id: u64, user_id: u64, until: &str) -> Result<()> {
        let now = self.now().fixed_offset();
        let moment = parse_date(until).unwrap_or(now).min(now);
        let (g, u) = (guild_id.to_string(), user_id.to_string());
        let db = self.db.lock();
        if moment > seen(&db, &g, &u)? {
            db.prepare_cached(SET_PREF)?
                .execute((g, u, "activity_seen", isoformat(moment)))?;
        }
        Ok(())
    }

    pub fn known_people(&self, guild_id: u64) -> Result<Vec<u64>> {
        let db = self.db.scan();
        let mut stmt = db.prepare_cached(
            "SELECT id FROM (
            SELECT owner_id AS id,COUNT(*) AS n FROM tags WHERE guild_id=?1 GROUP BY owner_id
            UNION ALL SELECT user_id,0 FROM web_sessions WHERE guild_id=?1
            UNION ALL SELECT user_id,0 FROM web_comments WHERE guild_id=?1
            ) GROUP BY id ORDER BY MAX(n) DESC",
        )?;
        let mut rows = stmt.query([guild_id.to_string()])?;
        let mut ids = Vec::new();
        while let Some(r) = rows.next()? {
            let raw = r.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
            if !raw.starts_with('+')
                && let Ok(id) = raw.parse()
            {
                ids.push(id)
            }
        }
        Ok(ids)
    }
}
