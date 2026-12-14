"""Genera la tabla de str.casefold de la versión de Python del bot."""
from pathlib import Path
import unicodedata

target = Path(__file__).resolve().parents[2] / "crates/tagbot-core/src/casefold.rs"
with target.open("w") as out:
    print(f"//! tagbot/storage.py: str.casefold (Unicode {unicodedata.unidata_version}), generado por core_casefold.py.", file=out)
    print("pub(super) static FOLD: &[(char, &str)] = &[", file=out)
    for i in range(128, 0x110000):
        folded = chr(i).casefold()
        if folded != chr(i):
            print(f'    (\'\\u{{{i:x}}}\', "{folded}"),', file=out)
    print("];", file=out)
