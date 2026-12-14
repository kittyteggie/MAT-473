"""Resultados reales de uwu.py. Desde python-ref: python -B ../tools/golden/uwu_chat.py."""

import ast
import base64
import json
import os
import random
import re
import sys
import timeit
import unicodedata as ud
from pathlib import Path

sys.path.insert(0, str(Path.cwd()))
from tagbot import uwu as u

assert ud.unidata_version == "15.1.0"
crate = Path("../crates/tagbot-uwu")
golden = crate / "tests/golden"
# Sondas adicionales que no están en el repositorio; sin ellas el corpus sale más corto.
pentest = Path(os.environ.get("UWU_EXTRA_CORPUS", "extra-corpus"))
links = ["https://mika.onl/a", "https://x.com/AbC"]


def literals(path):
    for node in ast.walk(ast.parse(path.read_text())):
        if isinstance(node, ast.Constant) and isinstance(node.value, str):
            yield node.value
        if isinstance(node, ast.BinOp) and isinstance(node.op, (ast.Mult, ast.Add)):
            try:
                a, b = ast.literal_eval(node.left), ast.literal_eval(node.right)
            except (ValueError, TypeError):
                continue
            if isinstance(a, str) and isinstance(b, int) and isinstance(node.op, ast.Mult):
                yield a * b
            if isinstance(a, str) and isinstance(b, str) and isinstance(node.op, ast.Add):
                yield a + b


def tests():
    for name in ("test_uwulock.py", "test_points.py"):
        path = Path("tests", name)
        yield from literals(path)
        for node in ast.walk(ast.parse(path.read_text())):
            if isinstance(node, ast.FunctionDef) and node.name in {
                "test_spanish_sounds",
                "test_disguised_text_does_not_pass",
                "test_every_message_changes_and_ends_in_a_face",
                "test_no_word_gets_through",
                "test_letters_made_of_signs_and_drawings",
            }:
                dump(node.name, ast.literal_eval(node.decorator_list[0].args[1]))
    yield "hola amigo, ¿cómo estás? yo bien. la verdad es que mañana vamos a la playa. " * 4
    yield " ".join(f"<:e{n}x:{n}>" for n in range(8))
    yield "<@12> <#3> <t:1700000000:R> <id:guide> <id:linked-roles> <:hola_libre:99> https://discord.com/channels/1/2/3"
    yield (
        "mira <@123> <@&4> <#45> <a:baila:999> <:sol:1> <t:1700000000:R> :fire: @everyone https://ex.com/rr?l=1 <https://lol.com> "
        "`rl` ```\nperro\n```"
        " (https://x.com/lol) [link largo](https://x.com/lol)"
    )
    for link in ("https://tenor.com/view/hola-soy-libre-gif-1", "HTTPS://hola.soy/libre?no=si"):
        yield f"mira {link}, jaja"


def probes():
    yield from [
        "ja" * 2000,
        "!" * 4000,
        "$" * 4000,
        "x" * 1970 + "https://ejemplo.com/hola",
        "https://a.test/a_b_",
        "HTTPS://example.org/privado.png",
        "y https://youtu.be/abc",
    ]
    if not pentest.is_dir():
        return
    for name in ("probes", "boundaries"):
        data = json.loads((pentest / f"texto/{name}.json").read_text())
        for row in (data["messages"] if name == "boundaries" else data).values():
            yield row["text"]
    for name in ("spanish", "sweep", "seeds"):
        for line in (pentest / f"texto/{name}.jsonl").read_text().splitlines():
            yield json.loads(line)["text"]
    for path in sorted((pentest / "fable").glob("p*.py")):
        yield from literals(path)
    review = (pentest / "revision/REVIEW.md").read_text()
    yield from re.findall(r"^\| `([^`]+)` \|", review, re.M)
    diff = (pentest / "1.50.0.diff").read_text()
    yield from re.findall(r"^\+.*?«([^»\n]+)»", diff, re.M)


def disguises():
    for table in (
        u.CONFUSABLES,
        u.READ_AS,
        u.BRAILLE,
        u.KEEP,
        u.INVISIBLE,
        u.FLIPPED,
        u.LEET,
        u.LEET_SIGNS,
        u.LEET_END,
        u.VOWELS,
        u.U_AFTER,
        dict(u.LEET_MULTI),
    ):
        for glyph in sorted(table):
            yield f"ho{glyph}la"
            yield f"{glyph}0{glyph}4"
    for c in sorted(u.COUNTRIES):
        yield "".join(chr(0x1F1E6 + ord(k) - 65) for k in c)
    for code in u.MORSE:
        yield f".... {code} .-.. .- / ... --- -.--"
    for word in sorted(u.COMMON):
        yield "yos " + word[::-1] + "\naloh"
    for ident in sorted(u.GUIDE):
        yield f"<id:{ident}>"
    for start, end in [
        (0x1F130, 0x1F18A),
        (0x1D400, 0x1D800),
        (0xFF00, 0xFFEF),
        (0x300, 0x370),
        (0x1E030, 0x1E090),
        (0xE0000, 0xE1000),
    ]:
        for n in range(start, end, 16):
            yield "".join("a" + chr(cp) for cp in range(n, n + 16))
    for word in ("hola", "ñandú amigo", "NO LO SÉ", "Miércoles", "salir", "luz", "東京", "a" * 24):
        data = word.encode()
        for sep in ("", " ", "\t", "-", ", ", ".", ":", "\x1c"):
            for fmt in ("08b", "02x", "#04x", "d"):
                yield sep.join(format(n, fmt) for n in data)
        encoded = base64.b64encode(data).decode().rstrip("=")
        for suffix in ("", "=", "==", "===", "?"):
            yield encoded + suffix
    yield from [
        "holla",
        "aloh yos",
        "sÍ_ya",
        "ſİ Sı ſı Nİ tuı",
        "ſİ. HAİ ¡SÍ!",
        "iIıİßſKΣς",
        "hOlA",
        "N LL ñÜ",
        "JAJoJ",
        "JAJOj1",
        "aa$€",
        "İİı LLŉ",
        "lIlIl",
        "aIbIc",
        "105 111 108 97m",
        "a? ?! . ¡sí!",
        "foo???!?!a",
        "qué ???x",
        "??a",
        "??-",
        "e\u0301º",
        "a\u1acf\u0308",
        "\U00011382\U000113c9",
        "١٠٤ ١١١ ١٠٨ ٩٧",
        "🇵🇪🇦🇷",
        "👩🏽‍💻 🏳️‍🌈 1️⃣ 👨‍👩‍👧‍👧",
        "👩‍🔬 ¡hola! 👩‍❤️‍💋‍👨",
        "עברית שלום",
        "مرحبا بكم",
        "吾輩は猫である。",
        "한국어",
        "⿕臺灣",
        "\x1c\x1djaJA\x1e\x1f",
        "a" * 4097,
        "? " * 2100,
    ]


def fuzz():
    rng = random.Random(0xCC3D)
    parts = [
        "hola",
        "HOLAA",
        "yo",
        "SI",
        "jajaja",
        "lo siento",
        "muchísimas gracias",
        "¿qué?",
        "buenas noches",
        "adiós",
        "hermano",
        "idiotas",
        "gatito",
        "wow",
        "buenos días",
        "te adoro",
        "qué rica",
        "perros",
        "comida",
        "profe",
        "papá",
        "mamá",
        "no porfa",
        "vamos",
        "tengo hambre",
        "de nada",
        "callate",
        "en serio",
        "I'm here",
        "thanks",
        "YES",
        "OK",
        "why??",
        "HELLO WORLD",
        "llama",
        "mañana",
        "qUe",
        "güero",
        "sÍ",
        "pewro",
        "h.o.l.a",
        "n o",
        "n:o",
        "no",
        "😂",
        "??",
        "<@123>",
        "<@!123>",
        "<#45>",
        "<@&9>",
        "@here",
        "@everyone",
        "<t:-123:R>",
        "</mi comando:1>",
        "<:a:1>",
        "<:letra_ñ:2>",
        "<:foo:3>",
        "<a:bar:4>",
        "<:b_:5>",
        "<:letter_K:5>",
        "<:ı:1>",
        ":emoji:",
        "<id:customize>",
        "<id:hola>",
        "||spoiler||",
        "**hola**",
        "__x__",
        "> oye\n",
        "[link](<https://x.com/AbC>)",
        "https://mika.onl/a",
        "https://discord.com/channels/@me/1",
        "HTTPS://x.com/AbC",
        "httpſ://foo.org/a",
        "https://ejemplo.pe/¿qué?!)",
        "https://youtu.be/abc",
        "`hola`",
        "```py\nprint('hola')\n```",
    ]
    for _ in range(1800):
        text = "".join(
            rng.choice(parts) + rng.choice(["", " ", " ", "\n", ". ", "? ", "_", "! "])
            for _ in range(rng.randint(1, 9))
        )
        yield text.upper() if rng.random() < 0.2 else text
    for _ in range(3400):
        block = rng.choice(
            [rng.randrange(0, 0xD8), rng.randrange(0xE0, 0x300), rng.randrange(0xE00, 0x1100)]
        )
        abc = [chr(256 * block + rng.randrange(256)) for _ in range(10)]
        abc += list(
            rng.choice(
                [
                    "qruLlñNha¿¡oSIıſİ",
                    "h_.?/-o*l a#>$4",
                    "🙃🫂🏽👾\u200d\ufe0f",
                    "0123456789⚡",
                    "ABCxyz_ \n#.",
                    "áéゃ好ｈשب\u200b\u202e",
                ]
            )
        )
        yield "".join(rng.choices(abc, k=rng.randint(1, 35)))
    for _ in range(1200):
        yield "".join(
            rng.choices(
                rng.choice(
                    [
                        "....---/| •—∙−‧_",
                        "01 \n",
                        "abcde019x ,.-",
                        "12 4567-,.",
                        "a.o l_@\n!#-<>: ",
                        "h0l3$@#1|8!€*",
                        "IıİiſSsí-nÑqgu a",
                        "ab?!. \n",
                    ]
                ),
                k=rng.randint(4, 65),
            )
        )
    yield " ".join(parts) * 7
    for text in [
        "muchas gracias, muchas gracias. gracias, thx, sorry, perdón, perdona.",
        "buenos días, buenas noches, hola, holi, holaaaa, buenas, chao, chau, bye, nos vemos",
        "amigas panas compa hermana bro tontas idiota pendejos estúpidos bobos bobas",
        "bonitas lindas preciosos tiernos cute increíble genial brutal wow qué bueno",
        "te quiero, te amo. te adoro, delicioso qué rico! gato gatitos michis perro perritas",
        "comida profe profesora maestro mamá papá basta para ya detente no porfa vamos",
        "tengo hambre ¿qué ??? ?? sí de nada cállate callate en serio",
        "ſİ. Sı. İdİota. ſorry. gracıaſ. ¿QUÉ\\x1c???a. SI LLAMA NO Ñ",
        "yo y tú <@999> hola, no lo sé <@1>",
        "hola, no lo sé",
        "<@999> hola",
        "a:b:c:d> h:o:l:a <:letter_K:2> <a:regional_indicator_ſ:١٢٣>",
        "https://x.com/AbC, <https://mika.onl/a> [mira](https://x.com/AbC)",
        "🇦🇨 🇦🇫 🇧🇪 #1 C# mp3 mañana a las 10:05 am",
        "a.b.c.dfoo foo A_B_C_Dword x.Y.Z.uA q..a.......b.y.a",
        "ya nLLA ll NÑ NI Sİ ll né YA LLama ya llana",
    ]:
        yield text.replace("\\x1c", "\x1c")
        yield text.upper()
    for tag in (*u.FACES, *u.LOUD_FACES, *u.INTERJECTIONS, *u.ACTIONS, *u.HONORIFICS, *u.OPENERS):
        yield tag
    for prefix in (
        "regional_",
        "regional_indicator_",
        "letter_",
        "letra",
        "alphabet_",
        "alfabeto_",
        "abc_",
        "big_",
        "l_",
        "__",
        "",
    ):
        for suffix in ("_letter", "letra", "_emoji", "_big", "07", "_١", "____"):
            yield f"<a:{prefix}H{suffix}:123> <:{prefix}o{suffix}:2>"


def dump(name, data):
    with (golden / (name + ".json")).open("w") as out:
        out.write("[\n")
        for i, row in enumerate(data):
            if i:
                out.write(",\n")
            out.write(json.dumps(row, ensure_ascii=False, separators=(",", ":")))
        out.write("\n]\n")


def cases():
    inputs = dict.fromkeys(s for group in (tests, probes, disguises, fuzz) for s in group())
    print(len(inputs), "entradas,", len(inputs) * 12, "casos", flush=True)
    for n, s in enumerate(inputs):
        first, second = random.Random(n), random.Random(n)
        yield [
            s,
            u.unmask(s),
            u.speak(s),
            u.speak(s, full=True),
            u.uwuify(s),
            u.mock(s),
            u.seal(s, "uwu"),
            u.seal(s, "mock"),
            u.seal_short(s, "uwu"),
            u.seal_short(s, "mock"),
            u.uwuify(s, first, strict=True, links=links),
            u.speak(s, full=True, rng=second),
            u.mock(s, strict=True, links=links),
            str(first.getrandbits(32)),
            str(second.getrandbits(32)),
        ]


def bench():
    sample = (crate / "benches/chat.txt").read_text() * 16
    for n in (20, 200, 2000):
        text = sample[:n]
        for f in (lambda s: u.seal(s, "uwu"), u.unmask, u.uwuify):
            calls = 60000 // n
            times = timeit.repeat(lambda: f(text), number=calls, repeat=5)
            print(n, f.__name__, f"{min(times) / calls * 1e6:.3f} µs")


if __name__ == "__main__":
    if "--bench" in sys.argv:
        bench()
    else:
        dump("chat", cases())
