"""Medir bot.py sin red con los mismos mensajes que replay.rs."""
import asyncio
import json
import sys
import time
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1] / "python-ref"))
import discord
from discord.ext import commands
from tagbot.bot import Config, TagBot
from tagbot.services import Download, discord_media_key
from tagbot.votes import VoteButton

N = max(1, int(sys.argv[1])) if len(sys.argv) > 1 else 300
LATENCY = int(sys.argv[2]) / 1000 if len(sys.argv) > 2 else 0
URL = "https://cdn.discordapp.com/attachments/1/2/ana.png?ex=ffffffff&is=1&hm=2"
MESSAGE = (HERE / "message.json").read_text()


def no_network(event, _):
    if event in {"socket.connect", "socket.getaddrinfo", "socket.sendto"}:
        raise AssertionError("ensayo sin red")


def rss():
    return next(x for x in Path("/proc/self/status").read_text().splitlines() if x.startswith("VmRSS:"))


def stats(case, times):
    times.sort()
    n = len(times)
    print(f"{case:26} n={n:5} mean={sum(times)/n/1000:9.2f} p50={times[n//2]/1000:9.2f} p95={times[n*95//100]/1000:9.2f} max={max(times)/1000:9.2f} us")


async def main():
    sys.addaudithook(no_network)
    calls = []
    async def fake(*args, **kwargs):
        if LATENCY:
            await asyncio.sleep(LATENCY)
        calls.append((args, kwargs))
        return SimpleNamespace(id=777, channel=channel, guild=guild)

    async def hook(*args, **kwargs):
        return SimpleNamespace(send=fake)

    async def noop(*args, **kwargs):
        pass

    async def fail(*args, **kwargs):
        raise AssertionError("ensayo sin red")

    start = time.perf_counter()
    async with TagBot(Config(database_path=":memory:", backup_keep=0)) as bot:
        async def sync(*args, **kwargs):
            if LATENCY:
                await asyncio.sleep(LATENCY)

        bot.tree.sync = sync
        bot.change_presence = noop
        bot.http.request = fail
        # Simular GET users/@me antes de setup_hook y el PUT de sincronización.
        await sync()
        await bot.setup_hook()
        state = bot._connection
        me = dict(id="999", username="TagBot", bot=True, discriminator="0", avatar=None)
        state.user = discord.ClientUser(state=state, data=me)
        data = json.loads(MESSAGE)["d"]
        guild = discord.Guild(state=state, data=dict(
            id="200", name="Servidor", owner_id="1", member_count=2,
            roles=[dict(id="200", name="@everyone", permissions="536947712", position=0)],
            channels=[dict(id="300", name="general", type=0, permission_overwrites=[], position=0)],
            members=[dict(data["member"], user=me)]))
        state._add_guild(guild)
        channel = guild.get_channel(300)
        await bot.on_ready()
        print(f"discord.py {discord.__version__} setup={time.perf_counter()-start:.6f}s idle {rss()}")
        text = bot.store.create("200", "saludo", "Hola", "42")
        bot.store.create("200", "foto", "{attach:" + URL + "}", "42")
        bot.media_cache.put(discord_media_key(URL), Download(b"*" * 2**20, URL, 200, {}, "image/png"))
        lock = bot.get_cog("UwuLock")
        lock.put_lock(200, 43, 999, None)
        lock.webhook = hook
        tasks = []
        schedule = bot._schedule_event

        def capture(*args, **kwargs):
            task = schedule(*args, **kwargs)
            tasks.append(task)
            return task

        bot._schedule_event = capture
        with patch.object(commands.Context, "send", fake), patch.object(discord.Message, "delete", fake):
            for index, case in enumerate(["ignored", "text", "attachment", "vote", "locked", "mixed"]):
                times, requests = [], 0
                for i in range(N + 5):
                    kind = case
                    if case == "mixed":
                        kind = (["ignored"] * 90 + ["text"] * 6 + ["attachment", "vote", "locked", "locked"])[i % 100]
                    packet = json.loads(MESSAGE)
                    d = packet["d"]
                    if kind == "text":
                        d["content"] = ",t saludo"
                    if kind == "attachment":
                        d["content"] = ",t foto"
                    if kind == "locked":
                        d["author"]["id"] = "43"
                        d["content"] = "El perro corre por la carretera."
                    if kind == "vote":
                        packet["t"] = "INTERACTION_CREATE"
                        packet["d"] = dict(type=3, application_id="999", token="test", guild_id="200",
                                           channel_id="300", message={"id":"100"},
                                           member=dict(user=d["author"], roles=[]),
                                           data=dict(component_type=2, custom_id="vote:up:" + text["id"]))
                    packet["d"]["id"] = str(1_400_000_000_000_000_000 + ((index * 100_000 + i) * 6000 << 22))
                    line = json.dumps(packet, ensure_ascii=False, separators=(",", ":"))
                    calls.clear()
                    tasks.clear()
                    t = time.perf_counter_ns()
                    event = json.loads(line)
                    if event["t"] == "MESSAGE_CREATE":
                        state.parse_message_create(event["d"])
                        await asyncio.gather(*tasks)
                    else:
                        # El despacho dinámico usa aquí la misma devolución que el botón real.
                        _, direction, key = event["d"]["data"]["custom_id"].split(":")
                        click = SimpleNamespace(client=bot, guild_id=200, user=SimpleNamespace(id=42),
                                                response=SimpleNamespace(edit_message=fake),
                                                followup=SimpleNamespace(send=fake))
                        await VoteButton(direction, key).callback(click)
                    elapsed = time.perf_counter_ns() - t
                    if i < 5:
                        continue
                    expected = dict(ignored=0, text=1, attachment=1, vote=2, locked=2)[kind]
                    assert len(calls) == expected, (kind, calls)
                    if kind == "text":
                        assert str(calls[0][0][-1]).endswith("Hola"), calls
                    if kind == "attachment":
                        assert calls[0][1]["files"][0].fp.getbuffer().nbytes == 2**20
                    times.append(elapsed)
                    requests += len(calls)
                stats(f"{case} ({requests} calls)", times)
        print("after replay", rss())

        from aiohttp.test_utils import make_mocked_request
        from tagbot.web import WebSettings
        from tagbot.web.server import COOKIE, WebServer

        guild._add_member(discord.Member(data=dict(data["member"], user=data["author"]), state=state, guild=guild))
        server = WebServer(bot, WebSettings(enabled=True, guild_id=200))
        token = server.store.create_session("200", "42")
        for i in range(5000):
            bot.store.create("200", f"row{i}", "hola", "42")
        for mode in ("random&seed=5", "new", "top", "search&q=row", "new&render=1"):
            req = make_mocked_request("GET", f"/api/feed?mode={mode}",
                                      headers={"Host": "mika.onl", "Cookie": f"{COOKIE}={token}"},
                                      loop=asyncio.get_running_loop())
            times = []
            for i in range(51):
                t = time.perf_counter_ns()
                response = await server.security(req, server.feed)
                elapsed = time.perf_counter_ns() - t
                assert response.status == 200 and len(json.loads(response.body)["items"]) == 12
                if i:
                    times.append(elapsed)
                else:
                    print(f"{mode} cold={elapsed/1000:.2f}us")
            stats(mode, times)
        print("after feeds", rss())
        await server.stop()


asyncio.run(main())
