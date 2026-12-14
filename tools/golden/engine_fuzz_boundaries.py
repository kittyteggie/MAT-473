"""Compara safe_math y regex_replace directamente, sin el escape de argumentos del tag.

Desde python-ref: PYTHONPATH=. python -B ../tools/golden/engine_fuzz_boundaries.py math salida.json 20000 413
En la raíz: ENGINE_FUZZ=/ruta/absoluta/salida.json cargo test -p tagbot-engine --test differential -- --ignored
"""
import argparse
import json
from pathlib import Path
import random
import warnings

from tagbot import engine, functions
from tagbot.errors import TagError


MATH = [
    "🙂", "x²", "１+２", "٣+1", "007", "1__0", "0_1", "1_", " 1", "\t1", "1\n+1",
    "1;2", "0b2", "0o8", "é", "π", "ｐｉ", "ª+1", "ℯ", "1if 1else 2", "0xfor 1",
    "1#x", "1.", "1.e3", "1j", "1 #🙂", "'🙂'", "1/0 + 🙂", "1/0 + é", "1#\0", "\ufeff1",
]
REGEX = [
    "{audio{imagineurl7//2}}", "{imagineurl7//2}", "{i}", "{d}", "{e}", "{s<=1}", "{1}",
    "{audio", "{a}", "{x}", "a{x", "{", "a{", "a{1", "a{1,", "a{,2}", "x{e}", "a{i}",
    "a{b{c}}", "{audio{c}}", "{}", "}{", "a{{", "a{d}", "b{s}", r"\{image}", "[{image}]",
    "a{e,}", "a{e,x}", "a{e,e}", "a{2,1}", "a{,}", "{1,}", "a{1,2", r"\p{Sc}", r"\p{digit}",
]


def oracle(value, source):
    try:
        result = (engine.safe_math(value) if source is None
                  else functions.regex_replace(value, "[$&]", source))
    except ValueError:
        # engine.py convierte el ValueError de una ecuación sin coste en este TagError.
        if source is None:
            raise
        result = {"error": "Argumentos inválidos para {replace}."}
    except TagError as exc:
        result = {"error": str(exc)}
    return [value, source, result]


def math_inputs(rng):
    pick = rng.choice
    operands = MATH + ["0", "1", "2", ".5", "00", "00.1", "1.0", "1e-5", "0x1", "0b_1",
        "1e999", "1e-320", "1_000", "1/0", "3^13", "e", "pi", "a", "e\u0301", "真",
        "∞", "🍰", "👩🏽‍💻", "True", "None", "()", "[]", "...", "x.y", "'x'", "f(1)"]
    ops = ["+", "-", "*", "/", "//", "^", "**", "%", "|", "==", "<", ",", ".", " ", "\n",
           " and ", " if 1 else ", "#", "\\\n", "", " + ", "\r", "\t", "\u00a0"]
    while True:
        kind = rng.randrange(6)
        if kind == 0:
            yield pick(operands) + pick(ops) + pick(operands)
        elif kind == 1:
            digits = "001123789_.eEjJxobABC+-"
            yield pick(["", "0", "0x", "0b", "0o", "1.", "1e", "1e+", "."]) + "".join(
                rng.choices(digits, k=rng.randint(1, 9)))
        elif kind == 2:
            value = pick(operands)
            for _ in range(rng.randint(1, 4)):
                value = pick(["+", "-", "(", "", "[", "~"]) + value + pick(ops) + pick(operands) + pick(["", ")", "]"])
            yield value
        elif kind == 3:
            ch = chr(rng.choice([rng.randrange(0x3000), rng.randrange(0x1f000, 0x1fb00),
                                 rng.randrange(0x10000, 0x20000)]))
            yield pick(["", "x", "1+", "1/0+", "e|", "1#", "'", "(", "1.", "1 "]) + ch + pick(["", "", "1", "+1", ")", "'"])
        elif kind == 4:
            # Expresiones bien formadas: comprobar también los valores y el orden de errores.
            nums = ["0", "1", "2", "10", "1_000", "1.2", ".25", "0xff", "0b_10", "2e-2",
                    "1e-320", "1e15", "pi", "e", "ℯ", "ｐｉ", "-1", "-.5", "3.0"]
            value = pick(nums)
            for _ in range(rng.randint(1, 4)):
                value = "(" + value + pick(ops[:8]) + pick(nums) + ")"
            yield value
        else:
            yield "".join(rng.choices("0123_ \t\n#pié🙂'\"+-*/%^|.,()[]", k=rng.randint(1, 12)))


def regex_inputs(rng):
    pick = rng.choice
    atoms = ["a", "é", "🙂", "ab", "[a-c]", r"\d", r"\s", r"\w", ".", "(a)", "(?:ab)",
             "(?i:a)", "(?=a)", "(?!b)", "(?<=a)", "^", "$", r"\b", r"\A", r"\Z", r"\{", "[{}]"]
    repeats = ["", "+", "*", "?", "??", "*?", "++", "{0}", "{1}", "{,2}", "{2,}", "{1,3}",
               "{3,2}", "{,}", "{1", "{2,", "{1,x}", "{}", "{x}", "{image}", "{a{dado}}"]
    while True:
        kind = rng.randrange(5)
        if kind == 0:
            value = pick(["", "a", "{audio", "x|", "[", "\\", "[a]", "(", "(?:"]) + "{"
            value += pick(["", "d", "e", "i", "s", "1", "0,", ",", "2,", "1<", "e,", "i<="])
            value += "".join(rng.choices("abdeisxyz123,<={}🙂|", k=rng.randint(0, 9)))
            yield value + pick(["", "}", "}}", "}]", "})", "}a", "}+"])
        elif kind == 1:
            yield pick(atoms) + pick(repeats) + pick(["", "|", "a", "b", "+", "?"]) + pick(atoms)
        elif kind == 2:
            yield "".join(rng.choices("abcdeis012,{}{}[]()?*+|.^$\\", k=rng.randint(1, 12)))
        elif kind == 3:
            yield pick(["", "^", "(?:", "a", "a|", "(a)"]) + pick(atoms) + pick(repeats) + pick(["", ")", "$", r"\1", "*", "?", "+", "|b"])
        else:
            yield pick(["", "a", "[", "(a)", "a|", "\\", "x{", "é"]) + "\\" + pick(
                list("abdDsSwWAZzBfnrtvhH01239xupkgQj") + ["x41", "u00e9", "p{L}", "p{Sc}", "g<1>"]) + pick(["", "a", "1", "}", "]", "+", "?", "{2}"])


def generate(kind, count, seed):
    rng = random.Random(seed)
    if kind == "math":
        stream = ((value, None) for value in math_inputs(rng))
        cases = dict.fromkeys((value, None) for value in MATH)
    else:
        samples = ["", "aba", "baaa", "aA 1\n", "é🙂0\nb", "{image}a{1,}", "bbaaa\n", "12.aé"]
        stream = ((value, rng.choice(samples)) for value in regex_inputs(rng))
        cases = dict.fromkeys((value, text) for value in REGEX for text in samples)
    if count < len(cases):
        raise ValueError(f"Se necesitan al menos {len(cases)} casos de {kind}.")
    while len(cases) < count:
        cases[next(stream)] = None
    return [oracle(*case) for case in cases]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("kind", choices=["math", "regex"])
    parser.add_argument("output", type=Path)
    parser.add_argument("count", type=int)
    parser.add_argument("seed", type=int)
    args = parser.parse_args()
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", SyntaxWarning)
        rows = generate(args.kind, args.count, args.seed)
    args.output.write_text(json.dumps(rows, ensure_ascii=False))
    print(args.kind, args.seed, len(rows), "casos,", sum(isinstance(row[2], dict) for row in rows), "errores")
