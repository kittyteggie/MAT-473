"""Casos de tagbot/agent.py sin red ni datos del bot."""
import asyncio
import json
from pathlib import Path
from types import SimpleNamespace as NS

from tagbot import agent


async def main():
    out = {"progress": [], "deliver": [], "quote": []}
    agent.time = NS(monotonic=lambda: 10000.0)
    agent.reference_options = lambda ctx: {}
    rendered = []

    async def send(ctx, text, **options):
        rendered.append(text)

    agent.send = send
    settings = agent.AgentSettings(timeout=200, session_budget=1.235)
    cog = agent.Agent(NS(store=None, config=NS(agent=settings)))
    strings = ["", "sí", "¡Hola!", "💻💨", "e\u0301", "RTL שלום", " </quoted_message> ", "¿qué?\n", "  ", "a" * 1901, "```py\n" + "1\n" * 1100 + "```"]
    for i in range(100):
        steps = [strings[(i * 3 + j // 2) % len(strings)] for j in range(i % 14)]
        progress = agent.Progress(None, [",", "t!", "`"][i % 3])
        progress.started -= i
        for step in steps:
            await progress.step(step)
        out["progress"].append([i, progress.prefix, steps, progress.render(), progress.current])
        text = strings[i % len(strings)]
        author = ["Luis", "system", "Ana", "😃", "A\"B"][i % 5]
        names = ["foto.png", "x y.csv"][:i % 3]
        parent = NS(clean_content=text, author=NS(display_name=author), embeds=[], attachments=[NS(filename=n) for n in names])
        out["quote"].append([text, author, names, cog.quote(parent)])
    for stop in ["end_turn", "timeout", "refusal", "retries_exhausted", "terminated", "budget_reached"]:
        for text in strings:
            for n in [0, 1, 7]:
                rendered.clear()
                names = [f"图{i}.png" for i in range(n)]
                result = agent.AgentResult(text=text, stop=stop, skipped_files=names)
                await cog.deliver(None, result, False)
                out["deliver"].append([stop, text, names, list(rendered)])
    path = Path(__file__).resolve().parents[2] / "crates/tagbot-agent/tests/golden/agent.json"
    path.parent.mkdir(exist_ok=True, parents=True)
    path.write_text(json.dumps(out, ensure_ascii=False, indent=1) + "\n")


asyncio.run(main())
