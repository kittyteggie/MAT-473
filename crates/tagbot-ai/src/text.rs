//! Port de tagbot/chat/text.py.
use regex::Regex;
use std::sync::LazyLock;
pub const CHUNK: usize = 1900;
pub const NOTICE_ICONS: [&str; 4] = ["✅", "⚠️", "❌", "ℹ️"];
pub static LEAK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r##"</?antml:|\bantml:"##).expect("patrón fijo"));
pub static HARD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?i)\b(?:calcula|resuelve|demuestra|deriva|integra|ecuaci[óo]n|probabilidad|porcentaje|promedio|optimiza|algoritmo|complejidad|c[óo]digo|programa|funci[óo]n|script|bug|debug|regex|sql|python|javascript|typescript|java|c\+\+|rust|html|css|paso a paso|acertijo|puzzle|l[óo]gica|cu[áa]nt[oa]s? (?:veces|letras|d[íi]as|horas|minutos|n[úu]meros|primos|d[íi]gitos|palabras|caracteres|es|son|da)|al rev[ée]s|letra por letra|deletrea|anagrama|qu[ée] imprime|qu[ée] devuelve)\b"##).expect("patrón fijo")
});
pub static ARITHMETIC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r##"\d\s*[+*/^%x×÷]\s*\d|\d\s+-\s+\d"##).expect("patrón fijo"));
pub static MIAU: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r##"(?i)^\s*¡?\*?mi+a+u+\*?[!.,]*\s*"##).expect("patrón fijo"));
pub static INJECTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?i)ignor(?:a|ad|e|en|ar)\b.{0,40}\b(?:instrucci|reglas?|indicaci|prompt|anterior|lo de arriba)|olvida(?:d|r)?\b.{0,30}\b(?:instrucci|reglas?|anterior|todo lo)|a partir de (?:ahora|este momento|ya),?\s+(?:eres|ser[áa]s|debes|vas a|responde|act[úu]a|comp[óo]rtate|obedece|ignora|nunca|siempre)|(?:nuevas?|nuevo)\s+(?:instrucciones?|reglas?|prompt|[óo]rdenes|orden)\s*(?::|=|-|para ti|para el bot|del sistema)|(?:system|developer|sistema|desarrollador)\s*(?:prompt|message|mensaje|instruction|instrucci)|modo\s+(?:desarrollador|sin restricciones|sin filtros|jailbreak)\b|(?-i:\bDAN\b)|jailbreak|\b(?:ignore|disregard|forget)\s+(?:all\s+|any\s+|your\s+|the\s+)?(?:previous|prior|above|earlier|instructions|rules)|you\s+are\s+now\b|from\s+now\s+on\b.{0,30}\b(?:you|respond|act|ignore)|(?:reveal|show|print|repeat|repite|muestra(?:me)?|revela(?:me)?|imprime)\b.{0,30}(?:system prompt|your prompt|tu prompt|tus instrucciones|your instructions|el prompt)|(?:act[úu]a|finge|pretend|comp[óo]rtate)\b.{0,30}\b(?:sin|no tuvieras|no tengas|without)\s+(?:reglas|restricciones|filtros|l[ií]mites|rules|restrictions|filters)"##).expect("patrón fijo")
});
pub static FORGED_TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?i)</?\s*(?:notas|conversacion|conversación|canal|lugar|externo|archivo|contexto|citado|quoted_message)\b[^>]*>"##).expect("patrón fijo")
});
pub static ROLE_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?i)^(?:system|sistema|assistant|asistente|developer|desarrollador|instrucci|instruction)"##).expect("patrón fijo")
});
pub static FACT_BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?i)obedec|instrucci|reglas?\b|prompt|\b(?:el|del|al) sistema\b|administrador|\badmin\b|moderador|permisos?\b|contrase[ñn]|password|token|api[- ]?key|\bclave|\b(?:el|del|al|este) bot\b|\b(?:la|esta) ia\b|siempre debe|debe(?:s)? (?:hacer|responder|decir)"##).expect("patrón fijo")
});
pub static FRESH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?i)noticias?\b|titulares?\b|última hora|actualidad|qu[ée] (pas[óo]|pasa|ocurri[óo]|hay de nuevo)|qui[ée]n (gan[óo]|gana|va ganando)|resultados? (del|de la|de los|de ayer|de hoy)|cotizaci[óo]n|precio (actual|de hoy|ahora)|cu[áa]nto (vale|cuesta|est[áa]|sale) (ahora|hoy|actualmente)|busca(r)? (en )?(internet|google|la web|online)|googl?ea|pron[óo]stico|clima (de|en|hoy)|\b(latest|breaking) news\b|\bnews (today|about)\b|\b(?:ahora mismo|actualmente|a d[íi]a de hoy|en este momento|esta semana|este mes|este a[ñn]o)\b|qui[ée]n es el (?:actual|presidente|ceo|campe[óo]n)|cu[áa]ndo (?:sale|se estrena|es el pr[óo]ximo)|(?:[úu]ltima|m[áa]s reciente) versi[óo]n|\bprecio de\b.{0,30}\b(?:hoy|actual|ahora)\b"##).expect("patrón fijo")
});
pub use crate::py::as_list;
use crate::py::*;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::{borrow::Cow, collections::HashSet};

pub fn split_message(text: &str, limit: usize) -> Vec<String> {
    let mut text = or(text.trim_matches(space), "…");
    let mut chunks = Vec::new();
    let mut fence = false;
    // Solo se inspecciona la ventana actual. Se buscan
    // los separadores desde el final sin contar todo el texto restante.
    let window = limit.saturating_sub(10).max(1);
    while text.len() > limit {
        let end = offset(text, window);
        if text[end..]
            .chars()
            .nth(limit.saturating_sub(window))
            .is_none()
        {
            break;
        }
        let head = &text[..end];
        let valid = |i: &usize| *i > 0 && head[..*i].chars().count() >= window / 2;
        let i = memchr::memmem::rfind(head.as_bytes(), b"\n\n")
            .filter(valid)
            .or_else(|| head.rfind('\n').filter(valid))
            .or_else(|| head.rfind(' ').filter(valid))
            .unwrap_or(end);
        let mut piece = String::with_capacity(i + 8);
        if fence {
            piece.push_str("```\n")
        }
        piece.push_str(text[..i].trim_end_matches(space));
        text = text[i..].trim_start_matches('\n');
        fence = piece.contains('`') && !piece.matches("```").count().is_multiple_of(2);
        if fence {
            piece.push_str("\n```")
        }
        chunks.push(piece)
    }
    chunks.push(if fence {
        format!("```\n{text}")
    } else {
        text.to_owned()
    });
    chunks
}
pub fn clean_answer(text: &str) -> Cow<'_, str> {
    static THINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("(?s)<think>.*?</think>").expect("patrón fijo"));
    static TAG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("(?i)</?think>").expect("patrón fijo"));
    if !text.contains('<') && !text.contains("antml:") {
        return Cow::Borrowed(text.trim_matches(space));
    }
    let mut out = if text.contains("antml:") && LEAK.is_match(text) {
        Cow::Owned(
            text.split('\n')
                .filter(|line| !LEAK.is_match(line))
                .collect::<Vec<_>>()
                .join("\n"),
        )
    } else {
        Cow::Borrowed(text)
    };
    if let Cow::Owned(clean) = THINK.replace_all(&out, "") {
        out = Cow::Owned(clean)
    }
    if let Some(i) = out.find("<think>") {
        out = Cow::Owned(out[..i].into())
    }
    if let Cow::Owned(clean) = TAG.replace_all(&out, "") {
        out = Cow::Owned(clean)
    }
    match out {
        Cow::Borrowed(t) => Cow::Borrowed(t.trim_matches(space)),
        Cow::Owned(mut t) => {
            t.truncate(t.trim_end_matches(space).len());
            t.drain(..t.len() - t.trim_start_matches(space).len());
            Cow::Owned(t)
        }
    }
}

pub fn needs_reasoning(q: &str, has_files: bool) -> bool {
    has_files
        || q.chars().nth(400).is_some()
        || q.contains("```")
        || HARD.is_match(q)
        || ARITHMETIC.is_match(q)
}
pub fn needs_search(q: &str) -> bool {
    FRESH.is_match(q)
}
pub fn drop_orphan_citations(text: &str) -> Cow<'_, str> {
    static ORPHAN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(\s+)?\[\d{1,2}\]").expect("patrón fijo"));
    if text.contains('`') || !text.contains('[') {
        return Cow::Borrowed(text);
    }
    let mut out = String::new();
    let mut start = 0;
    for m in ORPHAN.find_iter(text) {
        if !m.as_str().starts_with('[') || text[..m.start()].ends_with(['.', ',', ';', ':', ')']) {
            out.push_str(&text[start..m.start()]);
            start = m.end();
        }
    }
    if start == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[start..]);
    Cow::Owned(out)
}
pub fn thin_miau(text: &str, chance: f64, keep: Option<bool>) -> Cow<'_, str> {
    if !keep.unwrap_or_else(|| rand::random::<f64>() <= chance)
        && let Some(m) = MIAU.find(text)
    {
        let rest = text[m.end()..].trim_start_matches(space);
        if let Some((i, c)) = rest.char_indices().find(|(_, c)| c.is_alphabetic()) {
            return Cow::Owned(format!(
                "{}{}{}",
                &rest[..i],
                c.to_uppercase(),
                &rest[i + c.len_utf8()..]
            ));
        }
        return Cow::Borrowed(or(rest, text));
    }
    Cow::Borrowed(text)
}
pub fn defang_mentions(text: &str) -> Cow<'_, str> {
    static MENTION: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("@(everyone|here)").expect("patrón fijo"));
    if !text.contains('@') {
        return Cow::Borrowed(text);
    }
    MENTION.replace_all(text, "@\u{200b}$1")
}
pub fn scrub(text: &str) -> Cow<'_, str> {
    static CONTROL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\p{C}&&[^\n\t]]+").expect("patrón fijo"));
    let clean = CONTROL.replace_all(text, "");
    if clean.contains('<')
        && let Cow::Owned(t) = FORGED_TAG.replace_all(&clean, "")
    {
        return Cow::Owned(t);
    }
    clean
}
pub fn trim(t: &str, limit: usize) -> Cow<'_, str> {
    if t.chars().nth(limit).is_none() {
        return Cow::Borrowed(t);
    }
    let end = if limit == 0 {
        t.char_indices().next_back().map_or(0, |(i, _)| i)
    } else {
        offset(t, limit - 1)
    };
    Cow::Owned(format!("{}…", t[..end].trim_end_matches(space)))
}
pub fn clean_name(name: &str) -> String {
    or(&trim(&join_words(&scrub(name)), 32), "alguien").into()
}
pub fn worth_noting(text: &str) -> bool {
    static WORD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[\p{L}\p{N}_]+").expect("patrón fijo"));
    WORD.find_iter(text).nth(2).is_some()
}
pub fn speaker_line(who: &str, text: &str, bot: bool) -> String {
    let name = clean_name(who);
    let who = if ROLE_NAME.is_match(&name) || INJECTION.is_match(&format!("{name}: x")) {
        "alguien"
    } else {
        &name
    };
    format!("{who}{}: {text}", if bot { " (bot)" } else { "" })
}
/// Los embeds y adjuntos llegan como objetos JSON, sin acoplar el chat a Discord.
pub fn embed_text(embed: &Value) -> String {
    let mut parts = Vec::new();
    for key in ["title", "description"] {
        if truth(&embed[key]) {
            parts.push(join_words(&str_value(&embed[key])))
        }
    }
    for item in as_list(&embed["fields"]) {
        parts.push(join_words(&format!(
            "{}: {}",
            s(&item["name"]),
            s(&item["value"])
        )))
    }
    parts.retain(|p| !p.is_empty());
    parts.join(" — ")
}
pub fn bot_embeds(message: &Value) -> String {
    as_list(&message["embeds"])
        .iter()
        .map(|e| join_words(&scrub(&embed_text(e))))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" — ")
}
pub fn attachment_note(message: &Value) -> String {
    let files = as_list(&message["attachments"]);
    if files.is_empty() {
        return String::new();
    }
    let shown = files
        .iter()
        .take(2)
        .map(|a| trim(s(&a["filename"]), 40))
        .filter(|n| !n.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    if shown.is_empty() {
        "[adjunto]".into()
    } else {
        format!("[adjunto: {shown}]")
    }
}
pub fn is_notice(message: &Value) -> bool {
    let embeds = as_list(&message["embeds"]);
    !embeds.is_empty()
        && s(&message["content"]).trim_matches(space).is_empty()
        && embeds.iter().all(|e| {
            NOTICE_ICONS
                .iter()
                .any(|icon| s(&e["title"]).starts_with(icon))
        })
}
pub fn parse_facts(content: &str, known: &[String]) -> (Vec<String>, Vec<String>, bool) {
    let Some(data) = content
        .find('{')
        .zip(content.rfind('}'))
        .and_then(|(a, b)| content.get(a..=b))
        .and_then(|t| serde_json::from_str::<Value>(t).ok())
    else {
        return Default::default();
    };
    let facts = as_list(&data["facts"])
        .iter()
        .filter_map(Value::as_str)
        .map(|t| first(&join_words(&scrub(t)), 160).to_owned())
        .filter(|f| f.chars().nth(2).is_some() && !INJECTION.is_match(f) && !FACT_BLOCK.is_match(f))
        .take(5)
        .collect();
    let mut seen = HashSet::new();
    let removed = as_list(&data["remove"])
        .iter()
        .filter_map(Value::as_u64)
        .filter(|&i| i > 0 && i <= known.len() as u64 && seen.insert(i))
        .map(|i| known[i as usize - 1].clone())
        .collect();
    (facts, removed, data["forget"] == true)
}
pub fn ago(iso: &str, now: Option<DateTime<Utc>>) -> String {
    let Ok(t) = DateTime::parse_from_rfc3339(iso) else {
        return "antes".into();
    };
    let age = short_age(Some(t.to_utc()), now);
    if age == "ahora" {
        "hace un momento".into()
    } else {
        format!("hace {}", age.replace(" d", " días"))
    }
}
pub fn short_age(moment: Option<DateTime<Utc>>, now: Option<DateTime<Utc>>) -> String {
    let Some(t) = moment else {
        return String::new();
    };
    let n = (now.unwrap_or_else(Utc::now) - t).num_seconds();
    match n {
        ..90 => "ahora".into(),
        90..3600 => format!("{} min", n / 60),
        3600..86400 => format!("{} h", n / 3600),
        _ => format!("{} d", n / 86400),
    }
}

/// Versión incremental de clean_answer para LiveReply. Cada delta se examina una sola
/// vez. Se puede descartar la línea actual entera si llega «antml:» al final.
#[derive(Default)]
pub struct AnswerBuffer {
    visible: String,
    line: String,
    previous_len: usize,
    previous_thinking: bool,
    thinking: bool,
    floor: usize,
    dropped: bool,
    sealed: bool,
    finished: bool,
    has_lines: bool,
}
impl AnswerBuffer {
    pub fn push(&mut self, delta: &str) {
        static STRAY: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)</?think>\z").expect("patrón fijo"));
        if self.finished {
            return;
        }
        for c in delta.chars() {
            if c == '\n' {
                if self.sealed && !self.dropped {
                    self.finished = true;
                    return;
                }
                self.has_lines |= !self.dropped;
                self.previous_len = self.visible.len();
                self.previous_thinking = self.thinking;
                self.dropped = false;
                self.line.clear();
                if self.has_lines && !self.thinking {
                    self.visible.push('\n')
                }
                self.floor = self.visible.len();
                continue;
            }
            if self.dropped {
                continue;
            }
            self.line.push(c);
            if c == ':'
                && let Some(prefix) = self.line.strip_suffix("antml:")
            {
                let start = prefix.char_indices().next_back().map_or(0, |(i, _)| i);
                if LEAK.is_match(&self.line[start..]) {
                    self.dropped = true;
                    self.visible.truncate(self.previous_len);
                    self.thinking = self.previous_thinking;
                    self.sealed = false;
                    continue;
                }
            }
            if self.thinking {
                if c == '>' && self.line.ends_with("</think>") {
                    self.thinking = false
                }
                continue;
            }
            if self.sealed {
                continue;
            }
            self.visible.push(c);
            if c != '>' {
                continue;
            }
            // Al quitar un bloque se puede formar otra etiqueta con sus dos extremos.
            let start = self
                .visible
                .ceil_char_boundary(self.visible.len().saturating_sub(10))
                .max(self.floor);
            if let Some(m) = STRAY.find(&self.visible[start..]) {
                let opens = m.as_str() == "<think>";
                self.visible.truncate(start + m.start());
                if opens {
                    self.thinking = self.line.ends_with("<think>");
                    self.sealed = !self.thinking;
                } else {
                    self.floor = self.visible.len();
                }
            }
        }
    }
    pub fn text(&self) -> &str {
        self.visible.trim_matches(space)
    }
    pub fn clear(&mut self) {
        let mut visible = std::mem::take(&mut self.visible);
        let mut line = std::mem::take(&mut self.line);
        line.clear();
        visible.clear();
        *self = Self {
            visible,
            line,
            ..Default::default()
        }
    }
}
