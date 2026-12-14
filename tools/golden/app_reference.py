"""Casos diferenciales de tagbot/presentation.py, pagination.py y __main__.py."""
import asyncio
import json
from itertools import product
from pathlib import Path

from tagbot.__main__ import load_config
from tagbot.engine import RenderResult
from tagbot.errors import TagError
from tagbot.pagination import TagListView
from tagbot.presentation import message_options

OUT = Path(__file__).resolve().parents[2] / "crates/tagbot-app/tests/golden/reference.json"


def presentation():
    cases = []
    names = [None, "Mi `tag`", "@everyone *🦙*"]
    for text, name, old, mode, lead in product(
        ["", " \n", "Hola\n", "👩🏽‍💻 ¡acción!", "عَرَبِيّ", "café"],
        names, [False, True], range(4), [None, "¿De quién?"],
    ):
        embeds = [dict(title="Uno"), dict(footer=dict(text="Autor", icon_url="https://e.es"))] if mode == 1 else []
        links = [("https://e.es/á x?first=🦙&z=|<>#%", mode == 3)] if mode >= 2 else []
        options = message_options(RenderResult(text, embeds, file_links=links),
                                  imported=old, tag_name=name, lead=lead)
        cases.append([text, name, old, embeds, links, lead, options["content"],
                      [e.to_dict() for e in options.get("embeds", [])]])
    return cases


def config():
    cases = []
    for key, choices in {
        "GUESS_USER_ID": ["0", "NO", "NONE", "off", "31", "", "abc"],
        "AI_GUILD_IDS": ["", "0", "1", "1,2", " 11;11 \n 11", "a", "18446744073709551616"],
        "COMMAND_PREFIX": ["", "🐈", " ", "!!", "🐈" * 10, "🐈" * 11],
        "BACKUP_KEEP": ["0", "365", "366", "-1", " 2 ", " "],
        "WEB_URL": ["ftp://example.org", "https://example.org//"],
        "AGENT_PROVIDER": ["wrong", "openai", "anthropic"],
        "CHAT_PROVIDER": ["wrong", "openai", "anthropic"],
        "IMAGE_QUALITY": ["wrong", "low", "high"],
    }.items():
        for value in choices:
            try:
                c = load_config({key: value})
                expected = [c.prefix, c.guess_user_id, sorted(c.ai_guilds), c.backup_keep,
                            c.web.guild_id, c.web.url, c.chat.provider, c.agent.model, c.images.quality]
            except ValueError as e:
                expected = str(e)
            cases.append([key, value, expected])
    return cases


async def pages():
    out = []
    for n, page, numbered in product([0, 1, 19, 20, 21, 45], [-1, 0, 1, 2, 3], [True, False]):
        rows = [dict(name=f"*tag* @everyone {i}", alias_of="alias" if i % 2 else None,
                     imported=i % 3 == 0, note="😀" if i % 4 == 0 else "") for i in range(n)]
        try:
            v = TagListView(rows, owner_id=42, page=page, numbered=numbered, order_note="usos")
            expected = v.embed().to_dict()
            v.stop()
        except TagError as e:
            expected = str(e)
        out.append([n, page, numbered, expected])
    return out


if __name__ == "__main__":
    data = dict(presentation=presentation(), config=config(), pages=asyncio.run(pages()))
    OUT.write_text(json.dumps(data, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    print({k: len(v) for k, v in data.items()})
