//! Port de tagbot/chat/api.py. Traducción de Responses al formato común del chat.
use crate::{ChatSettings, py::*, text::trim};
use base64::{Engine, engine::general_purpose::STANDARD};
use regex::Regex;
use reqwest::Client;
use serde_json::{Value, json};
use std::{sync::LazyLock, time::Duration};
use tagbot_core::{Result, TagError};

pub(crate) const TIMEOUT: Duration = Duration::from_secs(180);
pub(crate) const SLOW: &str =
    "El servicio de IA no respondió a tiempo. Inténtalo de nuevo en un momento.";
pub(crate) const BUSY: &str = "El servicio de IA está saturado. Inténtalo de nuevo en un minuto.";
// Un rechazo puede repetir la cabecera de autorización o una URL firmada.
// Conservar los errores normales de parámetros, nunca el detalle sensible.
pub(crate) fn provider_detail<'a>(detail: &'a str, key: &str) -> &'a str {
    let lower = detail.to_ascii_lowercase();
    if (!key.is_empty() && detail.contains(key))
        || [
            "sk-",
            "bearer ",
            "authorization",
            "api-key",
            "api_key",
            "token=",
            "https://",
            "http://",
            "data:image/",
        ]
        .iter()
        .any(|marker| lower.contains(marker))
    {
        "detalle omitido"
    } else {
        detail
    }
}

/// Construir al arrancar y pasar clones baratos a ambos clientes. Los reintentos son nuestros.
pub fn http_client() -> Result<Client, reqwest::Error> {
    Client::builder()
        .connect_timeout(TIMEOUT)
        .read_timeout(TIMEOUT)
        .pool_max_idle_per_host(100)
        .tcp_keepalive(Duration::from_secs(60))
        .retry(reqwest::retry::never())
        .build()
}
/// Las fotos ya preparadas pueden ocupar varios MB. Se serializan fuera del
/// ejecutor y se reutilizan los mismos bytes en los reintentos.
pub(crate) async fn encode(body: Value) -> Result<(bytes::Bytes, Value)> {
    tokio::task::spawn_blocking(move || {
        let data = serde_json::to_vec(&body).map_err(|_| TagError::chat(BUSY, None))?;
        Ok((bytes::Bytes::from(data), body))
    })
    .await
    .map_err(|_| TagError::chat(BUSY, None))?
}

#[derive(Clone, Debug)]
pub struct Picture {
    pub mime: String,
    pub bytes: Vec<u8>,
}
impl Picture {
    pub fn data_url(&self) -> String {
        let mut url = format!("data:{};base64,", self.mime);
        STANDARD.encode_string(&self.bytes, &mut url);
        url
    }
    pub fn part(&self) -> Value {
        json!({"type":"image_url","image_url":{"url":self.data_url()}})
    }
}

pub(crate) fn parameters(f: &Value) -> Value {
    if truth(&f["parameters"]) {
        f["parameters"].clone()
    } else {
        json!({"type":"object","properties":{}})
    }
}
pub(crate) fn content(v: &Value) -> String {
    if truth(v) {
        str_value(v)
    } else {
        String::new()
    }
}
pub fn to_responses(payload: &Value) -> Value {
    let mut instructions = Vec::new();
    let mut items = Vec::new();
    for m in as_list(&payload["messages"]) {
        let c = &m["content"];
        match s(&m["role"]) {
            "system" => instructions.push(str_value(c)),
            "tool" => items.push(json!({
                "type": "function_call_output",
                "call_id": s(&m["tool_call_id"]),
                "output": content(c)
            })),
            "assistant" => {
                if truth(c) {
                    items.push(json!({"role": "assistant", "content": str_value(c)}));
                }
                for call in as_list(&m["tool_calls"]) {
                    let f = &call["function"];
                    items.push(json!({
                        "type": "function_call",
                        "call_id": s(&call["id"]),
                        "name": s(&f["name"]),
                        "arguments": or(s(&f["arguments"]), "{}")
                    }));
                }
            }
            _ if c.is_array() => {
                let parts = as_list(c)
                    .iter()
                    .map(|part| {
                        if part["type"] == "image_url" {
                            json!({"type": "input_image", "image_url": part["image_url"]["url"]})
                        } else {
                            json!({"type": "input_text", "text": s(&part["text"])})
                        }
                    })
                    .collect();
                let mut item = json!({"role": "user"});
                item["content"] = Value::Array(parts);
                items.push(item);
            }
            _ => items.push(json!({"role": "user", "content": content(c)})),
        }
    }
    let mut body = json!({
        "model": payload["model"],
        "input": null,
        "store": false,
        "max_output_tokens": payload["max_tokens"]
    });
    body["input"] = Value::Array(items);
    if !instructions.is_empty() {
        body["instructions"] = instructions.join("\n\n").into()
    }
    for k in ["reasoning", "prompt_cache_key", "safety_identifier"] {
        if truth(&payload[k]) {
            body[k] = payload[k].clone()
        }
    }
    let tools = as_list(&payload["tools"])
        .iter()
        .map(|t| {
            if t["type"] != "function" {
                return t.clone();
            }
            let f = &t["function"];
            json!({
                "type": "function",
                "name": f["name"],
                "description": s(&f["description"]),
                "parameters": parameters(f),
                "strict": false
            })
        })
        .collect::<Vec<_>>();
    if !tools.is_empty() {
        body["tools"] = Value::Array(tools);
        body["tool_choice"] = match payload.get("tool_choice") {
            None => json!("auto"),
            Some(c) if c["type"] == "function" => {
                json!({"type":"function","name":c["function"]["name"]})
            }
            Some(c) => c.clone(),
        };
    }
    body
}
pub fn strip_citations(t: &str, annotations: &[Value]) -> String {
    let mut spans = annotations
        .iter()
        .filter(|a| a["type"] == "url_citation")
        .filter_map(|a| Some((a["start_index"].as_i64()?, a["end_index"].as_i64()?)))
        .collect::<Vec<_>>();
    if spans.is_empty() {
        return t.into();
    }
    spans.sort_unstable_by(|a, b| b.cmp(a));
    let mut text = t.to_string();
    for (a, b) in spans {
        let position = |i: i64| {
            if i < 0 {
                text.chars()
                    .count()
                    .saturating_sub(i.unsigned_abs() as usize)
            } else {
                i as usize
            }
        };
        let (start, end) = (offset(&text, position(a)), offset(&text, position(b)));
        if start <= end {
            text.replace_range(start..end, "")
        }
    }
    static SPACES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[ \t]{2,}").expect("patrón fijo"));
    static PUNCT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[ \t]+([.,;:!?)])").expect("patrón fijo"));
    static END: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)[ \t]+$").expect("patrón fijo"));
    END.replace_all(
        &PUNCT.replace_all(&SPACES.replace_all(&text, " "), "$1"),
        "",
    )
    .into_owned()
}

#[derive(Default)]
pub(crate) struct Answer {
    pub text: String,
    pub notes: Vec<Value>,
    pub calls: Vec<Value>,
    pub searches: u64,
    pub code: bool,
}
impl Answer {
    pub fn citation(&mut self, n: &Value) {
        if truth(&n["url"]) {
            self.notes.push(
                json!({"type":"url_citation","url_citation":{"url":n["url"],"title":n["title"]}}),
            )
        }
    }
    pub fn call(&mut self, id: &str, name: &str, args: &str) {
        self.calls
            .push(json!({"id":id,"type":"function","function":{"name":name,"arguments":args}}))
    }
    pub fn finish(
        self,
        model: &str,
        total: u64,
        prompt: u64,
        cached: u64,
        cost: f64,
        raw: Option<&Value>,
    ) -> Value {
        let text = self.text.trim_matches(space);
        let mut message = json!({"role":"assistant","content":(!text.is_empty()).then_some(text)});
        if !self.calls.is_empty() {
            message["tool_calls"] = Value::Array(self.calls);
            if let Some(raw) = raw {
                message["raw"] = raw.clone()
            }
        }
        if !self.notes.is_empty() {
            message["annotations"] = Value::Array(self.notes)
        }
        let mut out = json!({
            "model": model,
            "choices": [{"message": null}],
            "usage": {
                "total_tokens": total,
                "prompt_tokens": prompt,
                "prompt_tokens_details": {"cached_tokens": cached},
                "cost": cost,
                "server_tool_use": {"web_search_requests": self.searches}
            }
        });
        out["choices"][0]["message"] = message;
        out
    }
}
pub fn from_responses(data: &Value, settings: &ChatSettings) -> Value {
    let mut reply = Answer::default();
    for item in as_list(&data["output"]) {
        match s(&item["type"]) {
            "message" => {
                for part in as_list(&item["content"]) {
                    if part["type"] == "output_text" {
                        let annotations = as_list(&part["annotations"]);
                        reply
                            .text
                            .push_str(&strip_citations(s(&part["text"]), annotations));
                        for n in annotations {
                            if n["type"] == "url_citation" {
                                reply.citation(n)
                            }
                        }
                    }
                }
            }
            "function_call" => reply.call(
                or(s(&item["call_id"]), s(&item["id"])),
                s(&item["name"]),
                or(s(&item["arguments"]), "{}"),
            ),
            "web_search_call" => reply.searches += 1,
            "code_interpreter_call" => reply.code = true,
            _ => (),
        }
    }
    let u = &data["usage"];
    let prompt = uint(&u["input_tokens"]);
    let output = uint(&u["output_tokens"]);
    let cached = uint(&u["input_tokens_details"]["cached_tokens"]);
    let mut cost = (prompt.saturating_sub(cached) as f64 * settings.price_input
        + cached as f64 * settings.price_cached
        + output as f64 * settings.price_output)
        / 1e6
        + reply.searches as f64 * settings.price_search;
    if reply.code {
        cost += settings.price_code
    }
    let total = uint(&u["total_tokens"]);
    reply.finish(
        s(&data["model"]),
        if total == 0 {
            prompt.saturating_add(output)
        } else {
            total
        },
        prompt,
        cached,
        cost,
        None,
    )
}

#[derive(Clone)]
pub struct OpenAIChat {
    pub settings: ChatSettings,
    client: Client,
}
impl OpenAIChat {
    pub fn new(settings: ChatSettings, client: Client) -> Self {
        Self { settings, client }
    }
    pub fn parse(body: &str) -> Value {
        serde_json::from_str::<Value>(body)
            .ok()
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({}))
    }
    pub async fn post(&self, payload: &Value) -> Result<Value> {
        self.post_encoded(encode(to_responses(payload)).await?.0)
            .await
    }

    /// Comparte el transporte y los reintentos con quien necesita conservar los bytes de aiohttp.
    pub async fn post_encoded(&self, body: bytes::Bytes) -> Result<Value> {
        let url = format!("{}/responses", self.settings.base_url.trim_end_matches('/'));
        let mut last = BUSY;
        for attempt in 0..2 {
            if attempt != 0 {
                tokio::time::sleep(Duration::from_secs(2)).await
            }
            let result = async {
                let res = self
                    .client
                    .post(&url)
                    .timeout(TIMEOUT)
                    .bearer_auth(&self.settings.api_key)
                    .header("content-type", "application/json")
                    .body(body.clone())
                    .send()
                    .await?;
                Ok::<_, reqwest::Error>((res.status().as_u16(), res.text().await?))
            }
            .await;
            let (status, text) = match result {
                Ok(pair) => pair,
                Err(_) => {
                    tracing::warn!("OpenAI no respondió");
                    last = SLOW;
                    continue;
                }
            };
            let data = Self::parse(&text);
            let e = &data["error"];
            if status == 200 && !data["output"].is_null() {
                if data["status"] == "failed" {
                    return Err(TagError::chat(
                        format!(
                            "OpenAI no pudo responder: {}",
                            trim(
                                provider_detail(s(&e["message"]), &self.settings.api_key),
                                300
                            )
                        ),
                        None,
                    ));
                }
                return Ok(from_responses(&data, &self.settings));
            }
            let detail = provider_detail(
                or(s(&e["message"]), first(&text, 200)),
                &self.settings.api_key,
            );
            let reason = or(s(&e["code"]), s(&e["type"]));
            match status {
                401 | 403 => {
                    tracing::error!("OpenAI rechazó la clave ({status})");
                    return Err(TagError::chat(
                        "La clave de OpenAI no es válida o no tiene acceso al modelo. Avisa a quien administra el bot.",
                        None,
                    ));
                }
                429 if reason.contains("quota") => {
                    tracing::error!("OpenAI sin crédito");
                    return Err(TagError::chat(
                        "A OpenAI se le acabó el crédito. Avisa a quien administra el bot.",
                        None,
                    ));
                }
                400 | 404 | 422 => {
                    return Err(TagError::chat(
                        format!("OpenAI rechazó la petición: {}", trim(detail, 300)),
                        Some(status),
                    ));
                }
                _ => {
                    tracing::warn!("OpenAI devolvió {status}");
                    last = BUSY
                }
            }
        }
        Err(TagError::chat(last, None))
    }
}
