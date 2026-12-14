"""Guiones diferenciales y base de referencia de tagbot/storage.py e importer.py."""
import dataclasses
import inspect
import json
from datetime import UTC, datetime
from pathlib import Path
import shutil
import sys
import random
import uuid
from unittest.mock import patch
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path.cwd()))
from tagbot import storage
from tagbot.errors import TagError
from tagbot.importer import import_tags

OUT = Path(__file__).resolve().parents[2] / "crates/tagbot-core/tests/golden"


class Clock(datetime):
    instant = datetime(2026, 1, 2, 3, 4, 5, tzinfo=UTC)

    @classmethod
    def now(cls, tz=None):
        return cls.instant.astimezone(tz)


def normalize(value, ids):
    if isinstance(value, (tuple, list)):
        return [normalize(v, ids) for v in value]
    if isinstance(value, dict):
        result = {}
        for key, sub in value.items():
            if key in ("guild_id", "user_id", "editor_id", "banned_by", "locked_by", "added_by", "deleted_by"):
                sub = int(sub)
            elif key in ("nsfw", "locked", "bought", "imported") and "tags" not in value:
                sub = bool(sub)
            elif key in ("cost", "guild_cost", "boost_until"):
                sub = float(sub)
            result[key] = normalize(sub, ids)
        return result
    if isinstance(value, str):
        for i, uid in enumerate(ids):
            value = value.replace(uid, f"$uuid{i}")
    return value


def snapshot(db):
    names = [r[0] for r in db.execute("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")]
    result = {"schema": [list(r) for r in db.execute("SELECT type,name,sql FROM sqlite_master ORDER BY type,name")]}
    for name in names:
        result[name] = [list(r) for r in db.execute(f'SELECT * FROM "{name}" ORDER BY rowid')]
    return result


def generate(directory):
    storage.datetime = Clock
    path = directory / "python.sqlite3"
    store = storage.Store(str(path))
    cases, ids = [], []

    def guard(g, u):
        if u == 66:
            raise TagError("Con uwulock no puedes crear ni cambiar tags.")

    store.write_guard = guard

    def run(method, *args):
        if method == "clock":
            Clock.instant = datetime.fromisoformat(args[0])
        if method == "import":
            report = import_tags(store, args[0].encode(), args[1], args[2], replace=args[3])
            return {**dataclasses.asdict(report), "summary": report.summary()}
        if method == "transaction":
            with store.transaction():
                store.tegc_add(1, 10, 3, "transacción")
                with store.transaction():
                    store.tegc_spend(1, 10, 1, "pago")
                if args[0]:
                    raise TagError("cancelado")
            return None
        if method == "clock":
            return None
        if method == "backup":
            target = store.backup(directory / "backups", args[0])
            return target.name if target else None
        if method == "tegc_set":
            return store.tegc_set(*args[:2], **args[2])
        if method == "used":
            return store.used(*(store.get(1, name) for name in args))
        if method == "export":
            return store.export(*args).decode()
        args = list(args)
        if method in ("chain", "resolve", "require_edit"):
            args[0] = store.get(1, args[0])
        for i, arg in enumerate(args):
            if isinstance(arg, str) and arg.startswith("$id:"):
                args[i] = store.get(1, arg[4:])["id"]
        fn = getattr(store, method)
        return fn(**dict(zip(inspect.signature(fn).parameters, args, strict=True)))

    def call(method, *args):
        try:
            result = run(method, *args)
            if method in ("create", "copy", "import"):
                for row in store.db.execute("SELECT id FROM tags ORDER BY rowid"):
                    if row[0] not in ids:
                        ids.append(row[0])
            expected = normalize(result, ids)
        except (TagError, ValueError) as error:
            expected = {"error": str(error)}
        cases.append([method, args, expected])

    call("clock", Clock.instant.isoformat())
    for name in ["", "   ", "a\nb", "a\x00b", "🦊"*65, " \x1cHola\x1d ", "hola",
                 "Straße", "שָׁלוֹם", "a\u0301", "👩‍💻", "Μάϊος", "İẞ", "ﬃ", "🦊"*64]:
        call("create", 1, name, f"¡Hola! 100% _ {name}", 10, None, False)
    call("create", 1, "mal", "", 10, "missing", False)
    call("create", 1, "alias", "", 10, "$id:Hola", True)
    call("create", 1, "otro", "", 10, "$id:alias", False)
    call("create", 2, "Hola", "otros", 2**64-1, None, True)
    call("guard", 1, 66)
    call("guard", 1, 10)
    call("get", 1, " STRASSE ")
    call("get", 2, "no existe")
    call("get_id", 1, "$id:Hola")
    call("get_id", 1, "missing")
    call("chain", "otro")
    call("resolve", "otro")
    call("require_edit", "Hola", 55, False)
    call("require_edit", "Hola", 55, True)
    call("alias_count", "$id:Hola")
    call("copy", 1, "otro", "copia", 55)
    call("remove", 1, "Hola", 10, False)
    call("restore", 1, "Hola", 1, 10, False)
    call("history", 1, "alias")
    call("edit", 1, "alias", "x", 10, False)
    call("append", 1, "alias", "x", 10, False)
    for op in ["edit", "append", "rename"]:
        call(op, 1, "Hola", "bloqueado", 66, True)
    call("create", 1, "prohibido", "x", 66, None, False)
    call("restore", 1, "Hola", 1, 66, True)
    call("clock", "2026-01-02T03:04:05.012300+00:00")
    for i in range(16):
        call("edit", 1, "Hola", f"¡Qué tal! {i}", 10, False)
    call("append", 1, "Hola", "otra línea\n", 10, False)
    call("append", 1, "Hola", "final", 10, False)
    call("history", 1, "Hola")
    call("restore", 1, "Hola", 0, 10, False)
    call("restore", 1, "Hola", 2, 10, False)
    call("set_locked", 1, "Hola", True)
    call("set_nsfw", 1, "Hola", True, 10, False)
    call("set_nsfw", 1, "Hola", True, 1, True)
    call("set_locked", 1, "Hola", False)
    call("transfer", 1, "Hola", 20, 10, False)
    call("rename", 1, "Hola", "copia", 20, False)
    call("rename", 1, "Hola", "Saludo", 20, False)
    call("used", "Saludo", "Saludo", "alias")
    for query in ["", "strasse", "İ", "💻", "qué", "Σ", "a\u0301", "%", "_", "🦊", "ﬃ"]:
        for flag in (True, False):
            call("listing", 1, query, 3 if flag else None, None if flag else 10, flag)
            call("search_tags", 1, query, flag, 8)
        call("find", 1, query, 7)
    for op in ["all", "guess_candidates", "stats", "export"]:
        call(op, 1)
    for op in ["recent", "top", "guess_top"]:
        call(op, 1, 10)
    for flag in [True, False]:
        call("shuffle_names", 1, flag)
        for value in [1, 1, -1, 0, 1]:
            call("vote", 1, "$id:Saludo", int(flag), value)
            call("vote_summary", "$id:Saludo", int(flag))
        call("vote", 1, "$id:Straße", int(flag), -1)
        call("vote_ranking", 1, flag, flag)
        call("guess_record", 1, 10, flag)
    call("guess_stats", 1, 10)
    call("guess_top", 1, 10)
    for scope, action, key, value in [("x","get","x",None),("user","set","__a","x"),
            ("user","set","a",None),("user","other","x",None),("user","get","a",None),
            *(("user","set",str(i),"🙂") for i in range(6)),("user","set","1","nuevo"),
            ("user","variables","",None),("user","delete","1",None),("user","get","2",None)]:
        call("variable", "$id:Saludo", scope, 10, action, key, value)
    call("undelete", 1, "ausente", 10, False)
    call("remove", 1, "otro", 10, False)
    call("remove", 1, "alias", 10, False)
    call("undelete", 1, "otro", 10, False)
    call("undelete", 1, "alias", 11, False)
    call("undelete", 1, "alias", 10, False)
    call("trash", 1, 25)
    call("setting", 1, "chat", "on")
    call("set_setting", 1, "chat", "off")
    call("setting", 1, "chat", "on")
    call("state", "foo", "bar")
    call("set_state", "foo", "valor")
    call("state", "foo", "bar")
    call("chat_summary", 1, 7)
    for user in [10, 11, 10]:
        for prefix in ["agent", "image", "chat"]:
            call(prefix+"_today", 1, user)
        call("chat_record", 1, user, 2, 500, .25, 1)
        call("image_record", 1, user, 1, 2, .125)
        call("agent_record", 1, user, 2, .5)
    call("image_record", 1, 10, -5, -5, -2.)
    call("agent_record", 1, 10, -10, -2.)
    call("chat_summary", 1, 7)
    call("chat_cost_today", 1)
    call("agent_session", 1, 10)
    call("agent_session_set", 1, 10, "sess")
    for cost in [.75, .25]:
        call("agent_session_touch", 1, 10, cost)
        call("agent_session", 1, 10)
    call("agent_session_clear", 1, 10)
    call("agent_session_clear", 1, 10)
    call("agent_session_set", 1, 10, "persistente")
    for i in range(24):
        call("memory_add", 1, 10, f"pregunta {i}", "respuesta", 20)
        call("fact_add", 1, 10, f"le gusta {i}", 12)
    call("memory_recent", 1, 10, 3)
    call("facts", 1, 10)
    call("fact_remove", 1, 10, "le gusta 20")
    call("fact_add", 1, 10, "LE GUSTA 23", 25)
    call("exchanges_clear", 1, 10)
    call("memory_clear", 1, 10)
    call("memory_add", 1, 11, "¿hola?", "hola", 5)
    call("fact_add", 1, 11, "mañana", 25)
    for mid in [123, 2**64-1]:
        call("agent_message_add", mid, 1, 10, 14)
        call("chat_message_add", mid, "otra respuesta", 14)
        call("agent_message", mid)
        call("chat_message", mid)
        if mid == 123:
            call("clock", "2026-01-20T03:04:05.000001+00:00")
    call("agent_message", 123)
    call("chat_message", 123)
    for op in ["chat_today","image_today","agent_today","tegc"]:
        call(op, 1, 10)
    for u in [10, 11, 10]:
        call("ai_ban", u, 1, "🐈"*310 if u==10 else "spam")
        call("ai_banned", u)
        call("bot_admin_add", u, 1)
        call("bot_admin", u)
        call("uwu_lock", 1, u, 1, None, "mock", True)
        call("uwu_locks", 1)
    call("ai_bans")
    call("bot_admins")
    call("ai_unban", 10)
    call("bot_admin_remove", 10)
    call("uwu_unlock", 1, 10)
    call("uwu_locks", None)
    for i in range(30):
        call("tegc_message", 1, 10, "2026-01-20", i%3, 20)
        call("tegc_today", 1, 10, "2026-01-20")
    call("tegc_adjust",1,10,-200,"ajuste")
    call("tegc_add",1,10,200,"ingreso")
    call("tegc_spend",1,10,12,"tienda")
    for amount in [0,-1,80,300]:
        call("tegc_transfer",1,10,11,amount)
    call("tegc_set",1,10,{"title":"Rey","freezes":2,"last_day":"2026-01-20","boost_until":3.5})
    call("tegc_set",1,10,{"hack":1})
    for rollback in [True,False]:
        call("transaction",rollback)
        call("tegc_all",1)
    call("tegc",1,10)
    for i, file in enumerate(sorted(Path("examples").glob("*.json")), 50):
        for replace in (False, False, True):
            call("import", file.read_text(), i, 11, replace)
        call("all", i)
        call("export", i)
    call("get_id",51,"123456789012345678")
    for raw in ["invalid", "null", "[1]", '{"a":3}', r'{"a":"\ud800"}', '{"👍":"👍"}']:
        call("import",raw,99,10,False)
    base = {"name":"a","content":"b","id":1}
    for k,v in [("name",None),("name",""),("name","a\nb"),("content",False),("id",True),("id",""),
                ("user",0),("user",{"id":[]}),("reference_tag",[]),("locked","on"),("nsfw",0),
                ("created",0),("edited",False),("last_used",[]),("uses",True),("uses",2**63),("uses",-1)]:
        call("import",json.dumps([{**base,k:v}]),99,10,False)
    for data in [[base,base],[base,{**base,"name":"b"}],[{"name":"b"}],
                 [{"name":"b","reference_tag":{"id":False}}],
                 [{"name":"b","reference_tag":{"content":"x","nsfw":1}}],
                 [{"name":"x","reference_tag":{"name":"y"}},{"name":"y","reference_tag":{"name":"x"}}],
                 [{"name":"hijo","reference_tag":{"name":"a"}},{"name":"a","reference_tag":{"id":"ausente"}}],
                 [{"name":"ext","reference_tag":{"content":"externo","nsfw":True}}],
                 [{**base,"user":{"id":"autor antiguo"},"extra":[1.0,1e-8,"☀️"]}],
                 [{**base,"name":"otro"}],[{"name":"alias","reference_tag":{"name":" A "}}]]:
        call("import",json.dumps(data,ensure_ascii=False),99,10,False)
    # El límite de la cadena permite 50 enlaces, pero no 51.
    chain = [{"name":"raíz", "content":"destino"}]
    for i in range(51):
        chain.append({"name":f"paso{i}", "reference_tag":{"name":chain[-1]["name"]}})
    call("import", json.dumps(chain), 98, 10, False)
    call("all", 98)
    call("import", json.dumps(chain[:-1]), 98, 10, False)
    call("get", 98, "paso49")
    call("all",99)
    call("export",99)
    call("backup",0)
    call("backup",2)
    database = snapshot(store.db)
    call("close")
    public = {n for n, f in inspect.getmembers(storage.Store, inspect.isfunction) if not n.startswith("_")}
    assert public <= {c[0] for c in cases}
    assert all(database.values())
    shutil.copyfile(path, OUT / path.name)
    (OUT/"core.json").write_text(json.dumps({"cases":cases,"database":database},ensure_ascii=False,indent=1)+"\n")
    print(f"{len(cases)} casos, {len(public)} métodos, {len(database)-1} tablas")


if __name__ == "__main__":
    # La normalización comprueba las referencias; la semilla hace reproducible la base binaria.
    rng = random.Random(15002)
    def new_id():
        return uuid.UUID(int=rng.getrandbits(128), version=4)

    with TemporaryDirectory() as tmp, patch.object(uuid, "uuid4", new_id):
        generate(Path(tmp))
