> Documento histórico: las normas con las que se hizo el port de Python a Rust (diciembre de 2026).
> Lo que sigue vigente está en [CONTRIBUTING.md](../CONTRIBUTING.md) y [AGENTS.md](../AGENTS.md).

# TagBot 2.0.0: port from Python to Rust

Working contract for everyone porting a piece. Read it fully before writing code.

## How we work together

This guide was written by one colleague (Claude, coordinating) for others (you), before any Rust
existed. It is a starting position, not a set of orders. You have read more of your part of the
code than its author had when writing it. So:

- If a decision here or in your brief looks wrong for your piece (a library, a layering choice, an
  API shape, a test strategy, a speed rule that costs correctness), do the better thing, and say
  what you changed and why in your report. Do not follow an instruction you believe is a mistake.
- If you see a problem outside your piece (in the overall architecture, in another crate's
  contract, in the plan for later stages), write it down in your report. Those notes shape the
  next stage.
- The fixed points are the ones that protect production and other people's work in progress:
  ownership of files, the environment rules, and behaviour parity with the Python.

## What this is

`python-ref/` is a frozen, read-only copy of TagBot 1.50.2 (Python, discord.py): 26k lines in
`python-ref/tagbot`, 1112 passing tests in `python-ref/tests`. It runs in production today for a
Spanish-speaking Discord server. The job is a complete Rust rewrite that behaves the same and is
as fast as we can make it. The Python stays the source of truth for behaviour: when in doubt,
read it, run it, and match it.

The Rust bot must be a drop-in replacement: same `.env` variables, same SQLite file (schema and
stored values compatible in both directions, so a rollback to Python stays possible), same data
directory layout, same commands, same Spanish texts byte for byte.

## Layout and ownership

```
Cargo.toml            workspace, shared dependency versions (only the orchestrator edits it)
crates/tagbot-py      Python semantics: Random (MT19937 like CPython), float_repr   [done, frozen]
crates/tagbot-core    errors (done), config helpers (done), db handle (done), Store, importer
crates/tagbot-uwu     uwu.py, uwuglyphs.py
crates/tagbot-engine  engine.py, functions.py, formatting.py
crates/tagbot-media   media.py, ytpick.py
crates/tagbot-imaging images.py, chat/media.py, uwuframe.py
crates/tagbot-ai      chat/*.py without Discord types
crates/tagbot-agentapi agent.py + agent_openai.py HTTP clients, without Discord types
crates/tagbot-net     services.py without TagServices
crates/tagbot-web     web/store.py first; index, render, server later
crates/tagbot-discord Discord framework on twilight 0.18 + test kit
python-ref/           the Python source and tests (read-only)
tools/golden/         Python scripts that generate golden files for differential tests
```

You own exactly the crate (or the files inside it) named in your task. Do not edit other crates,
the root `Cargo.toml`, `.cargo/config.toml`, `PORTING.md` or `python-ref/`. If you need something
from a crate that someone else is writing right now, do not wait and do not write into it: define
a small trait or callback on your side and say so in your report. If you need a Python-semantics
helper that `tagbot-py` lacks (`str.title()`, `str.split()` whitespace rules, `round()`, floor
division…), put it in a `py` module inside your own crate and list it in your report; it gets
consolidated later.

Dependencies: use `name.workspace = true` when the root manifest has it. A dependency only your
crate needs goes in your crate's `Cargo.toml` with an explicit version. Remove the placeholder
dependencies you end up not using. Read a crate's real API from its source under
`~/.cargo/registry/src/` or with `cargo doc`, not from memory: several of these crates had
breaking releases recently (twilight 0.18, reqwest 0.13, rusqlite 0.44, axum 0.8, rand).

## Conventions

- Rust 2024 edition, stable toolchain (1.100). No `unsafe` unless measured and justified in a
  comment. No `unwrap()`/`expect()` on anything that depends on input, the network, Discord or
  the database: this is a long-running service and a panic in a handler must not be possible.
- Identifiers in English; comments and doc comments in Spanish, like the Python source. Keep the
  comments that explain *why* (many record a production incident); drop the ones that only made
  sense for Python.
- Keep the Python names where they translate (`split_script`, `seal_short`, `Store::get_id`), so
  the two codebases can be read side by side. Each Rust module starts with a doc line naming the
  Python file it ports.
- Errors the user sees are `tagbot_core::TagError` (see `crates/tagbot-core/src/errors.rs`); its
  text is Spanish and must match Python exactly. Programming/IO errors that Python logged and
  replaced with a generic message can be `anyhow`/`thiserror` types of your crate.
- Discord IDs (snowflakes) are `u64` in every Rust API. The database stores them as decimal TEXT
  exactly as Python does; convert at the SQL boundary.
- Text length, slicing and limits: Python counts code points. `len(s)` is `s.chars().count()`,
  `s[:n]` is the first `n` chars. Never slice by bytes at a position that came from a count.
  Discord's own limits (2000, 4096…) are also in code points/UTF-16 as Python applied them: keep
  whatever the Python did.
- Regular expressions: Python `re` and the third-party `regex` module are not the Rust `regex`
  crate. Check every pattern: lookarounds and backreferences need `fancy-regex`; `\w`, `\d`, `\s`,
  `\b` are Unicode-aware in both but not identical; `$` matches before a trailing newline in
  Python; `re.sub` replacement syntax (`\1`, `\g<name>`) differs. Compile every static pattern
  once (`std::sync::LazyLock`).
- Randomness: where Python seeds a `random.Random` (uwu text, web decks), use
  `tagbot_py::Random` so the output is identical. Unseeded randomness can use any fast RNG, but
  take an injectable RNG where the Python tests inject one.
- Time: `chrono` + `chrono-tz`; the server's day is `America/Lima` wherever Python used it.
  Timestamps written to the database keep Python's exact format (`datetime.isoformat()`).
- Logging: `tracing`, messages in Spanish like the Python ones (operators grep the journal for
  them, e.g. «Bot conectado como»).

## Speed

"As fast as possible" is a requirement, not a nice-to-have. Concretely:

- Never block the async runtime: file IO, image work, SQLite queries that scan, and anything CPU
  heavy go through `tokio::task::spawn_blocking` (or a dedicated pool) at the call site. Cheap
  indexed SQLite lookups may run inline.
- No work per call that can be done once: compiled regexes, lookup tables (`phf`, `match`, sorted
  arrays), parsed templates and prepared statements (`prepare_cached`) are static or cached.
- Avoid allocation in hot paths: take `&str`, return `Cow<str>` when the input is often returned
  unchanged, reuse buffers, prefer `SmallVec`/arrays for tiny collections. Hot paths are: every
  incoming Discord message (uwulock checks, points, chat triggers), tag lookup and render, the web
  feed, and media cache hits.
- One shared `reqwest::Client` per purpose (keep-alive, HTTP/2, pooled); never build a client per
  request. Stream large bodies instead of buffering when the Python streamed them.
- Concurrency: do independent network calls concurrently (`tokio::join!`, `FuturesUnordered`)
  wherever Python awaited them one after another without needing the order.
- Subprocesses (ffmpeg, magick, yt-dlp) stay subprocesses; keep the exact arguments unless a
  change is measurably faster with identical output, and say so in the report.
- Where you made a deliberate speed choice, leave a one-line comment with the reason. Add a
  `benches/` micro-benchmark (criterion) for the hot paths of your crate when it has any.

Correctness beats speed: never trade a behaviour difference for performance without flagging it.

## Tests

1. Port every Python test that covers your files to Rust (same test names, `#[test]` or
   `#[tokio::test]`), in `crates/<crate>/tests/` or unit tests. A test you cannot port yet because
   it needs another crate: list it in your report with the reason.
2. Differential tests against the real Python: write `tools/golden/<crate>_*.py`, which imports
   the Python code and writes inputs and outputs to `crates/<crate>/tests/golden/*.json`; a Rust
   test replays them. Make the corpus broad (hundreds to thousands of cases: the inputs from the
   Python tests, real-looking Spanish chat text, emoji, combining marks, RTL, empty strings, the
   limits). Commit both the script and the generated JSON. Run the Python with:

   ```
   cd python-ref && PYTHONPATH=. $TAGBOT_PYTHON -B ../tools/golden/<script>.py
   ```

   (that venv has discord.py, anthropic, Pillow, regex, yt-dlp, aiohttp, pytest; cwd `python-ref`
   makes `import tagbot` resolve to the reference copy). `serde_json` here has `float_roundtrip`
   and `preserve_order` enabled, so floats and key order survive.
3. Where the output cannot be identical (images drawn with a different rasteriser), test
   structure instead: dimensions, frame counts, palettes, that text lands inside its box, that the
   ffmpeg command line is the same string.
4. `cargo test -p <your crate>` and `cargo clippy -p <your crate> --all-targets -- -D warnings`
   must both pass before you report. Run `cargo fmt -p <your crate>` at the end.

## Environment rules

- Build with your own target directory so parallel builds do not fight for the lock:
  `export CARGO_TARGET_DIR=target-<crate>` (the
  short crate name, e.g. `target-uwu`). `.cargo/config.toml` limits jobs to 2: leave it, other
  builds and the live bot share this machine (12 cores, 14 GB RAM).
- The live bot runs from `/opt/discord-tagbot` as `tagbot.service`. Never touch `/opt`, the
  service, `sudo`, or the production database and `.env`. No secrets are available to you and
  none are needed.
- No paid or live external calls: no Discord API, no Anthropic/OpenAI API. Tests use local fake
  servers. Local `ffmpeg`, `ffprobe`, `magick` are installed and free to use; `yt-dlp` is in the
  venv above (avoid real downloads beyond a single short sanity check, and say if you did one).
- Git: the repository is local and only for checkpoints. Do not run git commands that change
  state (commit, add, stash, checkout, reset, clean). Reading (`git diff`, `git log`) is fine.
- Do not leave stray files: scratch scripts go in your target directory or get deleted.

## Report

End with a short report (under 60 lines), in this order:

1. What is ported, and anything in scope that is **not** done or only stubbed.
2. Test results: the exact `cargo test` summary line(s), clippy status, number of golden cases.
3. Known behaviour differences from Python, however small, each with the reason.
4. The public API other crates should use (types and main functions, one line each).
5. What you needed from other crates and how you bridged it (traits, callbacks).
6. Python-semantics helpers you added in your `py` module.
7. Speed notes: what you optimised, benchmark numbers if any (Rust vs Python on the same input).
