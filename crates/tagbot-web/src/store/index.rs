//! Port de tagbot/web/store.py: clasificación de tags y caché de enlaces.
use super::*;
use serde_json::Value;
use std::borrow::Cow;

#[derive(Debug, Clone, Copy)]
pub struct IndexOptions<'a> {
    pub content: Option<&'a str>,
    pub kind: &'a str,
    pub thumb: &'a str,
    pub count: i64,
    pub reason: &'a str,
    pub verified: bool,
    pub fails: i64,
    pub again: TimeDelta,
}

impl Default for IndexOptions<'_> {
    fn default() -> Self {
        Self {
            content: None,
            kind: "",
            thumb: "",
            count: 0,
            reason: "",
            verified: false,
            fails: 0,
            again: TimeDelta::days(7),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct IndexEntry {
    pub tag_id: String,
    pub stamp: String,
    pub status: String,
    pub kind: String,
    pub thumb: String,
    pub count: i64,
    pub reason: String,
    pub verified: i64,
    pub fails: i64,
    pub checked: String,
    pub next: String,
}

#[derive(Debug, Serialize)]
pub struct DueTag {
    #[serde(flatten)]
    pub tag: Tag,
    pub status: String,
    pub fails: i64,
    pub verified: i64,
}

pub fn unfurl_key(key: &str) -> Cow<'_, str> {
    if key.len() <= 300 || key.chars().nth(300).is_none() {
        Cow::Borrowed(key)
    } else {
        Cow::Owned(format!("{}#{}", py::prefix(key, 120), digest(key)))
    }
}

impl WebStore {
    /// Descarta comprobaciones antiguas si cambió la fecha o el contenido del tag.
    pub fn index_put(
        &self,
        tag_id: &str,
        tag_stamp: &str,
        status: &str,
        opts: IndexOptions<'_>,
    ) -> Result<()> {
        let now = self.now();
        self.execute(
            "INSERT OR REPLACE INTO web_index
            (tag_id,stamp,status,kind,thumb,count,reason,verified,fails,checked,next)
            SELECT ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11 WHERE EXISTS
            (SELECT 1 FROM tags WHERE id=?1 AND COALESCE(edited,created)=?2
            AND (?12 IS NULL OR content=?12))",
            params![
                tag_id,
                tag_stamp,
                status,
                opts.kind,
                py::prefix(opts.thumb, 1000),
                opts.count,
                py::prefix(opts.reason, 200),
                opts.verified,
                opts.fails,
                stamp(now),
                later(now, opts.again)?,
                opts.content
            ],
        )?;
        Ok(())
    }

    pub fn index_get(&self, tag_id: &str) -> Result<Option<IndexEntry>> {
        self.optional(
            "SELECT tag_id,stamp,status,kind,thumb,count,reason,verified,fails,checked,next
            FROM web_index WHERE tag_id=?",
            [tag_id],
            |r| {
                Ok(IndexEntry {
                    tag_id: r.get(0)?,
                    stamp: r.get(1)?,
                    status: r.get(2)?,
                    kind: r.get(3)?,
                    thumb: r.get(4)?,
                    count: r.get(5)?,
                    reason: r.get(6)?,
                    verified: r.get(7)?,
                    fails: r.get(8)?,
                    checked: r.get(9)?,
                    next: r.get(10)?,
                })
            },
        )
    }

    pub fn index_drop(&self, tag_id: &str) -> Result<()> {
        self.execute("DELETE FROM web_index WHERE tag_id=?", [tag_id])?;
        Ok(())
    }

    /// Si falla la red, se conserva el resultado y se programa otro intento.
    pub fn index_postpone(&self, tag_id: &str, tag_stamp: &str, again: TimeDelta) -> Result<()> {
        self.execute(
            "UPDATE web_index SET next=? WHERE tag_id=? AND stamp=?",
            params![later(self.now(), again)?, tag_id, tag_stamp],
        )?;
        Ok(())
    }

    pub fn index_missing(&self, guild_id: u64, limit: i64) -> Result<Vec<Tag>> {
        self.scan_rows(
            concat!(
                "SELECT ",
                tag_fields!(),
                " FROM tags t",
                index!(),
                "WHERE t.guild_id=? AND t.alias_of IS NULL
            AND t.nsfw=0 AND i.tag_id IS NULL ORDER BY t.uses DESC LIMIT ?"
            ),
            (guild_id.to_string(), limit),
            Tag::read,
        )
    }

    pub fn index_due(&self, guild_id: u64, limit: i64) -> Result<Vec<DueTag>> {
        self.scan_rows(
            concat!(
                "SELECT ",
                tag_fields!(),
                ", i.status, i.fails, i.verified FROM tags t JOIN ",
                current_index!(),
                "WHERE t.guild_id=? AND t.alias_of IS NULL AND t.nsfw=0 AND i.next<=?
            ORDER BY i.verified, t.uses DESC LIMIT ?"
            ),
            (guild_id.to_string(), stamp(self.now()), limit),
            |r| {
                Ok(DueTag {
                    tag: Tag::read(r)?,
                    status: r.get(16)?,
                    fails: r.get(17)?,
                    verified: r.get(18)?,
                })
            },
        )
    }

    pub fn index_summary(&self, guild_id: u64) -> Result<Counts> {
        self.scan_rows(
            concat!(
                "SELECT i.status || CASE WHEN i.verified THEN '' ELSE '?' END, COUNT(*)
            FROM tags t JOIN ",
                current_index!(),
                "WHERE t.guild_id=? GROUP BY 1"
            ),
            [guild_id.to_string()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    pub fn index_prune(&self) -> Result<()> {
        self.execute(
            "DELETE FROM web_index WHERE tag_id NOT IN (SELECT id FROM tags)",
            [],
        )?;
        Ok(())
    }

    pub fn unfurl(&self, key: &str) -> Result<Option<(f64, Value)>> {
        let row = self.optional(
            "SELECT value, expires FROM web_unfurl WHERE key=? AND expires>?",
            (unfurl_key(key), self.timestamp()),
            |r| Ok((r.get::<_, String>(0)?, r.get(1)?)),
        )?;
        Ok(row.and_then(|(raw, expires)| {
            serde_json::from_str(&raw)
                .ok()
                .map(|value| (expires, value))
        }))
    }

    pub fn save_unfurl(&self, key: &str, value: &Value, expires: f64) -> Result<()> {
        self.execute(
            "INSERT OR REPLACE INTO web_unfurl VALUES (?,?,?)",
            (unfurl_key(key), py::dumps(value)?, expires),
        )?;
        Ok(())
    }

    pub fn drop_unfurl(&self, key: &str) -> Result<()> {
        self.execute("DELETE FROM web_unfurl WHERE key=?", [unfurl_key(key)])?;
        Ok(())
    }

    pub fn prune_unfurl(&self) -> Result<()> {
        self.execute("DELETE FROM web_unfurl WHERE expires<?", [self.timestamp()])?;
        Ok(())
    }

    fn timestamp(&self) -> f64 {
        self.now().timestamp_micros() as f64 / 1e6
    }
}
