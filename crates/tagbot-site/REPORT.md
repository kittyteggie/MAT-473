# mika.onl · etapa 2

## Alcance
Portados web/__init__.py, index.py, render.py y server.py, incluidas todas las rutas, el comando híbrido, los avisos y el resumen semanal. Sin stubs.
Los 15 archivos de static coinciden byte por byte. La huella de esta copia es `cdabd4d37367`.
El router y el índice usan la conexión de App. Los cambios de tags usan su Store, con guard dentro de la transacción de creación o edición y renombrado.

## Pruebas
- `cargo test -p tagbot-site` · test result: ok. 91 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.16s
- Doc-tests · test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
- `cargo test -p tagbot-app` · test result: ok. 44 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s
- App unitarios y doc-tests · test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
- `cargo clippy -p tagbot-site --all-targets -- -D warnings`, `cargo fmt -p tagbot-site --check` y formato de App correctos.
- Los 80 nombres de test_site.py tienen contraparte en src/tests.rs. Ninguno pendiente. El transporte grabado prueba lotes, cupos y caché sin simular la latencia real de Discord. Las pruebas de concurrencia ralentizan TagHttp.
- `node --test tests/feed.test.cjs` pasó 2/2. Solo se ajustó la ruta de reels.js.
- tools/golden/site_reference.py genera 529 casos de Python (239 textos, 218 URL, 72 mazos) y la versión. El ensayo HTTP comprueba también igualdad del JSON decodificado y una sesión de Python antes y después.

## Diferencias y riesgos
- JSON compacto UTF-8, con umbral de compresión sobre esos bytes. Gzip y deflate respetan q=0. La validación de 64 KiB incluye peticiones sin Content-Length. Datos inválidos de tipos compuestos, números Unicode, escapes Unicode sueltos y URL mal formadas pueden diferir de Python.
- Estáticos precomprimidos y versionados durante la compilación. Se usan ETags por contenido y Vary, sin los tiempos de modificación ni los rangos de FileResponse para estáticos. /m/ sí sirve rangos y rechaza enlaces simbólicos. Los archivos son privados en disco para el usuario del bot hasta que se sirven por HTTP.
- Las subidas usan un temporal, publicación sin sobrescritura y segunda comprobación de cuota. Como en Python, se compara el consumo previo con 300 MiB, por lo que el último archivo puede superar ese total.
- Se invalidan miembros al recibir cambios y al reconectar. Sin eventos de miembros sigue existiendo una ventana de 600 s y se conserva el último dato si falla Discord. La búsqueda usa Bot::query_members. Verificar intents y permisos reales.
- El lock prohíbe publicar texto, subir archivos y agregar a colecciones. Igual que en Python, permite votar, reaccionar, seguir, cambiar preferencias, borrar y quitar elementos propios. El código fuente sigue disponible para tags ocultos salvo NSFW. La respuesta del juego omite el tag si dejó de ser visible.
- El índice conserva los plazos y contadores de Python. La siguiente verificación de una página ausente se programa en 7,2 h. Igual que allí, un aviso manual o una apertura puede adelantarla. La prueba de archivo exige URL vigente y 404/410. La verificación de YouTube conserva sus propios estados.
- El motor y el lector heredan los límites de App y AI, incluidos HTML mal formado y autores importados. Un ID no numérico se muestra en las tarjetas, pero WebStore exige u64 para filtrar el feed por usuario y para dar el premio semanal. En ese caso se publica sin premio.
- Las comprobaciones sin red usan cuatro tareas. La renovación agrupa también peticiones que llegan durante un lote en curso. Los resultados listos mientras se buscan autores pueden entrar en el feed. La clave en memoria usa SHA-256.
- Queda por ensayar con el montaje completo el sellado de mensajes privados, la caché parcial de Discord y las URLs firmadas reales. No se usaron datos de producción, Discord real, servicios de IA ni el túnel.

## Integración
- `install(&mut Builder, &Arc<App>)` registra WebStore, caché, listeners y comando cuando están configurados enabled y guild_id.
- `start(Bot, CancellationToken).await` enlaza antes de devolver un JoinHandle. Propagar el error de enlace. Al cerrar, cancelar el token y esperar `handle.await??` antes de cerrar Store. Arrancar una vez tras READY.
- `Site::new(bot)?.router()` monta solo HTTP para pruebas. Conservar el Arc para llamar a `close().await`.
- Único cambio compartido en código, `App::with_unlocked` en locks.rs. Serializa las escrituras de WebStore con los cambios de lock desde un trabajador. No llamarlo dentro de otra transacción.
- py.rs reutiliza localmente prefix, whitespace y casefold de WebStore, y añade field para la conversión de escalares JSON.

## Rendimiento
`cargo build -p tagbot-site --example local_site` y, desde python-ref, `PYTHONPATH=. $TAGBOT_PYTHON -B ../crates/tagbot-site/benches/compare.py`. Usar el mismo CARGO_TARGET_DIR.
Loopback, procesos separados, perfil dev optimizado, dos trabajadores Tokio, mismo SQLite temporal con 2.000 tags fijos, un autor y una sesión. Páginas de 12, gzip, 10 peticiones de calentamiento y 240 medidas por fila. Sin latencia de proveedores. Una ejecución en máquina compartida.

| Feed | Clientes | Python p50/p95 ms | Rust p50/p95 ms | Python req/s | Rust req/s |
|---|---:|---:|---:|---:|---:|
| new | 1 | 1.975 / 2.818 | 1.280 / 1.728 | 473 | 753 |
| new | 8 | 13.742 / 14.629 | 9.081 / 12.907 | 581 | 859 |
| random seed=9 | 1 | 0.814 / 0.923 | 0.299 / 0.369 | 1217 | 3256 |
| random seed=9 | 8 | 5.149 / 7.443 | 0.742 / 1.070 | 1461 | 10646 |
| random seed=9 render=1 | 1 | 0.930 / 0.993 | 0.387 / 0.495 | 1077 | 2514 |
| random seed=9 render=1 | 8 | 5.572 / 6.650 | 0.986 / 1.410 | 1413 | 7960 |

Clasificar 2.000 tags sintéticos mixtos sin red tardó 107,6 ms. Criterion con 200 tags y router local dio 158 µs para random y 217 µs con render. No extrapolar estos tiempos a páginas externas o a la base real.
