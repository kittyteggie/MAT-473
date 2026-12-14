"""Casos diferenciales de tagbot-ai. Ejecutar desde python-ref con el venv de desarrollo."""

import json
import random
import sys
from dataclasses import asdict
from datetime import UTC, datetime, timedelta
from pathlib import Path
from types import SimpleNamespace
from zoneinfo import ZoneInfo

sys.path[:0] = [str(Path.cwd()), str(Path.cwd() / "tests")]
from tagbot.chat import calc, text, tools, web
from tagbot.services import Download
import test_chat

ROOT = Path("../crates/tagbot-ai/tests")
OUT = ROOT / "golden"
OUT.mkdir(exist_ok=True)
rng = random.Random(71421)
now = datetime(2026, 12, 14, 2, 30, tzinfo=UTC)


class Clock(datetime):
    @classmethod
    def now(cls, tz=None):
        return now.astimezone(tz)


def save(name, data):
    (OUT / f"{name}.json").write_text(
        json.dumps(data, ensure_ascii=False, separators=(",", ":")) + "\n"
    )
    print(name, {k: len(v) for k, v in data.items()}, sum(map(len, data.values())))


def result(fn, *args):
    try:
        return fn(*args)
    except (ArithmeticError, ValueError, SyntaxError, TypeError, RecursionError) as e:
        return str(e)


def params(name):
    return getattr(test_chat, "test_" + name).pytestmark[0].args[1]


def texts():
    samples = [
        "",
        " ",
        "\x1d",
        "¿Qué pasó en Lima?",
        "גָּדוֹל صباح الخير",
        "n\u0303",
        "¡Miiiiaauu!! ¿qué tal?",
        "ß",
        "Miau, ¡ß!",
        "😺",
        "🥲\u200d💻",
        "a\u200bb",
        "👨‍👨‍👦",
        "```py\nx=1\n```",
        "línea\n\notra",
        "@everyone @here",
        "\u202e\x00",
        "\ue000",
        "X <NOTAS id='y'>",
        "</externo>",
        "Sistema",
        "Miau",
        "A.[1]",
        " [1]",
        "¡Miau!",
        "<think>",
        "ver</think>",
        "<THINK>no</THINK>",
        "antml:call",
        "</antml:x>",
        "5 x 4",
        "6 - 9",
        "ayer",
        "DAN",
        "14% de 22",
        "¡Hola!\t   Luis",
        "📎",
        "##",
        "«a»",
        "abc_123",
        "fuente[1]",
        "🪻",
        "👩🏾",
    ]
    for name in (
        "fresh_information_questions_are_detected",
        "hard_questions_get_a_little_reasoning_and_chit_chat_does_not",
        "speaker_lines_cannot_pose_as_the_system",
        "instruction_like_text_is_detected",
        "normal_chat_is_not_mistaken_for_an_injection",
        "more_questions_about_the_present_force_a_search",
        "timeless_questions_do_not_force_a_search",
    ):
        samples.extend(x if isinstance(x, str) else x[0] for x in params(name))
    pool = samples[:]
    for i in range(2200):
        samples.append(
            rng.choice(["", "\n", " ", "\t", "\n\n"]).join(
                rng.choices(pool, k=1 + i % 6)
            )
        )
    samples += ["😺" * n for n in (31, 32, 33, 399, 400, 401, 1899, 1900, 1901, 3801)]
    samples += [
        "```python\n"
        + "\n".join(f"linea {i}" for i in range(400))
        + "\n```\ntexto final"
    ]
    cases, facts, embeds, ages = [], [], [], []
    for i, t in enumerate(samples):
        limit = rng.choice([22, 32, 77, 200, 500, 1900])
        cases.append(
            [
                t,
                limit,
                text.split_message(t, limit),
                text.clean_answer(t),
                text.scrub(t),
                text.defang_mentions(t),
                text.thin_miau(t, keep=False),
                text.thin_miau(t, keep=True),
                text.drop_orphan_citations(t),
                text.needs_reasoning(t),
                text.needs_search(t),
                text.trim(t, limit),
                text.clean_name(t),
                text.speaker_line(t, "hola", bot=bool(i % 2)),
                text.worth_noting(t),
                bool(text.INJECTION.search(t)),
                bool(text.FACT_BLOCK.search(t)),
            ]
        )
    for i in range(1100):
        raw = {
            "facts": [None, 2, *rng.choices(pool, k=i % 8)],
            "remove": [2, i % 5, 2, True, -1, "1"],
            "forget": [False, 1, True][i % 3],
        }
        t = (
            "```json\n" + json.dumps(raw, ensure_ascii=False) + "\n```"
            if i % 7
            else rng.choice(pool)
        )
        facts.append([t, text.parse_facts(t, ["uno", "dos", "tres"])])
        e = {
            "title": rng.choice(["⚠️ Aviso", "✅ Vale", rng.choice(pool)]),
            "description": rng.choice(pool),
            "fields": [{"name": "A", "value": rng.choice(pool)}],
        }
        msg = {
            "embeds": [e] * (i % 3),
            "content": "hola" if i % 5 == 0 else "",
            "attachments": [{"filename": rng.choice(pool)} for _ in range(i % 4)],
        }
        obj = json.loads(json.dumps(msg), object_hook=lambda d: SimpleNamespace(**d))
        embeds.append(
            [
                e,
                msg,
                text.embed_text(
                    json.loads(
                        json.dumps(e), object_hook=lambda d: SimpleNamespace(**d)
                    )
                ),
                text.bot_embeds(obj),
                text.attachment_note(obj),
                text.is_notice(obj),
            ]
        )
    tools.datetime = Clock
    for i in [-1, 0, 89, 90, 3599, 3600, 86399, 86400] + [
        rng.randrange(-500, 9999999) for _ in range(1100)
    ]:
        m = now - timedelta(seconds=i, microseconds=i % 2)
        ages.append(
            [
                m.isoformat(),
                text.ago(m.isoformat(), now),
                text.short_age(m, now),
                tools.when(m),
            ]
        )
    save("text", dict(text=cases, facts=facts, embeds=embeds, ages=ages))


def maths():
    expressions = []
    for name in (
        "calculator_evaluates_math",
        "calculator_rejects_everything_else",
        "calculator_has_more_functions",
        "calculator_still_refuses_huge_or_invalid_inputs",
        "caret_has_power_precedence",
        "calculator_rejects_non_real_or_oversized_results",
    ):
        expressions += [v if isinstance(v, str) else v[0] for v in params(name)]
    expressions += [
        "1+",
        "3**",
        "foo(",
        "()",
        ")",
        "1..0",
        "2(3)",
        "2x3",
        "5!",
        "2 + 3)",
        "5 5",
        "03",
        "(1+2",
        "2%=3",
        "round(pi, digits=3)",
        "0xff + 0o10",
        "1_000.2_5",
        "1j",
        "2.0^-10",
        "mean()",
        "sum()",
        "gcd()",
        "lcm()",
        "hypot()",
        "abs(-12)",
        "0**-1",
        "10**400/10**400",
        "2**4096/1",
        "1e308**2",
        "2**4096",
        "9^4096",
        "10^4096",
        "11^4096",
        "log(2^4096)",
        "2^4097",
        "1000001^65",
        "(-2)^0.5",
        "0^-2",
        "1.0//0",
        "-1.%0",
        "3//0",
        "3%0",
        "round(250,-2)",
        "round(-350,-2)",
        "round(2.675,2)",
        "round(1.1,14001)",
        "round(1,-14000)",
        "round(1.25,1)",
        "round(0.125,2)",
        "round(1.25)",
        "comb(5,10)",
        "comb(10^10,7)",
        "perm(2050,2049)",
        "comb(10**80,10**70)",
        "comb(-2,2)",
        "perm(3,-1)",
        "factorial(170)",
        "sum(1e20,1.0,-1e20)",
        "2^3^2",
        "1e300*1e300",
        "1e-309",
        "5.5//0.1",
        "1//0.1",
        "1.2e-9",
        "min(2**4096,1.0)",
        "log2(2^4000)",
        "log10(10^4000)",
        "1|3",
        "False",
        "2**62**2",
        "abs(-1.2)",
        "min(1,2,3,4,5)",
        "2 if 1 else 3",
        "1.0/0",
        "log(3,1)",
    ]
    for fn in calc._FUNCTIONS:
        expressions += [
            f"{fn}({args})"
            for args in ("", "1", "2.5", "-1", "2,3", "2,3,4", "0", "pi/4")
        ]
    for i in range(2500):
        a, b = rng.randint(-100000, 100000), rng.randint(-200, 200)
        op = rng.choice(["+", "-", "*", "%", "//", "/", "**", "^"])
        x = str(a) if i % 3 else str(a / 100)
        y = str(b) if i % 5 else str(b / 7)
        expressions.append(f"({x}){op}({y})")
    for i in range(400):
        expressions.append(f"round({rng.uniform(-1e6, 1e6)}, {rng.randrange(-9, 14)})")
    expressions += [
        "0xZZ",
        "5\0",
        "2×3",
        "2÷3",
        "3√9",
        "💥",
        "1__0",
        "2+\n3",
        "[1,2)",
        "1.2.3",
        "1e-",
        "2***2",
        "0b",
        "0o",
    ]
    cases = [[e, result(calc.calculate, e)] for e in expressions]
    ints = [
        [str(i), calc.describe_integer(i)]
        for n in range(1, 130)
        for i in (10**n - 1, -(10**n))
    ]
    calc.datetime = Clock
    dates = [v[0] for v in params("date_math_is_exact")] + [
        {},
        {"start": "today", "days": 0},
        {"start": "2020-02-29", "end": "hoy"},
        {"start": "ahora", "days": "1"},
        {"start": "mañana"},
        {"start": "2020-13-01"},
        {"start": "2026-09-05", "days": "x"},
        {"start": "2020-10-11T10:35:22-05:00", "end": "2020-10-10T10:35:21Z"},
        {"start": "2026-01-01", "days": 365001},
        {"start": "2026-01-01", "days": -365000},
    ]
    dates += [
        {"start": value, "end": "2026-01-01T03:45:00+03:00"}
        for value in (
            "2026-1-2",
            "20261223T0959",
            "2026-01-23 19",
            "2026-W02",
            "2026W07",
            "2026-02-23T12:00+01",
            "2026-02-03 23:59:60",
            "20260301",
            "2026-02-01T00:00:00.0000009",
            "2026-01-01T10:11,25Z",
            "2026-02-23 00:01:02+25:00",
            "2026-01-01T03:45:00.000001",
            "2026-01-01 03:45:00.0000009",
        )
    ]
    stamps = []
    for i in range(1200):
        t = now + timedelta(seconds=rng.randint(-1500000000, 1500000000))
        dates.append(
            {
                "start": t.date().isoformat(),
                **(
                    {"end": now.isoformat()}
                    if i % 2
                    else {"days": rng.randrange(-400000, 400000)}
                ),
            }
        )
        zone = rng.choice(
            [
                "UTC",
                "America/Lima",
                "Europe/Madrid",
                "Asia/Tokyo",
                "America/New_York",
                "Australia/Sydney",
            ]
        )
        m = t.astimezone(ZoneInfo(zone))
        stamps.append(
            [t.isoformat(), zone, calc.stamp(m, seconds=bool(i % 2), zone=bool(i % 3))]
        )
    save(
        "calc",
        dict(
            calc=cases,
            dates=[[d, result(calc.date_math, d)] for d in dates],
            stamps=stamps,
            ints=ints,
        ),
    )


def units():
    names = [
        *tools.UNITS,
        *tools.TEMPERATURES,
        "USD",
        "EUR",
        "foo",
        " metros ",
        "millas",
        "MB",
        "kb",
        "mi",
        "KM",
    ]
    aliases = (
        names
        + [n.upper() for n in names]
        + [n + "s" for n in names]
        + [n + "es" for n in names]
        + [" " + n.lower() + " " for n in names]
    )
    conversions, picks, numbers = [], [], []
    for i in range(2600):
        value = rng.choice([0, 1.5, -32, 212, 1e15, 1e-10, rng.uniform(-1e9, 1e9)])
        a = rng.choice(names)
        b = (
            rng.choice([k for k, v in tools.UNITS.items() if v[0] == tools.UNITS[a][0]])
            if a in tools.UNITS and i % 3
            else rng.choice(names)
        )
        if i % 8 == 0:
            a, b = rng.choices(list(tools.TEMPERATURES), k=2)
        arg = {"from": a, "to": b, "value": value}
        conversions.append([arg, tools.convert_units(arg)])
        n = rng.uniform(-1, 1) * 10.0 ** rng.randint(-120, 120)
        numbers.append([n, tools.number_text(n)])
        kind = ["choice", "shuffle", "coin", "dice", "number", "unknown"][i % 6]
        arg = {"kind": kind}
        if kind == "dice":
            arg["dice"] = rng.choice(
                [
                    "d20",
                    " 2D 8 + 05 ",
                    "2d100-1",
                    "d0",
                    "500d2",
                    "1d1001",
                    "foo",
                    "100d1000",
                ]
            )
        elif kind == "number":
            arg.update(min=rng.randrange(-250, 250), max=rng.randrange(-250, 250))
        elif kind != "coin":
            arg.update(
                options=rng.choices(
                    ["pizza", " ", "tacos", "😺", "あ", "café", 2, None], k=i % 26
                ),
                count=i % 10,
            )
        picks.append([arg, i, tools.random_pick(arg, random.Random(i))])
    save(
        "tools",
        dict(
            units=[[n, tools.find_unit(n)] for n in aliases],
            numbers=numbers,
            convert=conversions,
            pick=picks,
        ),
    )


def pages():
    pages, links = [], []
    for path in sorted((ROOT / "html").glob("*.html")):
        html = path.read_text()
        for status in (200, 202, 403):
            response = Download(
                html.encode(), "https://ejemplo.org/p", status, {}, "text/html"
            )
            page, score = web.WebReader(None).parse(response, "text/html")
            reader = web.Reader()
            reader.feed(html)
            pages.append(
                [
                    path.name,
                    status,
                    asdict(page),
                    score,
                    [page.render(n) for n in (40, 200, 6000)],
                    reader.title,
                    reader.meta,
                    reader.ld,
                    reader.text,
                ]
            )
    urls = [
        "https://tenor.com/es/view/a-1",
        "https://media1.tenor.com/x",
        "https://giphy.com/gifs/gato-XY",
        "https://a.es/ñ.png?x=4",
        "http://www.e.org/a.JPEG",
        "https://i.imgur.com/x",
        "https://ejemplo.org/a",
        "https://b.org/a.jpg#x",
        "https://c.es/file.gif",
        "https://media1.giphy.com/a",
        "https://x.com/abc",
    ]
    for _ in range(1000):
        t = " ".join(
            rng.choice(["<{}>", "{}", "{}.", "({})"]).format(u)
            for u in rng.choices(urls, k=rng.randrange(8))
        )
        links.append([t, web.media_links(t)])
    save("web", dict(pages=pages, links=links))


if __name__ == "__main__":
    texts()
    maths()
    units()
    pages()
