"""Casos de tagbot/tags.py. Ejecutar desde python-ref con PYTHONPATH=. y python -B."""
import asyncio
import json
from pathlib import Path
from types import SimpleNamespace as NS

import discord

from tagbot.bot import Config, TagBot
from tagbot.tags import Tags, message_as_tag
from tests.test_bot import context


async def main():
    cases = []
    async with TagBot(Config(database_path=":memory:")) as bot:
        bot._connection.user = discord.ClientUser(
            state=bot._connection,
            data=dict(id="999", username="TagBot", discriminator="0", avatar=None),
        )
        tags = Tags(bot)
        await bot.add_cog(tags)
        for i, text in enumerate(["", "hola", "á 😺", "مرحبا", "u\u0308", "`ping`", "@everyone",
                                  "línea\nnueva", "x" * 1980, "🦙" * 1000]):
            for j, template in enumerate(["{}", "Hola {{user}} {}", "{{args}} {}", "{{channel}} {}",
                                          "{{userid}} {}", "{{prefix}} {}", "{{tagname}} {}",
                                          "{{usernick}} {}", "{{channelid}} {}", "{{arg:0}} {}"]):
                for old in (False, True):
                    name = f"prueba{i}_{j}_{int(old)}"
                    source = template.format(text)
                    bot.store.create("200", name, source, "42")
                    if old:
                        bot.store.db.execute("UPDATE tags SET imported=1 WHERE name=?", (name,))
                        bot.store.db.commit()
                    ctx = context(bot)
                    options, _ = await tags.render_tag(ctx, name, "amigo mío")
                    cases.append(dict(name=name, source=source, old=old,
                                      content=options["content"], file=bool(options.get("file"))))

        replies = []
        for text in ["", "  ", "Hola", " مرحبا ", "a\u0301", "@everyone", "😸", "```", "🔒\n", "\x1cA\x1d"]:
            for n in range(3):
                for forward in (False, True):
                    for embed in (False, True):
                        files = [NS(url=f"https://cdn.discordapp.com/attachments/1/{i}/a.png") for i in range(n)]
                        msg = NS(content=text, attachments=files, embeds=[])
                        if forward:
                            msg = NS(content="", attachments=[], message_snapshots=[msg], embeds=[])
                        if embed:
                            msg.embeds = [NS(description=" Hola del bot ")]
                        replies.append(dict(text=text, count=n, forward=forward, embed=embed,
                                            expected=message_as_tag(msg)))
    Path(__file__).with_name("cases.json").write_text(
        json.dumps(dict(shows=cases, replies=replies), ensure_ascii=False, separators=(",", ":")) + "\n"
    )


if __name__ == "__main__":
    asyncio.run(main())
