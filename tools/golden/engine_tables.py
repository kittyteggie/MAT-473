"""Regenera los nombres del intérprete y las tablas Unicode de Python."""
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path.cwd()))
from tagbot import engine as e, functions as f, formatting as t

def quote(s):
    return json.dumps(s, ensure_ascii=False)

dest = Path("../crates/tagbot-engine/src")
with (dest / "names.rs").open("w") as out:
    def emit(*args):
        print(*args, file=out)
    emit("//! Tablas de engine.py, functions.py y formatting.py. Generadas por engine_tables.py.")
    for name, table in (("canonical", {k:f.ALIASES.get(k,k) for k in sorted(e.SUPPORTED_FUNCTIONS)}), ("context_key", e.CONTEXT_FUNCTIONS),
                        ("user_key", e.USER_FUNCTIONS), ("markup", e.MARKUP),
                        ("symbol", t.GREEK | t.SYMBOLS | t.SPACES),
                        ("accent", t.ACCENTS), ("blackboard", t.BLACKBOARD),
                        ("superscript", t.SUPERSCRIPT), ("subscript", t.SUBSCRIPT)):
        char = name in ("superscript", "subscript")
        signature = "(&'static str, &'static str)" if name == "markup" else "char" if char else "&'static str"
        emit(f"pub fn {name}(name: {'char' if char else '&str'}) -> Option<{signature}> {{ match name {{")
        for key, value in table.items():
            emit(repr(key) if char else quote(key), "=> Some(", repr(value) if char else
                 "("+",".join(map(quote,value))+")" if isinstance(value,tuple) else quote(value), "),")
        emit("_=>None,}}")
    for name, table in (("SERVICE_FUNCTIONS",f.SERVICE_FUNCTIONS), ("STORAGE_FUNCTIONS",f.STORAGE_FUNCTIONS),
                        ("IMAGE_FUNCTIONS",f.IMAGE_FUNCTIONS), ("SUPPORTED_FUNCTIONS",e.SUPPORTED_FUNCTIONS),
                        ("TRANSPARENT",t.TRANSPARENT), ("DROPPED",t.DROPPED), ("FUNCTIONS",t.FUNCTIONS),
                        ("LATEX_WORDS",set(t.GREEK)|set(t.SYMBOLS)|{"frac","dfrac","sqrt","boxed","left","right"})):
        emit("pub const",name,": &[&str] = &[",",".join(map(quote,sorted(table))),"];")
    for pred, members in (("service", f.SERVICE_FUNCTIONS), ("storage", f.STORAGE_FUNCTIONS)):
        emit(f"pub fn {pred}(name:&str)->bool{{ matches!(name,", "|".join(map(quote,sorted(members))),")}")
    emit("pub fn casefold_special(c:char)->Option<&'static str>{match c {")
    for c in map(chr,range(sys.maxunicode+1)):
        if c.casefold()!=c.lower():
            emit(repr(c),"=>Some(",quote(c.casefold()),"),")
    emit("_=>None,}}")
    emit("pub const DECIMAL_ZEROS: &[u32] = &[",",".join(str(i) for i in range(sys.maxunicode+1)
         if chr(i).isdecimal() and int(chr(i))==0),"];")
