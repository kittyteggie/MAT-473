"""Diferenciales y prueba de ida y vuelta de tagbot/web/store.py con SQLite real."""

import json
import sqlite3
import sys
from dataclasses import asdict
from datetime import UTC, datetime, timedelta
from pathlib import Path
from timeit import repeat

sys.path.insert(0, str(Path.cwd()))
from tagbot import storage
from tagbot.__main__ import ConfigError, web_settings
from tagbot.errors import TagError
from tagbot.web import store

OUT = Path(__file__).resolve().parents[2] / "crates/tagbot-web/tests/golden"
G, A, B, C = (
    "111111111111111111",
    "222222222222222222",
    "333333333333333333",
    str(2**64 - 1),
)
START = datetime(2026, 5, 4, 18, 0, 0, 123000, tzinfo=UTC)
clock = START
realtime = store.utcnow
store.utcnow = lambda: clock
storage.now = lambda: clock.isoformat()


def seed(path):
    bot = storage.Store(path)
    db = bot.db
    names = [
        "uno",
        "dos",
        "canción",
        "piñata",
        "100%_\\",
        "Straße",
        "gato",
        "gato bebé",
        "mi gato",
        "é",
        "مرحبا",
        "😂",
        "privado",
        "atajo",
        "otro",
        "archivo",
        "uno más",
    ]
    for i, name in enumerate(names):
        content = [
            "el gato dormilón",
            "otra cosa",
            "mira un gato",
            "🇵🇪 café",
            "hola %_\\",
        ][i % 5]
        created = (START - timedelta(seconds=5000 - i)).isoformat()
        owner = "legacy" if i == 15 else [A, B, C][i % 3]
        db.execute(
            "INSERT INTO tags(id,guild_id,name,name_key,content,owner_id,created,uses,nsfw,alias_of,edited) "
            "VALUES(?,?,?,?,?,?,?,?,?,?,?)",
            (
                f"t{i}",
                "42" if i == 14 else G,
                name,
                name.casefold(),
                content,
                owner,
                created,
                i * 2,
                i == 12,
                "t0" if i == 13 else None,
                "" if i == 16 else None,
            ),
        )
    db.commit()
    for i, who, value in [
        (0, B, 1),
        (0, C, 1),
        (1, A, 1),
        (2, B, -1),
        (3, A, 1),
        (5, A, -1),
        (7, C, 1),
        (10, A, 1),
        (12, A, 1),
        (13, A, 1),
    ]:
        bot.vote(G, f"t{i}", who, value)
        with db:
            db.execute(
                "UPDATE tag_votes SET created=? WHERE tag_id=? AND user_id=?",
                ((START - timedelta(seconds=i + 100)).isoformat(), f"t{i}", who),
            )
    return bot


def schema(db):
    return "PRAGMA foreign_keys=ON;\n" + "".join(
        row[0] + ";\n"
        for row in db.execute(
            "SELECT sql FROM sqlite_master WHERE tbl_name IN ('tags','tag_votes') AND sql IS NOT NULL"
        )
    )


def generate():
    global clock
    bot = seed(":memory:")
    db = bot.db
    sql = schema(db)
    inserts = "\n".join(
        x
        for x in db.iterdump()
        if x.startswith(('INSERT INTO "tags"', 'INSERT INTO "tag_votes"'))
    )
    web = store.WebStore(db)
    calls, tokens = [], {}

    def call(method, *args, **kw):
        step = [method, args, kw]
        real = [tokens.get(a, a) if isinstance(a, str) else a for a in args]
        try:
            if method == "advance":
                global clock
                clock += timedelta(seconds=args[0])
                result = clock.isoformat()
            elif method == "scalar":
                result = db.execute(*args).fetchone()[0]
            elif method == "is_after":
                result = store.is_after(args[0], clock)
            elif method == "sql":
                with db:
                    db.execute(*args)
                result = None
            else:
                if method == "index_postpone":
                    real[-1] = timedelta(seconds=real[-1])
                actual = kw.copy()
                if "again" in actual:
                    actual["again"] = timedelta(seconds=kw["again"])
                result = getattr(web, method)(*real, **actual)
                if method in ("create_login", "create_session"):
                    alias = f"$token{len(tokens)}"
                    tokens[alias] = result
                    result = alias
                if isinstance(result, set):
                    result = sorted(result)
                if isinstance(result, datetime):
                    result = result.isoformat()
        except (TagError, sqlite3.IntegrityError) as exc:
            result = {"error": str(exc)}
        calls.append([*step, result])
        return result

    for value in [
        "1999-01-01T00:00:00Z",
        "2026-05-04T18:00:00.123000+00:00",
        "2026-05-04T18:00:00.123001+00:00",
        "2026-05-04T18:00:00.1230009+00:00",
        "2026-05-04T18:00:01+00:00",
        "2026-05-04 12:00:00-07:00",
        "",
        "error",
    ]:
        call("is_after", value)
    for bad in ("", "sin sesión", "🔥"):
        for method in (
            "redeem_login",
            "session",
            "session_info",
            "renew_session",
            "end_session",
        ):
            call(method, bad)
    login = call("create_login", G, C)
    call("scalar", "SELECT expires FROM web_logins")
    call("advance", 600)
    call("redeem_login", login)
    call("redeem_login", login)
    login = call("create_login", G, B)
    call("advance", 601)
    call("redeem_login", login)
    token = call("create_session", G, C)
    call("session", token)
    call("scalar", "SELECT created || char(10) || expires FROM web_sessions")
    call("advance", 86400)
    call("session_info", token)
    call("advance", 1)
    call("session_info", token)
    call("renew_session", token)
    call("session_info", token)
    call("advance", 30 * 86400)
    call("session_info", token)
    call("advance", 1)
    call("session", token)
    call("end_session", token)
    call("advance", int((START - clock).total_seconds()))
    for g, who in [(G, A), (G, A), (G, B), ("42", A)]:
        call("create_session", g, who)
    link = call("create_login", G, A)
    call("totals", G)
    call("end_sessions", G, A)
    call("redeem_login", link)
    call("end_sessions", G, A)
    call("session", "$token5")
    call("session", "$token6")

    call("index_missing", G, 3)
    call("index_due", G, 50)
    for i in range(17):
        tag_id = f"t{i}"
        ts = db.execute(
            "SELECT COALESCE(edited,created) FROM tags WHERE id=?", (tag_id,)
        ).fetchone()[0]
        if i == 0:
            call("index_put", tag_id, ts, "dead", content="otra versión")
            call("index_get", tag_id)
        if i == 11:
            continue
        kind = (["text", "image", "text"] + list(store.KINDS) + ["text"] * 6)[i]
        call(
            "index_put",
            tag_id,
            ts,
            "dead" if i == 9 else "ok",
            kind=kind,
            thumb=(
                "🐱" * 1002 if i == 4 else f"https://img/{i}" if kind == "image" else ""
            ),
            count=i,
            reason="é" * 203 if i == 4 else "",
            verified=i % 2 == 1,
            fails=i % 3,
            again=i - 6,
        )
        call("index_get", tag_id)
    call("index_summary", G)
    call("index_due", G, 50)
    call("index_missing", G, 500)
    call("index_postpone", "t16", "", 0)
    call("index_postpone", "t16", "viejo", 3600)
    call("index_due", G, 5)
    call("sql", "UPDATE tags SET content='nuevo' WHERE id='t16'")
    call("index_put", "t16", "", "dead", content="anterior")
    call("index_get", "t16")
    call("index_drop", "t16")
    call(
        "sql",
        "INSERT INTO web_index(tag_id,stamp,status,checked,next) VALUES ('gone','','dead','','')",
    )
    call("index_prune")
    call("index_get", "gone")

    for mode in ("new", "top", "uses", "unknown"):
        for query in (
            "",
            "GATO",
            "uno",
            "ß",
            "%",
            "_",
            "\\",
            "ا",
            "é",
            "🔥",
            "DORMILÓN",
            "🎶",
        ):
            for offset, limit in ((0, 20), (1, 2), (15, 0), (-1, -1)):
                call("feed", G, mode, query=query, offset=offset, limit=limit)
        for kind in (*store.KINDS, "invalid", ""):
            call("feed", G, mode, kind=kind, owner_id=A)
    for g in (G, "42", "99"):
        call("deck", g)
        call("tag", g, "t0", B)
        call("stats", g)
        call("creators", g, 30)
        call("profile", g, A)
        call("kinds", g)
        call("kinds", g, C)
        call("guess_owners", g, 1)
        call("guess_owners", g, 3)
        call("known_people", g)

    for who in (A, B, C):
        for on in (True, True, False, False, True):
            call("follow", G, who, A, on)
            call("follow_info", G, A, who)
        call("followed_ids", G, who)
    call("scalar", "SELECT created FROM web_follows LIMIT 1")
    for emoji in (*store.REACTIONS, "❤", "👍", ""):
        for who in (A, C, B, B):
            call("react", G, "t0", who, emoji)
        call("reactions", "t0", A)
    call("view", G, "t1", A)
    call("view", G, "t1", A)
    call("view", G, "t1", C)
    call("views", "t1")
    call("scalar", "SELECT day FROM web_views LIMIT 1")
    call("seen_ids", G, A)
    call("create_collection", G, A, "\x1c\t ")
    collection = call("create_collection", G, A, "   lo\x1f mejor \n" + "🤯" * 70)
    for tag in ("t0", "t1", "t3", "t5", "t9", "t12", "missing", "t3", "t3"):
        call("advance", 1)
        call("toggle_item", collection, tag)
        call("has_item", collection, tag)
        call("collection_cover", collection)
    call("scalar", "SELECT added FROM web_collection_items WHERE tag_id='t3'")
    call("collections", G, A)
    call("collections", G, A, "t0")
    call("collection", G, collection)
    call("collection", "42", collection)
    for ids in ([], ["none"], ["t1", "t0", "t0", "none", "t14", "t12", "t15", "t11"]):
        call("tags", G, ids, C)
        call("tags", G, ids, A)
        call("saved_ids", G, A, ids)
    for kind in ("text", "image", "xxx", ""):
        for offset, limit in ((0, 50), (1, 2), (2, 0), (99, 1)):
            call("liked_feed", G, A, offset, limit, kind)
            call("following_feed", G, B, offset, limit, kind)
            call("collection_feed", collection, offset, limit, kind)
            call("trending", G, 7, limit, offset, kind)
    call("delete_collection", collection)
    call("has_item", collection, "t0")
    call("collections", G, A)
    for i in range(51):
        call("create_collection", G, C, f"Colección {i}")
    for i in range(501):
        call("toggle_item", 2, f"item{i}")
    call("toggle_item", 2, "item0")
    call("toggle_item", 2, "item500")

    for text in (
        "",
        "\x1f",
        " 🔥" + "a" * 500,
        "🌱" * 500,
        " \n¡Hola!\x1c",
        "عربي",
        "á",
        "👨‍👩‍👧‍👦",
    ):
        call("add_comment", G, "t0", B, text)
    call("comment", 1)
    call("delete_comment", 1)
    call("comment", 1)
    call("comment_count", G, B)
    for limit in (0, 2, 200, -1):
        call("comments", "t0", limit)
    call("add_comment", G, "t1", C, f"hola <@{A}>")
    call("add_comment", G, "t0", A, "¡gracias!")
    call("add_comment", G, "t12", B, "oculto")
    call("activity", G, A, 60)
    call("activity_seen", G, A)
    call("unread", G, A)
    last = clock.isoformat()
    call("advance", 2)
    call("add_comment", G, "t0", B, "llegó después")
    for until in [
        last,
        "2000-01-01T00:00:00Z",
        "2999-01-01T00:00:00+00:00",
        "basura",
        "",
    ]:
        call("mark_read", G, A, until)
        call("activity_seen", G, A)
        call("unread", G, A)
    call("set_pref", G, B, "activity_seen", "roto")
    call("activity_seen", G, B)
    call("mark_read", G, B, "2026-05-04T12:00:00.009000-05:00")
    call("pref", G, B, "activity_seen", "")
    for i in range(201):
        call("add_comment", G, "t0", C, f"comentario {i}")
    call("unread", G, A)
    call("activity", G, A, 3)
    call("known_people", G)
    call("totals", G)
    call("pref", G, A, "notify_votes", "on")
    call("set_pref", G, A, "notify_votes", "off")
    call("pref", G, A, "notify_votes", "on")
    for i in (1, 5, 5, 10, 1):
        call("milestone", "t0", i)
        call("award", G, f"2026-W{i}", A, "t0")
        call("awards", G, A)
    for who in (A, B, C):
        call("guess_stats", G, who)
        for correct in (True, False, True, True, True, False, True, who == B):
            call("guess_result", G, who, correct)
        call("guess_stats", G, who)
    call("guess_top", G, 20)
    call("guess_top", G, 1)
    for path in ("gato.jpg", "🌱.mp4", "gato.jpg"):
        call("add_upload", path, G, B, 1234567890)
        call("upload_usage", G, B)
    call("advance", 86400)
    call("upload_usage", G, B)
    call("view", G, "t1", A)
    call("views", "t1")
    call("add_comment", G, "t0", C, "justo un día")
    call("advance", 1)
    call("add_comment", G, "t0", C, "día nuevo")
    call("advance", 61 * 86400)
    call("activity", G, A, 60)
    call("trending", G, 7, 50, 0, "")
    for n in (0, 119, 120, 299, 300, 301, 2000):
        key = "猫" * n
        call(
            "save_unfurl",
            key,
            [
                {
                    "url": "https://mika.onl/ã",
                    "type": "image",
                    "nested": [3.1, False, None],
                }
            ],
            clock.timestamp() + 1,
        )
        call("unfurl", key)
        call("unfurl", key + "x")
        call("advance", 1)
        call("unfurl", key)
        call("prune_unfurl")
        call("drop_unfurl", key)
    call(
        "save_unfurl",
        "bytes",
        {"á": "✔\n", "nested": [1.0, 1e-8, 1e20, False, None, {"a": "🎞️"}]},
        9e12,
    )
    call("scalar", "SELECT value FROM web_unfurl WHERE key='bytes'")
    call("sql", "INSERT INTO web_unfurl VALUES ('mala','{',9e12)")
    call("unfurl", "mala")
    call("advance", 1)
    call("prune_unfurl")
    methods = {
        name
        for name, method in vars(store.WebStore).items()
        if callable(method) and not name.startswith("_")
    }
    assert not methods - {s[0] for s in calls}
    configs = []
    for env in [
        {},
        {
            "WEB": "yes",
            "WEB_HOST": " x ",
            "WEB_GUILD_ID": C,
            "WEB_PORT": "65535",
            "WEB_URL": " http://localhost/// ",
        },
        {"WEB": "No", "WEB_HOST": " ", "WEB_GUILD_ID": ""},
        {"WEB_URL": "ftp://mika.onl"},
        *({"WEB_PORT": v} for v in ["", " ", "0", "1", "65536", "no"]),
        *({"WEB_GUILD_ID": v} for v in ["0", "²", str(2**64), " 123 "]),
    ]:
        for fallback in (None, 42):
            try:
                result = asdict(web_settings(env, fallback))
            except ConfigError as exc:
                result = {"error": str(exc)}
            configs.append([env, fallback, result])
    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / "schema.sql").write_text(sql)
    # Un paso por línea para poder revisar cambios en el corpus.
    header = json.dumps(
        dict(start=START.isoformat(), inserts=inserts, settings=configs),
        ensure_ascii=False,
    )
    lines = ",\n".join(
        json.dumps(step, ensure_ascii=False, separators=(",", ":")) for step in calls
    )
    (OUT / "web_store.json").write_text(
        header[:-1] + ', "calls":[\n' + lines + "\n]}\n"
    )
    print(
        len(calls), "pasos,", len(configs), "configuraciones,", len(methods), "métodos"
    )


def cross(path, rust_tokens):
    assert (OUT.parents[1] / "src/store/schema.sql").read_text() == store.SCHEMA
    if not rust_tokens:
        bot = seed(path)
        web = store.WebStore(bot.db)
        web.add_comment(G, "t0", C, "desde Python")
        web.save_unfurl("💀" * 301, ["vista"], 9e12)
        print(web.create_login(G, C), web.create_session(G, A))
    else:
        bot = storage.Store(path)
        web = store.WebStore(bot.db)
        login, session = rust_tokens
        assert web.redeem_login(login) == (G, A) and web.redeem_login(login) is None
        assert web.session_info(session) == (G, C, False)
        assert web.comments("t0")[1]["content"] == "desde Rust"
        assert web.comments("t0")[1]["created"] == START.isoformat()
        assert web.unfurl("💀" * 301) == (9e12, ["desde Rust"])
        assert web.index_get("t0")["kind"] == "text"
        assert web.tags(G, ["t0"], A)[0]["reacted"] == ["🔥"]
        assert web.collections(G, A)[0]["size"] == 1
        assert web.unread(G, A) == 2
        assert bot.db.execute("PRAGMA integrity_check").fetchone()[0] == "ok"
        assert not bot.db.execute("PRAGMA foreign_key_check").fetchall()
    bot.close()


def bench():
    store.utcnow = realtime
    bot = storage.Store(":memory:")
    web = store.WebStore(bot.db)
    bot.db.executescript((OUT / "bench.sql").read_text())
    ids = web.feed("1", "new")
    session = web.create_session("1", "7")
    for name, fn, n in [
        ("session_info", lambda: web.session_info(session), 10000),
        ("feed/new", lambda: web.feed("1", "new"), 100),
        ("feed/top", lambda: web.feed("1", "top"), 100),
        ("tags/20", lambda: web.tags("1", ids, "7"), 500),
    ]:
        print(name, sorted(repeat(fn, number=n, repeat=5))[2] * 1e6 / n, "µs")
    bot.close()


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "--cross":
        cross(sys.argv[2], sys.argv[3:])
    elif sys.argv[1:] == ["--bench"]:
        bench()
    else:
        generate()
