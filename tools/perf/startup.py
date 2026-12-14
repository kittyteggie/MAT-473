"""Medir también la carga del ejecutable o intérprete hasta el saludo simulado."""
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
RUST = Path(os.environ["CARGO_TARGET_DIR"]) / "release" / "tagbot-replay"
REPEATS = int(sys.argv[1]) if len(sys.argv) > 1 else 5
LATENCY = sys.argv[2] if len(sys.argv) > 2 else "0"


def launch(command, marker):
    start = time.perf_counter_ns()
    with subprocess.Popen([*command, "1", LATENCY], stdout=subprocess.PIPE, text=True) as child:
        line = child.stdout.readline()
        elapsed = (time.perf_counter_ns() - start) / 1e6
        assert marker in line, line
        print(f"{elapsed:.2f} ms  {line.strip()}", flush=True)
        # Dejar que el ensayo cierre la base y borre el directorio temporal.
        child.communicate()
        assert child.returncode == 0
        return elapsed


rust, python = [], []
for _ in range(REPEATS):
    rust.append(launch([RUST], "fake READY"))
    python.append(launch([sys.executable, "-B", "-u", HERE / "replay.py"], "discord.py"))
for label, runs in (("Rust", rust), ("Python", python)):
    print(f"{label} n={len(runs)} median={statistics.median(runs):.2f} ms")
