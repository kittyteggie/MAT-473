"""Casos sin red de imagecmds.py y mediacmds.py. Ejecutar desde python-ref."""
import json
from pathlib import Path
from types import SimpleNamespace as Obj

import discord
from tagbot import mediacmds as media, imagecmds as images

guild = Obj(get_member=lambda uid: None)
ctx = Obj(guild=guild, message=Obj(mentions=[]))
cog = object.__new__(media.Media)
ai = object.__new__(images.Images)
values = ["", "   ", "🤷🏻‍♀️", "❤️", "👨‍👩‍👧", "🍓", "مرحبا", "á", "ñ" * 71,
          "<a:perrito:15>", "<:perrito:15>", "<@!77>", "<#111>", "voz.ogg", "!@#$%",
          "https://media.tenor.com/x", "https://youtu.be/v", "<https://x.org/x.gif>",
          "https://cdn.discordapp.com/attachments/1/2/a", "https://foo.com/z.mp4?b=1"]
values += [f"https://example.org/hola.{ext.upper()}?a=4" for ext in sorted(media.MEDIA_EXTENSIONS)]
cases = []
for token in values:
    for s in [token, f"  {token}  hola   mundo ", f"¿qué?   {token}", f"x\t{token}  y",
              f"{token} https://i.redd.it/y", f"  😅 {token}   🎨 "]:
        cases.append([s, *cog.split_source(ctx, s), *cog.split_source(ctx, s, links_only=True),
                      media.safe_name(s, "video"), ai.token_url(ctx, s)])
messages = []
for token in values:
    for kind in ["image", "video", "gifv", "rich"]:
        item = {"attachments":[{"filename":token, "url":"https://x.org/f", "content_type":None}],
                "embeds":[{"type":kind,"url":"https://x.org/view","thumbnail":{"url":"https://x.org/t.png"},
                           "image":{"url":"https://x.org/i.png"},"video":{"url":token}}],
                "content":f"mira {token} https://x.org/f"}
        msg = Obj(attachments=[Obj(**a) for a in item["attachments"]],
                  embeds=[discord.Embed.from_dict(e) for e in item["embeds"]], content=item["content"])
        messages.append([item, media.message_media(msg), images.message_image_urls(msg)])
data = {"words":cases, "messages":messages,
        "effects":[[key,media.kinds_text(media.media.EFFECTS[key])] for key in media.EFFECT_COMMANDS]}
dest = Path(__file__).resolve().parents[2] / "crates/tagbot-visual/tests/golden/reference.json"
dest.parent.mkdir(exist_ok=True)
dest.write_text(json.dumps(data,ensure_ascii=False,separators=(",", ":"))+"\n")
print({key:len(items) for key,items in data.items()})
