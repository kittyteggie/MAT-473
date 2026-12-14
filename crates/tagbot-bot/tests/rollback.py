"""Ensayo sin red de tagbot/bot.py, storage.py y web/store.py sobre una copia temporal."""
import asyncio
import json
import sys
from unittest.mock import AsyncMock, patch

from tagbot.bot import Config, TagBot, Web, WebSettings
from tagbot.errors import TagError
from tagbot.help import TOPICS, help_embed
from tagbot.importer import import_tags

G, U = "200", "42"
TARGET = 555555555555555556


def seed(s, web):
    t = s.create(G, "corazón", "viejo", U)
    s.edit(G, "corazón", "de Python", U, False)
    s.create(G, "latido", "", U, alias_of=t["id"])
    s.vote(G, t["id"], U, -1)
    s.variable(t["id"], "server", G, "set", "p", "🪼")
    s.tegc_add(G, U, 50, "origen")
    s.tegc_message(G, U, "2026-02-28", 1, 60)
    s.uwu_lock(G, 77, U, None, "mock")
    s.memory_add(G, U, "uno", "dos")
    s.fact_add(G, U, "Le gusta el café.")
    s.agent_session_set(G, 77, "sesn_python")
    s.agent_session_touch(G, 77, 0.21)
    s.image_record(G, 77, images=1, cost=0.063)
    web.add_comment(G, t["id"], U, "primero")
    import_tags(s, b'{"legado":"py"}', G, U)
    return web.create_session(G, U)


def verify(bot, web, token):
    s = bot.store
    t = s.get(G, "flor")
    assert t["owner_id"] == U and t["uses"] == 1
    assert s.resolve(s.get(G, "rosa"))["id"] == t["id"]
    assert s.history(G, "flor")[0]["content"] == "inicial"
    assert s.variable(t["id"], "server", G, "get", "n") == "42"
    assert s.vote_summary(t["id"], U) == (1, 0, 1)
    assert s.get(G, "importado")["imported"]
    assert s.get(G, "lote39")["content"] == "número 39"
    assert s.tegc(G, U)["balance"] >= 1400
    assert bot.uwu_mode(200, TARGET) == "uwu"
    assert any(r["user_id"] == str(TARGET) and r["bought"] for r in s.uwu_locks(G))
    try:
        s.create(G, "prohibido", "no", str(TARGET))
    except TagError as e:
        assert "uwulock" in str(e)
    else:
        raise AssertionError("El lock de Rust no impidió escribir en Python")
    assert s.memory_recent(G, U)[-1]["answer"] == "Carretera secreta del ferrocarril."
    assert s.agent_session(G, U)["cost"] == 0.12
    assert s.agent_session(G, U)["session_id"] == "sesn_1"
    assert s.db.execute("SELECT SUM(images) FROM image_usage WHERE user_id='42'").fetchone()[0] == 1
    assert web.session(token) == (G, U)
    assert web.comments(t["id"])[0]["content"] == "desde Rust"
    assert s.get(G, "sitio")["content"] == "música 🎶"
    s.edit(G, "flor", "vuelta", U, False)
    s.vote(G, t["id"], U, -1)
    s.tegc_add(G, U, 25, "vuelta")
    web.add_comment(G, t["id"], U, "desde Python")
    return web.create_session(G, U)


async def main():
    path, *tokens = sys.argv[1:]
    cfg = Config(database_path=path, backup_keep=0, web=WebSettings(enabled=True, guild_id=200))
    cfg.agent.daily_limit = 3
    with patch.object(Web, "cog_load", AsyncMock()), patch.object(Web, "cog_unload", AsyncMock()):
        async with TagBot(cfg) as bot:
            bot.tree.sync = AsyncMock()
            await bot.setup_hook()
            s, web = bot.store, bot.get_cog("Web").store
            session = verify(bot, web, tokens[0]) if tokens else seed(s, web)
            assert s.db.execute("PRAGMA integrity_check").fetchone()[0] == "ok"
            assert not s.db.execute("PRAGMA foreign_key_check").fetchall()
            pages = {t.key if t else "": help_embed(bot, 200, t).to_dict() for t in (None, *TOPICS)}
            print(json.dumps({"session": session, "pages": pages}))


asyncio.run(main())
