//! Intérprete acotado de engine.py y functions.py. Formato del chat en formatting.py.
mod dates;
pub mod formatting;
mod functions;
mod math;
mod names;
mod parser;
mod py;
mod replace;

pub use functions::{safe_filename, traverse_json};
pub use math::safe_math;
pub use names::{IMAGE_FUNCTIONS, SERVICE_FUNCTIONS, STORAGE_FUNCTIONS, SUPPORTED_FUNCTIONS};
pub use parser::{UPSTREAM_FUNCTIONS, needs_services, split_script, unsupported_functions};
pub use py::argument_list;
pub use replace::{regex_replace, regex_replace_python};

use parser::{Token, Tokens};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tagbot_core::{Result, TagError, errors::Kind};
use tagbot_py::Random;

pub const MAX_CONTENT: usize = 100_000;
pub const GENERATED_PREFIX: &str = "tagbot-image://";
pub const RENDER_TIMEOUT: Duration = Duration::from_secs(180);
pub const SERVICE_TIMEOUT: Duration = Duration::from_secs(150);
pub const RENDER_WORKERS: usize = 24;

/// Error del temporizador externo al trabajador (render_async en Python).
pub fn render_timeout_error() -> TagError {
    TagError::new(format!(
        "El tag superó {} segundos de ejecución.",
        RENDER_TIMEOUT.as_secs()
    ))
}
pub fn service_timeout_error() -> TagError {
    TagError::new("La operación del tag tardó demasiado.")
}
const NO_STORE: &str = "Las variables persistentes necesitan el repositorio del bot.";
const NO_TAGS: &str = "No hay un repositorio de tags disponible.";

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct RenderResult {
    pub text: String,
    pub embeds: Vec<Value>,
    pub files: Vec<File>,
    pub file_links: Vec<(String, bool)>,
}
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct File {
    pub data: Vec<u8>,
    pub filename: String,
    pub spoiler: bool,
    pub description: Option<String>,
}
#[derive(Debug, Clone)]
pub struct Tag {
    pub id: String,
    pub source_id: Option<String>,
    pub name: String,
    pub owner_id: u64,
    pub content: String,
}

/// Adaptador síncrono de TagServices. El llamador usa un trabajador si needs_services es true.
/// El adaptador debe cancelar sus esperas al llegar a SERVICE_TIMEOUT o al plazo del motor.
pub trait Services: Sync {
    fn tag_lookup(&self, _id: &str) -> Result<Tag> {
        Err(TagError::new(NO_TAGS))
    }
    fn storage(
        &self,
        _tag_id: &str,
        _scope: &str,
        _scope_id: u64,
        _action: &str,
        _key: &str,
        _value: Option<&str>,
    ) -> Result<Option<String>> {
        Err(TagError::new(NO_STORE))
    }
    fn external(&self, name: &str, _parts: &[&str], _engine: &mut Engine<'_>) -> Result<String> {
        Err(disconnected(name))
    }
}
fn disconnected(name: &str) -> TagError {
    TagError::new(format!(
        "{{{name}}} necesita ejecutarse desde el bot conectado."
    ))
}

pub struct Engine<'s> {
    pub context: Value,
    pub arguments: String,
    pub args: Vec<String>,
    pub variables: Map<String, Value>,
    pub result: RenderResult,
    pub steps: usize,
    pub tag_calls: usize,
    pub nested_tags: usize,
    pub network_requests: usize,
    pub network_bytes: usize,
    pub generated: HashMap<String, Vec<u8>>,
    pub image_ops: usize,
    pub cancelled: bool,
    /// Lo activa el llamador al cancelar la tarea externa. Se crea solo si se solicita.
    pub cancellation: Option<Arc<AtomicBool>>,
    pub deadline: Instant,
    pub services: Option<&'s dyn Services>,
    pub random: Option<Box<Random>>,
    /// Reloj fijo opcional, en segundos Unix, para reproducir una ejecución.
    pub now: Option<f64>,
    pub cache_scripts: bool,
}
impl Default for Engine<'_> {
    fn default() -> Self {
        Self {
            context: Value::Object(Map::new()),
            arguments: String::new(),
            args: vec![],
            variables: Map::new(),
            result: RenderResult::default(),
            steps: 0,
            tag_calls: 0,
            nested_tags: 0,
            network_requests: 0,
            network_bytes: 0,
            generated: HashMap::new(),
            image_ops: 0,
            cancelled: false,
            cancellation: None,
            deadline: Instant::now() + RENDER_TIMEOUT,
            services: None,
            random: None,
            now: None,
            cache_scripts: true,
        }
    }
}

#[derive(Debug)]
enum Flow {
    Error(TagError),
    Invalid,
    Exit(String, bool),
}
impl From<TagError> for Flow {
    fn from(e: TagError) -> Self {
        Self::Error(e)
    }
}
type Eval<T = String> = std::result::Result<T, Flow>;
fn error(message: impl Into<String>) -> Flow {
    TagError::new(message).into()
}
fn limit(message: &str) -> Flow {
    TagError::of(Kind::Limit, message).into()
}
fn recoverable(e: &Flow) -> bool {
    matches!(e,Flow::Error(e) if e.kind!=Kind::Limit)
}

impl<'s> Engine<'s> {
    pub fn new(context: Value, arguments: &str) -> Result<Self> {
        Ok(Self {
            context: if context.is_object() {
                context
            } else {
                json!({})
            },
            arguments: arguments.into(),
            args: argument_list(arguments)?,
            ..Self::default()
        })
    }
    pub fn with_services(mut self, services: &'s dyn Services) -> Self {
        self.services = Some(services);
        self
    }
    pub fn with_random(mut self, random: Random) -> Self {
        self.random = Some(Box::new(random));
        self
    }
    pub fn rng(&mut self) -> &mut Random {
        // Inicialización diferida: los tags de texto y adjuntos no necesitan entropía.
        self.random
            .get_or_insert_with(|| Box::new(Random::from_bytes(uuid::Uuid::new_v4().as_bytes())))
    }
    pub fn cancellation_flag(&mut self) -> Arc<AtomicBool> {
        self.cancellation.get_or_insert_with(Arc::default).clone()
    }
    fn check_deadline(&self, now: Instant) -> Eval<()> {
        if self.cancelled
            || self
                .cancellation
                .as_ref()
                .is_some_and(|c| c.load(Ordering::Relaxed))
            || now > self.deadline
        {
            return Err(limit("Se agotó el tiempo de ejecución del tag."));
        }
        Ok(())
    }
    fn call_service<T>(&mut self, call: impl FnOnce(&mut Self) -> Result<T>) -> Eval<T> {
        // El adaptador debe interrumpir la E/S. Aquí se comprueba el plazo al volver.
        let start = Instant::now();
        let result = call(self);
        let now = Instant::now();
        self.check_deadline(now)?;
        if now.duration_since(start) > SERVICE_TIMEOUT {
            return Err(service_timeout_error().into());
        }
        Ok(result?)
    }
    pub fn add_file(
        &mut self,
        data: Vec<u8>,
        filename: &str,
        spoiler: bool,
        description: Option<String>,
    ) -> Result<()> {
        let max = self
            .context
            .get("max_file_size")
            .and_then(|v| v.as_i64().or_else(|| py::int(v.as_str()?)))
            .unwrap_or(10 * 1024 * 1024);
        if data.len() as i64 > max {
            return Err(TagError::new(
                "El archivo supera el tamaño permitido en este servidor.",
            ));
        }
        if self.result.files.len() >= 10 {
            return Err(TagError::new("Máximo 10 archivos por mensaje."));
        }
        if self
            .result
            .files
            .iter()
            .map(|f| f.data.len())
            .sum::<usize>()
            + data.len()
            > 50 * 1024 * 1024
        {
            return Err(TagError::new("Los archivos superan 50 MiB en total."));
        }
        self.result.files.push(File {
            data,
            filename: safe_filename(filename),
            spoiler,
            description,
        });
        Ok(())
    }
    pub fn render(&mut self, content: &str) -> Result<&RenderResult> {
        self.result.text = match self.render_at(content, 0) {
            Ok(text) => text,
            Err(Flow::Exit(text, silent)) => {
                if !silent {
                    self.result.embeds.clear();
                    self.result.files.clear();
                    self.result.file_links.clear()
                }
                text
            }
            Err(Flow::Error(e)) => return Err(e),
            Err(Flow::Invalid) => return Err(TagError::new("Argumentos inválidos.")),
        };
        Ok(&self.result)
    }
    pub fn into_result(mut self, content: &str) -> Result<RenderResult> {
        self.render(content)?;
        Ok(self.result)
    }

    fn step(&mut self) -> Eval<()> {
        self.steps = self.steps.saturating_add(1);
        if self.steps > 450 {
            return Err(limit("El tag supera el límite de 450 operaciones."));
        }
        Ok(())
    }
    fn check_input(&self, s: &str, depth: usize) -> Eval<()> {
        self.check_deadline(Instant::now())?;
        if depth > 32 || (s.len() > MAX_CONTENT && s.chars().count() > MAX_CONTENT) {
            return Err(limit("El tag supera el límite de profundidad o de texto."));
        }
        Ok(())
    }
    fn render_at(&mut self, s: &str, depth: usize) -> Eval {
        self.check_input(s, depth)?;
        if parser::plain(s) {
            return Ok(s.to_owned());
        }
        // El adjunto simple domina el tráfico. No se construyen tokens ni listas intermedias.
        if depth == 0
            && let Some(url) = s.strip_prefix("{attach:").and_then(|s| s.strip_suffix('}'))
            && !url.contains(['{', '}', '|', '\\'])
        {
            self.step()?;
            let result = self.service("attach", &[url.trim_end_matches(py::whitespace)])?;
            if result.chars().count() > MAX_CONTENT {
                return Err(limit("El resultado supera 100.000 caracteres."));
            }
            return Ok(result);
        }
        if self.cache_scripts && depth == 0 && (48..=4096).contains(&s.len()) {
            self.execute(s, depth, parser::compiled(s).iter().copied())
        } else {
            self.execute(s, depth, Tokens::new(s))
        }
    }
    fn execute(&mut self, s: &str, depth: usize, tokens: impl Iterator<Item = Token>) -> Eval {
        let mut output = String::with_capacity(s.len().min(4096));
        let mut length = 0;
        for token in tokens {
            let owned;
            let value = match token {
                Token::TooDeep => return Err(limit("El tag supera 32 niveles de anidamiento.")),
                Token::Text(i, j) => &s[i..j],
                Token::Call {
                    start,
                    end,
                    split,
                    name,
                } => {
                    self.step()?;
                    let inner = &s[start..end];
                    let original = &inner[..split];
                    let raw = inner.get(split + 1..).unwrap_or("");
                    let result = match name {
                        Some(name) => self.function(name, raw, inner, depth + 1),
                        None => self.unknown(original, inner, depth + 1),
                    };
                    owned = match result {
                        Err(Flow::Invalid) => {
                            return Err(error(format!(
                                "Argumentos inválidos para {{{original}}}."
                            )));
                        }
                        Err(Flow::Exit(text, true)) if depth == 0 => {
                            // Solo se copia el prefijo si de verdad se ejecuta exitsilent.
                            output.push_str(&text);
                            return Err(Flow::Exit(output, true));
                        }
                        result => result?,
                    };
                    owned.as_str()
                }
            };
            length += value.chars().count();
            if length > MAX_CONTENT {
                return Err(limit("El resultado supera 100.000 caracteres."));
            }
            output.push_str(value)
        }
        Ok(output)
    }
    fn parts(&mut self, raw: &str, amount: usize, d: usize) -> Eval<Vec<String>> {
        split_script(raw, amount)
            .iter()
            .map(|part| self.render_at(part, d))
            .collect()
    }
    fn function(&mut self, name: &str, raw: &str, inner: &str, d: usize) -> Eval {
        match name {
            "ignore" => return Ok(raw.into()),
            "note" => return Ok(String::new()),
            "choose" => {
                let parts = split_script(raw, 0);
                let i = self.rng().choice_index(parts.len());
                return self.render_at(&parts[i], d);
            }
            "set" | "get" | "delete" => return self.variable(name, raw, inner, d),
            "variables" => return Ok(py::json(&Value::Object(self.variables.clone()), true)),
            "if" => return self.conditional(raw, inner, d),
            "iferror" | "and" | "or" | "includes" => {
                let mut value = String::new();
                for (i, part) in split_script(raw, 0).iter().enumerate() {
                    let result = self.render_at(part, d);
                    if name == "iferror" {
                        if result.as_ref().is_err_and(recoverable) {
                            continue;
                        }
                        return result;
                    }
                    let v = result?;
                    if name == "includes" && i > 0 {
                        if value == v {
                            return Ok("true".into());
                        }
                        continue;
                    }
                    value = v;
                    if (name == "and" && value.is_empty()) || (name == "or" && !value.is_empty()) {
                        return Ok(value);
                    }
                }
                return Ok(if name == "includes" {
                    "false".into()
                } else {
                    value
                });
            }
            "substring" => {
                let p = split_script(raw, 3);
                let text = self.render_at(&p[0], d)?;
                let len = text.chars().count();
                let mut bound = |i: usize| -> Eval<usize> {
                    Ok(py::int(&self.render_at(p.get(i).ok_or(Flow::Invalid)?, d)?)
                        .ok_or(Flow::Invalid)?
                        .clamp(0, len as i64) as usize)
                };
                let start = bound(1)?;
                let end = if p.len() > 2 { bound(2)? } else { len };
                return Ok(text
                    .chars()
                    .skip(start.min(end))
                    .take(start.abs_diff(end))
                    .collect());
            }
            "eval" | "evalsilent" => {
                let res = self.render_at(raw, d).and_then(|s| self.render_at(&s, d));
                if name == "evalsilent" && res.as_ref().is_err_and(recoverable) {
                    return Ok(String::new());
                }
                return res;
            }
            "tag" => return self.nested(raw, d),
            _ => (),
        }
        if let Some(key) = names::user_key(name) {
            if !raw.is_empty() {
                return self.user(name, key, raw, d);
            }
            self.render_at("", d)?;
            return Ok(py::field(&self.context["user"], key, ""));
        }
        if let Some(key) = names::context_key(name) {
            let arg = self.render_at(raw, d)?;
            if !raw.is_empty()
                && matches!(
                    name,
                    "channel" | "channelid" | "channelmention" | "messagecontent"
                )
            {
                return self.service(name, &[&arg]);
            }
            return Ok(py::field(&self.context, key, ""));
        }
        self.advanced(name, raw, d)
    }
    fn unknown(&mut self, original: &str, inner: &str, d: usize) -> Eval {
        let name = parser::lower(original);
        if UPSTREAM_FUNCTIONS.contains(name.as_ref()) {
            return Err(error(format!(
                "La función {{{name}}} de NotSoBot necesita una adaptación adicional. Su contenido importado sigue disponible con /tag raw."
            )));
        }
        Ok(format!("{{{}}}", self.render_at(inner, d)?))
    }
    fn variable(&mut self, name: &str, raw: &str, inner: &str, d: usize) -> Eval {
        // get:idx y get:valuex se repiten dentro de foreach sin separadores.
        let parts;
        let p = if raw.contains('|') {
            parts = split_script(raw, 2);
            parts.as_slice()
        } else {
            &[std::borrow::Cow::Borrowed(raw)]
        };
        let key = self.render_at(&p[0], d)?;
        let key = py::strip(&key);
        if key.chars().count() > 64 || (name != "get" && key.starts_with("__")) {
            return Err(error(
                "Clave de variable inválida; máximo 64 caracteres y sin prefijo __.",
            ));
        }
        if name == "get" {
            return match key {
                "__args" => Ok(py::json(&json!(self.args), true)),
                "__argsString" => Ok(self.arguments.clone()),
                "__files" => Ok(py::json(
                    &Value::Array(
                        self.result
                            .files
                            .iter()
                            .map(|f| json!({"filename":f.filename,"description":f.description}))
                            .collect(),
                    ),
                    true,
                )),
                _ => match self.variables.get(key) {
                    Some(Value::String(s)) => Ok(s.clone()),
                    Some(v) => Ok(py::json(v, true)),
                    None => self.render_at(p.get(1).map_or("", |v| v.as_ref()), d),
                },
            };
        }
        if name == "delete" {
            self.variables.shift_remove(key);
            return Ok(String::new());
        }
        if p.len() != 2 {
            return Ok(format!("{{{inner}}}"));
        }
        if !self.variables.contains_key(key) && self.variables.len() >= 100 {
            return Err(error("Máximo 100 variables por ejecución."));
        }
        let value = self.render_at(&p[1], d)?;
        self.variables.insert(key.into(), py::strip(&value).into());
        Ok(String::new())
    }

    fn conditional(&mut self, raw: &str, inner: &str, d: usize) -> Eval {
        let p = split_script(raw, 6);
        if p.len() < 4 {
            return Ok(format!("{{{inner}}}"));
        }
        let l = self.render_at(&p[0], d)?;
        let r = self.render_at(&p[2], d)?;
        let mut actions = [None; 3];
        for a in &p[3..] {
            let invalid = || error("Usa {if:a|=|b|then:...|else:...|finally:...}.");
            let (label, value) = a.split_once(':').ok_or_else(invalid)?;
            let i = match label {
                "then" => 0,
                "else" => 1,
                "finally" => 2,
                _ => return Err(invalid()),
            };
            if actions[i].replace(value).is_some() {
                return Err(invalid());
            }
        }
        let test = match p[1].as_ref() {
            "=" | "==" => l == r,
            "!=" => l != r,
            "~" => py::fold(&l) == py::fold(&r),
            op @ (">" | ">=" | "<" | "<=") => {
                py::float(&l)
                    .zip(py::float(&r))
                    .is_some_and(|(l, r)| match op {
                        ">" => l > r,
                        ">=" => l >= r,
                        "<" => l < r,
                        _ => l <= r,
                    })
            }
            _ => return Ok(format!("{{{inner}}}")),
        };
        let mut result = self.render_at(actions[usize::from(!test)].unwrap_or(""), d)?;
        result.push_str(&self.render_at(actions[2].unwrap_or(""), d)?);
        Ok(result)
    }
    fn nested(&mut self, raw: &str, d: usize) -> Eval {
        let services = self.services.ok_or_else(|| error(NO_TAGS))?;
        self.tag_calls += 1;
        if self.tag_calls > 2 {
            return Err(error("Máximo dos llamadas a otros tags por ejecución."));
        }
        let p = split_script(raw, 2);
        let name = self.render_at(&p[0], d)?;
        let target = self.call_service(|_| services.tag_lookup(py::strip(&name)))?;
        let arguments = if p.len() > 1 {
            self.render_at(&p[1], d)?
        } else {
            String::new()
        };
        // Validar antes de cambiar de ámbito. Un error recuperable debe dejar
        // al llamador sus argumentos y el identificador de sus variables.
        let args = argument_list(&arguments)?;
        let old_context = self.context.clone();
        let old_arguments = std::mem::replace(&mut self.arguments, arguments);
        let ctx = self.context.as_object_mut().ok_or(Flow::Invalid)?;
        ctx.insert(
            "tag_id".into(),
            target
                .source_id
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| target.id.clone())
                .into(),
        );
        ctx.insert("tag_name".into(), target.name.into());
        ctx.insert("tag_owner_id".into(), target.owner_id.to_string().into());
        ctx.insert("tag_content".into(), target.content.clone().into());
        ctx.insert("storage_tag_id".into(), target.id.into());
        let old_args = std::mem::replace(&mut self.args, args);
        let old_variables = std::mem::take(&mut self.variables);
        self.nested_tags += 1;
        let result = self.render_at(&target.content, d);
        self.nested_tags -= 1;
        (self.context, self.arguments, self.args, self.variables) =
            (old_context, old_arguments, old_args, old_variables);
        result
    }
}
