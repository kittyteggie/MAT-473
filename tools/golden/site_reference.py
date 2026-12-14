"""Contrato de web/render.py y de los mazos de web/server.py, sin red."""
import json
from pathlib import Path
from types import SimpleNamespace
from tagbot.web import render as r
from tagbot.web.server import WebServer
from tagbot.functions import SERVICE_FUNCTIONS, ALIASES

texts = ["", "¡hola!", "هلا", "é", "🎞️", "a"*301, "👩‍💻" * 30]
for name in sorted(set(SERVICE_FUNCTIONS) | set(ALIASES) | r.RANDOM_FUNCTIONS | r.ARGUMENT_FUNCTIONS | {"user", "randuser", "unknown", "iferror", "tag"}):
    for form in ["{%s}", "hola {  %s:🐱}", "{iferror:{%s:a}|b}", "{%s:x}{args}"]:
        texts.append(form % name.upper())
urls = [f"https://{host}/attachments/1/2/{file}{suffix}" for host in [
    "cdn.discordapp.com","media.discordapp.net","i.imgur.com","images.example","media1.tenor.com","i.giphy.com"]
    for file in ["a.jpg","SPOILER_gato.png","1.MP4","a.mp3","b.webm","v.gifv","g.gif","a.pdf","z.avif","a.m4a","t","x.webp"]
    for suffix in ["", "?ex=ffffffff&is=1&hm=2", "?foo=1#test"]]
urls += ["https://youtu.be/abcdefghijk","https://www.youtube.com/watch?v=abcdefg1234"]
def media(u):
    item = r.Renderer.classify(u)
    return [u,item,r.thumbnail(u),r.reel_image(u),r.cover({"media":[dict(item,src=item["url"])] if item else []})]
rows = [dict(id=str(i),owner_id=str((i//3)%7),score=i%9-3,uses=i**2,kind=["image","text"][i%2]) for i in range(54)]
seen = {"1","3","8","10","13","14","39"}
fake = SimpleNamespace(decks={},gid="200",tag_pool=lambda:rows,store=SimpleNamespace(seen_ids=lambda *_:seen),spread=WebServer.spread)
decks = [[seed,kind,WebServer.deck(fake,"42",seed,kind)] for seed in range(24) for kind in ("","text","image")]
data = dict(texts=[[s,r.traits(s),r.dynamic(s),r.web_compatible(s)] for s in texts],urls=list(map(media,urls)),decks=decks,version=WebServer.version(SimpleNamespace(assets=((),""))))
out=Path(__file__).resolve().parents[2]/"crates/tagbot-site/tests/golden/site.json"
out.write_text(json.dumps(data,ensure_ascii=False,separators=(",",":"))+"\n")
print(len(texts),len(urls),len(decks),data["version"])
