"""Desde python-ref: PYTHONPATH=. python -B ../crates/tagbot-site/benches/compare.py
Compilar antes con cargo build -p tagbot-site --example local_site.
Ambos procesos usan el mismo SQLite temporal y una misma sesión creada en Python.
"""
import asyncio
import os
import statistics
import sys
import tempfile
import time
from pathlib import Path
from types import SimpleNamespace as NS

import aiohttp
from aiohttp.test_utils import TestServer
from tagbot.storage import Store
from tagbot.web import WebSettings
from tagbot.web.server import WebServer
from tagbot.web.store import WebStore


async def serve(path):
    asset = NS(url="https://cdn.discordapp.com/embed/avatars/0.png?size=128")
    asset.replace = lambda **_: asset
    ana = NS(id=42, name="ana", display_name="Ana", mention="<@42>", discriminator="0",
             status=None, display_avatar=asset, guild_permissions=NS(manage_guild=False))
    guild = NS(id=200, name="Servidor", member_count=1, members=[ana], get_member=lambda uid: ana)
    bot = NS(store=Store(path), config=NS(prefix=",", database_path=path), tag_http=None,
             get_guild=lambda gid: guild, get_user=lambda uid: ana)
    server = WebServer(bot, WebSettings(enabled=True, guild_id=200))
    async with TestServer(server.app()) as http:
        print(http.port, flush=True)
        await asyncio.to_thread(sys.stdin.buffer.read, 1)
    await server.stop()
    bot.store.close()


async def run(name, cmd, path, token, expected):
    child = await asyncio.create_subprocess_exec(*cmd, path, stdin=-1, stdout=-1)
    try:
        port = int(await child.stdout.readline())
        async with aiohttp.ClientSession(headers={"Cookie": "mika_session=" + token,
                                                  "Accept-Encoding": "gzip"}) as client:
            for query in ["mode=new", "mode=random&seed=9", "mode=random&seed=9&render=1"]:
                url = f"http://127.0.0.1:{port}/api/feed?{query}"

                async def get():
                    async with client.get(url) as reply:
                        assert reply.status == 200 and reply.headers["Content-Encoding"] == "gzip"
                        return await reply.read()

                for _ in range(10):
                    await get()
                import json
                body = json.loads(await get())
                assert len(body["items"]) == 12 and body["next"] == 12
                if "render" in query:
                    assert all("render" in i for i in body["items"])
                assert expected.setdefault(query, body) == body, query
                for concurrency in (1, 8):
                    samples = []

                    async def worker():
                        for _ in range(240 // concurrency):
                            start = time.perf_counter_ns()
                            await get()
                            samples.append((time.perf_counter_ns() - start) / 1e6)

                    start = time.perf_counter()
                    await asyncio.gather(*(worker() for _ in range(concurrency)))
                    elapsed = time.perf_counter() - start
                    print(f"{name} {query} c={concurrency} p50={statistics.median(samples):.3f}ms "
                          f"p95={sorted(samples)[227]:.3f}ms {240/elapsed:.0f} req/s", flush=True)
    finally:
        if child.returncode is None:
            child.stdin.close()
        assert await child.wait() == 0


async def main():
    target = Path(os.environ["CARGO_TARGET_DIR"])
    with tempfile.TemporaryDirectory(dir=target) as tmp:
        path = str(Path(tmp) / "bench.sqlite3")
        store = Store(path)
        db = WebStore(store.db)
        token = db.create_session("200", "42")
        for i in range(2000):
            row = store.create("200", f"piñata {i}", f"¡Hola, qué tal! {i}\nhttps://example.com/{i}.png", "42")
            db.index_put(row["id"], row["created"], "ok", kind="image", count=1, verified=True)
        store.close()
        expected = {}
        await run("Python", [sys.executable, "-B", __file__], path, token, expected)
        await run("Rust", [target / "debug/examples/local_site"], path, token, expected)
        store = Store(path)
        assert WebStore(store.db).session(token) == ("200", "42")
        store.close()


if __name__ == "__main__":
    asyncio.run(serve(sys.argv[1]) if len(sys.argv) > 1 else main())
