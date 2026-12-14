//! Pruebas de test_claude.py y test_chat.py con servidores de bucle local.
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::State,
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::post,
};
use futures::{StreamExt, stream};
use serde_json::{Value as V, json};
use std::{
    collections::VecDeque,
    convert::Infallible,
    sync::{Arc, Mutex},
    time::Duration,
};
use tagbot_ai::{api::*, claude::*, prompt, text, *};
use tagbot_core::config::Env;
use tokio::sync::Notify;

#[derive(Clone)]
struct Request {
    headers: HeaderMap,
    body: V,
    path: String,
}
#[derive(Default)]
struct StateData {
    requests: Vec<Request>,
    responses: VecDeque<Response>,
}
struct Server {
    url: String,
    state: Arc<Mutex<StateData>>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort()
    }
}
async fn handle(
    State(state): State<Arc<Mutex<StateData>>>,
    uri: Uri,
    headers: HeaderMap,
    Json(body): Json<V>,
) -> Response {
    let mut state = state.lock().unwrap();
    state.requests.push(Request {
        headers,
        body,
        path: uri.to_string(),
    });
    state
        .responses
        .pop_front()
        .unwrap_or_else(|| StatusCode::BAD_REQUEST.into_response())
}
impl Server {
    async fn new(responses: Vec<Response>) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(StateData {
            requests: vec![],
            responses: responses.into(),
        }));
        let app = Router::new()
            .route("/v1/messages", post(handle))
            .route("/v1/responses", post(handle))
            .with_state(state.clone());
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self { url, state, task }
    }
    fn requests(&self) -> Vec<Request> {
        self.state.lock().unwrap().requests.clone()
    }
    fn claude(&self) -> ClaudeChat {
        let settings = chat_settings(&Env::from_pairs([
            ("ANTHROPIC_API_KEY", "clave-de-prueba"),
            ("ANTHROPIC_BASE_URL", &self.url),
        ]))
        .unwrap();
        ClaudeChat::new(settings, local_client())
    }
    fn openai(&self) -> OpenAIChat {
        OpenAIChat::new(
            ChatSettings {
                api_key: "clave-de-prueba".into(),
                base_url: format!("{}/v1/", self.url),
                ..Default::default()
            },
            local_client(),
        )
    }
}
fn local_client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(8))
        .build()
        .unwrap()
}
fn response(v: V) -> Response {
    Json(v).into_response()
}
fn failure(status: u16, kind: &str, msg: &str, retry: Option<bool>) -> Response {
    let mut r = response(json!({"type":"error","error":{"type":kind,"message":msg}}));
    *r.status_mut() = StatusCode::from_u16(status).unwrap();
    r.headers_mut()
        .insert("retry-after-ms", "2".parse().unwrap());
    if let Some(b) = retry {
        r.headers_mut()
            .insert("x-should-retry", b.to_string().parse().unwrap());
    }
    r
}
fn message(content: V, stop: &str) -> V {
    json!({"id":"msg_1","type":"message","role":"assistant","model":DEFAULT_MODEL,"content":content,"stop_reason":stop,"stop_sequence":null,
 "usage":{"input_tokens":1000,"cache_creation_input_tokens":0,"cache_read_input_tokens":0,"output_tokens":500,"server_tool_use":{"web_search_requests":0}}})
}
fn text_message(t: &str) -> V {
    message(json!([{"type":"text","text":t}]), "end_turn")
}
fn payload(settings: &ChatSettings) -> V {
    json!({"model":settings.model,"max_tokens":settings.max_tokens,"messages":[{"role":"system","content":prompt::system_prompt(settings)},{"role":"user","content":"Luis: antes"},{"role":"user","content":"Ana: ¿qué hora es?"}],
 "safety_identifier":"1234567890abcdef","prompt_cache_key":"0123456789abcdef","reasoning":{"effort":"low"},"tools":prompt::tool_definitions(settings.web_search,settings.code,false),"tool_choice":{"type":"web_search"}})
}
fn output(t: &str) -> V {
    json!({"model":"gpt-6.1-sol","status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":t}]}]})
}
fn check(r: &Request, path: &str) {
    assert_eq!(r.path, path);
    assert_eq!(r.headers["authorization"], "Bearer clave-de-prueba");
    assert_eq!(r.headers["content-type"], "application/json")
}
#[tokio::test]
async fn test_plain_answer_sends_a_clean_messages_request() {
    let mut m = message(
        json!([{"type":"thinking","thinking":"","signature":"firma-opaca"},{"type":"text","text":"Hola","citations":[{"type":"web_search_result_location","title":"A","url":"https://a.com/x","cited_text":"algo","encrypted_index":"x"}]},{"type":"text","text":" Ana"}]),
        "end_turn",
    );
    m["usage"]["cache_read_input_tokens"] = 4000.into();
    m["usage"]["server_tool_use"]["web_search_requests"] = 1.into();
    let server = Server::new(vec![response(m)]).await;
    let client = server.claude();
    let data = client.post(&payload(&client.settings), None).await.unwrap();
    let r = ChatReply::from_response(&data);
    assert_eq!(r.text, "Hola Ana");
    assert_eq!(r.model, DEFAULT_MODEL);
    assert_eq!(r.sources, [("A".into(), "https://a.com/x".into())]);
    assert_eq!(
        (r.searches, r.prompt_tokens, r.cached_tokens, r.calls),
        (1, 5000, 4000, 1)
    );
    assert_eq!(r.cost, (1000. * 4. + 4000. * 0.2 + 500. * 20.) / 1e6 + 0.01);
    let req = &server.requests()[0];
    check(req, "/v1/messages");
    assert_eq!(req.headers["anthropic-version"], ANTHROPIC_VERSION);
    assert_eq!(req.headers["anthropic-beta"], FALLBACK_BETA);
    let b = &req.body;
    assert_eq!(b["model"], DEFAULT_MODEL);
    assert_eq!(b["fallbacks"], "default");
    assert_eq!(b["max_tokens"], 16000);
    assert_eq!(b["output_config"]["effort"], "low");
    for k in [
        "temperature",
        "top_p",
        "top_k",
        "thinking",
        "store",
        "reasoning",
        "stream",
    ] {
        assert!(b.get(k).is_none())
    }
    assert_eq!(b["cache_control"], json!({"type":"ephemeral"}));
    assert_eq!(b["metadata"]["user_id"].as_str().unwrap().len(), 16);
    assert_eq!(
        b["system"][0]["cache_control"],
        json!({"type":"ephemeral","ttl":"1h"})
    );
    assert!(
        b["system"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Claude, de Anthropic")
    );
    assert_eq!(b["messages"].as_array().unwrap().len(), 1);
    assert_eq!(b["messages"][0]["content"][0]["text"], "Luis: antes");
    assert_eq!(
        b["tools"][0],
        json!({"type":"web_search_20260209","name":"web_search"})
    );
    assert_eq!(
        b["tools"][2]["input_schema"]["required"],
        json!(["expression"])
    );
    assert_eq!(b["tool_choice"]["type"], "auto")
}
#[tokio::test]
async fn test_one_hour_cache_writes_cost_double() {
    let mut m = text_message("hola");
    m["usage"] = json!({"input_tokens":100,"cache_creation_input_tokens":11000,"output_tokens":200,"cache_creation":{"ephemeral_5m_input_tokens":1000,"ephemeral_1h_input_tokens":10000}});
    let server = Server::new(vec![response(m)]).await;
    let c = server.claude();
    let r = ChatReply::from_response(&c.post(&payload(&c.settings), None).await.unwrap());
    assert_eq!(
        r.cost,
        (100. * 4. + 1000. * 4. * 1.25 + 10000. * 4. * 2. + 200. * 20.) / 1e6
    )
}
#[test]
fn test_without_search_python_comes_from_code_execution() {
    let tools = tool_definitions(&prompt::tool_definitions(false, true, false));
    assert_eq!(
        tools[0],
        json!({"type":"code_execution_20260521","name":"code_execution"})
    );
    assert!(tools.iter().all(|t| t["name"] != "web_search"))
}
#[test]
fn test_hard_questions_get_medium_effort() {
    let s = ChatSettings::default();
    let mut p = payload(&s);
    if text::needs_reasoning("Ana: resuelve la integral de x^2 paso a paso", false) {
        p["reasoning"]["effort"] = s.reasoning_hard.into()
    }
    assert_eq!(to_messages(&p)["output_config"]["effort"], "medium")
}
#[test]
fn test_translation_merges_turns_and_rebuilds_tool_calls_without_raw() {
    let b = to_messages(
        &json!({"model":DEFAULT_MODEL,"max_tokens":800,"messages":[{"role":"system","content":"reglas"},{"role":"user","content":"a"},{"role":"assistant","content":"","tool_calls":[{"id":"t1","type":"function","function":{"name":"calculator","arguments":"no es json"}}]},{"role":"tool","tool_call_id":"t1","content":""},{"role":"user","content":"sigue"}]}),
    );
    assert_eq!(b["system"][0]["text"], "reglas");
    assert_eq!(b["max_tokens"], 16000);
    assert_eq!(b["output_config"]["effort"], "medium");
    assert!(b.get("tools").is_none());
    assert_eq!(
        b["messages"][1]["content"],
        json!([{"type":"tool_use","id":"t1","name":"calculator","input":{}}])
    );
    assert_eq!(
        b["messages"][2]["content"],
        json!([{"type":"tool_result","tool_use_id":"t1","content":"(sin resultado)"},{"type":"text","text":"sigue"}])
    )
}
#[tokio::test]
async fn test_tool_rounds_send_back_claudes_blocks_unchanged() {
    let blocks = json!([{"type":"thinking","thinking":"","signature":"firma-opaca"},{"type":"text","text":"Calculo."},{"type":"tool_use","name":"calculator","id":"toolu_a","input":{"expression":"2^10"}},{"type":"tool_use","name":"search_tags","id":"toolu_b","input":{"query":"nada"}}]);
    let server = Server::new(vec![
        response(message(blocks.clone(), "tool_use")),
        response(text_message("Son 1024.")),
    ])
    .await;
    let c = server.claude();
    let mut p = payload(&c.settings);
    let first = c.post(&p, None).await.unwrap();
    let m = p["messages"].as_array_mut().unwrap();
    m.push(first["choices"][0]["message"].clone());
    m.push(
        json!({"role":"tool","tool_call_id":"toolu_a","content":calc::calculate("2^10").unwrap()}),
    );
    m.push(json!({"role":"tool","tool_call_id":"toolu_b","content":"<externo id=\"x\">nada</externo>"}));
    assert_eq!(
        ChatReply::from_response(&c.post(&p, None).await.unwrap()).text,
        "Son 1024."
    );
    let turns = &server.requests()[1].body["messages"];
    assert_eq!(turns[1]["content"], blocks);
    assert_eq!(turns[2]["content"][0]["content"], "1024");
    assert_eq!(turns[2]["content"][1]["tool_use_id"], "toolu_b")
}
#[test]
fn test_the_last_round_keeps_tools_defined_but_unusable() {
    let mut p = payload(&Default::default());
    p["tool_choice"] = "none".into();
    let b = to_messages(&p);
    assert_eq!(b["tool_choice"], json!({"type":"none"}));
    assert!(b["tools"].is_array())
}
#[tokio::test]
async fn test_paused_searches_are_resumed() {
    let block = json!({"type":"server_tool_use","id":"srvtoolu_1","name":"web_search","input":{}});
    let mut paused = message(json!([block]), "pause_turn");
    let mut done = text_message("Encontré esto.");
    for v in [&mut paused, &mut done] {
        v["usage"]["server_tool_use"]["web_search_requests"] = 1.into()
    }
    let server = Server::new(vec![response(paused), response(done)]).await;
    let c = server.claude();
    let r = ChatReply::from_response(&c.post(&payload(&c.settings), None).await.unwrap());
    assert_eq!(
        (r.text.as_str(), r.searches, r.tokens),
        ("Encontré esto.", 2, 3000)
    );
    assert_eq!(
        server.requests()[1].body["messages"][1],
        json!({"role":"assistant","content":[block]})
    )
}
#[test]
fn test_images_are_sent_as_base64_blocks() {
    let picture = Picture {
        mime: "image/png".into(),
        bytes: b"ABC".to_vec(),
    };
    let p = json!({"model":DEFAULT_MODEL,"max_tokens":10,"messages":[{"role":"user","content":[picture.part(),{"type":"text","text":"hola"}]}]});
    let b = to_messages(&p);
    let blocks = &b["messages"][0]["content"];
    assert_eq!(
        blocks[0],
        json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":"QUJD"}})
    );
    assert_eq!(blocks[1]["type"], "text");
    assert_eq!(
        to_responses(&p)["input"][0]["content"][0]["image_url"],
        picture.data_url()
    )
}
#[tokio::test]
async fn test_refusals_and_cut_answers_are_explained() {
    let server=Server::new(vec![response(message(json!([]),"refusal")),response(message(json!([{"type":"text","text":"Empiezo"},{"type":"tool_use","name":"calculator","input":{},"id":"t"}]),"max_tokens"))]).await;
    let c = server.claude();
    let p = payload(&c.settings);
    assert!(
        c.post(&p, None)
            .await
            .unwrap_err()
            .message
            .contains("normas de seguridad")
    );
    let r = c.post(&p, None).await.unwrap();
    assert!(ChatReply::from_response(&r).text.contains("se cortó"));
    assert!(r["choices"][0]["message"].get("tool_calls").is_none());
    assert_eq!(server.requests().len(), 2)
}
#[tokio::test]
async fn test_api_errors_become_clear_messages() {
    for (status, kind, detail, needle) in [
        (
            401,
            "authentication_error",
            "invalid x-api-key",
            "clave de Anthropic no es válida",
        ),
        (
            403,
            "permission_error",
            "no access",
            "clave de Anthropic no es válida",
        ),
        (429, "rate_limit_error", "slow down", "saturado"),
        (529, "overloaded_error", "Overloaded", "saturado"),
        (404, "not_found_error", "model: claude-x", "model: claude-x"),
        (
            400,
            "invalid_request_error",
            "Your credit balance is too low",
            "crédito",
        ),
    ] {
        let server = Server::new(vec![failure(status, kind, detail, Some(false))]).await;
        let c = server.claude();
        let err = c.post(&payload(&c.settings), None).await.unwrap_err();
        assert!(err.message.contains(needle));
        if status == 404 {
            assert_eq!(err.status, Some(404));
            assert_eq!(
                err.message,
                "Anthropic rechazó la petición: 404 model: claude-x (path: /v1/messages, type: not_found_error)"
            )
        }
        assert_eq!(server.requests().len(), 1)
    }
}
#[tokio::test]
async fn retries_and_server_fallback() {
    for status in [408, 409, 429, 500, 503, 529, 400] {
        let mut m = text_message("Vale");
        m["model"] = "claude-sonnet-5-5".into();
        let server = Server::new(vec![
            failure(
                status,
                "overloaded_error",
                "busy",
                (status == 400).then_some(true),
            ),
            failure(529, "overloaded_error", "Overloaded", None),
            response(m),
        ])
        .await;
        let c = server.claude();
        let r = c.post(&payload(&c.settings), None).await.unwrap();
        assert_eq!(r["model"], "claude-sonnet-5-5");
        let requests = server.requests();
        assert_eq!(requests.len(), 3);
        for (i, req) in requests.iter().enumerate() {
            assert_eq!(req.headers["x-stainless-retry-count"], i.to_string());
            assert_eq!(req.body, requests[0].body);
            assert_eq!(req.body["fallbacks"], "default")
        }
    }
    let server = Server::new(
        (0..4)
            .map(|_| failure(529, "overloaded_error", "busy", None))
            .collect(),
    )
    .await;
    let c = server.claude();
    assert!(c.post(&payload(&c.settings), None).await.is_err());
    assert_eq!(server.requests().len(), 3)
}
#[tokio::test]
async fn test_fact_extraction_also_uses_claude() {
    let server = Server::new(vec![response(text_message(
        r#"{"facts":["Se llama Ana"]}"#,
    ))])
    .await;
    let c = server.claude();
    let p = json!({"model":DEFAULT_MODEL,"messages":[{"role":"system","content":prompt::NOTES_PROMPT},{"role":"user","content":"Me llamo Ana"}],"reasoning":{"effort":"low"}});
    let r = ChatReply::from_response(&c.post(&p, None).await.unwrap());
    assert!(r.cost > 0.);
    assert_eq!(text::parse_facts(&r.text, &[]).0, ["Se llama Ana"]);
    let b = &server.requests()[0].body;
    assert!(b.get("tools").is_none());
    assert_eq!(b["output_config"]["effort"], "low")
}
#[tokio::test]
async fn test_the_cache_is_renewed_with_the_same_prefix_and_no_output() {
    let mut warm = message(json!([]), "end_turn");
    warm["usage"]["cache_read_input_tokens"] = 11000.into();
    warm["usage"]["output_tokens"] = 0.into();
    let server = Server::new(vec![response(text_message("Hola.")), response(warm)]).await;
    let c = server.claude();
    let p = payload(&c.settings);
    c.post(&p, None).await.unwrap();
    assert_eq!(c.warm(&p).await.unwrap(), (11000, 0));
    let req = server.requests();
    let b = &req[1].body;
    for key in ["tools", "system", "output_config"] {
        assert_eq!(b[key], req[0].body[key])
    }
    assert_eq!(b["max_tokens"], 0);
    for k in ["stream", "cache_control", "fallbacks"] {
        assert!(b.get(k).is_none())
    }
    assert!(!req[1].headers.contains_key("anthropic-beta"))
}

fn event(v: V) -> String {
    format!(
        "event: {}\r\ndata: {v}\r\n\r\n",
        v["type"].as_str().unwrap()
    )
}
fn start() -> String {
    event(json!({"type":"message_start","message":message(json!([]),"")}))
}
fn block(i: usize, v: V) -> String {
    event(json!({"type":"content_block_start","index":i,"content_block":v}))
}
fn delta(i: usize, v: V) -> String {
    event(json!({"type":"content_block_delta","index":i,"delta":v}))
}
fn stop(i: usize) -> String {
    event(json!({"type":"content_block_stop","index":i}))
}
fn parts(t: String) -> impl futures::Stream<Item = Result<Bytes, Infallible>> {
    stream::iter(
        t.as_bytes()
            .chunks(5)
            .map(|b| Ok(Bytes::copy_from_slice(b)))
            .collect::<Vec<_>>(),
    )
}
fn sse(body: Body) -> Response {
    Response::builder()
        .header("content-type", "text/event-stream")
        .body(body)
        .unwrap()
}
#[tokio::test]
async fn test_the_answer_streams_into_one_message_that_ends_complete() {
    let first = start()
        + "event: ping\ndata: {}\n\n"
        + &block(0, json!({"type":"thinking","thinking":"","signature":""}))
        + &delta(0, json!({"type":"thinking_delta","thinking":"privado"}))
        + &delta(0, json!({"type":"signature_delta","signature":"firma"}))
        + &stop(0)
        + &block(1, json!({"type":"fallback","to":{"model":"respaldo"}}))
        + &stop(1)
        + &block(2, json!({"type":"text","text":""}))
        + &delta(2, json!({"type":"text_delta","text":"Hola 😺"}));
    let second = delta(2, json!({"type":"text_delta","text":" ¡Ana!"}))
        + &delta(
            2,
            json!({"type":"citations_delta","citation":{"type":"web_search_result_location","url":"https://a.es","title":"A"}}),
        )
        + &stop(2)
        + &block(
            3,
            json!({"type":"tool_use","id":"t","name":"calculator","input":{}}),
        )
        + &delta(
            3,
            json!({"type":"input_json_delta","partial_json":"{\"expres"}),
        )
        + &delta(
            3,
            json!({"type":"input_json_delta","partial_json":"sion\":\"1+1\"}"}),
        )
        + &stop(3)
        + &event(
            json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":45,"cache_read_input_tokens":10,"server_tool_use":{"web_search_requests":2}}}),
        )
        + &event(json!({"type":"message_stop"}));
    // El servidor no entrega el final hasta que el primer delta llega al consumidor.
    let gate = Arc::new(Notify::new());
    let wait = gate.clone();
    let body = Body::from_stream(
        parts(first).chain(
            stream::once(async move {
                wait.notified().await;
                parts(second)
            })
            .flatten(),
        ),
    );
    let server = Server::new(vec![sse(body)]).await;
    let c = server.claude();
    let mut chunks = Vec::new();
    let p = payload(&c.settings);
    let data = tokio::time::timeout(
        Duration::from_secs(4),
        c.post(
            &p,
            Some(&mut |s: &str| {
                chunks.push(s.to_string());
                gate.notify_one()
            }),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(chunks, ["Hola 😺", " ¡Ana!"]);
    let reply = ChatReply::from_response(&data);
    assert_eq!(reply.text, chunks.concat());
    assert_eq!(reply.model, "respaldo");
    assert_eq!(reply.sources, [("A".into(), "https://a.es".into())]);
    assert_eq!((reply.tokens, reply.searches), (1055, 2));
    let m = &data["choices"][0]["message"];
    assert_eq!(m["raw"][0]["signature"], "firma");
    assert_eq!(m["raw"][0]["thinking"], "privado");
    assert_eq!(
        m["tool_calls"][0]["function"]["arguments"],
        r#"{"expression": "1+1"}"#
    );
    let req = &server.requests()[0];
    assert_eq!(req.body["stream"], true);
    assert_eq!(req.headers["x-stainless-stream-helper"], "beta.messages")
}
#[tokio::test]
async fn test_a_failed_answer_removes_the_half_written_message() {
    // La eliminación de Discord corresponde a LiveReply. Aquí debe llegar el fallo sin repetir texto.
    let data = start()
        + &block(0, json!({"type":"text","text":""}))
        + &delta(0, json!({"type":"text_delta","text":"Voy a mirar"}))
        + "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\"}}\n\n";
    let server = Server::new(vec![sse(Body::from(data))]).await;
    let c = server.claude();
    let mut shown = String::new();
    let e = c
        .post(&payload(&c.settings), Some(&mut |s| shown.push_str(s)))
        .await
        .unwrap_err();
    assert!(e.message.contains("saturado"));
    assert_eq!(shown, "Voy a mirar");
    assert_eq!(server.requests().len(), 1)
}
#[tokio::test]
async fn test_plain_answer_sends_expected_request() {
    let mut m = output("Hola");
    m["output"][0]["content"][0]["annotations"] =
        json!([{"type":"url_citation","url":"https://a.com/x","title":"A"}]);
    m["output"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"web_search_call"}));
    let server = Server::new(vec![response(m)]).await;
    let c = server.openai();
    let p = payload(&c.settings);
    let r = ChatReply::from_response(&c.post(&p).await.unwrap());
    assert_eq!(r.text, "Hola");
    assert_eq!(r.searches, 1);
    assert_eq!(r.sources, [("A".into(), "https://a.com/x".into())]);
    let req = &server.requests()[0];
    check(req, "/v1/responses");
    let b = &req.body;
    assert_eq!(b["model"], "gpt-6.1-sol");
    assert_eq!(b["store"], false);
    assert_eq!(b["max_output_tokens"], 6000);
    assert!(b["instructions"].as_str().unwrap().contains("MAT-473"));
    assert_eq!(b["input"][0]["content"], "Luis: antes");
    assert_eq!(b["input"][1]["content"], "Ana: ¿qué hora es?");
    assert_eq!(b["tools"][0]["type"], "web_search");
    assert_eq!(b["tools"][1]["type"], "code_interpreter");
    assert_eq!(b["tools"].as_array().unwrap().len(), 15);
    assert!(
        b["tools"].as_array().unwrap()[2..]
            .iter()
            .all(|t| t["strict"] == false)
    );
    assert_eq!(b["reasoning"]["effort"], "low")
}
#[tokio::test]
async fn test_provider_errors_become_clear_messages() {
    for (status, kind, needle) in [
        (401, "invalid", "clave de OpenAI no es válida"),
        (403, "invalid", "clave de OpenAI no es válida"),
        (429, "insufficient_quota", "se le acabó el crédito"),
    ] {
        let server = Server::new(vec![failure(status, kind, "detalle interno", None)]).await;
        let c = server.openai();
        let e = c.post(&payload(&c.settings)).await.unwrap_err();
        assert!(e.message.contains(needle) && !e.message.contains("detalle interno"));
        assert_eq!(server.requests().len(), 1)
    }
}
#[tokio::test]
async fn test_rate_limit_is_retried_once_then_reported() {
    let server = Server::new(vec![
        failure(429, "rate_limit", "slow", None),
        response(output("Ya sí")),
        failure(503, "", "", None),
        failure(503, "", "", None),
    ])
    .await;
    let c = server.openai();
    let p = payload(&c.settings);
    assert_eq!(
        ChatReply::from_response(&c.post(&p).await.unwrap()).text,
        "Ya sí"
    );
    assert!(c.post(&p).await.unwrap_err().message.contains("saturado"));
    assert_eq!(server.requests().len(), 4)
}
#[tokio::test]
async fn test_other_bad_requests_are_reported_with_the_provider_detail() {
    let server = Server::new(vec![
        failure(400, "invalid", "bad request", None),
        failure(422, "invalid", "bad request", None),
        response(json!({"output":[],"status":"failed","error":{"message":"falló"}})),
    ])
    .await;
    let c = server.openai();
    let p = payload(&c.settings);
    for n in [400, 422] {
        let e = c.post(&p).await.unwrap_err();
        assert_eq!(e.status, Some(n));
        assert!(e.message.contains("bad request"))
    }
    assert_eq!(
        c.post(&p).await.unwrap_err().message,
        "OpenAI no pudo responder: falló"
    );
    assert_eq!(OpenAIChat::parse("[]"), json!({}));
    assert_eq!(OpenAIChat::parse("<html>"), json!({}))
}
#[tokio::test]
async fn test_a_404_is_reported_with_its_detail_and_not_as_saturation() {
    let server = Server::new(vec![failure(
        404,
        "missing",
        "No endpoints found for x/y.",
        None,
    )])
    .await;
    let c = server.openai();
    let e = c.post(&payload(&c.settings)).await.unwrap_err();
    assert_eq!(e.status, Some(404));
    assert!(e.message.contains("No endpoints found for x/y.") && !e.message.contains("saturado"));
    assert_eq!(server.requests().len(), 1)
}
#[test]
fn test_native_search_sources_are_shown_and_inline_links_are_removed() {
    let t = "El dato es 42. ([a.com](https://a.com/x)) Y más.";
    let data = json!({"model":"gpt-6.1-sol","output":[{"type":"web_search_call"},{"type":"web_search_call"},{"type":"message","content":[{"type":"output_text","text":t,"annotations":[{"type":"url_citation","url":"https://a.com/x","title":"A","start_index":t.find('(').unwrap(),"end_index":t.find("))").unwrap()+2}]}]}],"usage":{"input_tokens":1000000,"input_tokens_details":{"cached_tokens":500000},"output_tokens":100000,"total_tokens":1100000}});
    let r = ChatReply::from_response(&from_responses(&data, &Default::default()));
    assert_eq!(r.text, "El dato es 42. Y más.");
    assert_eq!(r.all_sources(), [("A".into(), "https://a.com/x".into())]);
    assert_eq!(
        (r.searches, r.cached_tokens, r.prompt_tokens),
        (2, 500000, 1000000)
    );
    assert!((r.cost - 2.07).abs() < 1e-12)
}
#[tokio::test]
async fn test_the_api_request_is_stateless_and_carries_the_tool_round_trip() {
    let call = json!({"output":[{"type":"function_call","name":"calculator","arguments":"{\"expression\":\"6*7\"}","call_id":"call-9"}]});
    let server = Server::new(vec![response(call), response(output("Son 42."))]).await;
    let c = server.openai();
    let mut p = payload(&c.settings);
    let m = c.post(&p).await.unwrap();
    let turns = p["messages"].as_array_mut().unwrap();
    turns.push(m["choices"][0]["message"].clone());
    turns.push(
        json!({"role":"tool","tool_call_id":"call-9","content":calc::calculate("6*7").unwrap()}),
    );
    assert_eq!(
        ChatReply::from_response(&c.post(&p).await.unwrap()).text,
        "Son 42."
    );
    let b = &server.requests()[1].body;
    assert_eq!(b["store"], false);
    assert_eq!(b["input"][2]["call_id"], "call-9");
    assert_eq!(
        b["input"][3],
        json!({"type":"function_call_output","call_id":"call-9","output":"42"})
    )
}
#[test]
fn test_code_interpreter_runs_are_counted_in_the_cost() {
    let data = json!({"output":[{"type":"code_interpreter_call"},{"type":"code_interpreter_call"},{"type":"message","content":[{"type":"output_text","text":"Da 1."}]}]});
    let r = ChatReply::from_response(&from_responses(&data, &Default::default()));
    assert_eq!(r.text, "Da 1.");
    assert_eq!(r.cost, 0.03)
}

#[tokio::test]
async fn partial_tool_json_and_continuation_cap() {
    let start_tool = start()
        + &block(
            0,
            json!({"type":"tool_use","name":"example","id":"t","input":{}}),
        )
        + &delta(
            0,
            json!({"type":"input_json_delta","partial_json":"{\"complete\":2,\"unfinished\":\"a"}),
        )
        + &stop(0)
        + &event(
            json!({"type":"message_delta","delta":{"stop_reason":"pause_turn"},"usage":{"output_tokens":10}}),
        )
        + &event(json!({"type":"message_stop"}));
    let server = Server::new(
        (0..5)
            .map(|_| sse(Body::from(start_tool.clone())))
            .collect(),
    )
    .await;
    let c = server.claude();
    let data = c
        .post(&payload(&c.settings), Some(&mut |_| {}))
        .await
        .unwrap();
    assert_eq!(server.requests().len(), 4);
    assert_eq!(
        server.requests()[1].body["messages"][1]["content"][0]["input"],
        json!({"complete":2})
    );
    assert_eq!(data["usage"]["total_tokens"], 4040)
}
#[test]
fn test_images_use_the_vision_model_only() {
    let mut p = payload(&Default::default());
    p["messages"][2]["content"] = json!([{"type":"image_url","image_url":{"url":"https://cdn.discordapp.com/a.png"}},{"type":"text","text":"¿Qué es?"}]);
    let b = to_responses(&p);
    assert_eq!(b["model"], "gpt-6.1-sol");
    assert_eq!(
        b["input"][1]["content"][0],
        json!({"type":"input_image","image_url":"https://cdn.discordapp.com/a.png"})
    );
    assert_eq!(b["tools"][0]["type"], "web_search")
}
#[test]
fn test_the_cacheable_prefix_never_changes_between_requests() {
    for provider in ["openai", "anthropic"] {
        let settings = chat_settings(&Env::from_pairs([("CHAT_PROVIDER", provider)])).unwrap();
        let mut p = payload(&settings);
        let translate = if settings.claude() {
            to_messages
        } else {
            to_responses
        };
        let first = translate(&p);
        for t in ["10:01", "10:02", "11:45"] {
            p["messages"][2]["content"] = format!("Ana: hola {t}").into();
            let next = translate(&p);
            for k in ["system", "instructions", "tools"] {
                assert_eq!(first[k].to_string(), next[k].to_string())
            }
        }
    }
}
#[test]
fn test_cached_tokens_are_counted_and_logged() {
    let mut r = ChatReply::default();
    for cached in [2432, 0] {
        let result = from_responses(
            &json!({"usage":{"input_tokens":2500,"input_tokens_details":{"cached_tokens":cached}}}),
            &Default::default(),
        );
        r.collect(&result);
        assert_eq!(r.cached_tokens, 2432)
    }
    assert_eq!(r.prompt_tokens, 5000);
    assert_eq!(r.calls, 2)
}
#[tokio::test]
async fn test_the_fallback_model_is_used_when_the_main_one_does_not_respond() {
    // El servicio decide cuándo cambiar de modelo. El cliente debe preservar el 404
    // y respetar el modelo que el servicio mande en la petición siguiente.
    let server = Server::new(vec![
        failure(404, "missing", "model not found", None),
        response(output("Va")),
    ])
    .await;
    let mut c = server.openai();
    c.settings.fallback_model = "gpt-6.1-terra".into();
    let mut p = payload(&c.settings);
    let error = c.post(&p).await.unwrap_err();
    assert_eq!(error.status, Some(404));
    p["model"] = c.settings.fallback_model.clone().into();
    assert_eq!(
        ChatReply::from_response(&c.post(&p).await.unwrap()).text,
        "Va"
    );
    let requests = server.requests();
    assert_eq!(requests[0].body["model"], "gpt-6.1-sol");
    assert_eq!(requests[1].body["model"], "gpt-6.1-terra")
}

#[tokio::test]
async fn provider_errors_do_not_echo_credentials_or_signed_links() {
    for secret in [
        "clave-de-prueba",
        "Bearer abcdef",
        "https://cdn.example/file?sig=private",
        "sk-other",
    ] {
        let server = Server::new(vec![
            failure(400, "bad", secret, None),
            failure(400, "bad", secret, None),
        ])
        .await;
        let openai = server.openai();
        let claude = server.claude();
        for err in [
            openai.post(&payload(&openai.settings)).await.unwrap_err(),
            claude
                .post(&payload(&claude.settings), None)
                .await
                .unwrap_err(),
        ] {
            assert_eq!(err.status, Some(400));
            assert!(!err.message.contains(secret));
        }
    }
}
