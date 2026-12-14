"""Casos sin red de points.py, shop.py, help.py y chat/service.py."""
import asyncio
import json
from datetime import date, timedelta
from pathlib import Path
from types import SimpleNamespace as Obj
from unittest.mock import AsyncMock, patch

from tagbot import points as p
from tagbot.bot import Config
from tagbot.chat.service import ChatService
from tagbot.help import TOPICS, help_embed
from tagbot.shop import ShopView
from tagbot.storage import Store

OUT = Path(__file__).resolve().parents[2] / "crates/tagbot-community/tests/golden/python.json"
DAY = date(2026, 12, 10)


async def main():
    store = Store(":memory:")
    bot = Obj(store=store, ai_allowed=lambda g: g == 200, get_command=lambda name: None)
    cog = p.Points(bot)
    bot.get_cog = lambda name: cog if name == "Points" else None
    bot.uwu_mode = lambda g, u: None
    bot.config = Config(database_path=":memory:")
    values = ["", "²", "2,50", "١٠", "9"*5000, "1__000", "1.234,567", "٠", "1.5", "0.000.001"]
    for n in (0, 1, 50, 999, 1000, 12345, 9999999, 10000000, 10000001, 100000000):
        values.extend([str(n), f" {n} ", f"-{n}", f"+{n}", f"{n:,}", f"{n:_}", f"{n:,}".replace(",", ".")])
    out = {"amount": [[s, p.amount(s)] for s in values],
           "bar": [[n, goal, p.bar(n, goal)] for goal in (1, 3, 10, 20, 40, 101, 500)
                   for n in range(goal+2)],
           "points": [[n, p.points(n)] for n in (-100001, -1, 0, 1, 100, 999, 1000, 11111111, 2**63-1)],
           "streak": [], "count": [], "help": [], "title": [], "shop": []}
    for streak in (0, 1, 2, 6, 13, 19, 29, 59, 99, 199, 364, 400):
        for gap in (None, -1, 0, 1, 2, 3, 4, 5, 30):
            for freezes in range(4):
                last = (DAY - timedelta(days=gap)).isoformat() if gap is not None else None
                row = dict(streak=streak, last_day=last, freezes=freezes)
                out["streak"].append([streak, last, freezes, p.advance(row, DAY), p.live_streak(row, DAY)])
    store.set_setting("200", "streak_goal", "1")
    with patch.object(p, "today", lambda: DAY):
        for prev in (0, 1, 2, 6, 13, 19, 20, 29, 59, 99, 199, 364, 365):
            for gap in (1, 2, 3, 5):
                for boost in (0, 4102444800):
                    uid = len(out["count"]) + 100
                    msg = Obj(guild=Obj(id=200), author=Obj(id=uid, mention=f"<@{uid}>"),
                              add_reaction=AsyncMock(), channel=Obj(send=AsyncMock()))
                    last = (DAY - timedelta(days=gap)).isoformat()
                    store.tegc_set(200, uid, last_day=last, boost_until=boost, freezes=2, streak=prev)
                    await cog.count(msg)
                    profile = store.tegc(200, uid)
                    call = msg.channel.send.call_args
                    out["count"].append([uid, prev, last, boost, profile["streak"], profile["balance"],
                                         profile["freezes"], call.args[0] if call else None])
    store.set_setting("200", "streak_goal", "37")
    for prefix, guess, limits in [(",", True, True), ("¡", False, False)]:
        bot.config = Config(database_path=":memory:", prefix=prefix, guess_user_id=1 if guess else None)
        bot.config.chat.daily_limit = 200 if limits else 0
        bot.config.agent.daily_limit = 6 if limits else 0
        bot.config.images.user_daily_limit = 20 if limits else 0
        for guild in (200, 201):
            pages = {t.key if t else "": help_embed(bot, guild, t).to_dict() for t in (None, *TOPICS)}
            out["help"].append([prefix, guess, limits, guild, pages, ChatService.commands_text(Obj(bot=bot), guild)])
    ctx = Obj(guild=Obj(id=200), author=Obj(id=42))
    store.tegc_add(200, 42, 700, "inicio")
    view = ShopView(cog, ctx)
    for item in (None, *p.ITEMS):
        view.item = item
        out["shop"].append([item.key if item else "", view.embed().to_dict()])
    view.stop()
    for text in ("", "  \n", "Él   es\tRey", "ñ"*40, "😎"*41, "a\u0301", "مرحبا", "🏳️‍🌈",
                 "@everyone", "*gato* _sí_", "https://a", "hTtP", "<:x:999>", "# título",
                 "Hola @here", "[a](b)", "x"*5000, "ab\x1f cd", "- uno", "@12345678912345678"):
        store.tegc_set(200, 42, balance=3000, title="")
        result = cog.buy(ctx, p.BY_KEY["titulo"], title=text)
        out["title"].append([text, result.charged, result.embed.to_dict(), store.tegc(200, 42)["title"]])
    store.close()
    OUT.write_text(json.dumps(out, ensure_ascii=False, separators=(",", ":"))+"\n")
    print({k:len(v) for k,v in out.items()}, sum(map(len,out.values())))


asyncio.run(main())
