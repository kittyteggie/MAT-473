"""Compara la traducción y el JSON que envía el SDK, siempre con transporte simulado."""

import asyncio
import itertools
import json
import sys
from dataclasses import asdict
from pathlib import Path


sys.path.insert(0, str(Path.cwd()))
import anthropic
from anthropic._models import construct_type
from anthropic.types.beta import BetaMessage
import httpx2
from tagbot.__main__ import chat_settings, ConfigError
from tagbot.chat import api, claude, prompt, config
from tagbot.chat.service import ChatService
from tagbot.errors import ChatError

out = {}
flags = list(itertools.product([False, True], repeat=3))
out["tools"] = [
    [bits, prompt.tool_definitions(web_search=w, code=c, images=i)]
    for bits in flags
    for w, c, i in [bits]
]
out["rules"] = [
    [prompt.NOTES_PROMPT, prompt.RULES, prompt.CONTEXT_RULES, prompt.EXAMPLES]
]
out["prompts"] = []
for provider, persona, lore, code, search in itertools.product(
    ["openai", "anthropic"],
    ["", " gato と gato ", "   "],
    ["", "none", " Te creó Ana.\n "],
    [0, 1],
    [0, 1],
):
    env = {
        "CHAT_PROVIDER": provider,
        "CHAT_PERSONA": persona,
        "CHAT_LORE": lore,
        "CHAT_CODE": str(code),
        "CHAT_WEB_SEARCH": str(search),
    }
    if persona:
        env.update(CHAT_BOT_NAME="Miau😺", CHAT_SERVER_NAME="«Casa»")
    settings = chat_settings(env)
    service = ChatService(None, settings)
    out["prompts"].append([env, service.system_prompt(), service.rules()])
out["config"] = []
for env in [
    {},
    {
        "ANTHROPIC_API_KEY": " clave ",
        "CHAT_MODEL": "x",
        "ASK_MODEL": " y ",
        "CHAT_FALLBACK_MODEL": "z",
    },
    {
        "CHAT_PROVIDER": "openai",
        "ANTHROPIC_API_KEY": "k",
        "OPENAI_API_KEY": "o",
        "CHAT_MEMORY": "off",
    },
    *[
        {k: v}
        for k in (
            "CHAT_DAILY_LIMIT",
            "CHAT_DAILY_BUDGET",
            "CHAT_PROVIDER",
            "CHAT_REASONING",
            "CHAT_REASONING_HARD",
            "CHAT_CHANNEL_CHARS",
            "CHAT_CHANNEL_CONTEXT",
        )
        for v in (
            "-1",
            " ",
            "0",
            "1",
            "0,3",
            "x",
            "100",
            "1000",
            "1001",
            "100000",
            "100001",
            "2.5",
            "1_0",
            "nan",
            "inf",
            "MAX",
            "OFF",
            "hello",
        )
    ],
]:
    try:
        expected = asdict(chat_settings(env))
    except ConfigError as e:
        expected = str(e)
    out["config"].append([env, expected])

image = "data:image/jpeg;base64,QUJD"
content = [
    {"type": "image_url", "image_url": {"url": image}},
    {"type": "text", "text": "¿qué ves?"},
    {"type": "image_url", "image_url": {"url": "https://example.org/a.png"}},
    {"type": "text", "text": ""},
]
raw = [
    {"type": "thinking", "thinking": "", "signature": "opaco"},
    {
        "type": "text",
        "text": "Busco.",
        "citations": [
            {"type": "web_search_result_location", "url": "https://a.es", "title": "A"}
        ],
    },
    {
        "type": "server_tool_use",
        "id": "srv",
        "name": "web_search",
        "input": {"query": "noticias"},
    },
    {
        "type": "tool_use",
        "id": "t",
        "name": "fetch_url",
        "input": {"url": "https://a.es"},
    },
]
calls = [
    {
        "id": "t",
        "type": "function",
        "function": {"name": "fetch_url", "arguments": '{"url": "https://a.es"}'},
    },
    {
        "id": "t2",
        "type": "function",
        "function": {"name": "calc", "arguments": "no es json"},
    },
]
histories = [
    [],
    [
        {"role": "system", "content": "Reglas\n\n😺"},
        {"role": "system", "content": "Contexto"},
    ],
    [
        {"role": "user", "content": "uno"},
        {"role": "user", "content": "dos"},
        {"role": "assistant", "content": "hola"},
    ],
    [
        {"role": "assistant", "raw": raw, "tool_calls": calls},
        {"role": "tool", "tool_call_id": "t", "content": "nota", "images": [image]},
    ],
    [
        {"role": "assistant", "content": "Voy a mirar", "tool_calls": calls},
        {"role": "tool", "tool_call_id": "t", "content": ""},
        {"role": "tool", "tool_call_id": "t2", "content": "1024"},
    ],
]
out["users"] = [
    [v, claude.user_blocks(v)]
    for v in [
        None,
        "",
        "x",
        content,
        [],
        [{"type": "image_url", "image_url": {"url": "data:;base64,dg=="}}],
    ]
]
out["requests"] = []
out["wire"] = []


async def generate():
    async def handler(r):
        assert r.url.host == "local.invalid"
        out["wire"].append(
            [
                payload,
                mode,
                r.url.path,
                r.headers.get("anthropic-version"),
                r.headers.get("anthropic-beta"),
                json.loads(r.content),
            ]
        )
        return httpx2.Response(400, json={"error": {"message": "fin"}})

    client = claude.ClaudeChat(config.ChatSettings())
    client.client = anthropic.AsyncAnthropic(
        api_key="fake",
        base_url="http://local.invalid",
        timeout=180,
        max_retries=2,
        http_client=httpx2.AsyncClient(transport=httpx2.MockTransport(handler)),
    )
    for j, (history, c, toolset, choice) in enumerate(
        itertools.product(
            histories,
            ["hola", content, None],
            [
                [],
                out["tools"][0][1][:1],
                [{"type": "web_search"}, {"type": "code_interpreter"}],
                [
                    {"type": "code_interpreter"},
                    {"type": "function", "function": {"name": "f"}},
                ],
            ],
            ["auto", "none", {"type": "function", "function": {"name": "calculator"}}],
        )
    ):
        payload = {
            "model": "claude-opus-5-5",
            "messages": [*history, {"role": "user", "content": c}],
            "max_tokens": 800 if j % 2 else 17000,
        }
        if toolset:
            payload.update(tools=toolset, tool_choice=choice)
        if j % 3:
            payload.update(
                reasoning={"effort": "low"},
                safety_identifier="1234567890abcdef",
                prompt_cache_key="tagbot",
            )
        out["requests"].append(
            [
                payload,
                api.to_responses(payload),
                claude.to_messages(payload),
                claude.tool_definitions(toolset),
            ]
        )
    for payload in [out["requests"][j][0] for j in [13, 44, 55, 86, 125, 150, 169]] + [
        {
            "model": "claude-opus-5-5",
            "messages": [
                {"role": "system", "content": "Reglas"},
                {"role": "user", "content": content},
            ],
            "max_tokens": 16000,
            "tools": out["tools"][-1][1],
            "safety_identifier": "1234567890abcdef",
        }
    ]:
        for mode in ("plain", "stream", "warm"):
            try:
                if mode == "warm":
                    await client.warm(payload)
                else:
                    await client.post(
                        payload, (lambda _: None) if mode == "stream" else None
                    )
            except (ChatError, anthropic.BadRequestError):
                pass
    # Caso real de dos vueltas: la primera respuesta se convierte en modelos del SDK.
    out["roundtrip"] = []
    first = {
        "id": "msg",
        "type": "message",
        "model": "claude-opus-5-5",
        "role": "assistant",
        "stop_reason": "tool_use",
        "content": raw
        + [
            {
                "type": "tool_use",
                "name": "convert_units",
                "id": "t2",
                "input": {"value": 5, "from": "km", "to": "mi"},
                "caller": {"type": "direct"},
            }
        ],
        "usage": {"input_tokens": 10, "output_tokens": 5},
    }

    async def followup(request):
        out["roundtrip"].append([first, json.loads(request.content)])
        return httpx2.Response(400, json={"error": {"message": "fin"}})

    await client.close()
    client.client = anthropic.AsyncAnthropic(
        api_key="fake",
        base_url="http://local.invalid",
        timeout=180,
        max_retries=2,
        http_client=httpx2.AsyncClient(transport=httpx2.MockTransport(followup)),
    )
    original = construct_type(type_=BetaMessage, value=first)
    reply = claude.from_message(original, client.settings)["choices"][0]["message"]
    try:
        await client.post(
            {
                "model": first["model"],
                "messages": [
                    {"role": "user", "content": "hola"},
                    reply,
                    {"role": "tool", "tool_call_id": "t2", "content": "ok"},
                ],
            }
        )
    except ChatError:
        pass
    await client.close()


asyncio.run(generate())
out["responses"] = []
out["messages"] = []
for j in range(80):
    u = {
        "input_tokens": 1000 + j,
        "output_tokens": 300 - j,
        "input_tokens_details": {"cached_tokens": 500 if j % 2 else 0},
    }
    note = {
        "type": "url_citation",
        "title": "Fuente",
        "url": "https://a.es",
        "start_index": 6,
        "end_index": 9,
    }
    items = [
        {
            "type": "message",
            "content": [
                {
                    "type": "output_text",
                    "text": "😀hola [1] .\n",
                    "annotations": [note] if j % 2 else [],
                }
            ],
        }
    ]
    if j % 3:
        items += [
            {
                "type": "function_call",
                "name": "calculator",
                "arguments": "{}",
                "id": "x",
                "call_id": "xx",
            }
        ]
    items += [{"type": "web_search_call"}] * (j % 4) + [
        {"type": "code_interpreter_call"}
    ] * (j % 3)
    data = {"model": "gpt-x", "output": items, "usage": u}
    out["responses"].append([data, api.from_responses(data, config.ChatSettings())])
    blocks = raw[:] if j % 2 else [{"type": "text", "text": "Hola"}]
    if j % 3:
        blocks += [
            {
                "type": "tool_use",
                "id": "a",
                "name": "f",
                "input": {"ñ": "Sí", "z": [1, True, None, 1e-7]},
            }
        ]
    if j % 4:
        blocks += [{"type": "server_tool_use", "name": "code_execution", "input": {}}]
    usage = {
        "input_tokens": j,
        "output_tokens": j * 2,
        "cache_creation_input_tokens": 40,
        "cache_read_input_tokens": j * 10,
        "cache_creation": {"ephemeral_1h_input_tokens": j},
        "server_tool_use": {"web_search_requests": j % 4},
    }
    msg = {
        "model": "claude-opus-5-5",
        "stop_reason": ["end_turn", "tool_use", "refusal", "max_tokens", "pause_turn"][
            j % 5
        ],
        "content": blocks,
        "usage": usage,
    }
    obj = construct_type(type_=BetaMessage, value=msg)
    total = {}
    searches = claude.add_usage(total, obj.usage)
    try:
        parsed = claude.from_message(
            obj,
            chat_settings({"CHAT_PROVIDER": "anthropic"}),
            searches=searches,
            usage=total,
        )
    except ChatError as e:
        parsed = str(e)
    out["messages"].append([msg, parsed])
Path("../crates/tagbot-ai/tests/golden/providers.json").write_text(
    json.dumps(
        out,
        default=lambda block: block.to_dict(),
        ensure_ascii=False,
        separators=(",", ":"),
    )
    + "\n"
)
print({k: len(v) for k, v in out.items()}, sum(map(len, out.values())))
