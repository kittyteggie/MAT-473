"""Mismas entradas que benches/store.rs (SQLite en memoria)."""
import statistics
import timeit
from core_store import storage

store = storage.Store(":memory:")
tag = store.create(1, "Hola", "Hola {user}", 10)
store.bot_admin_add(10, 1)
store.tegc_add(1, 10, 1, "inicio")
for call in ['get(1, "hola")', 'get_id(1, tag["id"])', 'bot_admin(10)', 'tegc(1, 10)',
             'tegc_message(1, 10, "2026-01-02", 1, 9223372036854775807)']:
    samples = timeit.repeat("store." + call, globals=globals(), number=50000, repeat=5)
    print(call, round(statistics.median(samples) * 1e6 / 50000, 3), "µs")
store.close()
