//! Port de tagbot/importer.py. Contrato exportTags de NotSoBot/notsobot.ts (MIT).
//! Fuente y revisión verificadas en THIRD_PARTY_NOTICES.md.
use crate::{
    Store, StoreResult, TagError, bail, py,
    storage::{validate_content, validate_name},
};
use rusqlite::params;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use uuid::Uuid;

pub const MAX_IMPORT_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_IMPORT_TAGS: usize = 5000;

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct ImportReport {
    pub created: usize,
    pub updated: usize,
    pub skipped: usize,
    pub warnings: Vec<String>,
}
impl ImportReport {
    pub fn summary(&self) -> String {
        format!(
            "Importación terminada: {} creados, {} actualizados y {} omitidos.",
            self.created, self.updated, self.skipped
        )
    }
    fn skip(&mut self, message: String) {
        self.skipped += 1;
        self.warnings.push(message);
    }
}

fn records(payload: &[u8]) -> crate::Result<Vec<Value>> {
    if payload.len() > MAX_IMPORT_BYTES {
        bail!("El archivo supera el límite de 8 MiB.");
    }
    let payload = payload.strip_prefix(b"\xef\xbb\xbf").unwrap_or(payload);
    let mut data: Value = serde_json::from_slice(payload).map_err(|e| {
        let error = e.to_string();
        if error.contains("surrogate") || error.contains("unexpected end of hex escape") {
            TagError::new("Texto Unicode inválido. Se revirtió toda la importación.")
        } else {
            TagError::new("Archivo JSON inválido. Usa el archivo de .tag export de NotSoBot.")
        }
    })?;
    if let Some(tags) = data.get_mut("tags") {
        data = tags.take();
    }
    let data = match data {
        Value::Object(map) => {
            if !map.values().all(Value::is_string) {
                bail!("El JSON debe contener una lista «tags» o un mapa nombre → texto.");
            }
            if map.len() > MAX_IMPORT_TAGS {
                bail!("Solo se permiten 5,000 tags por archivo.");
            }
            map.into_iter()
                .map(|(name, content)| json!({"name":name,"content":content}))
                .collect()
        }
        Value::Array(items) if items.iter().all(Value::is_object) => items,
        _ => bail!(
            "Se requiere una exportación con nombre y contenido; una lista de nombres de .tag list no contiene los tags completos."
        ),
    };
    if data.len() > MAX_IMPORT_TAGS {
        bail!("Solo se permiten 5,000 tags por archivo.");
    }
    Ok(data)
}

fn string_id(value: &Value) -> crate::Result<Option<String>> {
    let id = match value {
        Value::Null => return Ok(None),
        Value::String(s) => s.clone(),
        Value::Number(n) if n.is_i64() || n.is_u64() => n.to_string(),
        _ => bail!("Los IDs deben ser cadenas o números enteros."),
    };
    if id.is_empty() || id.chars().count() > 128 {
        bail!("ID vacío o demasiado largo.");
    }
    Ok(Some(id))
}

struct Record<'a> {
    source: &'a Value,
    id: String,
    name: &'a str,
    key: String,
    content: &'a str,
    owner: String,
    source_id: Option<String>,
    uses: i64,
    old: bool,
    nsfw: bool,
    alias_of: Option<String>,
    skip: bool,
}

#[derive(Default)]
struct Index {
    names_seen: HashSet<String>,
    ids_seen: HashSet<String>,
    id_map: HashMap<String, String>,
    name_map: HashMap<String, String>,
    existing_ids: HashSet<String>,
}

impl Index {
    fn validate<'a>(&mut self, source: &'a Value, importer_id: u64) -> crate::Result<Record<'a>> {
        let name = validate_name(source["name"].as_str().unwrap_or(""))?;
        let key = py::casefold(name).into_owned();
        if !self.names_seen.insert(key.clone()) {
            bail!("Nombre duplicado en el archivo: «{name}».");
        }
        let reference = &source["reference_tag"];
        if !reference.is_null() && !reference.is_object() {
            bail!("reference_tag debe ser un objeto o null.");
        }
        if source.get("content").is_none() && reference.as_object().is_none_or(|r| r.is_empty()) {
            bail!("Falta el contenido del tag.");
        }
        let content = match source.get("content") {
            None => "",
            Some(Value::String(text)) => validate_content(text)?,
            _ => bail!("El contenido debe ser texto de hasta 100,000 caracteres."),
        };
        let source_id = string_id(&source["id"])?;
        if let Some(id) = &source_id
            && !self.ids_seen.insert(id.clone())
        {
            bail!("ID duplicado en el archivo: {id}.");
        }
        let user = &source["user"];
        if !user.is_null() && !user.is_object() {
            bail!("El autor «user» debe ser un objeto.");
        }
        let owner = string_id(&user["id"])?.unwrap_or_else(|| importer_id.to_string());
        for flag in ["locked", "nsfw"] {
            if source.get(flag).is_some_and(|v| !v.is_boolean()) {
                bail!("«{flag}» debe ser true o false.");
            }
        }
        let uses = match source.get("uses") {
            None => 0,
            Some(v) => v
                .as_i64()
                .filter(|n| *n >= 0)
                .ok_or_else(|| TagError::new("«uses» debe ser un entero no negativo."))?,
        };
        for timestamp in ["created", "edited", "last_used"] {
            if !source[timestamp].is_null() && !source[timestamp].is_string() {
                bail!("«{timestamp}» debe ser una cadena o null.");
            }
        }
        let old = self.name_map.contains_key(&key);
        let id = self
            .name_map
            .entry(key.clone())
            .or_insert_with(|| Uuid::new_v4().simple().to_string())
            .clone();
        if let Some(source_id) = &source_id {
            if self.id_map.get(source_id).is_some_and(|other| *other != id) {
                bail!(
                    "Ese ID ya pertenece a otro nombre en el servidor; renombra el tag existente antes de volver a importarlo."
                );
            }
            self.id_map.insert(source_id.clone(), id.clone());
        }
        Ok(Record {
            source,
            id,
            name,
            key,
            content,
            owner,
            source_id,
            uses,
            old,
            nsfw: source["nsfw"] == true,
            alias_of: None,
            skip: false,
        })
    }

    fn link(&self, items: &mut [Record], report: &mut ImportReport) -> crate::Result<()> {
        for item in items.iter_mut() {
            let reference = &item.source["reference_tag"];
            if reference.as_object().is_none_or(|r| r.is_empty()) {
                continue;
            }
            let target = match string_id(&reference["id"])? {
                Some(id) => self.id_map.get(&id),
                None => reference["name"]
                    .as_str()
                    .and_then(|s| self.name_map.get(py::casefold(py::strip(s)).as_ref())),
            };
            if let Some(id) = target {
                item.alias_of = Some(id.clone());
                item.content = "";
            } else if let Some(content) = reference["content"].as_str().filter(|s| !s.is_empty()) {
                item.content = validate_content(content)?;
                if reference.get("nsfw").is_some_and(|v| !v.is_boolean()) {
                    bail!("«reference_tag.nsfw» debe ser true o false. No se importó ningún tag.");
                }
                item.nsfw |= reference["nsfw"] == true;
                report.warnings.push(format!(
                    "«{}»: alias externo convertido en tag con su contenido exportado.",
                    item.name
                ));
            } else {
                item.skip = true;
                report.skip(format!(
                    "«{}»: falta el destino del alias. Exporta también el tag original.",
                    item.name
                ));
            }
        }
        // Propagar cada omisión una sola vez. Al omitir un reemplazo sigue el destino anterior.
        let mut dependents: HashMap<String, Vec<usize>> = HashMap::new();
        let mut missing = VecDeque::new();
        let available: HashSet<_> = items.iter().filter(|r| !r.skip).map(|r| &r.id).collect();
        for (i, item) in items.iter().enumerate() {
            if let Some(id) = &item.alias_of {
                dependents.entry(id.clone()).or_default().push(i);
                if !self.existing_ids.contains(id) && !available.contains(id) {
                    missing.push_back(i);
                }
            }
        }
        while let Some(i) = missing.pop_front() {
            let item = &mut items[i];
            item.skip = true;
            report.skip(format!(
                "«{}»: su alias de destino no pudo importarse.",
                item.name
            ));
            if !item.old
                && let Some(children) = dependents.remove(&item.id)
            {
                missing.extend(children);
            }
        }
        Ok(())
    }
}

/// Valida el lote antes de escribir. Un ciclo revierte también los reemplazos.
pub fn import_tags(
    store: &Store,
    payload: &[u8],
    guild_id: u64,
    importer_id: u64,
    replace: bool,
) -> StoreResult<ImportReport> {
    let sources = records(payload)?;
    store.transaction(|tx| {
        let db = tx.connection()?;
        let guild = guild_id.to_string();
        let mut index = Index::default();
        // Solo se necesitan las claves para decidir qué se reemplaza, no los scripts ni el JSON.
        {
            let mut stmt = db.prepare_cached(
                "SELECT id, name_key, source_id FROM tags WHERE guild_id=? ORDER BY name_key",
            )?;
            let mut rows = stmt.query([&guild])?;
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                if let Some(source_id) = row.get::<_, Option<String>>(2)?.filter(|s| !s.is_empty()) {
                    index.id_map.insert(source_id, id.clone());
                }
                index.existing_ids.insert(id.clone());
                index.name_map.insert(row.get(1)?, id);
            }
        }
        for id in &index.existing_ids {
            index.id_map.insert(id.clone(), id.clone());
        }
        let mut report = ImportReport::default();
        let mut items = Vec::with_capacity(sources.len());
        for (i, source) in sources.iter().enumerate() {
            let item = index.validate(source, importer_id).map_err(|e| {
                TagError::new(format!("Tag {}: {e} No se importó ningún tag.", i + 1))
            })?;
            if item.old && !replace {
                report.skip(format!(
                    "«{}»: ya existe; se conservó el tag actual.",
                    item.name
                ));
            } else {
                items.push(item);
            }
        }
        index.link(&mut items, &mut report)?;
        // La validación ya decidió qué filas existen dentro de esta transacción.
        // Separar las sentencias evita el coste del UPSERT con el índice y el
        // trigger de la web. Los doce primeros parámetros son comunes.
        let mut insert = db.prepare_cached(
            "INSERT INTO tags (id, content, owner_id, created, edited, last_used, uses,
             locked, nsfw, imported, source_id, source_json, guild_id, name, name_key)
             VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        )?;
        let mut update = db.prepare_cached(
            "UPDATE tags SET content=?2, owner_id=?3, created=?4, edited=?5,
             last_used=?6, uses=?7, locked=?8, nsfw=?9, imported=?10,
             source_id=?11, source_json=?12 WHERE id=?1",
        )?;
        // Tocar alias_of activa las comprobaciones de clave foránea de cada fila.
        // Hacerlo una sola vez y solo para enlaces nuevos o modificados.
        let mut link = db.prepare_cached("UPDATE tags SET alias_of=?1 WHERE id=?2 AND alias_of IS NOT ?1")?;
        // Primero las filas, después los enlaces: admite alias antes que su destino.
        for item in items.iter().filter(|r| !r.skip) {
            let source = item.source;
            let created = source["created"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map_or_else(|| tx.stamp(), str::to_owned);
            let values = params![
                item.id,
                item.content,
                item.owner,
                created,
                source["edited"].as_str(),
                source["last_used"].as_str(),
                item.uses,
                source["locked"] == true,
                item.nsfw,
                true,
                item.source_id,
                py::dumps(source, false)?,
                guild,
                item.name,
                item.key
            ];
            if item.old {
                update.execute(&values[..12])?;
                report.updated += 1;
            } else {
                insert.execute(values)?;
                report.created += 1;
            }
        }
        for item in items.iter().filter(|r| !r.skip && (r.old || r.alias_of.is_some())) {
            link.execute(params![item.alias_of, item.id])?;
        }
        // Comprobar también los alias antiguos: un reemplazo puede cerrar un ciclo.
        // Leer solo los enlaces una vez evita hasta 50 consultas por cada alias.
        let mut stmt = db.prepare_cached(
            "SELECT id, alias_of FROM tags WHERE guild_id=? ORDER BY name_key",
        )?;
        let mut links = HashMap::new();
        let mut targets = Vec::new();
        let mut rows = stmt.query([&guild])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let target = row.get::<_, Option<String>>(1)?.filter(|s| !s.is_empty());
            if let Some(target) = &target {
                targets.push(target.clone());
            }
            links.insert(id, target);
        }
        for target in &targets {
            let mut current = target;
            let mut depth = 1;
            loop {
                match links.get(current) {
                    Some(None) => break,
                    Some(Some(next)) if depth < 50 => {
                        current = next;
                        depth += 1;
                    }
                    Some(Some(_)) => bail!("Los alias forman un ciclo o una cadena demasiado larga. Se revirtió toda la importación."),
                    None => bail!("No se ha importado el tag con ID «{current}». Se revirtió toda la importación."),
                }
            }
        }
        Ok(report)
    })
}
