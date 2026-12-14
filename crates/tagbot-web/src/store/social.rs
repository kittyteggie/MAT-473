//! Port de tagbot/web/store.py: comentarios, seguidores, reacciones y colecciones.
use super::*;

#[derive(Debug, Serialize)]
pub struct Comment {
    pub id: i64,
    #[serde(serialize_with = "as_text")]
    pub user_id: u64,
    pub content: String,
    pub created: String,
}

#[derive(Debug, Serialize)]
pub struct StoredComment {
    #[serde(flatten)]
    pub comment: Comment,
    pub tag_id: String,
    #[serde(serialize_with = "as_text")]
    pub guild_id: u64,
}

impl Comment {
    fn read(r: &Row<'_>) -> SqlResult<Self> {
        Ok(Self {
            id: r.get(0)?,
            user_id: snowflake(r, 1)?,
            content: r.get(2)?,
            created: r.get(3)?,
        })
    }
}

#[derive(Debug, Serialize)]
pub struct FollowInfo {
    pub followers: i64,
    pub following: i64,
    pub followed: bool,
}

#[derive(Debug, Serialize)]
pub struct Collection {
    pub id: i64,
    pub name: String,
    #[serde(serialize_with = "as_text")]
    pub owner_id: u64,
    pub created: String,
    pub size: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has: Option<bool>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "optional_id"
    )]
    pub guild_id: Option<u64>,
    /// Ya viene en el lote para no hacer otra consulta por colección al mostrar las portadas.
    #[serde(skip)]
    pub cover: String,
}

fn optional_id<S: Serializer>(id: &Option<u64>, s: S) -> std::result::Result<S::Ok, S::Error> {
    match id {
        Some(id) => s.collect_str(id),
        None => s.serialize_none(),
    }
}

macro_rules! collection_columns {
    () => {
        concat!(
            "SELECT c.id,c.name,c.owner_id,c.created,
        (SELECT COUNT(*) FROM web_collection_items x JOIN tags t ON t.id=x.tag_id",
            index!(),
            "WHERE x.collection_id=c.id AND ",
            shown!(),
            ") AS size,
        COALESCE((SELECT i.thumb FROM web_collection_items x JOIN tags t ON t.id=x.tag_id",
            index!(),
            "WHERE x.collection_id=c.id AND i.thumb<>'' AND ",
            shown!(),
            "ORDER BY x.added DESC LIMIT 1),'') AS cover "
        )
    };
}

impl Collection {
    fn read(r: &Row<'_>) -> SqlResult<Self> {
        Ok(Self {
            id: r.get(0)?,
            name: r.get(1)?,
            owner_id: snowflake(r, 2)?,
            created: r.get(3)?,
            size: r.get(4)?,
            cover: r.get(5)?,
            has: r.get(6)?,
            guild_id: if r.get_ref(7)? == rusqlite::types::ValueRef::Null {
                None
            } else {
                Some(snowflake(r, 7)?)
            },
        })
    }
}

impl WebStore {
    pub fn comments(&self, tag_id: &str, limit: i64) -> Result<Vec<Comment>> {
        let mut rows: Vec<_> = self.rows(
            "SELECT id,user_id,content,created FROM web_comments
             WHERE tag_id=? ORDER BY id DESC LIMIT ?",
            (tag_id, limit),
            Comment::read,
        )?;
        rows.reverse();
        Ok(rows)
    }

    pub fn add_comment(
        &self,
        guild_id: u64,
        tag_id: &str,
        user_id: u64,
        content: &str,
    ) -> Result<Comment> {
        let content = content.trim_matches(py::whitespace);
        if content.is_empty() {
            bail!("El comentario está vacío.")
        }
        if content.chars().nth(MAX_COMMENT).is_some() {
            bail!("Máximo {MAX_COMMENT} caracteres por comentario.")
        }
        let since = later(self.now(), TimeDelta::days(-1))?;
        let created = isoformat(self.now().fixed_offset());
        // Comprobar el límite e insertar en la misma sentencia evita carreras entre peticiones.
        let id = self
            .optional(
                "INSERT INTO web_comments (tag_id,guild_id,user_id,content,created)
            SELECT ?1,?2,?3,?4,?5 WHERE (SELECT COUNT(*) FROM web_comments
            WHERE guild_id=?2 AND user_id=?3 AND created>?6)<200 RETURNING id",
                (
                    tag_id,
                    guild_id.to_string(),
                    user_id.to_string(),
                    content,
                    &created,
                    since,
                ),
                first,
            )?
            .ok_or_else(|| TagError::new("Llegaste al máximo de comentarios por hoy."))?;
        Ok(Comment {
            id,
            user_id,
            content: content.into(),
            created,
        })
    }

    pub fn comment(&self, comment_id: i64) -> Result<Option<StoredComment>> {
        self.optional(
            "SELECT id,user_id,content,created,tag_id,guild_id FROM web_comments WHERE id=?",
            [comment_id],
            |r| {
                Ok(StoredComment {
                    comment: Comment::read(r)?,
                    tag_id: r.get(4)?,
                    guild_id: snowflake(r, 5)?,
                })
            },
        )
    }

    pub fn delete_comment(&self, comment_id: i64) -> Result<()> {
        self.execute("DELETE FROM web_comments WHERE id=?", [comment_id])?;
        Ok(())
    }

    pub fn comment_count(&self, guild_id: u64, user_id: u64) -> Result<i64> {
        self.one(
            "SELECT COUNT(*) FROM web_comments WHERE guild_id=? AND user_id=?",
            [guild_id.to_string(), user_id.to_string()],
            first,
        )
    }

    pub fn follow(&self, guild_id: u64, follower: u64, followed: u64, on: bool) -> Result<()> {
        if follower == followed {
            bail!("No puedes seguirte a ti.")
        }
        let ids = (
            guild_id.to_string(),
            follower.to_string(),
            followed.to_string(),
        );
        if on {
            self.execute(
                "INSERT OR IGNORE INTO web_follows VALUES (?,?,?,?)",
                (ids.0, ids.1, ids.2, stamp(self.now())),
            )?;
        } else {
            self.execute(
                "DELETE FROM web_follows WHERE guild_id=? AND follower_id=? AND followed_id=?",
                ids,
            )?;
        }
        Ok(())
    }

    pub fn follow_info(&self, guild_id: u64, user_id: u64, viewer_id: u64) -> Result<FollowInfo> {
        self.one("SELECT (SELECT COUNT(*) FROM web_follows WHERE guild_id=?1 AND followed_id=?2),
            (SELECT COUNT(*) FROM web_follows WHERE guild_id=?1 AND follower_id=?2),
            EXISTS(SELECT 1 FROM web_follows WHERE guild_id=?1 AND follower_id=?3 AND followed_id=?2)",
            [guild_id.to_string(),user_id.to_string(),viewer_id.to_string()],
            |r|Ok(FollowInfo{followers:r.get(0)?,following:r.get(1)?,followed:r.get(2)?}))
    }

    pub fn followed_ids(&self, guild_id: u64, follower: u64) -> Result<Vec<u64>> {
        self.rows(
            "SELECT followed_id FROM web_follows WHERE guild_id=? AND follower_id=?",
            [guild_id.to_string(), follower.to_string()],
            |r| snowflake(r, 0),
        )
    }

    pub fn react(&self, guild_id: u64, tag_id: &str, user_id: u64, emoji: &str) -> Result<()> {
        if !REACTIONS.contains(&emoji) {
            bail!("Esa reacción no existe.")
        }
        let user = user_id.to_string();
        let mut db = self.db.lock();
        let tx = db.transaction()?;
        let removed = tx
            .prepare_cached("DELETE FROM web_reactions WHERE tag_id=? AND user_id=? AND emoji=?")?
            .execute((tag_id, &user, emoji))?;
        if removed == 0 {
            tx.prepare_cached("INSERT INTO web_reactions VALUES (?,?,?,?,?)")?
                .execute((tag_id, guild_id.to_string(), user, emoji, stamp(self.now())))?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn reactions(&self, tag_id: &str, user_id: u64) -> Result<(Counts, Vec<String>)> {
        let mut mine = Vec::new();
        let counts = self.rows(
            "SELECT emoji,COUNT(*),SUM(user_id=?) FROM web_reactions WHERE tag_id=? GROUP BY emoji",
            (user_id.to_string(), tag_id),
            |r| {
                let emoji: String = r.get(0)?;
                if r.get::<_, bool>(2)? {
                    mine.push(emoji.clone())
                }
                Ok((emoji, r.get(1)?))
            },
        )?;
        Ok((counts, mine))
    }

    pub fn collections(
        &self,
        guild_id: u64,
        owner_id: u64,
        tag_id: Option<&str>,
    ) -> Result<Vec<Collection>> {
        self.rows(
            concat!(
                collection_columns!(),
                ", EXISTS(SELECT 1 FROM web_collection_items
            WHERE collection_id=c.id AND tag_id=?),NULL
            FROM web_collections c WHERE c.guild_id=? AND c.owner_id=? ORDER BY c.id DESC"
            ),
            (
                tag_id.unwrap_or_default(),
                guild_id.to_string(),
                owner_id.to_string(),
            ),
            Collection::read,
        )
    }

    pub fn collection(&self, guild_id: u64, collection_id: i64) -> Result<Option<Collection>> {
        self.optional(
            concat!(
                collection_columns!(),
                ", NULL,c.guild_id FROM web_collections c WHERE c.guild_id=? AND c.id=?"
            ),
            (guild_id.to_string(), collection_id),
            Collection::read,
        )
    }

    pub fn create_collection(&self, guild_id: u64, owner_id: u64, name: &str) -> Result<i64> {
        // " ".join(name.split())[:60] sin construir la cadena completa.
        let name: String = name
            .split(py::whitespace)
            .filter(|word| !word.is_empty())
            .flat_map(|word| std::iter::once(' ').chain(word.chars()))
            .skip(1)
            .take(60)
            .collect();
        if name.is_empty() {
            bail!("Ponle un nombre a la colección.")
        }
        let id = self.optional(
            "INSERT INTO web_collections (guild_id,owner_id,name,created)
            SELECT ?1,?2,?3,?4 WHERE (SELECT COUNT(*) FROM web_collections
            WHERE guild_id=?1 AND owner_id=?2)<?5 RETURNING id",
            (
                guild_id.to_string(),
                owner_id.to_string(),
                name,
                stamp(self.now()),
                MAX_COLLECTIONS,
            ),
            first,
        )?;
        Ok(id.ok_or_else(|| TagError::new(format!("Máximo {MAX_COLLECTIONS} colecciones.")))?)
    }

    pub fn delete_collection(&self, collection_id: i64) -> Result<()> {
        let mut db = self.db.lock();
        let tx = db.transaction()?;
        tx.prepare_cached("DELETE FROM web_collection_items WHERE collection_id=?")?
            .execute([collection_id])?;
        tx.prepare_cached("DELETE FROM web_collections WHERE id=?")?
            .execute([collection_id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn toggle_item(&self, collection_id: i64, tag_id: &str) -> Result<bool> {
        let mut db = self.db.lock();
        let tx = db.transaction()?;
        let removed = tx
            .prepare_cached("DELETE FROM web_collection_items WHERE collection_id=? AND tag_id=?")?
            .execute((collection_id, tag_id))?;
        if removed == 0 {
            let inserted = tx
                .prepare_cached(
                    "INSERT INTO web_collection_items SELECT ?1,?2,?3
                WHERE (SELECT COUNT(*) FROM web_collection_items WHERE collection_id=?1)<500",
                )?
                .execute((collection_id, tag_id, stamp(self.now())))?;
            if inserted == 0 {
                bail!("Una colección admite hasta 500 tags.")
            }
        }
        tx.commit()?;
        Ok(removed == 0)
    }

    pub fn has_item(&self, collection_id: i64, tag_id: &str) -> Result<bool> {
        self.one(
            "SELECT EXISTS(SELECT 1 FROM web_collection_items WHERE collection_id=? AND tag_id=?)",
            (collection_id, tag_id),
            first,
        )
    }

    pub fn collection_cover(&self, collection_id: i64) -> Result<String> {
        Ok(self
            .optional(
                concat!(
                    "SELECT i.thumb FROM web_collection_items c JOIN tags t ON t.id=c.tag_id",
                    index!(),
                    "WHERE c.collection_id=? AND i.thumb<>'' AND ",
                    shown!(),
                    "ORDER BY c.added DESC LIMIT 1"
                ),
                [collection_id],
                first,
            )?
            .unwrap_or_default())
    }
}
