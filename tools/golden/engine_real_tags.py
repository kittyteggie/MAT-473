"""Oráculo con los tags reales: el contenido de cada tag de una copia de la base de datos,
ejecutado con el motor de Python y los servicios falsos de engine_cases.py.
Desde python-ref: PYTHONPATH=. python -B ../tools/golden/engine_real_tags.py <copia.sqlite3> <salida.json>
Después: ENGINE_FUZZ=<salida.json> cargo test -p tagbot-engine --test differential fuzz -- --ignored
La salida contiene el texto de los tags: no la dejes en el repositorio."""
import json, random, sqlite3, sys, uuid
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path.cwd()))
sys.path.insert(0, str(Path.cwd().parent / "tools/golden"))
import engine_cases as ec
from tagbot import functions as f

db = sqlite3.connect(f"file:{sys.argv[1]}?mode=ro", uri=True)
contents = [row[0] for row in db.execute("SELECT content FROM tags WHERE alias_of IS NULL ORDER BY id")]
unique = list(dict.fromkeys(contents))
with patch.object(f, "datetime", ec.Clock), patch.object(f.time, "time", lambda: ec.NOW), patch.object(
    uuid, "uuid4", lambda: uuid.UUID(int=random.getrandbits(128), version=4)
):
    rows = [ec.render(source) for source in unique]
json.dump(
    dict(context=ec.CTX, arguments=ec.ARGS, seed=ec.SEED, now=ec.NOW, child=ec.CHILD, cases=rows),
    open(sys.argv[2], "w"),
    ensure_ascii=False,
)
plain = sum("{" not in s for s in unique)
attach = sum(s.startswith("{attach:") and s.count("{") == 1 for s in unique)
errors = sum("error" in r[1] for r in rows)
print(f"{len(contents)} tags, {len(unique)} contenidos distintos: {plain} texto, {attach} solo adjunto, {errors} con error en Python")
