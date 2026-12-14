# Ensayo del montaje de TagBot 2.0 contra Python 1.50.2

**No sustituir todavía el proceso de producción.** Las seis pruebas ignoradas reproducen salidas sin sellar, una referencia al mensaje borrado y una devolución incorrecta de cuota. Verificar las correcciones con `cargo test --offline -p tagbot-bot --test integration -- --include-ignored`.
Se usaron los siete módulos de `assemble`, SQLite en memoria y en disco temporal, el transporte grabador de Discord, HTTP y SSE locales, PNG local, ffmpeg y las rutas reales del sitio. No se usaron credenciales ni datos de producción.
El subproceso Unix recibe READY, RESUMED y READY. Verifica un solo sitio y una sola copia, SIGTERM con `,ask` pendiente y salida 1 por puerto ocupado. Se prueban los diagnósticos 4004 y 4014 y 160 entradas parciales o malformadas. La conexión tiene guard no Send y transacciones síncronas. Se comprueba también una escritura con dos streams abiertos.
El ensayo de vuelta alterna escritores Python → Rust → Python → Rust y repite los dos últimos pasos en una restauración. Comprueba integridad y claves foráneas, 40 altas, importación, alias, versiones, variables, usos, votos, puntos, compra, locks, memoria, sesión y coste de agente, imágenes, sesiones web, comentarios y contenido. Usa `TAGBOT_PYTHON` o el entorno de desarrollo indicado en PORTING y la referencia congelada con -B.
Faltan una copia autorizada de datos y archivos reales, perfiles de carga y latencia, comparación exhaustiva de respuestas y verificación del gasto concurrente y diferido. En un servidor de prueba comprobar intents, registro remoto, reconexión, permisos, MD, caducidad de interacciones y URL, webhooks, límites de subida y CDN, vídeo, OCR y facturación real. Acordar umbrales y rollback con un solo escritor.

## Pruebas
En Bot, App y Core, 136 pruebas pasan y 6 quedan ignoradas. Las seis fallan al ejecutarlas expresamente. Clippy con `--all-targets -- -D warnings` y formato pasan. Se comparan cinco páginas de ayuda completas con Python en ejecución, además de los 385 casos dorados de App y 447 de Core. Sin ficheros dorados nuevos.
Orden de Cargo con `--offline -p tagbot-bot -p tagbot-core -p tagbot-app --no-fail-fast` · App (lib, app), Bot (lib, main, cli, integration), Core (lib, golden, importer, related, storage) y documentación de los tres.
```text
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 46 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.11s
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 20 passed; 0 failed; 6 ignored; 0 measured; 0 filtered out; finished in 4.58s
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 20 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
test result: ok. 18 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
```
Cruces cubiertos por nombre de Python, sin duplicar todas las aserciones unitarias de cada módulo.
- [x] Catálogo con y sin Web y ayuda · `test_cogs_and_commands_are_registered_for_prefix_only`, `test_commands_and_help_page`, `test_command_is_registered_and_listed_in_help`, `test_about_shows_the_chat_and_search_provider`, `test_bot_help_lists_only_real_commands`. Se cuentan las sintaxis de grupo y alias. Python tampoco enumera la propia ayuda ni el menú de mensaje «Guardar como tag».
- [x] Tags y Chat con Images · `test_generate_image_tool_attaches_one_image_and_uses_the_image_quota`, `test_the_answer_with_an_image_is_sent_with_the_file`, `test_tag_image_functions_share_the_limits_and_refund_failures`, `test_chat_image_generates_or_edits_with_the_same_quota` (generación).
- [x] Veto, administradores, canales e hilos · `test_banning_stops_a_running_agent_task`, `test_banned_people_cannot_use_any_ai_feature`, `test_mentions_and_agent_replies_from_banned_people_are_ignored`, `test_only_the_main_admin_can_name_admins`, `test_listener_triggers_on_mention_or_reply_to_chat_answers_only`, `test_mentions_outside_allowed_channels_are_ignored_silently`.
- [x] Repost, errores, archivos, ediciones, seguimientos y canal de respaldo · `test_the_bot_replies_to_the_repost`, `test_the_bot_does_not_speak_for_them`, `test_commands_do_not_evade_the_lock`, `test_contexts_are_the_locked_kind`, `test_a_failed_repost_does_not_keep_the_original`. Se prueban tag, Chat, Agent, Images, Media, puntos y tienda. Véanse las excepciones abajo.
- [x] Tienda, botón y modal ya abiertos, prefijo, slash, menú y API · `test_profile_rankings_and_paying` (perfil y pago), `test_the_shop_menu_buys_a_lock_once_even_with_a_double_click`, `test_tags_cannot_be_written_from_buttons_or_the_web_either`, `test_locked_people_cannot_write_tags_or_post_on_the_web`, `test_votes_are_shared_with_the_bot`, `test_login_link_is_single_use`.
- [x] Filtros y copias · `test_nsfw_cannot_be_bypassed_through_alias_chain_or_nested_call`, `test_feed_skips_nsfw_and_aliases`, `test_backup_loop_makes_one_daily_copy`, `test_backup_loop_survives_sqlite_errors` (este último en App).

## Diferencias y defectos
- Core comprueba el guard de create, edit, append, restore y rename dentro de la transacción para cerrar la carrera con una compra. App conserva el día UTC de la reserva de imágenes al cobrar y devolver. Se corrige el saldo negativo que permitía Python, sin cambiar el esquema.
- Se mantiene `estimate_cost` como Option en Imaging. App rechaza una calidad sin precio también en configuración programática antes de iniciar HTTP. Python daría KeyError. Se conserva el diagnóstico de la configuración por entorno.
- App identifica el servidor de un envío sin guild_id solo cuando el canal pertenece a un servidor en caché. Pasa también `review_guildless_command_uses_cached_channel_for_reply` de UwuLock al incluir ignoradas. El gancho protege la entrega y no cambia el enrutamiento de comandos.
- Dos correcciones mínimas de compilación durante el montaje en paralelo, `key.clone()` en discord/src/ui.rs y receptor `self: &Shared` en site/src/people.rs. La prueba App de adjunto slash comprueba ahora confirmación 5 seguida de subida por webhook.
- [ ] Tags y UwuLock · `locked_history_selector_does_not_echo_raw_versions` reproduce texto de una versión en la etiqueta pública de info:version. Sellar las etiquetas dinámicas sin cambiar los valores de selección.
- [ ] Chat · `locked_memory_selector_does_not_echo_raw_facts` muestra notas originales en las etiquetas de memory:forget en MD. `locked_memory_dm_update_keeps_the_originating_guild_policy` devuelve el embed sin sellar tras borrar una nota. Conservar en la vista el servidor que la abrió. El MD lo recibe el titular.
- [ ] Visual · `locked_caption_never_renders_raw_text_even_if_ocr_misses_it` recibe un PNG idéntico byte por byte al de una persona sin lock si el OCR no ve texto. Sellar el argumento de caption antes de dibujar y revisar meme. La detección positiva sí pasa.
- [ ] Discord · `partial_message_reply_waits_for_the_repost` muestra que sin guild_id la respuesta sellada puede llegar antes del borrado y apuntar al original. Inferir el servidor del canal en caché antes de filtrar listeners en Bot::publish. Con guild_id se verifican orden y referencia en nueve caminos.
- [ ] Agent · `agent_rejection_refunds_the_original_utc_day` reproduce saldos (1, −1) tras un 403 al crear sesión. Core ya permite corregirlo. Reservation debe guardar la fecha UTC al comprobar y reservar, y reutilizarla en Drop. Repetir también `failed_agent_run_crossing_midnight_refunds_the_original_day` en Agent.
Las seis reproducciones están en [locks.rs](tests/cases/locks.rs) y [providers.rs](tests/cases/providers.rs).

## API y ejecución
- `tagbot_bot::assemble(&Arc<App>)` y `verify(&Bot, web)` montan y validan antes de sincronizar. El transporte sustituible de arranque queda privado.
- `Store::utc_day()` devuelve NaiveDate. Pasar esa fecha como primer argumento de `image_usage_on`, `image_record_on`, `agent_usage_on` y `agent_record_on`. Las API de hoy siguen disponibles. `App::reserve_images` retiene la fecha automáticamente.
- Sin adaptadores nuevos en producción. Las pruebas sustituyen TagHttp para el adjunto, usan Builder::test para Discord y axum local para IA. Sin auxiliares de semántica Python, optimizaciones ni mediciones de velocidad nuevas.
