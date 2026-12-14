# Offline replay after the runtime changes

These results extend the original [review](REVIEW.md). Each column is the median of three release runs on a shared host, alternating the order of the builds. Each run reports p50 unless specified. The assembled bot used synthetic data and simulated REST. Other crates changed concurrently, so small differences between entire bot builds are inconclusive. The [measurements](FOLLOWUP.txt) include individual runs, the CPU experiment and exact test summaries.

| Operation | Before | After |
|---|---:|---:|
| WAL point lookup alone | 2.75 µs | 2.77 µs |
| During no-match search | 848 µs | 2.64 µs |
| During top feed | 995 µs | 3.50 µs |
| During backup | 1,422 µs | 4.32 µs |
| Gateway lock lookup during commits, p95 | 4.72 µs | 0.06 µs |
| Lock change | 8.46 µs | 8.49 µs |
| Newest page | 1,312 µs | 104 µs |
| Newest with rendering, warm | 1,763 µs | 167 µs |
| Top | 1,390 µs | 1,318 µs |
| Search | 1,466 µs | 1,234 µs |
| New random deck and first page | 507 µs | 490 µs |
| Cached random page | 75.84 µs | 75.06 µs |
| RSS growth from one to 300 decks | 108 MiB | 44 MiB |

## Database and consistency

File-backed Stores share one writer and one read-only WAL connection with WebStore. The latter uses query_only, a five-second busy timeout and an 8 MiB page-cache target. Independent searches, lists, rankings, bulk site queries and backup use this reader. They can queue behind one another. A statement starting after a commit sees it, including a tag creation or vote. An overlapping statement can finish on the earlier snapshot. No snapshot is retained between calls. Transactions keep their own reads on the writer, as do individual tag lookups, hydration, vote summaries and write guards. In-memory databases keep a single connection.

Lock changes publish under the writer mutex after a successful COMMIT. During the commit, gateway readers can still see the previously published lock. Every subsequent writer sees the new guard before admission. The p95 above samples a separate thread while changing a lock 3,000 times. For the WAL rows the sampler sleeps 100 µs between lookups during 50 searches, 50 top feeds or 10 backups. Slow reads reduce sample counts, especially for the original backup case.

WebStore installs only `CREATE INDEX IF NOT EXISTS tags_guild_created_name ON tags(guild_id, created DESC, name_key)`. The index persists when the site is disabled or the file returns to Python. Core-only creation keeps the reference schema. Guess and shuffle explicitly retain the prior source_id and rowid order. The timing build ran the same DDL in the web schema batch. Final code runs it immediately after that batch to keep the Python SQL fixture identical. Setup is outside the page and import timers.

| 5,000 tags, web triggers installed | Old importer | Updated importer |
|---|---:|---:|
| Insert without index | 41.92 ms | 20.89 ms |
| Insert with index | 154.50 ms | 24.09 ms |
| Replace without index | 52.74 ms | 24.80 ms |
| Replace with index | 60.67 ms | 28.53 ms |

Each run alternates 11 pairs after warm-up on disposable files. The old importer used UPSERT and touched every alias. The new one uses validated row identity inside the same transaction, then updates only changed alias links. For the old build the same import function was separately linked against its original core and web libraries to include the web triggers.

No extra score or search index shipped. In a separate SQLite check with 5,000 indexed text tags and 1,000 votes, a covering vote index moved top from 3.14 to 3.05 ms. A wide partial tag index moved it to 3.00 ms and search from 2.09 to 2.13 ms. Pre-grouping votes reached 2.82 ms but materialized votes across guilds. The substring filter and CASE ordering still need a scan. Extra maintenance on every vote or use does little here.

## Bounds and shutdown

Decks share catalog rows and store an array of indices. The cache budgets 16 MiB for arrays and retained catalog allocations, counting each generation once, with at most 300 decks. The active catalog, transient results, map overhead and allocator slack are separate. RSS includes all of them. Refreshes share an initialization cell outside the mutex. Invalidating a pool prevents an older load from repopulating the cache. Existing 30-second pool and 30-minute random order lifetimes remain. Eviction can rebuild an order sooner. Media retains up to 4,096 files within the existing body budget. Refreshed URLs keep up to 30,000 entries and 8 MiB of keys and values. The site shares these entries except for a bounded five-minute fallback for short signatures. Pressure can cause earlier fetches.

The site gives sockets five seconds to drain after cancellation, then waits for outstanding database and render workers before closing storage. This is deliberately no hard deadline for a worker already in SQLite. Media discovers executables on a blocking worker from async entry points. The synchronous API remains for synchronous callers. Processes drain both pipes, reject stdout above 16 MiB and keep only the final 16 KiB of stderr. These limits and cancellation behavior have targeted tests. No speedup is attributed to them.

## Validation and next step

All 329 Rust tests including the compile-fail doctest passed across core, web, site, app, net and media. The golden inputs contain 9,028 entries, including 72 shuffled deck cases. Both Node feed tests passed. Formatting and Clippy with warnings denied passed for those six crates and the standalone harness. The Python 1.50.2 rollback check used the Rust golden test output and the original `core_rollback.verify` function. A second copy with the site schema and index passed alias resolution, editing, export/import, reopen, integrity and foreign-key checks. The web cross-language test also exercised the actual WebStore initialization.

At 25 ms of simulated latency per REST call, one paired run gave 26.30 → 26.32 ms for text, 52.48 → 52.49 ms for voting and 52.45 → 52.43 ms for locked reposts. A partial JSON parse saves roughly 2 µs before accounting for any additional fields. I would measure time to first visible response by command, separating queue, rate-limit and transport time, then look for a dispensable or safely parallelizable round trip with the same user feedback.

## Build and reproduction

The median of five paired runs of the CPU harness with generic and native code generation was 13.97 → 12.27 ms for resize, 97.21 → 92.28 ms for decoding, resizing and JPEG preparation, 8.68 → 8.52 µs for 200-character uwu, 0.42 → 0.42 µs for typical engine evaluation, and 2.46 → 2.56 µs for JSON. Both builds used mimalloc, opt-level 3, fat LTO and one codegen unit. Keep the portable build. A host-specific binary is worth revisiting for sustained image workloads. There is no representative production training trace for PGO.

Run from the repository root with the local Cargo cache. The third replay argument adds 299 seeds and the import experiment. Normal replay now uses the actual shared Store for contention. The historical two-Store comparison and temporary newest index in RESULTS.txt have been superseded.

```bash
export CARGO_TARGET_DIR="$PWD/target-site" CARGO_BUILD_JOBS=2
cargo build --offline --release --manifest-path tools/perf/Cargo.toml
"$CARGO_TARGET_DIR/release/tagbot-replay" 500 0 stress
"$CARGO_TARGET_DIR/release/tagbot-replay" 100 25
for variant in generic native; do
    unset RUSTFLAGS
    if [ "$variant" = native ]; then export RUSTFLAGS="-C target-cpu=native"; fi
    cargo build --offline --release --manifest-path tools/perf/Cargo.toml --no-default-features --features cpu --bin cpu
    cp "$CARGO_TARGET_DIR/release/cpu" "$CARGO_TARGET_DIR/cpu-$variant"
done
unset RUSTFLAGS
for pair in 'generic native' 'native generic' 'generic native' 'native generic' 'generic native'; do
    for variant in $pair; do "$CARGO_TARGET_DIR/cpu-$variant"; done
done
```
