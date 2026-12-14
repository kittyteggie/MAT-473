"""Genera docs/DEPENDENCIES.md con la licencia declarada de cada dependencia de Cargo.lock.
Desde la raíz: cargo metadata --format-version 1 | python3 tools/licenses.py > docs/DEPENDENCIES.md"""
import collections
import json
import sys

meta = json.load(sys.stdin)
own = set(meta["workspace_members"])
rows = sorted(
    (p["name"], p["version"], " ".join((p.get("license") or "ver el crate").replace("/", " OR ").split()), p.get("repository") or "")
    for p in meta["packages"]
    if p["id"] not in own
)
by = collections.Counter(row[2] for row in rows)
print("# Dependencias\n")
print(f"{len(rows)} crates de `Cargo.lock`, con la licencia que declara cada uno. Lo genera `tools/licenses.py`.\n")
print("| Licencia | Crates |\n|---|---:|")
for licence, count in by.most_common():
    print(f"| {licence} | {count} |")
print("\n| Crate | Versión | Licencia |\n|---|---|---|")
for name, version, licence, repo in rows:
    label = f"[{name}]({repo})" if repo.startswith("http") else name
    print(f"| {label} | {version} | {licence} |")
