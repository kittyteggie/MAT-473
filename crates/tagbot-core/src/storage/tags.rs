//! tagbot/storage.py: tags, alias, historial, variables y papelera.
use super::*;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

fn integrity(error: StoreError, message: &str) -> StoreError {
    if let StoreError::Sql(e) = &error
        && e.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation)
    {
        return TagError::new(message).into();
    }
    error
}
fn duplicate(error: StoreError) -> StoreError {
    integrity(error, "Ya existe un tag con ese nombre.")
}

impl<C: Access> Store<C> {
    pub fn variable(
        &self,
        tag_id: &str,
        scope: &str,
        scope_id: u64,
        action: &str,
        key: &str,
        value: Option<&str>,
    ) -> StoreResult<Option<String>> {
        if !matches!(scope, "global" | "server" | "channel" | "user") {
            bail!("Ámbito de almacenamiento inválido.");
        }
        if action != "variables"
            && (key.is_empty() || key.chars().count() > 128 || key.starts_with("__"))
        {
            bail!("Clave persistente inválida; máximo 128 caracteres.");
        }
        let scope_id = scope_id.to_string();
        let args = [tag_id, scope, &scope_id];
        let db = self.connection()?;
        if action == "variables" {
            let pairs = rows(
                &db,
                "SELECT name, value FROM tag_variables
                 WHERE tag_id=? AND scope=? AND scope_id=?",
                args,
                |r| Ok((r.get::<_, String>(0)?, Value::String(r.get(1)?))),
            )?;
            return Ok(Some(py::dumps(
                &Value::Object(pairs.into_iter().collect()),
                false,
            )?));
        }
        let lookup = [tag_id, scope, &scope_id, key];
        let row = one(
            &db,
            "SELECT value FROM tag_variables
             WHERE tag_id=? AND scope=? AND scope_id=? AND name=?",
            lookup,
            first,
        )?;
        if action == "get" {
            return Ok(row);
        }
        atomic(&db, || {
            match action {
                "delete" => {
                    exec(
                        &db,
                        "DELETE FROM tag_variables
                         WHERE tag_id=? AND scope=? AND scope_id=? AND name=?",
                        lookup,
                    )?;
                }
                "set" => {
                    let Some(value) = value.filter(|v| v.chars().count() <= 16_384) else {
                        bail!("Una variable persistente admite hasta 16.384 caracteres.");
                    };
                    if row.is_none()
                        && db
                            .prepare_cached(
                                "SELECT count(*) FROM tag_variables
                                 WHERE tag_id=? AND scope=? AND scope_id=?",
                            )?
                            .query_row(args, first::<i64>)?
                            >= 5
                    {
                        bail!("Máximo 5 variables persistentes por tag y ámbito.");
                    }
                    exec(
                        &db,
                        "INSERT INTO tag_variables(tag_id, scope, scope_id, name, value)
                         VALUES(?,?,?,?,?) ON CONFLICT(tag_id, scope, scope_id, name) DO UPDATE
                         SET value=excluded.value",
                        [tag_id, scope, &scope_id, key, value],
                    )?;
                }
                _ => bail!("Operación de almacenamiento inválida."),
            }
            Ok(Some(String::new()))
        })
    }

    pub fn get(&self, guild_id: u64, name: &str) -> StoreResult<Tag> {
        let key = py::casefold(py::strip(name));
        one(
            &*self.connection()?,
            "SELECT id, guild_id, name, name_key, content, owner_id, alias_of, created,
             edited, last_used, uses, locked, nsfw, imported, source_id, source_json
             FROM tags WHERE guild_id=? AND name_key=?",
            params![guild_id.to_string(), key.as_ref()],
            Tag::read,
        )?
        .ok_or_else(|| TagError::new(format!("No existe el tag «{name}» en este servidor.")).into())
    }

    pub fn get_id(&self, guild_id: u64, tag_id: &str) -> StoreResult<Tag> {
        // Dos búsquedas indexadas: el OR recorría todos los tags del servidor.
        let db = self.connection()?;
        let g = guild_id.to_string();
        if let Some(tag) = one(
            &db,
            "SELECT id, guild_id, name, name_key, content, owner_id, alias_of, created,
             edited, last_used, uses, locked, nsfw, imported, source_id, source_json
             FROM tags WHERE id=? AND guild_id=?",
            [tag_id, &g],
            Tag::read,
        )? {
            return Ok(tag);
        }
        one(
            &db,
            "SELECT id, guild_id, name, name_key, content, owner_id, alias_of, created,
             edited, last_used, uses, locked, nsfw, imported, source_id, source_json
             FROM tags WHERE guild_id=? AND source_id=?",
            [&g, tag_id],
            Tag::read,
        )?
        .ok_or_else(|| {
            TagError::new(format!("No se ha importado el tag con ID «{tag_id}».")).into()
        })
    }

    pub fn all(&self, guild_id: u64) -> StoreResult<Vec<Tag>> {
        rows(
            &*self.scan()?,
            "SELECT id, guild_id, name, name_key, content, owner_id, alias_of, created,
             edited, last_used, uses, locked, nsfw, imported, source_id, source_json
             FROM tags WHERE guild_id=? ORDER BY name_key",
            [guild_id.to_string()],
            Tag::read,
        )
    }

    pub fn listing(
        &self,
        guild_id: u64,
        query: &str,
        limit: Option<i64>,
        owner_id: Option<u64>,
        newest_first: bool,
    ) -> StoreResult<Vec<Listing>> {
        // No cargar scripts ni metadatos para las listas y el autocompletado.
        let sql = match newest_first {
            true => {
                "SELECT name, name_key, alias_of, imported FROM tags
                 WHERE guild_id=? AND instr(name_key,?)>0 AND (?3 IS NULL OR owner_id=?3)
                 ORDER BY created DESC, name_key LIMIT ?4"
            }
            false => {
                "SELECT name, name_key, alias_of, imported FROM tags
                 WHERE guild_id=? AND instr(name_key,?)>0 AND (?3 IS NULL OR owner_id=?3)
                 ORDER BY name_key LIMIT ?4"
            }
        };
        rows(
            &*self.scan()?,
            sql,
            params![
                guild_id.to_string(),
                py::casefold(query).as_ref(),
                owner_id.map(|u| u.to_string()),
                limit.unwrap_or(-1)
            ],
            Listing::read,
        )
    }

    pub fn chain(&self, tag: &Tag) -> StoreResult<Vec<Tag>> {
        let db = self.connection()?;
        let view = Store {
            conn: &*db,
            hooks: self.hooks.clone(),
        };
        let mut chain = vec![tag.clone()];
        let mut seen = HashSet::new();
        while let Some(tag) = chain.last()
            && let Some(target) = tag.alias_of.as_deref().filter(|s| !s.is_empty())
        {
            if seen.len() >= 50 || !seen.insert(tag.id.clone()) {
                bail!("Los alias forman un ciclo o una cadena demasiado larga.");
            }
            chain.push(view.get_id(tag.guild_id, target)?);
        }
        Ok(chain)
    }

    pub fn resolve(&self, tag: &Tag) -> StoreResult<Tag> {
        if tag.alias_of.is_none() {
            return Ok(tag.clone());
        }
        self.chain(tag)?
            .pop()
            .ok_or(StoreError::Sql(rusqlite::Error::QueryReturnedNoRows))
    }

    pub fn require_edit(&self, tag: &Tag, user_id: u64, manager: bool) -> crate::Result<()> {
        if !manager && (tag.owner_id != user_id.to_string() || tag.locked) {
            bail!(
                "Solo el autor o alguien con «Gestionar servidor» puede modificarlo; los tags bloqueados requieren ese permiso."
            );
        }
        Ok(())
    }

    pub fn create(
        &self,
        guild_id: u64,
        name: &str,
        content: &str,
        owner_id: u64,
        alias_of: Option<&str>,
        nsfw: bool,
    ) -> StoreResult<Tag> {
        self.transaction(|tx| {
            tx.guard(guild_id, owner_id)?;
            let name = validate_name(name)?;
            validate_content(content)?;
            if let Some(id) = alias_of.filter(|s| !s.is_empty()) {
                tx.get_id(guild_id, id)?;
            }
            exec(
                tx.conn,
                "INSERT INTO tags (id, guild_id, name, name_key, content, owner_id, alias_of,
                 created, nsfw) VALUES (?,?,?,?,?,?,?,?,?)",
                params![
                    Uuid::new_v4().simple().to_string(),
                    guild_id.to_string(),
                    name,
                    py::casefold(name).as_ref(),
                    content,
                    owner_id.to_string(),
                    alias_of,
                    self.stamp(),
                    nsfw
                ],
            )
            .map_err(duplicate)?;
            tx.get(guild_id, name)
        })
    }

    fn editable(&self, guild_id: u64, name: &str, user_id: u64, manager: bool) -> StoreResult<Tag> {
        let tag = self.get(guild_id, name)?;
        self.require_edit(&tag, user_id, manager)?;
        Ok(tag)
    }

    pub fn edit(
        &self,
        guild_id: u64,
        name: &str,
        content: &str,
        user_id: u64,
        manager: bool,
    ) -> StoreResult<()> {
        self.transaction(|tx| {
            tx.guard(guild_id, user_id)?;
            let tag = tx.editable(guild_id, name, user_id, manager)?;
            if tag.alias_of.as_deref().is_some_and(|s| !s.is_empty()) {
                bail!("Es un alias. Edita su tag de destino.");
            }
            tx.replace_content(&tag, validate_content(content)?, user_id)
        })
    }

    fn replace_content(&self, tag: &Tag, content: &str, editor_id: u64) -> StoreResult<()> {
        let db = self.connection()?;
        if tag.content != content {
            exec(
                &db,
                "INSERT INTO tag_history (tag_id, content, editor_id, saved)
                 VALUES (?,?,?,?)",
                params![tag.id, tag.content, editor_id.to_string(), self.stamp()],
            )?;
            exec(
                &db,
                "DELETE FROM tag_history WHERE tag_id=? AND id NOT IN (SELECT id
                 FROM tag_history WHERE tag_id=? ORDER BY id DESC LIMIT ?)",
                params![tag.id, tag.id, HISTORY_LIMIT],
            )?;
        }
        exec(
            &db,
            "UPDATE tags SET content=?,edited=? WHERE id=?",
            params![content, self.stamp(), tag.id],
        )?;
        Ok(())
    }

    pub fn append(
        &self,
        guild_id: u64,
        name: &str,
        text: &str,
        user_id: u64,
        manager: bool,
    ) -> StoreResult<Tag> {
        self.transaction(|tx| {
            tx.guard(guild_id, user_id)?;
            let tag = tx.editable(guild_id, name, user_id, manager)?;
            if tag.alias_of.as_deref().is_some_and(|s| !s.is_empty()) {
                bail!("Es un alias. Añade el texto a su tag de destino.");
            }
            let sep = if tag.content.is_empty() || tag.content.ends_with('\n') {
                ""
            } else {
                "\n"
            };
            let content = format!("{}{sep}{text}", tag.content);
            tx.replace_content(&tag, validate_content(&content)?, user_id)?;
            tx.get(guild_id, name)
        })
    }

    pub fn history(&self, guild_id: u64, name: &str) -> StoreResult<Vec<HistoryEntry>> {
        let tag = self.get(guild_id, name)?;
        if tag.alias_of.as_deref().is_some_and(|s| !s.is_empty()) {
            bail!("Es un alias. Consulta el historial de su tag de destino.");
        }
        rows(
            &*self.connection()?,
            "SELECT content, editor_id, saved FROM tag_history WHERE tag_id=?
             ORDER BY id DESC",
            [tag.id],
            HistoryEntry::read,
        )
    }

    pub fn restore(
        &self,
        guild_id: u64,
        name: &str,
        version: i64,
        user_id: u64,
        manager: bool,
    ) -> StoreResult<HistoryEntry> {
        self.transaction(|tx| {
            tx.guard(guild_id, user_id)?;
            let tag = tx.editable(guild_id, name, user_id, manager)?;
            let mut versions = tx.history(guild_id, name)?;
            if versions.is_empty() {
                bail!("Este tag no tiene versiones anteriores.");
            }
            if version < 1 || version > versions.len() as i64 {
                bail!("Elige una versión entre 1 y {}.", versions.len());
            }
            let entry = versions.swap_remove(version as usize - 1);
            tx.replace_content(&tag, &entry.content, user_id)?;
            Ok(entry)
        })
    }

    pub fn set_locked(&self, guild_id: u64, name: &str, locked: bool) -> StoreResult<()> {
        self.transaction(|tx| {
            let tag = tx.get(guild_id, name)?;
            exec(
                tx.conn,
                "UPDATE tags SET locked=? WHERE id=?",
                params![locked, tag.id],
            )?;
            Ok(())
        })
    }

    pub fn set_nsfw(
        &self,
        guild_id: u64,
        name: &str,
        nsfw: bool,
        user_id: u64,
        manager: bool,
    ) -> StoreResult<()> {
        self.transaction(|tx| {
            let tag = tx.editable(guild_id, name, user_id, manager)?;
            exec(
                tx.conn,
                "UPDATE tags SET nsfw=? WHERE id=?",
                params![nsfw, tag.id],
            )?;
            Ok(())
        })
    }

    pub fn transfer(
        &self,
        guild_id: u64,
        name: &str,
        new_owner_id: u64,
        user_id: u64,
        manager: bool,
    ) -> StoreResult<()> {
        self.transaction(|tx| {
            let tag = tx.editable(guild_id, name, user_id, manager)?;
            exec(
                tx.conn,
                "UPDATE tags SET owner_id=? WHERE id=?",
                [new_owner_id.to_string(), tag.id],
            )?;
            Ok(())
        })
    }

    pub fn copy(
        &self,
        guild_id: u64,
        name: &str,
        new_name: &str,
        owner_id: u64,
    ) -> StoreResult<Tag> {
        let chain = self.chain(&self.get(guild_id, name)?)?;
        let target = chain.last().ok_or(rusqlite::Error::QueryReturnedNoRows)?;
        self.create(
            guild_id,
            new_name,
            &target.content,
            owner_id,
            None,
            chain.iter().any(|t| t.nsfw),
        )
    }

    pub fn top(&self, guild_id: u64, limit: i64) -> StoreResult<Vec<TopTag>> {
        rows(
            &*self.scan()?,
            "SELECT name, uses FROM tags WHERE guild_id=? AND uses>0
             ORDER BY uses DESC, name_key LIMIT ?",
            params![guild_id.to_string(), limit],
            TopTag::read,
        )
    }

    pub fn stats(&self, guild_id: u64) -> StoreResult<Stats> {
        Ok(self
            .scan()?
            .prepare_cached(
                "SELECT COUNT(*) AS tags, COUNT(alias_of) AS aliases, COALESCE(SUM(uses),0)
                 AS uses, COUNT(DISTINCT owner_id) AS authors, COALESCE(SUM(imported),0) AS
                 imported, COALESCE(SUM(locked),0) AS locked FROM tags WHERE guild_id=?",
            )?
            .query_row([guild_id.to_string()], Stats::read)?)
    }

    pub fn alias_count(&self, tag_id: &str) -> StoreResult<i64> {
        Ok(self
            .connection()?
            .prepare_cached("SELECT COUNT(*) FROM tags WHERE alias_of=?")?
            .query_row([tag_id], first)?)
    }

    pub fn rename(
        &self,
        guild_id: u64,
        name: &str,
        new_name: &str,
        user_id: u64,
        manager: bool,
    ) -> StoreResult<()> {
        self.transaction(|tx| {
            tx.guard(guild_id, user_id)?;
            let tag = tx.editable(guild_id, name, user_id, manager)?;
            let new_name = validate_name(new_name)?;
            exec(
                tx.conn,
                "UPDATE tags SET name=?,name_key=?,edited=? WHERE id=?",
                params![
                    new_name,
                    py::casefold(new_name).as_ref(),
                    self.stamp(),
                    tag.id
                ],
            )
            .map_err(duplicate)?;
            Ok(())
        })
    }

    pub fn remove(
        &self,
        guild_id: u64,
        name: &str,
        user_id: u64,
        manager: bool,
    ) -> StoreResult<()> {
        self.transaction(|tx| {
            let tag = tx.editable(guild_id, name, user_id, manager)?;
            // Si quedan alias, la clave foránea impide borrar y se revierte también la papelera.
            exec(
                tx.conn,
                "INSERT INTO tag_trash (guild_id, tag_id, name, name_key, content, owner_id,
                 alias_of, created, edited, last_used, uses, locked, nsfw, imported,
                 source_id, source_json, deleted, deleted_by)
                 SELECT guild_id, id, name, name_key, content, owner_id, alias_of, created,
                 edited, last_used, uses, locked, nsfw, imported, source_id, source_json,?,?
                 FROM tags WHERE id=?",
                params![self.stamp(), user_id.to_string(), tag.id],
            )?;
            exec(tx.conn, "DELETE FROM tags WHERE id=?", [tag.id])?;
            let g = guild_id.to_string();
            exec(
                tx.conn,
                "DELETE FROM tag_trash
                 WHERE guild_id=? AND (deleted<? OR id NOT IN (SELECT id FROM tag_trash
                 WHERE guild_id=? ORDER BY id DESC LIMIT ?))",
                params![g, isoformat(self.ago(TRASH_DAYS)?), g, TRASH_LIMIT],
            )?;
            Ok(())
        })
        .map_err(|e| {
            integrity(
                e,
                "Otros alias apuntan a este tag. Elimina primero esos alias.",
            )
        })
    }

    pub fn trash(&self, guild_id: u64, limit: i64) -> StoreResult<Vec<TrashEntry>> {
        rows(
            &*self.connection()?,
            "SELECT name, name_key, owner_id, deleted, deleted_by FROM tag_trash
             WHERE guild_id=? ORDER BY id DESC LIMIT ?",
            params![guild_id.to_string(), limit],
            TrashEntry::read,
        )
    }

    pub fn undelete(
        &self,
        guild_id: u64,
        name: &str,
        user_id: u64,
        manager: bool,
    ) -> StoreResult<Tag> {
        self.transaction(|tx| {
            let g = guild_id.to_string();
            let entry = one(
                tx.conn,
                "SELECT id, owner_id, alias_of FROM tag_trash
                 WHERE guild_id=? AND name_key=? ORDER BY id DESC LIMIT 1",
                params![g, py::casefold(py::strip(name)).as_ref()],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?)),
            )?;
            let Some((id, owner, target)) = entry else {
                bail!(
                    "No hay un tag eliminado llamado «{name}». La papelera guarda los últimos {TRASH_LIMIT} durante {TRASH_DAYS} días."
                );
            };
            if !manager && owner != user_id.to_string() {
                bail!("Solo su autor o alguien con «Gestionar servidor» puede recuperarlo.");
            }
            if let Some(target) = target
                && !target.is_empty()
                && !exists(tx.conn, "SELECT 1 FROM tags WHERE id=? AND guild_id=?", [target, g])?
            {
                bail!("Es un alias y su tag de destino ya no existe. Recupera primero ese tag.");
            }
            exec(
                tx.conn,
                "INSERT INTO tags (id, guild_id, name, name_key, content, owner_id, alias_of,
                 created, edited, last_used, uses, locked, nsfw, imported, source_id, source_json)
                 SELECT tag_id, guild_id, name, name_key, content, owner_id, alias_of,
                 created, edited, last_used, uses, locked, nsfw, imported, source_id,
                 source_json FROM tag_trash WHERE id=?",
                [id],
            ).map_err(duplicate)?;
            exec(tx.conn, "DELETE FROM tag_trash WHERE id=?", [id])?;
            tx.get(guild_id, name)
        })
    }

    pub fn recent(&self, guild_id: u64, limit: i64) -> StoreResult<Vec<Recent>> {
        rows(
            &*self.scan()?,
            "SELECT name, name_key, alias_of, imported, created FROM tags
             WHERE guild_id=? ORDER BY created DESC, name_key LIMIT ?",
            params![guild_id.to_string(), limit],
            Recent::read,
        )
    }

    pub fn search_tags(
        &self,
        guild_id: u64,
        query: &str,
        include_nsfw: bool,
        limit: i64,
    ) -> StoreResult<Vec<SearchHit>> {
        let needle = py::casefold(query);
        let db = self.scan()?;
        let mut stmt = db.prepare_cached(
            "SELECT name, name_key, content, nsfw FROM tags
             WHERE guild_id=? AND alias_of IS NULL ORDER BY name_key",
        )?;
        let mut cursor = stmt.query([guild_id.to_string()])?;
        let mut hits = Vec::new();
        while let Some(r) = cursor.next()? {
            if !include_nsfw && r.get::<_, bool>(3)? {
                continue;
            }
            if text(r, 1)?.contains(needle.as_ref())
                || py::casefold(text(r, 2)?).contains(needle.as_ref())
            {
                hits.push(SearchHit {
                    name: r.get(0)?,
                    content: r.get(2)?,
                });
                if hits.len() as i64 >= limit {
                    break;
                }
            }
        }
        Ok(hits)
    }

    pub fn find(&self, guild_id: u64, query: &str, limit: i64) -> StoreResult<Vec<Listing>> {
        let needle = py::casefold(query);
        let db = self.scan()?;
        let mut stmt = db.prepare_cached(
            "SELECT name, name_key, alias_of, imported, content FROM tags
             WHERE guild_id=? AND alias_of IS NULL ORDER BY name_key",
        )?;
        let mut cursor = stmt.query([guild_id.to_string()])?;
        let mut hits = Vec::new();
        while let Some(r) = cursor.next()? {
            if py::casefold(text(r, 4)?).contains(needle.as_ref()) {
                hits.push(Listing::read(r)?);
                if hits.len() as i64 >= limit {
                    break;
                }
            }
        }
        Ok(hits)
    }

    pub fn used(&self, tags: &[&Tag]) -> StoreResult<()> {
        self.transaction(|tx| {
            let mut stmt = tx
                .conn
                .prepare_cached("UPDATE tags SET uses=uses+1,last_used=? WHERE id=?")?;
            let mut seen = HashSet::new();
            for tag in tags {
                if tags.len() == 1 || seen.insert(&tag.id) {
                    stmt.execute(params![self.stamp(), tag.id])?;
                }
            }
            Ok(())
        })
    }

    pub fn export(&self, guild_id: u64) -> StoreResult<Vec<u8>> {
        let tags = self.all(guild_id)?;
        // La exportación ya contiene todas las filas: resolver enlaces sin volver a SQLite.
        let index: HashMap<_, _> = tags.iter().map(|t| (t.id.as_str(), t)).collect();
        let stamp = (self.time().timestamp_micros() as f64 / 1_000_000.0 * 1000.0) as i64;
        let mut records = Vec::with_capacity(tags.len());
        for tag in &tags {
            let mut target = tag;
            let mut nsfw = tag.nsfw;
            let mut depth = 0;
            while let Some(id) = target.alias_of.as_deref().filter(|s| !s.is_empty()) {
                if depth >= 50 {
                    bail!("Los alias forman un ciclo o una cadena demasiado larga.");
                }
                target = index.get(id).copied().ok_or_else(|| {
                    TagError::new(format!("No se ha importado el tag con ID «{id}»."))
                })?;
                nsfw |= target.nsfw;
                depth += 1;
            }
            let mut record = serialize(tag, nsfw, false)?;
            if depth > 0 {
                record["reference_tag"] = serialize(target, target.nsfw, true)?;
            }
            records.push(record);
        }
        let mut out = json!({"serverId":guild_id.to_string(),"timestamp":stamp});
        out["tags"] = Value::Array(records);
        Ok(py::dumps(&out, true)?.into_bytes())
    }
}

fn text<'a>(row: &'a Row, index: usize) -> rusqlite::Result<&'a str> {
    row.get_ref(index)?.as_str().map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, Box::new(e))
    })
}
fn serialize(tag: &Tag, nsfw: bool, reference: bool) -> StoreResult<Value> {
    let mut source: serde_json::Map<String, Value> = serde_json::from_str(&tag.source_json)?;
    let mut user = source
        .get("user")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    user.insert("id".into(), Value::String(tag.owner_id.clone()));
    let fields = json!({
        "id": tag.source_id.as_deref().filter(|s| !s.is_empty()).unwrap_or(&tag.id),
        "name": tag.name,
        "content": if reference { "" } else { &tag.content },
        "created": tag.created,
        "edited": tag.edited,
        "last_used": tag.last_used,
        "uses": tag.uses,
        "server_id": tag.guild_id.to_string(),
        "guild_id": tag.guild_id.to_string(),
        "locked": tag.locked,
        "nsfw": nsfw,
        "global": false,
        "is_command": false,
        "is_on_directory": false,
        "user": user,
        "reference_tag": null
    });
    if let Value::Object(fields) = fields {
        source.extend(fields);
    }
    Ok(Value::Object(source))
}
