//! Comandos de tagbot/bot.py y semántica de discord.ext.commands.StringView.
use crate::{
    Context, Error, Permissions, Result, Value, id, json, list,
    runtime::{Handler, handler},
    string,
};
use parking_lot::Mutex;
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
    time::Duration,
};
use tokio::time::Instant;

pub(crate) fn space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}
const OPEN: &str = "\"‘‚“„⹂「『〝﹁﹃＂｢«‹《〈";
const CLOSE: &str = "\"’‛”‟⹂」』〞﹂﹄＂｣»›》〉";
/// Extrae una palabra y deja el resto sin interpretar. La primera barra de una palabra
/// sin comillas es literal, y las comillas simples ASCII no son delimitadores.
pub fn quoted_word(input: &mut &str) -> Result<Option<String>> {
    let mut chars = input.trim_start_matches(space).chars();
    let Some(first) = chars.next() else {
        *input = "";
        return Ok(None);
    };
    let close = OPEN
        .chars()
        .zip(CLOSE.chars())
        .find(|(c, _)| *c == first)
        .map(|(_, c)| c);
    let mut out = String::new();
    if close.is_none() {
        out.push(first)
    }
    let quote = |c: char| OPEN.contains(c) || CLOSE.contains(c);
    while let Some(c) = chars.next() {
        if c == '\\' {
            let Some(n) = chars.clone().next() else { break };
            if close.map_or_else(|| quote(n), |end| n == first || n == end) {
                chars.next();
                out.push(n);
                continue;
            }
        } else if Some(c) == close {
            if chars.next().is_some_and(|n| !space(n)) {
                return Err(Error::Input);
            }
            *input = chars.as_str();
            return Ok(Some(out));
        } else if close.is_none() {
            if quote(c) {
                return Err(Error::Input);
            }
            if space(c) {
                break;
            }
        }
        out.push(c)
    }
    if close.is_some() {
        return Err(Error::Input);
    }
    *input = chars.as_str();
    Ok(Some(out))
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum Kind {
    Text,
    Bool,
    Int,
    Member,
    User,
    Channel,
    Attachment,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Param {
    pub name: String,
    pub kind: Kind,
    #[serde(default)]
    pub rest: bool,
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub backtrack: bool,
    #[serde(default)]
    pub default: Value,
}
impl Param {
    pub fn new(name: &str, kind: Kind) -> Self {
        Self {
            name: name.into(),
            kind,
            rest: false,
            optional: false,
            backtrack: false,
            default: Value::Null,
        }
    }
    pub fn rest(mut self) -> Self {
        self.rest = true;
        self
    }
    pub fn optional(mut self, default: Value) -> Self {
        self.optional = true;
        self.backtrack = default.is_null();
        self.default = default;
        self
    }
}
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Metadata {
    pub name: String,
    pub aliases: Vec<String>,
    pub cog: String,
    pub topic: String,
    pub hidden: bool,
    pub signature: String,
    pub description: String,
    pub help: Option<String>,
    pub guild_only: bool,
    pub manage_guild: bool,
    pub cooldown: Option<(u32, f64)>,
    pub dynamic: bool,
    pub params: Vec<Param>,
}
pub static COMMANDS: LazyLock<Vec<Metadata>> = LazyLock::new(|| {
    let mut commands: Vec<Metadata> =
        serde_json::from_str(include_str!("commands.json")).expect("contrato incorporado");
    commands.push(Metadata {
        name: "Guardar como tag".into(),
        cog: "Tags".into(),
        guild_only: true,
        ..Default::default()
    });
    commands
});
pub static SLASH: LazyLock<Vec<Value>> =
    LazyLock::new(|| serde_json::from_str(include_str!("slash.json")).expect("árbol incorporado"));

struct Window {
    start: Instant,
    discord_ms: Option<u64>,
    period: Duration,
    used: u32,
}
#[derive(Default)]
pub struct Buckets(Mutex<HashMap<u64, Window>>);
impl Buckets {
    /// Para los límites manuales de Media se usa el reloj local.
    pub fn take(&self, user: u64, rate: u32, seconds: f64) -> Result {
        self.take_at(user, rate, seconds, None)
    }
    fn take_at(&self, user: u64, rate: u32, seconds: f64, discord_ms: Option<u64>) -> Result {
        if rate == 0 || seconds <= 0.0 {
            return Ok(());
        }
        let period = Duration::try_from_secs_f64(seconds).map_err(Error::internal)?;
        let mut buckets = self.0.lock();
        let now = Instant::now();
        if buckets.len() > 1024 && buckets.len().is_multiple_of(256) && !buckets.contains_key(&user)
        {
            buckets.retain(|_, window| now.duration_since(window.start) < window.period)
        }
        let fresh = || Window {
            start: now,
            discord_ms,
            period,
            used: 0,
        };
        let window = buckets.entry(user).or_insert_with(fresh);
        // La hora del mensaje no depende de las demoras de la red o de otra tarea.
        let elapsed = match (discord_ms, window.discord_ms) {
            (Some(current), Some(start)) => Duration::from_millis(current.saturating_sub(start)),
            _ => now.duration_since(window.start),
        };
        if elapsed >= period {
            *window = fresh()
        }
        if window.used >= rate {
            return Err(Error::Cooldown(
                period.saturating_sub(elapsed).as_secs_f64(),
            ));
        }
        window.used += 1;
        Ok(())
    }
    pub fn reset(&self, user: u64) {
        self.0.lock().remove(&user);
    }
}
type Dynamic = Box<dyn Fn(&Context) -> Option<(u32, f64)> + Send + Sync>;
pub struct Command {
    pub meta: Metadata,
    pub buckets: Buckets,
    pub defer_after: Duration,
    pub defer_ephemeral: bool,
    pub(crate) slash: Option<Value>,
    pub(crate) callback: Handler,
    pub(crate) check: Option<Handler>,
    pub(crate) complete: Option<Handler>,
    pub(crate) dynamic: Option<Dynamic>,
}
impl Command {
    pub fn new<F, Fut>(name: &str, f: F) -> Self
    where
        F: Fn(Context) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        Self {
            meta: Metadata {
                name: name.into(),
                ..Default::default()
            },
            buckets: Buckets::default(),
            defer_after: Duration::from_millis(2300),
            defer_ephemeral: true,
            callback: handler(f),
            slash: None,
            check: None,
            complete: None,
            dynamic: None,
        }
    }
    pub fn port<F, Fut>(name: &str, f: F) -> Result<Self>
    where
        F: Fn(Context) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        let mut cmd = Self::new(name, f);
        cmd.meta = COMMANDS
            .iter()
            .find(|c| c.name == name)
            .cloned()
            .ok_or_else(|| Error::Internal(format!("Comando desconocido: {name}")))?;
        if cmd.meta.cog == "Media" {
            cmd.meta.guild_only = true
        }
        if name == "tag show" {
            cmd.defer_after = Duration::from_millis(1500);
            cmd.defer_ephemeral = false
        }
        Ok(cmd)
    }
    pub fn slash(mut self, spec: Value) -> Self {
        self.slash = Some(spec);
        self
    }
    pub fn check<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(Context) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        self.check = Some(handler(f));
        self
    }
    pub fn autocomplete<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(Context) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result> + Send + 'static,
    {
        self.complete = Some(handler(f));
        self
    }
    pub fn dynamic_cooldown(
        mut self,
        f: impl Fn(&Context) -> Option<(u32, f64)> + Send + Sync + 'static,
    ) -> Self {
        self.dynamic = Some(Box::new(f));
        self
    }
    pub(crate) async fn invoke(&self, mut ctx: Context, tail: &str, opts: &[Value]) -> Result {
        if ctx.interaction_type() == Some(4) {
            ctx.args = option_values(opts);
            return match &self.complete {
                Some(cb) => cb(ctx).await,
                None => ctx.choices(vec![]).await,
            };
        }
        for check in &ctx.bot.0.checks {
            check(&ctx)?;
        }
        let m = &self.meta;
        if (m.guild_only || m.manage_guild) && ctx.guild_id().is_none() {
            return Err(Error::GuildOnly);
        }
        if m.manage_guild && !ctx.guild_permissions().contains(Permissions::MANAGE_GUILD) {
            return Err(Error::MissingPermissions);
        }
        if let Some(check) = &self.check {
            check(ctx.clone()).await?
        }
        let cd = self.dynamic.as_ref().map_or(m.cooldown, |f| f(&ctx));
        if let Some((rate, period)) = cd {
            let stamp = id(&ctx.raw["id"]).map(|v| v >> 22).filter(|ms| *ms > 0);
            self.buckets.take_at(ctx.user_id(), rate, period, stamp)?
        }
        ctx.args = if ctx.is_interaction() {
            slash_args(&ctx, opts, &m.params)?
        } else {
            prefix_args(&ctx, tail, &m.params).await?
        };
        (self.callback)(ctx).await
    }
}
fn option_values(opts: &[Value]) -> Value {
    Value::Object(
        opts.iter()
            .filter_map(|o| Some((o["name"].as_str()?.to_owned(), o["value"].clone())))
            .collect(),
    )
}
fn slash_args(ctx: &Context, opts: &[Value], params: &[Param]) -> Result<Value> {
    let mut args = option_values(opts);
    let data = &ctx.raw["data"];
    let resolved = &data["resolved"];
    if let Some(target) = data["target_id"].as_str() {
        args["target"] = resolved["messages"][target].clone()
    }
    for p in params {
        let v = &mut args[&p.name];
        if v.is_null() {
            if !p.optional {
                return Err(Error::Input);
            }
            *v = p.default.clone();
            continue;
        }
        let key = match p.kind {
            Kind::Member => "members",
            Kind::User => "users",
            Kind::Channel => "channels",
            Kind::Attachment => "attachments",
            _ => continue,
        };
        let uid = v.as_str().ok_or(Error::Input)?;
        let mut obj = resolved[key][uid].clone();
        if !obj.is_object() {
            return Err(Error::Input);
        }
        if p.kind == Kind::Member {
            obj["user"] = resolved["users"][uid].clone()
        }
        *v = obj;
    }
    Ok(args)
}
async fn prefix_args(ctx: &Context, mut tail: &str, params: &[Param]) -> Result<Value> {
    let mut args = json!({});
    let mut files = list(&ctx.raw["attachments"]).iter();
    for p in params {
        let before = tail;
        let value = if p.kind == Kind::Attachment {
            match files.next() {
                Some(f) => f.clone(),
                None if p.optional => p.default.clone(),
                None => return Err(Error::MissingAttachment),
            }
        } else if tail.trim_matches(space).is_empty() {
            if !p.optional {
                return Err(Error::Input);
            }
            p.default.clone()
        } else {
            let token = if p.rest {
                let word = tail.trim_matches(space).to_string();
                tail = "";
                word
            } else {
                match quoted_word(&mut tail) {
                    Ok(Some(token)) => token,
                    _ if p.backtrack => {
                        // Optional también retrocede ante comillas mal cerradas.
                        args[&p.name] = p.default.clone();
                        tail = before;
                        continue;
                    }
                    _ => return Err(Error::Input),
                }
            };
            match ctx.convert(p.kind, &token).await {
                Ok(v) => v,
                Err(Error::Input) if p.backtrack => {
                    tail = before;
                    p.default.clone()
                }
                Err(e) => return Err(e),
            }
        };
        args[&p.name] = value
    }
    Ok(args)
}
fn snowflake(s: &str, channel: bool) -> Option<u64> {
    let raw = if channel {
        s.strip_prefix("<#")
    } else {
        s.strip_prefix("<@!").or_else(|| s.strip_prefix("<@"))
    };
    let digits = if let Some(v) = raw {
        v.strip_suffix('>')?
    } else {
        s
    };
    if !(15..=20).contains(&digits.len()) || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}
fn matches_user(user: &Value, s: &str) -> bool {
    user["username"] == s
        || user["global_name"] == s
        || s.rsplit_once('#')
            .is_some_and(|(name, disc)| user["username"] == name && user["discriminator"] == disc)
}
impl Context {
    pub async fn convert(&self, kind: Kind, s: &str) -> Result<Value> {
        let guild = self.guild_id().and_then(|g| self.bot.cache().guild(g));
        let uid = snowflake(s, kind == Kind::Channel);
        match kind {
            Kind::Text => Ok(json!(s)),
            Kind::Int => s.parse::<i64>().map(Value::from).map_err(|_| Error::Input),
            Kind::Bool => match s.to_ascii_lowercase().as_str() {
                "yes" | "y" | "true" | "t" | "1" | "enable" | "on" => Ok(json!(true)),
                "no" | "n" | "false" | "f" | "0" | "disable" | "off" => Ok(json!(false)),
                _ => Err(Error::Input),
            },
            Kind::Channel => {
                let g = guild.ok_or(Error::Input)?;
                uid.map_or_else(
                    || g.channels().into_iter().find(|c| c["name"] == s),
                    |id| g.channel(id),
                )
                .map(|v| (*v).clone())
                .ok_or(Error::Input)
            }
            Kind::Member | Kind::User => {
                if let Some(uid) = uid {
                    if let Some(u) = list(&self.raw["mentions"])
                        .iter()
                        .find(|u| id(&u["id"]) == Some(uid))
                    {
                        if kind == Kind::User {
                            return Ok(u.clone());
                        }
                        if u["member"].is_object() {
                            let mut m = u["member"].clone();
                            m["user"] = u.clone();
                            return Ok(m);
                        }
                    }
                    if kind == Kind::User {
                        if let Some(u) = self.bot.cache().user(uid) {
                            return Ok(u);
                        }
                        return self
                            .bot
                            .rest()
                            .get(format!("users/{uid}"))
                            .await
                            .map_err(|_| Error::Input);
                    }
                    return self
                        .bot
                        .find_member(guild.ok_or(Error::Input)?.id, uid)
                        .await?
                        .ok_or(Error::Input);
                }
                let test = |m: &Value| {
                    matches_user(&m["user"], s) || (kind == Kind::Member && m["nick"] == s)
                };
                let found = if kind == Kind::User {
                    self.bot
                        .cache()
                        .guilds()
                        .into_iter()
                        .flat_map(|g| g.members())
                        .find(|m| test(m))
                        .map(|m| m["user"].clone())
                } else {
                    let g = guild.ok_or(Error::Input)?;
                    if let Some(m) = g.members().into_iter().find(|m| test(m)) {
                        return Ok((*m).clone());
                    }
                    let query = s
                        .rsplit_once('#')
                        .filter(|(_, d)| *d == "0" || d.len() == 4)
                        .map_or(s, |(n, _)| n);
                    self.bot
                        .query_members(g.id, query, 100)
                        .await?
                        .into_iter()
                        .find(test)
                };
                found.ok_or(Error::Input)
            }
            Kind::Attachment => Err(Error::Input),
        }
    }
}

#[derive(Default)]
pub(crate) struct Registry {
    pub all: HashMap<String, Arc<Command>>,
    roots: HashMap<String, Arc<Command>>,
    children: HashMap<String, HashMap<String, Arc<Command>>>,
    pub slash: Vec<Value>,
    pub slash_names: std::collections::HashSet<String>,
}
impl Registry {
    pub fn compile(commands: Vec<Command>) -> Result<Self> {
        let mut r = Self::default();
        for command in commands {
            let m = &command.meta;
            if m.dynamic && command.dynamic.is_none() {
                return Err(Error::Internal(format!(
                    "Falta cooldown dinámico: {}",
                    m.name
                )));
            }
            let cmd = Arc::new(command);
            let m = &cmd.meta;
            if r.all.insert(m.name.clone(), cmd.clone()).is_some() {
                return Err(Error::Internal(format!("Comando duplicado: {}", m.name)));
            }
            if m.name == "Guardar como tag" || cmd.slash.as_ref().is_some_and(|s| s["type"] == 3) {
                continue;
            }
            let (map, name) = if let Some((parent, child)) = m.name.split_once(' ') {
                (r.children.entry(parent.into()).or_default(), child)
            } else {
                (&mut r.roots, m.name.as_str())
            };
            for alias in std::iter::once(name).chain(m.aliases.iter().map(String::as_str)) {
                if map.insert(alias.into(), cmd.clone()).is_some() {
                    return Err(Error::Internal(format!("Alias duplicado: {alias}")));
                }
            }
        }
        for spec in SLASH.iter() {
            let name = string(&spec["name"]);
            let mut entry = spec.clone();
            if list(&spec["options"]).iter().any(|o| o["type"] == 1) {
                if let Some(opts) = entry["options"].as_array_mut() {
                    opts.retain(|o| {
                        r.all
                            .contains_key(&format!("{name} {}", string(&o["name"])))
                    });
                    if opts.is_empty() {
                        continue;
                    }
                }
            } else if !r.all.contains_key(name) {
                continue;
            }
            r.slash.push(entry)
        }
        for c in r.all.values() {
            if let Some(spec) = &c.slash {
                if spec["name"] != c.meta.name || r.slash.iter().any(|o| o["name"] == spec["name"])
                {
                    return Err(Error::Input);
                }
                r.slash.push(spec.clone());
            }
        }
        for spec in &r.slash {
            let root = string(&spec["name"]);
            if list(&spec["options"]).iter().any(|o| o["type"] == 1) {
                for sub in list(&spec["options"]) {
                    r.slash_names
                        .insert(format!("{root} {}", string(&sub["name"])));
                }
            } else {
                r.slash_names.insert(root.to_owned());
            }
        }
        Ok(r)
    }
    pub fn lookup<'a>(&self, text: &'a str) -> Option<(&Arc<Command>, &'a str, &'a str)> {
        let end = text.find(space).unwrap_or(text.len());
        let (name, tail) = text.split_at(end);
        let root = self.roots.get(name)?;
        if let Some(children) = self.children.get(&root.meta.name) {
            let rest = tail.trim_start_matches(space);
            let (child, args) = rest.split_at(rest.find(space).unwrap_or(rest.len()));
            if let Some(cmd) = children.get(child) {
                return Some((cmd, child, args));
            }
        }
        Some((root, name, tail))
    }
}
