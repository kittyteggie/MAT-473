"""Congela uwu.py y uwuglyphs.py para Rust. Ejecutar desde python-ref con CPython 3.13."""

import json
import re
import sys
import unicodedata as ud
from pathlib import Path

sys.path.insert(0, str(Path.cwd()))
from tagbot import uwu as u

assert ud.unidata_version == "15.1.0"
target = Path("../crates/tagbot-uwu/src/tables.rs")
lines = [
    "//! uwu.py y uwuglyphs.py: generado por tools/golden/uwu_tables.py (Unicode 15.1).",
    "//! No editar a mano. Las páginas idénticas comparten almacenamiento.",
]


def quoted(s):
    return re.sub(r"\\u([0-9a-f]{4})", r"\\u{\1}", json.dumps(s, ensure_ascii=False))


def array(items):
    return "&[" + ",".join(quoted(it) for it in items) + "]"


def emit(name, ty, data):
    lines.extend(["#[rustfmt::skip]", f"pub static {name}: {ty} = {data};"])


def pages(name, values):
    # Dos accesos por carácter incluso para alfabetos poco frecuentes.
    blocks, offsets = {}, []
    for i in range(0, len(values), 256):
        block = tuple(values[i : i + 256])
        offsets.append(blocks.setdefault(block, len(blocks)))
    assert len(blocks) < 256 and max(values) <= 65535
    for suffix, ty, nums in [
        ("_PAGE", "u8", offsets),
        ("", "u16", [n for block in blocks for n in block]),
    ]:
        rows = [",".join(map(str, nums[i : i + 32])) for i in range(0, len(nums), 32)]
        emit(name + suffix, f"&[{ty}]", "&[\n" + ",\n".join(rows) + "\n]")


def char_class(predicate):
    result = []
    start = None
    for i in range(0x110000):
        if predicate(chr(i)):
            if start is None:
                start = i
        elif start is not None:
            result.append(f"\\x{{{start:x}}}" + (f"-\\x{{{i - 1:x}}}" if i > start + 1 else ""))
            start = None
    return 'r"[' + "".join(result) + ']"'


def unicode_tables():
    props, glyphs, cases = [], [], []
    forms = {"": 0}
    case_ids = {("", ""): 0}
    for i in range(0x110000):
        c = chr(i)
        cat = ud.category(c)
        flags = (
            c.isalpha(),
            c.isalnum(),
            c.isdecimal(),
            c.isdigit(),
            c.isupper(),
            c.islower(),
            cat == "Lt",
            c.isspace(),
            c.isprintable(),
            cat in ("Mn", "Me"),
            cat.startswith("P") or cat in ("Sm", "Sk", "Sc"),
            cat != "Cn",
            c in u.INVISIBLE,
            c in u.FLIPPED,
            c in u.LEET_SIGNS or c in u.LEET,
        )
        props.append(sum(1 << j for j, yes in enumerate(flags) if yes))
        # _table, READ_AS, BRAILLE, LATIN_NAME, CONFUSABLES, NFKD recursivo y LETTER_NAME
        # se resuelven una sola vez. También hay glifos sin nombre en esta versión.
        plain = u._plain(c) if cat != "Cn" or c in u.CONFUSABLES else c
        glyphs.append(0 if c == plain else forms.setdefault(plain, len(forms)))
        pair = c.lower(), c.upper()
        cases.append(0 if pair == (c, c) else case_ids.setdefault(pair, len(case_ids)))
    pages("PROPS", props)
    pages("GLYPHS", glyphs)
    pages("CASES", cases)
    emit("PLAIN", "&[&str]", array(forms))
    emit(
        "CASE",
        "&[(&str,&str)]",
        "&[\n" + ",\n".join(f"({quoted(a)},{quoted(b)})" for a, b in case_ids) + "\n]",
    )
    emit("WORD", "&str", char_class(lambda c: c.isalnum() or c == "_"))
    emit("DECIMAL", "&str", char_class(str.isdecimal))
    emit("SPACE", "&str", char_class(str.isspace))
    print(
        "glifos",
        sum(bool(n) for n in glyphs),
        "formas",
        len(forms),
        "cambios de caja",
        len(case_ids),
    )


unicode_tables()
lines.extend(
    [
        "#[rustfmt::skip]",
        "pub fn common(word: &[u8])->bool {",
        "    matches!(word, " + "|".join("b" + quoted(w) for w in sorted(u.COMMON)) + ")",
        "}",
    ]
)
for name in ("VOWELS", "U_AFTER", "LEET_END", "LINK_END", "LEET_SIGNS", "ONE_LETTER_WORDS"):
    value = getattr(u, name)
    emit(name, "&str", quoted(value if isinstance(value, str) else "".join(sorted(value))))
for name in ("FACES", "LOUD_FACES", "ACTIONS", "HONORIFICS", "OPENERS", "COUNTRIES", "GUIDE"):
    value = getattr(u, name)
    emit(name, "&[&str]", array(value if isinstance(value, list) else sorted(value)))
for name in ("FACES", "LOUD_FACES", "INTERJECTIONS"):
    emit("ESCAPED_" + name, "&[&str]", array(map(u._escape, getattr(u, name))))
for name in ("LEET_MULTI", "LEET", "MORSE"):
    value = getattr(u, name)
    emit(
        name,
        "&[(&str,&str)]",
        "&[\n"
        + ",\n".join(
            f"({quoted(a)},{quoted(b)})"
            for a, b in (value if isinstance(value, list) else value.items())
        )
        + "\n]",
    )
emit(
    "JAPANESE",
    "&[(&str,&[&str])]",
    "&[\n"
    + ",\n".join(f"({quoted(pattern)},{array(words)})" for pattern, words in u.JAPANESE)
    + "\n]",
)
for name in ("PROTECTED", "EMOJI_LETTER", "EMOJI", "MENTION", "MESSAGE_LINK", "NUMBERISH"):
    emit(name + "_RE", "&str", quoted(getattr(u, name).pattern))
target.write_text("\n".join(lines) + "\n")
