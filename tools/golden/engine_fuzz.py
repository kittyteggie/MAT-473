"""Fuzz independiente del motor (escrito por el coordinador): scripts al azar con todos los nombres.
Desde python-ref: PYTHONPATH=. python -B ../tools/golden/engine_fuzz.py <salida.json> <cuántos> [semilla] [--all-functions]
La salida tiene el formato de crates/tagbot-engine/tests/golden/scripts.json."""
import json, random, re, sys, uuid
from pathlib import Path
from unittest.mock import patch
sys.path.insert(0, str(Path.cwd())); sys.path.insert(0, str(Path.cwd().parent / "tools/golden"))
import engine_cases as ec
from tagbot import engine as e, functions as f
src = Path("tagbot/engine.py").read_text() + Path("tagbot/functions.py").read_text()
names = sorted(set(re.findall(r'"([a-z][a-z0-9_]{1,18})"', src)) | set(e.CONTEXT_FUNCTIONS) | set(e.USER_FUNCTIONS) | set(e.MARKUP) | set(f.ALIASES))
# Conservamos el muestreo original para reproducir las semillas antiguas.
# El barrido de literales omite los nombres generados, los puntos y «e».
if "--all-functions" in sys.argv:
    names = sorted(set(names) | e.SUPPORTED_FUNCTIONS)
    sys.argv.remove("--all-functions")
rng = random.Random(int(sys.argv[3]) if len(sys.argv) > 3 else 20261214)
atoms = ec.SPECIAL + ["hola", "mundo", "5", "10", "2.5", "-3", "1e3", "0.1", "abc def", "a,b,c", "true", "false", "==", "!=", ">", "<", ">=", "~", "a", "A", "é", "%Y-%m-%d", "[1,2,3]", '{"a":{"b":[1,"x"]}}', "a.b.0", "https://example.org/x.png", "(1+2)*3", "2**10", "7//2", "-7%3", "1/0", "sqrt(2)", "\\d+", "(a)(b)", "$1", "42", "43", "321", "🙂", "x" * 50]
def node(depth):
    r = rng.random()
    if depth <= 0 or r < 0.35:
        return rng.choice(atoms)
    if r < 0.42:
        return rng.choice(["{", "}", "{{", "}}", "|", ":", "\\{", "{:}", "{|}", "{ user }", "{USER}"])
    name = rng.choice(names)
    args = [node(depth - 1) for _ in range(rng.choice([0, 1, 1, 2, 2, 3, 4, 6]))]
    sep = rng.choice([":", ":", ":", " ", ""]) if args else ""
    return "{" + name + sep + "|".join(args) + "}"
def script():
    return rng.choice(["", "", " ", "\n", "txt "]).join(node(rng.choice([1, 2, 2, 3])) for _ in range(rng.choice([1, 1, 2, 3])))
with patch.object(f, "datetime", ec.Clock), patch.object(f.time, "time", lambda: ec.NOW), patch.object(uuid, "uuid4", lambda: uuid.UUID(int=random.getrandbits(128), version=4)):
    rows = [ec.render(s) for s in dict.fromkeys(script() for _ in range(int(sys.argv[2])))]
json.dump(dict(context=ec.CTX, arguments=ec.ARGS, seed=ec.SEED, now=ec.NOW, child=ec.CHILD, cases=rows), open(sys.argv[1], "w"), ensure_ascii=False)
print(len(rows), "casos;", len(names), "nombres;", sum("error" in r[1] for r in rows), "con error")
