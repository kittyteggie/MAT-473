//! Port de tagbot/chat/claude.py y del protocolo de anthropic 2.18.0.
use crate::{
    ChatSettings,
    api::{Answer, BUSY, SLOW, content, parameters},
    py::*,
    text::trim,
};
use reqwest::{Client, header::HeaderMap};
use serde_json::{Value, json};
use std::time::{Duration, SystemTime};
use tagbot_core::{Result, TagError};

pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
pub const MIN_OUTPUT_TOKENS: u64 = 16000;
pub const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
pub const ANTHROPIC_VERSION: &str = "2026-10-21";
pub const MAX_CONTINUATIONS: usize = 3;
pub const CACHE_WRITE: f64 = 1.25;
pub const CACHE_WRITE_HOUR: f64 = 2.;
pub type OnText<'a> = Option<&'a mut (dyn FnMut(&str) + Send)>;

pub fn image_block(url: &str) -> Value {
    if let Some((header, data)) = url.strip_prefix("data:").and_then(|t| t.split_once(',')) {
        let mime = or(header.split(';').next().unwrap_or_default(), "image/png");
        json!({"type":"image","source":{"type":"base64","media_type":mime,"data":data}})
    } else {
        json!({"type":"image","source":{"type":"url","url":url}})
    }
}
pub fn user_blocks(c: &Value) -> Vec<Value> {
    if let Some(parts) = c.as_array() {
        return parts
            .iter()
            .filter_map(|p| {
                if p["type"] == "image_url" {
                    Some(image_block(s(&p["image_url"]["url"])))
                } else if truth(&p["text"]) {
                    Some(json!({"type":"text","text":str_value(&p["text"])}))
                } else {
                    None
                }
            })
            .collect();
    }
    if truth(c) {
        vec![json!({"type":"text","text":str_value(c)})]
    } else {
        vec![]
    }
}
pub fn assistant_blocks(m: &Value) -> Vec<Value> {
    if truth(&m["raw"]) {
        return as_list(&m["raw"]).to_vec();
    }
    let mut blocks = Vec::new();
    if truth(&m["content"]) {
        blocks.push(json!({"type":"text","text":str_value(&m["content"])}))
    }
    for call in as_list(&m["tool_calls"]) {
        let f = &call["function"];
        let args = serde_json::from_str::<Value>(s(&f["arguments"]))
            .ok()
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}));
        blocks
            .push(json!({"type":"tool_use","id":s(&call["id"]),"name":s(&f["name"]),"input":args}))
    }
    blocks
}
pub fn tool_definitions(tools: &[Value]) -> Vec<Value> {
    // El buscador ejecuta código por dentro. Declarar ambos confunde al modelo.
    let web = tools.iter().any(|t| t["type"] == "web_search");
    let mut result = Vec::new();
    for t in tools {
        match s(&t["type"]) {
            "function" => {
                let f = &t["function"];
                result.push(json!({"name":f["name"],"description":s(&f["description"]),"input_schema":parameters(f)}))
            }
            "web_search" => {
                result.insert(0, json!({"type":"web_search_20260209","name":"web_search"}))
            }
            "code_interpreter" if !web => result.insert(
                0,
                json!({"type":"code_execution_20260521","name":"code_execution"}),
            ),
            _ => (),
        }
    }
    result
}
fn tool_result(m: &Value) -> Value {
    let result = content(&m["content"]);
    let text = or(&result, "(sin resultado)");
    let pictures = as_list(&m["images"]);
    let mut out = json!({"type":"tool_result","tool_use_id":s(&m["tool_call_id"])});
    out["content"] = if pictures.is_empty() {
        text.into()
    } else {
        let mut blocks = vec![json!({"type":"text","text":text})];
        blocks.extend(pictures.iter().map(|p| image_block(s(p))));
        Value::Array(blocks)
    };
    out
}
pub fn to_messages(payload: &Value) -> Value {
    let mut system = Vec::new();
    let mut messages: Vec<Value> = Vec::new();
    for m in as_list(&payload["messages"]) {
        let (role, blocks) = match s(&m["role"]) {
            "system" => {
                system.push(content(&m["content"]));
                continue;
            }
            "tool" => ("user", vec![tool_result(m)]),
            "assistant" => ("assistant", assistant_blocks(m)),
            _ => ("user", user_blocks(&m["content"])),
        };
        if blocks.is_empty() {
            continue;
        }
        if let Some(last) = messages.last_mut()
            && last["role"] == role
            && let Some(parts) = last["content"].as_array_mut()
        {
            parts.extend(blocks)
        } else {
            let mut turn = json!({"role":role});
            turn["content"] = Value::Array(blocks);
            messages.push(turn)
        }
    }
    let mut body = json!({
        "model": payload["model"],
        "max_tokens": uint(&payload["max_tokens"]).max(MIN_OUTPUT_TOKENS),
        "messages": null,
        "output_config": {"effort": or(s(&payload["reasoning"]["effort"]), "medium")},
        "cache_control": {"type": "ephemeral"}
    });
    body["messages"] = Value::Array(messages);
    // La marca explícita conserva herramientas y sistema una hora entre preguntas distintas.
    if !system.is_empty() {
        body["system"] = json!([{"type":"text","text":system.join("\n\n"),"cache_control":{"type":"ephemeral","ttl":"1h"}}])
    }
    if truth(&payload["safety_identifier"]) {
        body["metadata"] = json!({"user_id":payload["safety_identifier"]})
    }
    let tools = tool_definitions(as_list(&payload["tools"]));
    if !tools.is_empty() {
        body["tools"] = Value::Array(tools);
        body["tool_choice"] = json!({"type":if payload["tool_choice"]=="none"{"none"}else{"auto"}})
    }
    body
}

/// Orden exacto de beta.messages.create y beta.messages.stream, que difieren entre sí.
pub fn request_body(mut body: Value, stream: bool, warm: bool) -> Value {
    let order = if stream {
        [
            "max_tokens",
            "messages",
            "model",
            "cache_control",
            "metadata",
            "output_config",
            "fallbacks",
            "system",
            "tools",
            "tool_choice",
        ]
    } else {
        [
            "max_tokens",
            "messages",
            "model",
            "cache_control",
            "fallbacks",
            "metadata",
            "output_config",
            "system",
            "tool_choice",
            "tools",
        ]
    };
    let mut out = json!({});
    for key in order {
        match key {
            "max_tokens" if warm => out[key] = 0.into(),
            "cache_control" | "fallbacks" if warm => (),
            "fallbacks" => out[key] = "default".into(),
            _ => {
                if let Some(v) = body.get_mut(key) {
                    out[key] = v.take()
                }
            }
        }
    }
    if stream {
        out["stream"] = true.into()
    }
    out
}
pub fn add_usage(total: &mut Value, usage: &Value) -> u64 {
    if !total.is_object() {
        *total = json!({})
    }
    for key in [
        "input_tokens",
        "cache_creation_input_tokens",
        "cache_read_input_tokens",
        "output_tokens",
        "cache_hour_tokens",
    ] {
        let n = if key == "cache_hour_tokens" {
            &usage["cache_creation"]["ephemeral_1h_input_tokens"]
        } else {
            &usage[key]
        };
        total[key] = uint(&total[key]).saturating_add(uint(n)).into()
    }
    uint(&usage["server_tool_use"]["web_search_requests"])
}
// Orden de los campos de BetaMessage.content en anthropic 2.18.0. El SDK
// convierte los bloques en modelos y los vuelca en este orden al reanudar.
// «input» es un diccionario del modelo: su orden interno no debe cambiar.
fn sdk_order(value: &mut Value) {
    if let Some(items) = value.as_array_mut() {
        for v in items {
            sdk_order(v)
        }
        return;
    }
    let fields: &[&str] = match s(&value["type"]) {
        "text" if value.get("data").is_some() => &["data", "media_type", "type"],
        "text" => &["citations", "text", "type"],
        "char_location" => &[
            "cited_text",
            "document_index",
            "document_title",
            "end_char_index",
            "file_id",
            "start_char_index",
            "type",
        ],
        "page_location" => &[
            "cited_text",
            "document_index",
            "document_title",
            "end_page_number",
            "file_id",
            "start_page_number",
            "type",
        ],
        "content_block_location" => &[
            "cited_text",
            "document_index",
            "document_title",
            "end_block_index",
            "file_id",
            "start_block_index",
            "type",
        ],
        "web_search_result_location" => &["cited_text", "encrypted_index", "title", "type", "url"],
        "search_result_location" => &[
            "cited_text",
            "end_block_index",
            "search_result_index",
            "source",
            "start_block_index",
            "title",
            "type",
        ],
        "thinking" => &["signature", "thinking", "type"],
        "redacted_thinking" => &["data", "type"],
        "tool_use" => &["id", "input", "name", "type", "caller", "toolset_name"],
        "direct" => &["type"],
        "code_execution_20250825" | "code_execution_20260120" => &["tool_id", "type"],
        "server_tool_use" => &["id", "input", "name", "type", "caller"],
        "web_search_tool_result" | "web_fetch_tool_result" => {
            &["content", "tool_use_id", "type", "caller"]
        }
        "web_search_tool_result_error"
        | "web_fetch_tool_result_error"
        | "advisor_tool_result_error"
        | "code_execution_tool_result_error"
        | "bash_code_execution_tool_result_error" => &["error_code", "type"],
        "web_search_result" => &["encrypted_content", "page_age", "title", "type", "url"],
        "web_fetch_result" => &["content", "retrieved_at", "type", "url"],
        "document" => &["citations", "source", "title", "type"],
        "base64" => &["data", "media_type", "type"],
        "advisor_tool_result"
        | "code_execution_tool_result"
        | "bash_code_execution_tool_result"
        | "text_editor_code_execution_tool_result"
        | "tool_search_tool_result" => &["content", "tool_use_id", "type"],
        "advisor_result" => &["stop_reason", "text", "type"],
        "advisor_redacted_result" => &["encrypted_content", "stop_reason", "type"],
        "code_execution_result" | "bash_code_execution_result" => {
            &["content", "return_code", "stderr", "stdout", "type"]
        }
        "code_execution_output" | "bash_code_execution_output" | "container_upload" => {
            &["file_id", "type"]
        }
        "encrypted_code_execution_result" => &[
            "content",
            "encrypted_stdout",
            "return_code",
            "stderr",
            "type",
        ],
        "text_editor_code_execution_tool_result_error" | "tool_search_tool_result_error" => {
            &["error_code", "error_message", "type"]
        }
        "text_editor_code_execution_view_result" => &[
            "content",
            "file_type",
            "num_lines",
            "start_line",
            "total_lines",
            "type",
        ],
        "text_editor_code_execution_create_result" => &["is_file_update", "type"],
        "text_editor_code_execution_str_replace_result" => &[
            "lines",
            "new_lines",
            "new_start",
            "old_lines",
            "old_start",
            "type",
        ],
        "tool_search_tool_search_result" => &["tool_references", "type"],
        "tool_reference" => &["tool_name", "type"],
        "mcp_tool_use" => &["id", "input", "name", "server_name", "type"],
        "mcp_tool_result" => &["content", "is_error", "tool_use_id", "type"],
        "compaction" => &[
            "content",
            "encrypted_content",
            "type",
            "signature",
            "tool_changes",
        ],
        "fallback" => &["from", "to", "trigger", "type"],
        "refusal" => &["category", "type"],
        "mcp_tool_listing" => &["mcp_server_name", "tools", "type"],
        _ => return,
    };
    let Some(map) = value.as_object_mut() else {
        return;
    };
    let mut original = std::mem::take(map);
    for &key in fields {
        if let Some((name, mut v)) = original.shift_remove_entry(key) {
            if key != "input" {
                sdk_order(&mut v)
            }
            map.insert(name, v);
        }
    }
    map.extend(original);
}

pub fn from_message(
    message: &Value,
    settings: &ChatSettings,
    searches: u64,
    usage: &Value,
) -> Result<Value> {
    let mut reply = Answer {
        searches,
        ..Default::default()
    };
    for block in as_list(&message["content"]) {
        match s(&block["type"]) {
            "text" => {
                reply.text.push_str(s(&block["text"]));
                for n in as_list(&block["citations"]) {
                    reply.citation(n)
                }
            }
            "tool_use" => reply.call(
                s(&block["id"]),
                s(&block["name"]),
                &if truth(&block["input"]) {
                    dumps(&block["input"])
                } else {
                    "{}".into()
                },
            ),
            "server_tool_use" if block["name"] == "code_execution" => reply.code = true,
            _ => (),
        }
    }
    match s(&message["stop_reason"]) {
        "refusal" => {
            tracing::warn!("Claude rechazó la petición");
            return Err(TagError::chat(
                "Claude no quiso responder a eso por sus normas de seguridad. Prueba a preguntarlo de otra forma.",
                None,
            ));
        }
        "max_tokens" => {
            tracing::warn!(
                "Claude llegó al tope de {} tokens de salida.",
                uint(&message["usage"]["output_tokens"])
            );
            reply.calls.clear();
            let t = reply.text.trim_matches(space);
            if !t.is_empty() {
                reply.text = format!("{t}\n\n*(La respuesta se cortó por larga.)*")
            }
        }
        _ => (),
    }
    let fresh = uint(&usage["input_tokens"]);
    let written = uint(&usage["cache_creation_input_tokens"]);
    let hour = written.min(uint(&usage["cache_hour_tokens"]));
    let cached = uint(&usage["cache_read_input_tokens"]);
    let output = uint(&usage["output_tokens"]);
    let mut cost = (fresh as f64 * settings.price_input
        + (written - hour) as f64 * settings.price_input * CACHE_WRITE
        + hour as f64 * settings.price_input * CACHE_WRITE_HOUR
        + cached as f64 * settings.price_cached
        + output as f64 * settings.price_output)
        / 1e6
        + searches as f64 * settings.price_search;
    if reply.code {
        cost += settings.price_code
    }
    let prompt = fresh.saturating_add(written).saturating_add(cached);
    let mut result = reply.finish(
        s(&message["model"]),
        prompt.saturating_add(output),
        prompt,
        cached,
        cost,
        Some(&message["content"]),
    );
    if let Some(raw) = result.pointer_mut("/choices/0/message/raw") {
        sdk_order(raw)
    }
    Ok(result)
}
fn header<'a>(headers: &'a HeaderMap, k: &str) -> &'a str {
    headers
        .get(k)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
}
fn should_retry(status: u16, headers: &HeaderMap) -> bool {
    match header(headers, "x-should-retry") {
        "true" => true,
        "false" => false,
        _ => matches!(status, 408 | 409 | 429 | 500..),
    }
}
fn delay(attempt: u32, headers: Option<&HeaderMap>) -> Duration {
    if let Some(h) = headers {
        let retry = header(h, "retry-after");
        let seconds = header(h, "retry-after-ms")
            .parse::<f64>()
            .ok()
            .map(|n| n / 1000.)
            .or_else(|| retry.parse().ok())
            .or_else(|| {
                httpdate::parse_http_date(retry)
                    .ok()?
                    .duration_since(SystemTime::now())
                    .ok()
                    .map(|d| d.as_secs_f64())
            });
        if let Some(seconds) = seconds.filter(|n| *n > 0.) {
            return Duration::from_secs_f64(seconds.min(4_294_967.));
        }
    }
    Duration::from_secs_f64(
        (0.5 * 2f64.powi(attempt as i32)).min(8.) * (1. - 0.25 * rand::random::<f64>()),
    )
}
fn status_error(status: u16, headers: &HeaderMap, text: &str, key: &str) -> TagError {
    let raw = text.trim();
    let body = serde_json::from_str::<Value>(raw).unwrap_or_else(|_| raw.into());
    let e = &body["error"];
    let details = &e["details"];
    let message = or(s(&e["message"]), s(&body));
    let mut detail = if body == "" {
        format!("{status} status code (no body)")
    } else if message.is_empty() {
        format!("{status} {body}")
    } else {
        format!("{status} {message}")
    };
    let fields = [
        ("error_code", s(&details["error_code"])),
        (
            "request_id",
            or(header(headers, "request-id"), s(&body["request_id"])),
        ),
        ("path", "/v1/messages"),
        ("type", s(&e["type"])),
    ];
    let items = fields
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join(", ");
    detail.push_str(&format!(" ({items})"));
    if !details.is_null()
        && details
            .as_object()
            .is_none_or(|o| o.keys().any(|k| k != "error_code"))
    {
        detail.push_str("\n\n");
        detail.push_str(&serde_json::to_string_pretty(details).unwrap_or_default())
    }
    match status {
        401 | 403 => {
            tracing::error!("Anthropic rechazó la clave ({status})");
            TagError::chat(
                "La clave de Anthropic no es válida o no tiene acceso al modelo. Avisa a quien administra el bot.",
                None,
            )
        }
        400 | 404 => {
            let detail = trim(crate::api::provider_detail(&detail, key), 300);
            if detail.to_lowercase().contains("credit balance") {
                tracing::error!("Anthropic sin crédito");
                TagError::chat(
                    "A Anthropic se le acabó el crédito. Avisa a quien administra el bot.",
                    None,
                )
            } else {
                TagError::chat(
                    format!("Anthropic rechazó la petición: {detail}"),
                    Some(status),
                )
            }
        }
        429 => {
            tracing::warn!("Anthropic limitó las peticiones");
            TagError::chat(BUSY, None)
        }
        _ => {
            tracing::warn!("Anthropic devolvió {status}");
            TagError::chat(BUSY, None)
        }
    }
}
fn invalid() -> TagError {
    TagError::chat(BUSY, None)
}

// El SDK usa jiter en modo parcial. Una herramienta puede quedar cortada
// entre dos propiedades cuando se agotan los tokens o se pausa la búsqueda.
fn tool_input(raw: &str) -> Result<Value> {
    use jiter::{JsonValue, PartialMode};
    fn convert(v: &JsonValue<'_>) -> Value {
        match v {
            JsonValue::Null => Value::Null,
            JsonValue::Bool(b) => (*b).into(),
            JsonValue::Int(n) => (*n).into(),
            JsonValue::BigInt(n) => serde_json::from_str(&n.to_string()).unwrap_or_default(),
            JsonValue::Float(x) => (*x).into(),
            JsonValue::Str(t) => t.as_ref().into(),
            JsonValue::Array(a) => Value::Array(a.iter().map(convert).collect()),
            JsonValue::Object(o) => {
                Value::Object(o.iter().map(|(k, v)| (k.to_string(), convert(v))).collect())
            }
        }
    }
    let value = JsonValue::parse_with_config(raw.as_bytes(), true, PartialMode::On)
        .map_err(|_| invalid())?;
    Ok(convert(&value))
}

// Solo se retienen la línea SSE, el evento en curso y el mensaje acumulado.
// Una trama HTTP puede cortar incluso un carácter UTF-8.
#[derive(Default)]
struct Stream {
    line: Vec<u8>,
    cr: bool,
    event: String,
    data: String,
    message: Value,
    inputs: std::collections::HashMap<usize, String>,
}
impl Stream {
    fn feed(&mut self, bytes: &[u8], on_text: &mut OnText<'_>) -> Result<()> {
        for &byte in bytes {
            if byte == b'\n' && self.cr {
                self.cr = false;
                continue;
            }
            self.cr = byte == b'\r';
            if byte == b'\n' || self.cr {
                if self.line.is_empty() {
                    if self.event == "error" {
                        tracing::warn!("Anthropic devolvió un error en directo");
                        return Err(invalid());
                    }
                    if !self.event.is_empty() && self.event != "ping" && !self.data.is_empty() {
                        let value = serde_json::from_str(&self.data).map_err(|_| invalid())?;
                        self.accumulate(value, on_text)?
                    }
                    self.data.clear();
                    self.event.clear();
                } else {
                    let line = std::str::from_utf8(&self.line).map_err(|_| invalid())?;
                    let (key, value) = line.split_once(':').unwrap_or((line, ""));
                    let value = value.strip_prefix(' ').unwrap_or(value);
                    match key {
                        "event" => {
                            self.event.clear();
                            self.event.push_str(value)
                        }
                        "data" => {
                            if !self.data.is_empty() {
                                self.data.push('\n')
                            }
                            self.data.push_str(value)
                        }
                        _ => (),
                    }
                    self.line.clear()
                }
            } else {
                self.line.push(byte)
            }
        }
        Ok(())
    }
    fn block(&mut self, i: usize) -> Result<&mut Value> {
        self.message
            .get_mut("content")
            .and_then(|a| a.get_mut(i))
            .filter(|v| v.is_object())
            .ok_or_else(invalid)
    }
    fn accumulate(&mut self, mut e: Value, on_text: &mut OnText<'_>) -> Result<()> {
        let i = uint(&e["index"]) as usize;
        match s(&e["type"]) {
            "message_start" => {
                if !e["message"]["content"].is_array() || !e["message"]["usage"].is_object() {
                    return Err(invalid());
                }
                self.message = e["message"].take();
            }
            "content_block_start" => {
                let block = e["content_block"].take();
                if block["type"] == "fallback" && self.message.is_object() {
                    self.message["model"] = block["to"]["model"].clone()
                }
                let blocks = self
                    .message
                    .get_mut("content")
                    .and_then(Value::as_array_mut)
                    .ok_or_else(invalid)?;
                if blocks.len() != i {
                    return Err(invalid());
                }
                blocks.push(block)
            }
            "content_block_delta" => {
                let delta = &e["delta"];
                let b = self.block(i)?;
                match s(&delta["type"]) {
                    "text_delta" | "thinking_delta" => {
                        let key = if delta["type"] == "text_delta" {
                            "text"
                        } else {
                            "thinking"
                        };
                        let piece = s(&delta[key]);
                        if b["type"] == key {
                            if b[key].is_null() {
                                b[key] = "".into()
                            }
                            if let Value::String(t) = &mut b[key] {
                                t.push_str(piece)
                            }
                        }
                        if key == "text"
                            && let Some(f) = on_text
                        {
                            f(piece)
                        }
                    }
                    "signature_delta" if b["type"] == "thinking" => {
                        b["signature"] = delta["signature"].clone()
                    }
                    "compaction_delta" if b["type"] == "compaction" => {
                        for k in ["content", "encrypted_content"] {
                            b[k] = delta[k].clone()
                        }
                    }
                    "citations_delta" if b["type"] == "text" => {
                        if !b["citations"].is_array() {
                            b["citations"] = json!([])
                        }
                        if let Some(notes) = b["citations"].as_array_mut() {
                            notes.push(delta["citation"].clone())
                        }
                    }
                    "input_json_delta"
                        if matches!(
                            s(&b["type"]),
                            "tool_use" | "server_tool_use" | "mcp_tool_use"
                        ) =>
                    {
                        // No se publica el JSON parcial. Analizarlo al cerrar evita trabajo cuadrático.
                        self.inputs
                            .entry(i)
                            .or_default()
                            .push_str(s(&delta["partial_json"]))
                    }
                    _ => (),
                }
            }
            "content_block_stop" => {
                if let Some(raw) = self.inputs.remove(&i)
                    && !raw.is_empty()
                {
                    self.block(i)?["input"] = tool_input(&raw)?;
                }
            }
            "message_delta" => {
                if !self.message["usage"].is_object() {
                    return Err(invalid());
                }
                for key in ["stop_reason", "stop_sequence", "stop_details", "container"] {
                    if !e["delta"][key].is_null() {
                        self.message[key] = e["delta"][key].clone()
                    }
                }
                for key in ["context_management", "input_transformations"] {
                    if !e[key].is_null() {
                        self.message[key] = e[key].clone()
                    }
                }
                // Son totales acumulados. Los campos omitidos conservan el valor de message_start.
                for key in [
                    "output_tokens",
                    "input_tokens",
                    "cache_creation_input_tokens",
                    "cache_read_input_tokens",
                    "server_tool_use",
                    "output_tokens_details",
                    "iterations",
                    "fallback_credit",
                ] {
                    if !e["usage"][key].is_null() {
                        self.message["usage"][key] = e["usage"][key].clone()
                    }
                }
            }
            _ => (),
        }
        Ok(())
    }
    async fn read(mut response: reqwest::Response, on_text: &mut OnText<'_>) -> Result<Value> {
        let mut state = Stream::default();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| TagError::chat(SLOW, None))?
        {
            state.feed(&chunk, on_text)?;
        }
        if !state.message.is_object() {
            return Err(TagError::chat(SLOW, None));
        }
        // El SDK devuelve la instantánea al llegar a EOF aunque falte message_stop.
        for (i, raw) in std::mem::take(&mut state.inputs) {
            if !raw.is_empty() {
                state.block(i)?["input"] = tool_input(&raw)?;
            }
        }
        Ok(state.message)
    }
}

#[derive(Clone)]
pub struct ClaudeChat {
    pub settings: ChatSettings,
    client: Client,
}
impl ClaudeChat {
    pub fn new(settings: ChatSettings, client: Client) -> Self {
        Self { settings, client }
    }
    pub async fn post(&self, payload: &Value, mut on_text: OnText<'_>) -> Result<Value> {
        let mut body = request_body(to_messages(payload), on_text.is_some(), false);
        let mut usage = json!({});
        let mut searches = 0u64;
        for turn in 0..=MAX_CONTINUATIONS {
            let (bytes, original) = crate::api::encode(body).await?;
            body = original;
            let mut message = self.send(bytes, false, &mut on_text).await?;
            searches = searches.saturating_add(add_usage(&mut usage, &message["usage"]));
            if message["stop_reason"] != "pause_turn" || turn == MAX_CONTINUATIONS {
                return from_message(&message, &self.settings, searches, &usage);
            }
            sdk_order(&mut message["content"]);
            body["messages"]
                .as_array_mut()
                .ok_or_else(invalid)?
                .push(json!({"role":"assistant","content":message["content"]}))
        }
        Err(invalid())
    }
    pub async fn warm(&self, payload: &Value) -> Result<(u64, u64)> {
        let body = request_body(to_messages(payload), false, true);
        let msg = self
            .send(crate::api::encode(body).await?.0, true, &mut None)
            .await?;
        let u = &msg["usage"];
        Ok((
            uint(&u["cache_read_input_tokens"]),
            uint(&u["cache_creation_input_tokens"]),
        ))
    }
    async fn send(
        &self,
        wire: bytes::Bytes,
        warm: bool,
        on_text: &mut OnText<'_>,
    ) -> Result<Value> {
        let stream = on_text.is_some();
        let url = format!(
            "{}/v1/messages",
            or(&self.settings.base_url, "https://api.anthropic.com").trim_end_matches('/')
        );
        for attempt in 0..=2 {
            let mut req = self
                .client
                .post(&url)
                .bearer_auth(&self.settings.api_key)
                .header("accept", "application/json")
                .header("anthropic-version", ANTHROPIC_VERSION)
                .header("x-stainless-retry-count", attempt)
                .header("x-stainless-read-timeout", "180")
                .header("content-type", "application/json")
                .body(wire.clone());
            if !warm {
                req = req.header("anthropic-beta", FALLBACK_BETA)
            }
            if stream {
                req = req
                    .header("x-stainless-helper-method", "stream")
                    .header("x-stainless-stream-helper", "beta.messages")
            }
            let mut headers = None;
            match req.send().await {
                Ok(response) => {
                    let status = response.status().as_u16();
                    if response.status().is_success() && stream {
                        return Stream::read(response, on_text).await;
                    }
                    let h = response.headers().clone();
                    match response.text().await {
                        Ok(text) if (200..300).contains(&status) => {
                            return serde_json::from_str(&text).map_err(|_| invalid());
                        }
                        Ok(text) => {
                            if attempt == 2 || !should_retry(status, &h) {
                                return Err(status_error(
                                    status,
                                    &h,
                                    &text,
                                    &self.settings.api_key,
                                ));
                            }
                        }
                        Err(_) => {
                            tracing::warn!("Claude no respondió");
                            if header(&h, "x-should-retry") == "false" {
                                return Err(TagError::chat(SLOW, None));
                            }
                        }
                    }
                    headers = Some(h)
                }
                Err(_) => {
                    tracing::warn!("Claude no respondió");
                }
            }
            if attempt < 2 {
                tokio::time::sleep(delay(attempt, headers.as_ref())).await
            }
        }
        Err(TagError::chat(SLOW, None))
    }
}
