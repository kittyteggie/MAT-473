"""Mismo contenido y adaptador local que benches/render.rs."""
from pathlib import Path
import json
import sys
import timeit
sys.path.insert(0,str(Path.cwd()))
from tagbot.engine import Engine

prefix = "Hola {user}, te damos la bienvenida a {server}. {newline}Tu canal es {channel}. {markupbold:Información} "
sentence = "Consulta las reglas del servidor y saluda a los demás. "
scripts = {
    "plain": "Hola, bienvenido al servidor 👋",
    "attach": "{attach:https://example.org/path/to/a/photo.png}",
    "typical": (prefix + sentence * 5)[:300],
}
for tag in json.loads(Path("examples/notsobot-advanced-export.json").read_text())["tags"]:
    if tag["name"] in ("test-foreach", "test-counter"):
        scripts[tag["name"]] = tag["content"]
dest=Path("../crates/tagbot-engine/benches/inputs.json")
dest.write_text(json.dumps(scripts,ensure_ascii=False,indent=2)+"\n")

def external(name,parts,engine):
    return ""

def storage(tag_id,scope,scope_id,action,key,value):
    return None

def run(source):
    return Engine(external_handler=external,storage_handler=storage).render(source)
for name,s in scripts.items():
    times=timeit.repeat(lambda:run(s),number=10000,repeat=5)
    print(name,sorted(times)[2]*100,"µs")
