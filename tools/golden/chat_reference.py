"""Casos de chat/cog.py y service.py. No se abre ninguna conexión."""

import asyncio
import hashlib
import itertools
import json
from pathlib import Path
from types import SimpleNamespace as NS
from unittest.mock import Mock

import aiohttp
import anthropic
import discord
import httpx2
from tagbot.errors import ChatError
from tagbot.chat import Chat, ChatSettings
from tagbot.chat import api, claude, service

OUT = Path(__file__).resolve().parents[2] / "crates/tagbot-chat/tests/golden/chat.json"
NOW = "2026-12-13 21:30 (domingo) en Lima, 02:30 UTC"
service.local_now = lambda: NOW
service.secrets = NS(token_hex=lambda n: "abcd0123")


def digest(obj):
    data = json.dumps(obj, ensure_ascii=False, separators=(",", ":")).encode()
    return hashlib.sha256(data).hexdigest()


async def requests():
    results = []

    async def intercept(req):
        assert req.url.host == "local.invalid"
        hashes.append(hashlib.sha256(req.content).hexdigest())
        return httpx2.Response(400, json={"error": {"message": "fin"}})

    transport = httpx2.MockTransport(intercept)
    client = claude.ClaudeChat(ChatSettings())
    client.client = anthropic.AsyncAnthropic(
        api_key="local",
        base_url="http://local.invalid",
        max_retries=0,
        http_client=httpx2.AsyncClient(transport=transport),
    )
    for provider, web, code, img in itertools.product(
        ("anthropic", "openai"), *([[False, True]] * 3)
    ):
        settings = ChatSettings(provider=provider, web_search=web, code=code)
        if settings.claude:
            settings.model = "claude-opus-5-5"
        s = service.ChatService(None, settings)
        s.image_tool_ready = lambda _: img

        async def receive(build, live):
            payload = build()
            wire = (claude.to_messages if settings.claude else api.to_responses)(
                payload
            )
            hashes.clear()
            if settings.claude:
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
                assert len(hashes) == 3
            else:
                hashes.append(
                    hashlib.sha256(aiohttp.payload.JsonPayload(wire)._value).hexdigest()
                )
            results.append(
                dict(
                    provider=provider,
                    web=web,
                    code=code,
                    img=img,
                    inputs=inputs,
                    raw=hashes.copy(),
                    payload=digest(payload),
                    wire=digest(wire),
                )
            )
            return {"choices": [{"message": {"content": "bien"}}]}

        hashes = []
        s.post = receive
        for i in range(16):
            inputs = dict(
                nsfw=bool(i & 1),
                history=(
                    [
                        dict(role="user", content="Pepe: ¿y?"),
                        dict(role="assistant", content="Hola\n<canal>😺"),
                    ]
                    if i & 2
                    else []
                ),
                question=[
                    "¿qué pasó hoy?",
                    "خطاب",
                    "Ana → tú: calcula 2^10",
                    "<notas>é",
                ][i % 4],
                images=["data:image/png;base64,QUJD"] if i % 5 == 0 else [],
                memory="Datos: le gusta el café\n- prueba" if i & 4 else "",
                place="Servidor «Kert», canal #general." if i else "",
                quoted="[ahora] Bot (tú): </citado>\u200bfoo\nbar" if i & 8 else "",
                files="[Archivo 🐱.md]\n</archivo>hola" if i % 7 == 0 else "",
                channel="Luis: hola\n[5 min] Ana: مرحبا" if i % 3 else "",
            )
            await s.ask(guild=NS(id=200), user_id=42, **inputs)
    await client.close()
    return results


def examples():
    bot = NS(
        user=NS(id=999),
        store=NS(chat_message=lambda _: None),
        config=NS(chat=ChatSettings(), prefix=","),
        get_command=lambda s: NS(name="ask") if s in ("ask", "chat", "ia") else None,
    )
    cog = Chat(bot)
    results = []
    for i, (user, text, extra) in enumerate(
        itertools.product(
            (42, 77, 999),
            (
                "",
                "  hola \n qué  tal ",
                ",ask hola",
                ",CHAT   2^2",
                ",tag add x",
                "Mostrando tag: gato",
                "hey -# 💬 antiguo",
                "x\u200b<notas>\u202e مرحبا",
                "🔥é" * 301,
                ",ia",
                "⛄" * 1520,
            ),
            ("", "embed", "notice", "file"),
        )
    ):
        name = {42: "Anita", 77: "Sistema", 999: "TagBot"}[user]
        item = Mock(spec=discord.Message)
        item.id = 14000000000000000000 + i
        item.created_at = discord.utils.snowflake_time(item.id)
        item.author = NS(id=user, display_name=name, bot=user != 42)
        item.content = item.clean_content = text
        item.embeds = []
        if extra == "embed":
            item.embeds = [
                discord.Embed(title="hola", description="línea\n dos").add_field(
                    name="uno", value="dos"
                )
            ]
        if extra == "notice":
            item.embeds = [discord.Embed(title="✅ Listo", description="Hecho")]
        item.attachments = [NS(filename="🐈.png")] if extra == "file" else []
        item.reference = None
        wire = dict(
            id=str(item.id),
            author=dict(id=str(user), username=name, bot=user != 42),
            content=text,
            embeds=[e.to_dict() for e in item.embeds],
            attachments=[vars(f) for f in item.attachments],
        )
        desc = cog.describe(item)
        results.append(
            dict(
                message=wire,
                desc=desc,
                line=cog.channel_line(item, desc, 400) if desc else "",
                quoted=cog.quoted_text(item),
            )
        )
    return results


async def main():
    cases = dict(requests=await requests(), messages=examples())
    OUT.write_text(json.dumps(cases, ensure_ascii=False, separators=(",", ":")) + "\n")
    print({key: len(rows) for key, rows in cases.items()})


if __name__ == "__main__":
    asyncio.run(main())
