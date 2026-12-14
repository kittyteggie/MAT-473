"""Casos diferenciales de uwulock.py y uwumedia.py sin Discord ni red."""
import json
import random
from pathlib import Path

from tagbot import uwulock as lock, uwumedia as media

rng = random.Random(1502)
cases = []
for unit in [*lock.UNITS, "años", "?", ""]:
    for value in ("12", "١", "0", "0,5", "99999", "1.25", "1h y 2"):
        text = f" {value} {unit} "
        cases.append(["duration", text, lock.parse_duration(text)])

words = ["hola", "Soy libre", "🇭🇴🇱🇦", "🔥", "👨‍👩‍👧", "👍🏿", "اَلْعَرَبِيَّةُ", "🤍", "á",
         "你好", " ", "ß", "Clyde", "dIScord", "a b", "<@12345>", "💜", "MAT-473", "🄰🄱🄲",
         "año", "3S COMPLICAD0", "https://x.com/abc", "https://a.com/f.png", "[mira](https://a.b/c)",
         "||https://tenor.com/gif||", "`hola`", "🇵🇪", "¡sí!", "no", "", "\n"]
for _ in range(200):
    a = " ".join(rng.choices(words, k=rng.randrange(1, 10)))
    b = rng.choice([a[::-1], " ".join(rng.choices(words, k=4)), a + " añadido", a[4:]])
    limit = rng.randrange(12, 51)
    mode = rng.choice(["uwu", "mock"])
    links = [[l.url, l.label, a[l.start:l.end]] for l in media.image_links(a)]
    cases.extend([["key", a, lock.plain_key(a)], ["username", a, lock.webhook_username(a)],
                  ["repeat", a, b, lock.repeats(a, b)], ["split", a, limit, lock.split_message(a, limit)],
                  ["transform", ",ask " + a, mode, lock.UwuLock.transform(",ask " + a, ",ask", mode)],
                  ["links", a, links]])
dest = Path(__file__).resolve().parents[2] / "crates/tagbot-uwulock/tests/golden/reference.json"
dest.write_text(json.dumps(cases, ensure_ascii=False, separators=(",", ":")) + "\n")
print(len(cases))
