"""Casos diferenciales de agent.py y agent_openai.py. No se conecta a ningún proveedor."""
import asyncio
import dataclasses
import itertools
import json
import logging
import sys
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import AsyncMock

import anthropic
import httpx2

root = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(root / "python-ref"))
from tagbot import agent as a, agent_openai as o
from tagbot.__main__ import ConfigError, agent_settings

logging.disable(logging.WARNING)
cases = []


def add(func, *args):
    cases.append([func.__name__, args, func(*args)])


texts = [
    "", " ", "\x1c \n\xa0", "Ana: hola", "BTC: **$65k**.", "¿Cuál es el precio del dólar?",
    "e\u0301 á ñ\n אבג\t⁦العربية⁩", "🎞️🧑🏽‍💻✨", "👋" * 81, "a" * 60,
    "a" * 59 + "\t☕", "hola " * 22, "/bin/bash -lc 'python plot.py'", 'bash -lc "echo `a`"',
    "python -c 'print(1)'\nls", "[x](sandbox:/workspace/outputs/a b.png)",
    "Listo: [chart.png](/workspace/outputs/chart.png), según [CMC](https://coinmarketcap.com/x).",
    "[x](http://a.b) [dos](<https://example>)", "  [☕](https://x.com/a?q=1&x=2)  ",
    "[](/workspace/outputs/a) [a](https://x z)", "[x](https://x\x1fz)", "[a\nb](/workspace/xyz)",
    "ab\x00\x7f", "ּ ⅓ Ⅴ ˣ 𝟙 𐐀", "🧑🏽‍💻" * 51,
]
for provider, network, effort, names in itertools.product(
    ("openai", "anthropic"), a.NETWORKS, a.EFFORTS,
    [("MAT-473", "Kert House"), ('Bot {x} 🎉 "A"', "Mi peña\nאבג e\u0301")],
):
    settings = dict(provider=provider, effort=effort, network=network, bot_name=names[0],
                    server_name=names[1], allowed_domains=[] if names[0] == "MAT-473" else ["例子.es", "a.b"],
                    model="claude-opus-5-5" if provider == "anthropic" else "gpt-6.3-astra")
    s = a.AgentSettings(**settings)
    definitions = [a.agent_definition(s), a.environment_config(s), o.template_config(s)]
    cases.append(["settings", [settings], [a.system_prompt(s), *definitions, *map(a.fingerprint, definitions)]])

chat = SimpleNamespace(bot_name="Ñ", server_name="Mi casa")
envs = [{}, {"AGENT_PROVIDER": " OpenAI ", "OPENAI_API_KEY": " k ", "AGENT_ALLOWED_DOMAINS": "X.org; Y.Z , , X.org"},
        {"ANTHROPIC_API_KEY": " a ", "ANTHROPIC_BASE_URL": "https://x", "OPENAI_BASE_URL": "https://y",
         "AGENT_MODEL": " xyz ", "AGENT_EFFORT": "HIGH", "AGENT_NETWORK": "LIMITED", "AGENT": "No",
         "AGENT_ID": "a1", "AGENT_ENVIRONMENT_ID": "e1"}]
for key, values in {
    "PROVIDER": ["claude", "gpt", "Anthropic"], "EFFORT": ["turbo", *a.EFFORTS], "NETWORK": ["off", *a.NETWORKS],
    "DAILY_LIMIT": ["-1", "0", "10000", "10001"], "DAILY_BUDGET": ["-1", "0", "10000", "10001", "nan"],
    "SESSION_BUDGET": ["0", "0,05", "1,5", "1000", "1001"], "IDLE_HOURS": ["0", ".1", "720", "721"],
    "TIMEOUT": ["-1", "0", "86400", "86401"],
}.items():
    envs += [{"AGENT_" + key: v} for v in values]
for env in envs:
    try:
        output = dataclasses.asdict(agent_settings(env, chat))
    except ConfigError as e:
        output = str(e)
    cases.append(["env", [env], output])

for i, text in enumerate(texts):
    add(a.fingerprint, {"ñ": [text, i, i/10, 1e-8, False, None], "x": {text: True, "🔥": "\f\b "}})
    add(o.clean_text, text)
    for limit in [0, 1, 2, 40, 50, 60, 70, 80]:
        add(a.one_line, text, limit)
    for kind in ["web_search", "web_search_call", "bash", "command_execution", "shell", "read",
                 "write", "edit", "glob", "grep", "message", "web_fetch", text]:
        add(a.describe_step, kind, dict(action={"query": text}, command=text, text=text, path=text, url=text))
        if i < 3:
            add(a.describe_step, kind, None)
    for media in ["png", "jpeg", "gif", "webp"]:
        add(o.to_input, [{"type": "text", "text": text}, {"type": "image",
            "source": {"type": "base64", "media_type": "image/" + media, "data": "QQ=="}}])
    for prefix in ["", "../", ".\\..\\", "/tmp/", "__", "---", "\x00\u202e", "é" * 79]:
        add(a.clean_filename, prefix + text + "_.")
    for tool, phase in itertools.product(["command_execution", "web_search_call", "file_search_call", "reasoning"],
                                         ["final_answer", "commentary"]):
        def answer(t, p):
            return dict(turn_id="t", type="message", role="assistant", phase=p, content=[
                dict(type="output_text", text=t), dict(type="refusal", text="no")])
        items = [answer("Voy a mirar.", phase), dict(type=tool, turn_id="t"), answer(text, "commentary"),
                 {**answer("previo", "final_answer"), "turn_id": "otro"}]
        if i % 2:
            items.append(dict(type="command_execution", turn_id="t"))
        result = a.AgentResult()
        o.read_items(items, "t", result)
        cases.append(["read_items", [items, "t"], [result.text, result.tools]])

for name in ["../../ventas 2026.csv", "💻", ".", ".htaccess", ".env", "a:b?.txt", "\x00", "CON", "a"*500]:
    add(a.clean_filename, name)
for value in ["250", "0001", "-100", "  +200 ", 0, 1, 1.0, True, "1_2", "1__2", "1e9", "٠١٢", None, *texts]:
    add(a.dollars, {"amount": value, "currency": "USD"})
add(a.dollars, None)
request = httpx2.Request("GET", "https://example.invalid")
for status, message in itertools.product([None, 400, 401, 402, 403, 404, 409, 429, 500, 529],
                                         ["", "credit balance", "Billing", "QUOTA"]):
    if status:
        cls = {401: anthropic.AuthenticationError, 403: anthropic.PermissionDeniedError,
               429: anthropic.RateLimitError}.get(status, anthropic.APIStatusError)
        exc = cls(message, response=httpx2.Response(status, request=request), body=None)
        for code in ["insufficient_quota", "model_not_found", "unknown"]:
            payload = {"error": {"code": code, "message": message}}
            cases.append(["error_for", [status, payload], str(o.OpenAIAgentClient.error_for(status, payload, "/x"))])
    else:
        exc = anthropic.APIConnectionError(request=request)
    cases.append(["explain", [status, message], str(a.explain(exc))])


async def costs():
    for model, container, elapsed, cached in itertools.product(
        ["gpt-6.1-sol", *a.OPENAI_PRICES, "other"], a.CONTAINER_PRICES, [None, 0, 60, 300, 1234], [0, 10000, 12000],
    ):
        settings = {"provider": "openai", "model": "new", "price_input": 2.25 if model == "other" else 2.0}
        state = dict(billed=["prev"], model=model, container=container)
        turn = dict(id="t1", started_at=100, completed_at=100+elapsed if elapsed is not None else None,
                    usage=dict(input_tokens=11000, input_tokens_details={"cached_tokens": cached}, output_tokens=100))
        turns = [turn, dict(id="missing", usage=None), {**turn, "id": "prev"}, turn]
        client = o.OpenAIAgentClient(a.AgentSettings(**settings), None)
        client.request = AsyncMock(return_value={"data": turns})
        client.state = lambda sid: state
        saved = {}
        client.save = lambda sid, **changes: saved.update(changes)
        result = a.AgentResult()
        result.tools["web_search"] = 2
        amount = await client.cost("s", result)
        cases.append(["cost", [settings, state, turns, 2], [amount, saved["billed"]]])


asyncio.run(costs())
target = root / "crates/tagbot-agentapi/tests/golden/agentapi.json"
target.write_text("[\n" + ",\n".join(json.dumps(c, ensure_ascii=False) for c in cases) + "\n]\n")
print(len(cases), "casos")

