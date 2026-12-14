"""Comparación local de tagbot/tags.py. Desde python-ref, usar PYTHONPATH=. y python -B."""
import asyncio
from datetime import timedelta
from statistics import median
from time import perf_counter

import discord
from tagbot.bot import Config, TagBot
from tagbot.services import Download, discord_media_key
from tagbot.tags import Tags
from tests.test_bot import context

URL = "https://cdn.discordapp.com/attachments/1/2/gato.png?ex=ffffffff&hm=s"


async def run():
    async with TagBot(Config(database_path=":memory:")) as bot:
        bot._connection.user = discord.ClientUser(
            state=bot._connection,
            data=dict(id="999", username="TagBot", discriminator="0", avatar=None),
        )
        await bot.add_cog(Tags(bot))
        bot.store.create("200", "foto", "{attach:" + URL + "}", "42")
        bot.store.create("200", "hola", "Hola", "42")
        message = context(bot).message
        message.id = 100
        message.to_reference = lambda **kwargs: {"message_id": "100"}

        async def send(**options):
            assert options["content"].startswith("Mostrando tag")
            if size:
                assert options["files"][0].filename == "gato.png"
                options["files"][0].close()

        for name, size in [("hola", 0), ("foto", 65536), ("foto", 1048576)]:
            bot.media_cache.put(discord_media_key(URL), Download(bytes(size), URL, 200, {}, "image/png"))
            message.content = ",t " + name
            samples = []
            for _ in range(6):
                start = perf_counter()
                for _ in range(200):
                    message.created_at += timedelta(seconds=6)
                    ctx = await bot.get_context(message)
                    ctx.send = send
                    await ctx.command.invoke(ctx)
                samples.append((perf_counter() - start) * 1e6 / 200)
            print(name, size, round(median(samples[1:]), 1), "µs")


if __name__ == "__main__":
    asyncio.run(run())
