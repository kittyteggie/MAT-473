"""Tablas del intérprete que usa agent.py (Unicode y MIME de los adjuntos de httpx2)."""
import json
import mimetypes
import sys
from itertools import groupby
from pathlib import Path

target = Path(__file__).resolve().parents[2] / "crates/tagbot-agentapi/src/tables.rs"


def spans(predicate):
    for matched, points in groupby(range(sys.maxunicode + 1), lambda cp: predicate(chr(cp))):
        if matched:
            first = next(points)
            yield first, max(points, default=first)


mimetypes.init()
with target.open("w") as out:
    print("//! tagbot/agent.py: tablas generadas por tools/golden/agentapi_tables.py.", file=out)
    for name, predicate in [("ALNUM", str.isalnum), ("DECIMAL", str.isdecimal)]:
        print(f"pub static {name}: &[(u32, u32)] = &[", file=out)
        for start, end in spans(predicate):
            print(f"    ({start}, {end}),", file=out)
        print("];", file=out)
    print("pub static MIME: &[(&str, &str)] = &[", file=out)
    for suffix, mime in sorted(mimetypes.types_map.items()):
        if suffix == suffix.lower():
            print(f"    ({json.dumps(suffix[1:])}, {json.dumps(mime)}),", file=out)
    print("];", file=out)
