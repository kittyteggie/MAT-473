"""Comprueba la vuelta a Python con el fichero creado por la prueba Rust."""
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from core_store import OUT, snapshot, normalize, storage, import_tags


def raw(data):
    ids = [row[0] for row in data["tags"]] + [row[2] for row in data["tag_trash"]]
    return normalize(data, ids)


def verify(path):
    db = storage.Store(str(path))
    golden = json.loads((OUT / "core.json").read_text())
    assert raw(snapshot(db.db)) == raw(golden["database"])
    assert db.db.execute("PRAGMA integrity_check").fetchone()[0] == "ok"
    assert not db.db.execute("PRAGMA foreign_key_check").fetchall()
    tag = db.resolve(db.get("1", "alias"))
    assert tag["name"] == "Saludo"
    assert db.variable(tag["id"], "user", "10", "get", "2") == "🙂"
    db.edit("1", "Saludo", "Python tras Rust", "20", False)
    db.undelete("1", "otro", "10", False)
    assert db.resolve(db.get("1", "otro"))["content"] == "Python tras Rust"
    assert db.tegc_transfer(1, 11, 10, 1)
    assert import_tags(db, db.export(51), "88", "10").created == 2
    db.close()
    db = storage.Store(str(path))
    assert db.get("1", "Saludo")["content"] == "Python tras Rust"
    assert db.resolve(db.get("88", "hola"))["name"] == "saludo"
    db.close()
    print("Rust → Python: esquema, todas las tablas, integridad, escrituras y reapertura correctos")


if __name__ == "__main__":
    root = Path(__file__).resolve().parents[2]
    with TemporaryDirectory() as tmp:
        path = Path(tmp) / "rust.sqlite3"
        subprocess.run(["cargo", "test", "-p", "tagbot-core", "--test", "golden", "replay_python"],
                       cwd=root, check=True, env={**os.environ, "CARGO_TARGET_DIR": str(root / "target-core"),
                                                   "TAGBOT_CORE_TEST_OUTPUT": str(path)})
        verify(path)
