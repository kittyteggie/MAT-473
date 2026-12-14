"""Cobertura completa en bloques sin almacenar millones de cadenas casi idénticas."""

import json
import sys
import unicodedata as ud
import zlib
from pathlib import Path

sys.path.insert(0, str(Path.cwd()))
from tagbot import uwu

assert ud.unidata_version == "15.1.0"


def sweep():
    for start in range(0, 0x110000, 512):
        if 0xD800 <= start < 0xE000:
            continue
        text = "".join(map(chr, range(start, start + 512)))
        # Separadores para impedir que la marca se aplique a otra muestra.
        stress = "".join("a" + c + "\u0308|" for c in text)
        values = [
            ud.normalize("NFC", stress),
            "".join(map(uwu._plain, text)),
            "".join(map(str.lower, text)),
            text.upper(),
            uwu.unmask(text),
            uwu.mock(text),
            uwu.speak(text, full=True),
            uwu.seal(text, "uwu"),
        ]
        yield [start, *(zlib.crc32(s.encode()) for s in values)]


out = Path("../crates/tagbot-uwu/tests/golden/unicode.json")
out.write_text("[\n" + ",\n".join(json.dumps(row) for row in sweep()) + "\n]\n")
