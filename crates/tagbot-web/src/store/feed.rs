//! Port de tagbot/web/store.py: consultas del feed, perfiles y estadísticas.
use super::*;
use std::fmt;

/// Los JSON de NotSoBot también admiten identificadores de autor que no son de Discord.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum OwnerId {
    Discord(u64),
    Imported(String),
}

impl OwnerId {
    pub(super) fn read(r: &Row<'_>, col: usize) -> SqlResult<Self> {
        let raw = r.get_ref(col)?.as_str()?;
        Ok(match raw.parse() {
            Ok(id) if !raw.starts_with('+') && (!raw.starts_with('0') || raw == "0") => {
                Self::Discord(id)
            }
            _ => Self::Imported(raw.into()),
        })
    }
}

impl fmt::Display for OwnerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Discord(id) => id.fmt(f),
            Self::Imported(id) => f.write_str(id),
        }
    }
}

impl Serialize for OwnerId {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

#[derive(Debug, Serialize)]
pub struct Tag {
    pub id: String,
    #[serde(serialize_with = "as_text")]
    pub guild_id: u64,
    pub name: String,
    pub name_key: String,
    pub content: String,
    pub owner_id: OwnerId,
    pub alias_of: Option<String>,
    pub created: String,
    pub edited: Option<String>,
    pub last_used: Option<String>,
    pub uses: i64,
    pub locked: i64,
    pub nsfw: i64,
    pub imported: i64,
    pub source_id: Option<String>,
    pub source_json: String,
}

impl Tag {
    pub(super) fn read(r: &Row<'_>) -> SqlResult<Self> {
        Ok(Self {
            id: r.get(0)?,
            guild_id: snowflake(r, 1)?,
            name: r.get(2)?,
            name_key: r.get(3)?,
            content: r.get(4)?,
            owner_id: OwnerId::read(r, 5)?,
            alias_of: r.get(6)?,
            created: r.get(7)?,
            edited: r.get(8)?,
            last_used: r.get(9)?,
            uses: r.get(10)?,
            locked: r.get(11)?,
            nsfw: r.get(12)?,
            imported: r.get(13)?,
            source_id: r.get(14)?,
            source_json: r.get(15)?,
        })
    }

    pub fn stamp(&self) -> &str {
        self.edited.as_deref().unwrap_or(&self.created)
    }
}

#[derive(Debug, Serialize)]
pub struct TagRow {
    #[serde(flatten)]
    pub tag: Tag,
    pub ups: i64,
    pub downs: i64,
    pub mine: i64,
    pub comments: i64,
    pub views: i64,
    pub status: Option<String>,
    pub kind: String,
    pub thumb: String,
    pub media_count: i64,
    pub verified: i64,
    #[serde(flatten)]
    pub viewer: Option<ViewerData>,
}

#[derive(Debug, Serialize, Default)]
pub struct ViewerData {
    pub reactions: Counts,
    pub reacted: Vec<String>,
    pub saved: bool,
}

impl TagRow {
    fn read(r: &Row<'_>) -> SqlResult<Self> {
        Ok(Self {
            tag: Tag::read(r)?,
            ups: r.get(16)?,
            downs: r.get(17)?,
            mine: r.get(18)?,
            comments: r.get(19)?,
            views: r.get(20)?,
            status: r.get(21)?,
            kind: r.get(22)?,
            thumb: r.get(23)?,
            media_count: r.get(24)?,
            verified: r.get(25)?,
            viewer: None,
        })
    }
}

#[derive(Debug, Serialize)]
pub struct DeckTag {
    pub id: String,
    pub owner_id: OwnerId,
    pub uses: i64,
    pub content: String,
    pub score: i64,
    pub kind: String,
}

#[derive(Debug, Serialize)]
pub struct Profile {
    pub tags: i64,
    pub uses: i64,
    pub score: i64,
}
#[derive(Debug, Serialize)]
pub struct Stats {
    pub tags: i64,
    pub uses: i64,
    pub authors: i64,
}
#[derive(Debug, Serialize)]
pub struct Creator {
    pub owner_id: OwnerId,
    pub tags: i64,
    pub uses: i64,
    pub score: i64,
}
#[derive(Debug, Serialize)]
pub struct Totals {
    pub views: i64,
    pub comments: i64,
    pub reactions: i64,
    pub votes: i64,
    pub people: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct FeedOptions<'a> {
    pub offset: i64,
    pub limit: i64,
    pub owner_id: Option<u64>,
    pub query: &'a str,
    pub kind: &'a str,
}

impl Default for FeedOptions<'_> {
    fn default() -> Self {
        Self {
            offset: 0,
            limit: 20,
            owner_id: None,
            query: "",
            kind: "",
        }
    }
}

macro_rules! tag_columns {
    () => {
        concat!(
            "SELECT ",
            tag_fields!(),
            ",
        (SELECT COUNT(*) FROM tag_votes WHERE tag_id=t.id AND value=1) AS ups,
        (SELECT COUNT(*) FROM tag_votes WHERE tag_id=t.id AND value=-1) AS downs,
        COALESCE((SELECT value FROM tag_votes WHERE tag_id=t.id AND user_id=?1),0) AS mine,
        (SELECT COUNT(*) FROM web_comments WHERE tag_id=t.id) AS comments,
        (SELECT COUNT(*) FROM web_views WHERE tag_id=t.id) AS views,
        i.status AS status, COALESCE(i.kind,'') AS kind, COALESCE(i.thumb,'') AS thumb,
        COALESCE(i.count,0) AS media_count, COALESCE(i.verified,0) AS verified "
        )
    };
}

impl WebStore {
    pub fn feed(&self, guild_id: u64, mode: &str, opts: FeedOptions<'_>) -> Result<Vec<String>> {
        let owner = opts.owner_id.map(|id| id.to_string());
        self.feed_filtered(guild_id, mode, opts, owner.as_deref())
    }

    /// Los autores importados pueden tener identificadores de texto, incluso con ceros iniciales.
    pub fn feed_for_owner(
        &self,
        guild_id: u64,
        mode: &str,
        opts: FeedOptions<'_>,
        owner: &str,
    ) -> Result<Vec<String>> {
        self.feed_filtered(guild_id, mode, opts, (!owner.is_empty()).then_some(owner))
    }

    fn feed_filtered(
        &self,
        guild_id: u64,
        mode: &str,
        opts: FeedOptions<'_>,
        owner: Option<&str>,
    ) -> Result<Vec<String>> {
        // Solo «top» necesita sumar los votos. La búsqueda no penaliza el feed normal.
        macro_rules! base {
            () => {
                concat!(
                    "SELECT t.id FROM tags t",
                    index!(),
                    "WHERE t.guild_id=?1 AND ",
                    shown!(),
                    "AND (?2 IS NULL OR t.owner_id=?2) AND (?3 IS NULL OR i.kind=?3) "
                )
            };
        }
        macro_rules! feed_sql {
            ($order:expr) => {{
                if opts.query.is_empty() {
                    concat!(base!(),"ORDER BY ",$order," LIMIT ?4 OFFSET ?5")
                } else {
                    concat!(base!(),r"AND (t.name_key LIKE ?6 ESCAPE '\' OR (i.kind='text' AND t.content LIKE ?6 ESCAPE '\'))
                        ORDER BY CASE WHEN t.name_key=?7 THEN 0 WHEN t.name_key LIKE ?8 ESCAPE '\' THEN 1
                        WHEN t.name_key LIKE ?6 ESCAPE '\' THEN 2 ELSE 3 END, ",$order," LIMIT ?4 OFFSET ?5")
                }
            }}
        }
        let sql = match mode {
            "top" => feed_sql!(concat!(score!(), " DESC, t.uses DESC, t.name_key")),
            "new" => feed_sql!("t.created DESC, t.name_key"),
            "uses" => feed_sql!("t.uses DESC, t.name_key"),
            _ => feed_sql!("t.name_key"),
        };
        let g = guild_id.to_string();
        let kind = kind_filter(opts.kind);
        if opts.query.is_empty() {
            return self.scan_rows(sql, (g, owner, kind, opts.limit, opts.offset), first);
        }
        let key = py::casefold(opts.query);
        let mut escaped = String::with_capacity(key.len() + 1);
        for c in key.chars() {
            if matches!(c, '\\' | '%' | '_') {
                escaped.push('\\')
            }
            escaped.push(c);
        }
        escaped.push('%');
        self.scan_rows(
            sql,
            params![
                g,
                owner,
                kind,
                opts.limit,
                opts.offset,
                format!("%{escaped}"),
                key,
                escaped
            ],
            first,
        )
    }

    pub fn deck(&self, guild_id: u64) -> Result<Vec<DeckTag>> {
        self.scan_rows(
            concat!(
                "SELECT t.id,t.owner_id,t.uses,t.content,",
                score!(),
                ",COALESCE(i.kind,'')
            FROM tags t",
                index!(),
                "WHERE t.guild_id=? AND ",
                shown!(),
                "ORDER BY t.id"
            ),
            [guild_id.to_string()],
            |r| {
                Ok(DeckTag {
                    id: r.get(0)?,
                    owner_id: OwnerId::read(r, 1)?,
                    uses: r.get(2)?,
                    content: r.get(3)?,
                    score: r.get(4)?,
                    kind: r.get(5)?,
                })
            },
        )
    }

    pub fn seen_ids(&self, guild_id: u64, user_id: u64) -> Result<HashSet<String>> {
        self.scan_rows(
            "SELECT DISTINCT tag_id FROM web_views WHERE guild_id=? AND user_id=?",
            [guild_id.to_string(), user_id.to_string()],
            first,
        )
    }

    pub fn tag(&self, guild_id: u64, tag_id: &str, viewer_id: u64) -> Result<Option<TagRow>> {
        self.optional(
            concat!(
                tag_columns!(),
                "FROM tags t",
                index!(),
                "WHERE t.guild_id=?2 AND t.id=?3"
            ),
            (viewer_id.to_string(), guild_id.to_string(), tag_id),
            TagRow::read,
        )
    }

    /// Una sola consulta por lote. json_each mantiene orden y duplicados sin variar
    /// el SQL en función de la longitud de la página.
    pub fn tags(&self, guild_id: u64, ids: &[String], viewer_id: u64) -> Result<Vec<TagRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids = serde_json::to_string(ids)?;
        let sql = concat!(
            tag_columns!(),
            ",
            t.id IN (SELECT x.tag_id FROM web_collections c JOIN web_collection_items x
                ON x.collection_id=c.id WHERE c.guild_id=?2 AND c.owner_id=?1
                AND x.tag_id IN (SELECT value FROM json_each(?3))) AS saved,
            (SELECT json_group_array(json_array(emoji,n,mine)) FROM
                (SELECT emoji,COUNT(*) n,SUM(user_id=?1) mine FROM web_reactions
                 WHERE tag_id=t.id GROUP BY emoji ORDER BY emoji)) AS reactions
            FROM json_each(?3) j CROSS JOIN tags t ON t.id=j.value",
            index!(),
            "WHERE t.guild_id=?2"
        );
        self.rows(
            sql,
            (viewer_id.to_string(), guild_id.to_string(), ids),
            |r| {
                let mut row = TagRow::read(r)?;
                let mut viewer = ViewerData {
                    saved: r.get(26)?,
                    ..Default::default()
                };
                let raw = r.get_ref(27)?.as_str()?;
                if raw != "[]" {
                    let reactions: Vec<(String, i64, i64)> =
                        serde_json::from_str(raw).map_err(|e| {
                            rusqlite::Error::FromSqlConversionFailure(
                                r.as_ref().column_count() - 1,
                                rusqlite::types::Type::Text,
                                Box::new(e),
                            )
                        })?;
                    for (emoji, n, mine) in reactions {
                        if mine != 0 {
                            viewer.reacted.push(emoji.clone())
                        }
                        viewer.reactions.insert(emoji, n);
                    }
                }
                row.viewer = Some(viewer);
                Ok(row)
            },
        )
    }

    pub fn saved_ids(
        &self,
        guild_id: u64,
        user_id: u64,
        ids: &[String],
    ) -> Result<HashSet<String>> {
        if ids.is_empty() {
            return Ok(HashSet::new());
        }
        self.rows(
            "SELECT DISTINCT i.tag_id FROM web_collection_items i JOIN web_collections c
            ON c.id=i.collection_id WHERE c.guild_id=? AND c.owner_id=?
            AND i.tag_id IN (SELECT value FROM json_each(?))",
            [
                guild_id.to_string(),
                user_id.to_string(),
                serde_json::to_string(ids)?,
            ],
            first,
        )
    }

    pub fn profile(&self, guild_id: u64, user_id: u64) -> Result<Profile> {
        self.scan_one(
            concat!(
                "SELECT COUNT(*), COALESCE(SUM(t.uses),0),
            COALESCE(SUM((SELECT SUM(value) FROM tag_votes WHERE tag_id=t.id)),0)
            FROM tags t",
                index!(),
                "WHERE t.guild_id=? AND t.owner_id=? AND ",
                shown!()
            ),
            [guild_id.to_string(), user_id.to_string()],
            |r| {
                Ok(Profile {
                    tags: r.get(0)?,
                    uses: r.get(1)?,
                    score: r.get(2)?,
                })
            },
        )
    }

    pub fn stats(&self, guild_id: u64) -> Result<Stats> {
        self.scan_one(
            concat!(
                "SELECT COUNT(*),COALESCE(SUM(t.uses),0),COUNT(DISTINCT t.owner_id) FROM tags t",
                index!(),
                "WHERE t.guild_id=? AND ",
                shown!()
            ),
            [guild_id.to_string()],
            |r| {
                Ok(Stats {
                    tags: r.get(0)?,
                    uses: r.get(1)?,
                    authors: r.get(2)?,
                })
            },
        )
    }

    pub fn kinds(&self, guild_id: u64, owner_id: Option<u64>) -> Result<Counts> {
        self.scan_rows(
            concat!(
                "SELECT i.kind, COUNT(*) FROM tags t",
                index!(),
                "WHERE t.guild_id=?1 AND ",
                shown!(),
                "AND (?2 IS NULL OR t.owner_id=?2) AND i.kind<>'' GROUP BY 1"
            ),
            (guild_id.to_string(), owner_id.map(|id| id.to_string())),
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    pub fn liked_feed(
        &self,
        guild_id: u64,
        user_id: u64,
        offset: i64,
        limit: i64,
        kind: &str,
    ) -> Result<Vec<String>> {
        self.scan_rows(
            concat!(
                "SELECT t.id FROM tag_votes l JOIN tags t ON t.id=l.tag_id",
                index!(),
                "WHERE l.guild_id=? AND l.user_id=? AND l.value=1 AND ",
                shown!(),
                "AND (?3 IS NULL OR i.kind=?3) ORDER BY l.created DESC LIMIT ? OFFSET ?"
            ),
            (
                guild_id.to_string(),
                user_id.to_string(),
                kind_filter(kind),
                limit,
                offset,
            ),
            first,
        )
    }

    pub fn following_feed(
        &self,
        guild_id: u64,
        follower: u64,
        offset: i64,
        limit: i64,
        kind: &str,
    ) -> Result<Vec<String>> {
        self.scan_rows(
            concat!(
                "SELECT t.id FROM tags t JOIN web_follows f
            ON f.followed_id=t.owner_id AND f.guild_id=t.guild_id",
                index!(),
                "WHERE t.guild_id=? AND f.follower_id=? AND ",
                shown!(),
                "AND (?3 IS NULL OR i.kind=?3) ORDER BY t.created DESC LIMIT ? OFFSET ?"
            ),
            (
                guild_id.to_string(),
                follower.to_string(),
                kind_filter(kind),
                limit,
                offset,
            ),
            first,
        )
    }

    pub fn collection_feed(
        &self,
        collection_id: i64,
        offset: i64,
        limit: i64,
        kind: &str,
    ) -> Result<Vec<String>> {
        self.scan_rows(
            concat!(
                "SELECT t.id FROM web_collection_items c JOIN tags t ON t.id=c.tag_id",
                index!(),
                "WHERE c.collection_id=? AND ",
                shown!(),
                "AND (?2 IS NULL OR i.kind=?2) ORDER BY c.added DESC LIMIT ? OFFSET ?"
            ),
            (collection_id, kind_filter(kind), limit, offset),
            first,
        )
    }

    pub fn view(&self, guild_id: u64, tag_id: &str, user_id: u64) -> Result<()> {
        self.execute(
            "INSERT OR IGNORE INTO web_views VALUES (?,?,?,?)",
            (
                tag_id,
                guild_id.to_string(),
                user_id.to_string(),
                self.now().date_naive().to_string(),
            ),
        )?;
        Ok(())
    }

    pub fn views(&self, tag_id: &str) -> Result<i64> {
        self.one(
            "SELECT COUNT(*) FROM web_views WHERE tag_id=?",
            [tag_id],
            first,
        )
    }

    pub fn trending(
        &self,
        guild_id: u64,
        days: i64,
        limit: i64,
        offset: i64,
        kind: &str,
    ) -> Result<Vec<String>> {
        let since = self
            .now()
            .checked_sub_signed(TimeDelta::try_days(days).ok_or(StoreError::Date)?)
            .ok_or(StoreError::Date)?;
        self.scan_rows(
            concat!(
                "SELECT a.tag_id, SUM(a.points) AS score FROM (
            SELECT tag_id, 3.0*value AS points FROM tag_votes WHERE guild_id=?1 AND created>=?2
            UNION ALL SELECT tag_id, 2.0 FROM web_comments WHERE guild_id=?1 AND created>=?2
            UNION ALL SELECT tag_id, 1.0 FROM web_reactions WHERE guild_id=?1 AND created>=?2
            UNION ALL SELECT tag_id, 0.2 FROM web_views WHERE guild_id=?1 AND day>=?3
            ) a JOIN tags t ON t.id=a.tag_id",
                index!(),
                "WHERE ",
                shown!(),
                "AND (?4 IS NULL OR i.kind=?4)
            GROUP BY a.tag_id HAVING score>0 ORDER BY score DESC, t.uses DESC LIMIT ? OFFSET ?"
            ),
            (
                guild_id.to_string(),
                stamp(since),
                since.date_naive().to_string(),
                kind_filter(kind),
                limit,
                offset,
            ),
            first,
        )
    }

    pub fn creators(&self, guild_id: u64, limit: i64) -> Result<Vec<Creator>> {
        self.scan_rows(
            concat!(
                "SELECT t.owner_id,COUNT(*),SUM(t.uses) AS uses,COALESCE(SUM(",
                score!(),
                "),0) AS score
            FROM tags t",
                index!(),
                "WHERE t.guild_id=? AND ",
                shown!(),
                "GROUP BY t.owner_id ORDER BY score DESC, uses DESC LIMIT ?"
            ),
            (guild_id.to_string(), limit),
            |r| {
                Ok(Creator {
                    owner_id: OwnerId::read(r, 0)?,
                    tags: r.get(1)?,
                    uses: r.get(2)?,
                    score: r.get(3)?,
                })
            },
        )
    }

    pub fn totals(&self, guild_id: u64) -> Result<Totals> {
        self.scan_one(
            "SELECT
            (SELECT COUNT(*) FROM web_views WHERE guild_id=?1),
            (SELECT COUNT(*) FROM web_comments WHERE guild_id=?1),
            (SELECT COUNT(*) FROM web_reactions WHERE guild_id=?1),
            (SELECT COUNT(*) FROM tag_votes WHERE guild_id=?1),
            (SELECT COUNT(DISTINCT user_id) FROM web_sessions WHERE guild_id=?1)",
            [guild_id.to_string()],
            |r| {
                Ok(Totals {
                    views: r.get(0)?,
                    comments: r.get(1)?,
                    reactions: r.get(2)?,
                    votes: r.get(3)?,
                    people: r.get(4)?,
                })
            },
        )
    }
}
