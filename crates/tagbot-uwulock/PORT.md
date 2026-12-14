# Uwulock en el montaje de TagBot 2.0

Usar `tagbot_uwulock::install(&mut builder, &state)?` una vez sobre el builder de App. Registra los cinco comandos ocultos, los listeners y `Arc<dyn tagbot_app::ports::Sealer>`. No hay que crear otra instancia del índice ni instalar otro gancho de envío.

[Revisión de paridad, pruebas y riesgos pendientes](REVIEW.md)

## Canales con trato aparte

- `,uwudelist [canal]` saca un canal y sus hilos de uwulock: mensajes, ediciones, otros bots, reacciones, barrido y respuestas del bot. Repetirlo lo devuelve. Sin canal, enseña la lista.
- `,uwudetext [canal]` deja pasar sólo los mensajes que son un número del 1 al 500 en cifras ASCII, sin ceros delante ni nada más en el mensaje. Todo lo demás, incluida la edición de un número a otra cosa, sigue el camino normal. No incluye los hilos ni lo que digan otros bots.
- Las listas están en `guild_settings` (`uwu_delist`, `uwu_detext`) y se cargan en `install`, antes de conectar.

## Orden y recuperación

- El filtro síncrono reserva el ID y toma una copia del lock antes de que se lancen las tareas. El comando conserva el JSON original. Una vez admitido, el mensaje se procesa en el modo de entrada aunque caduque, se quite o se reemplace el lock. Un lock nuevo no alcanza hacia atrás a quien ya pasó el filtro. Los cambios de admin usan la transacción de la tienda para comprobar y cambiar el lock propio juntos.
- App comprueba el lock al **enviar**. Si sigue activo, una respuesta que cita el original espera el resultado y reconstruye la referencia a la primera copia. Un envío sin referencia puede llegar primero. Si el lock acaba antes de enviar, App deja de llamar al sellador y se pierde también esa espera. Si empieza en ese intervalo se sella la respuesta. Revisar esto si se quiere que el comando herede la política de entrada.
- Dos cadenas por canal ordenan el registro de lo dicho y las publicaciones finales. Un mensaje que no necesita copia también respeta la cadena. Así se puede reconocer el eco inmediato y borrar el segundo original mientras aún se prepara la primera copia. Una lectura REST de un evento incompleto (3 s) o del padre de otro bot (2 s) puede demorar la primera cadena. Un medio lento puede demorar la segunda. Las vistas previas temporales están fuera de la segunda cadena.
- Antes de borrar se descargan en paralelo los adjuntos que desaparecen, con límite de 20 s. Se mantiene la gracia de 4 s para adjuntos de comandos o respuestas sin voz. Tras DELETE exitoso se obtiene el webhook y se trabajan archivos y enlaces en paralelo. Un error transitorio de DELETE se reintenta una vez, 403 o 404 no publican nada. Sin permiso de webhook o ante fallo de publicación el original queda borrado. Un 404 de webhook sólo reintenta el fragmento pendiente.
- Los parches concurrentes se combinan por ID. Se revisan antes y después de DELETE. Cabe una segunda carga si cambia el material. Si cambia durante DELETE sólo se recuperan los bytes de adjuntos con el mismo ID, URL, tamaño, tipo y nombre. Los demás se omiten o se marcan como irrecuperables. Un evento posterior al borrado confirmado no resucita el mensaje. Sólo los borrados o ya desaparecidos entran en los 500 IDs terminados. Una edición posterior a un fallo puede volver a intentarlo.
- READY y tráfico en vivo comparten deduplicación. El marcador periódico se limita al menor ID en curso menos uno porque el historial excluye el límite. También se exploran canales sin último ID si hay permiso. Primera ejecución de dos minutos, máximo 20 páginas de 100 por canal. La recuperación depende de los servidores e hilos en caché, permisos, la disponibilidad de REST y el límite de páginas. No recupera ediciones de IDs anteriores al marcador. Una caída tras borrar y antes de publicar pierde la copia.

## Diferencias y dudas de paridad

- Se usa el JSON sin tipar. Campos desconocidos, componentes, flags dudosos y embeds impiden el atajo de texto sin cambios. Se intenta borrar tipos ajenos a los ordinarios y respuestas, con la excepción de los avisos de hilo sin cambio de texto. Python ignoraba otros tipos de sistema. Puede haber borrados de más. Sin servidor se intenta localizar el canal en caché. Sin canal, ID o servidor identificable no hay moderación fiable. El camino sin servidor se admite en la tarea asíncrona y no tiene el mismo orden garantizado.
- Hay lecturas REST para ediciones parciales y referencias sin autor. Si fallan con locks en ese servidor se intenta borrar incluso a riesgo de borrar algo ajeno. Se mantiene la ventana de 120 s de ediciones con fecha explícita. Se comprueba también la interacción antigua. Se guardan los nombres en el mismo estado, en segundo plano y con escritura serializada. Al superar 40 se expulsa el primero de la lista en memoria, que se guarda ordenada. El conjunto de Python expulsaba uno arbitrario. Se pueden recordar alias distintos. Tras error de renombrado se permite reintentar en una actualización futura.
- Los tiempos de eco se toman al admitir, no cuando se ejecuta la tarea. Ediciones en vuelo pueden añadir entradas entre las cinco últimas. La caché de miembros, el nombre del webhook, la atribución a un padre y el orden entre canales pueden producir decisiones distintas. App aporta el patrón de nombre incluso sin instalar Chat. Las tablas Unicode de Rust y CPython no garantizan equivalencia en todos los caracteres. `py` implementa los espacios extra, dígitos decimales y categorías de letras de Python.
- Las respuestas conservan las opciones finales, con referencia en el primer fragmento. Una edición larga conserva sólo el primer fragmento para no enviar el resto fuera de la edición privada. Se aplazan interacciones lentas con su privacidad. Se conserva el spoiler al pasar de archivo a texto. Se sellan encuestas y texto de componentes v2, se rechazan los reenvíos directos, los componentes de medios 11–13 y los tipos de componente desconocidos, se quita también vídeo remoto al sellar archivos y se actualizan miniaturas de adjuntos. Se escapan nombres de respuesta con el helper común. Faltan datos reales para comparar nombres y avatares de reserva, duración de encuestas inferida de la caducidad, CDN de stickers, aliases de comandos y límites de Discord.
- El cliente de red común restringe destinos y bytes. Se limita el seguimiento de imágenes de páginas y se rechazan delimitadores dudosos al montar una vista previa. La limpieza usa el token del webhook y, si falla, la ruta del canal. MIME, normalización de URL, selección de la vista real, extensiones y nombres raros de archivo pueden diferir de aiohttp, mimetypes y pathlib.
- El OCR usa el cliente compartido, 200 reservas por persona y día UTC en memoria y coste registrado por respuesta. La caché de 300 entradas incluye el número de cuadros además del hash JPEG y agrupa lecturas simultáneas. Exige tipos válidos y cajas finitas. Rechaza 40 líneas antes de filtrar vacías. Al fallar la lectura se pixela, al fallar la conversión se quita el archivo. Sólo JPEG, PNG, GIF y WebP pueden conservar los bytes tras una lectura sin texto. Hay un límite adicional de 100 000 cuadros y un mínimo de dos píxeles al redondear vídeo par.
- No hay garantía de igualdad visual. Decodificadores, orientación, muestreo, transparencia, escalado, JPEG de entrada, paleta, tipografía, contraste, recorte y redondeo de cajas pueden cambiar la lectura o dejar píxeles que Pillow cubría. Se usó un servidor local de visión y ffmpeg real sobre datos sintéticos. No se midió al modelo real ni se validó contra Discord.

## Riesgos que ya tiene Python

- Una vista temporal de GIF puede verse antes de la lectura. Si se pierde la respuesta del POST, falla la limpieza o el destino cambia, puede quedar contenido sin verificar. Respetar la referencia mantiene ese riesgo.
- Doce muestras pueden perder texto entre cuadros, una lectura sin texto puede ser errónea y pixelar a 14 píxeles puede conservar detalles en originales diminutos. Los archivos devueltos sin recodificar pueden traer metadatos u otras pistas. El renombrado conserva la extensión, que puede contener texto.
- Cinco mensajes, 20 s de eco, 12 s de espera de comando, dos respuestas para aprender una palabra y nombres conocidos no cubren todas las atribuciones. La interacción o una referencia con autor conocido pueden decidir antes de comparar texto. Las etiquetas de controles clásicos y los iconos de autor y pie de embed se consideran del bot. Revisar que ningún comando los construya con entrada libre.
- Sin Gestionar mensajes no se puede retirar el original. Sin Gestionar hilos puede quedar el nombre original. El cupo de visión se reinicia al reiniciar el proceso. El límite de historial y el marcador global pueden dejar huecos. La exclusión del primer ID en curso por el marcador se corrige aquí.

## Cobertura de test_uwulock.py

El índice siguiente usa los nombres de la referencia. Hay 51 pruebas con el mismo nombre en este crate, 14 en otros y un caso de integración pendiente. No implica que todos los dobles de prueba sean idénticos.

- En el montaje final repetir los comandos de escritura y eco con Tags, Chat, Images, Agent, Media, Community y tienda. Aquí se usan comandos registrados de prueba, el guard real de App, la base en memoria, el cliente de imágenes con servidor local y REST simulado. Se comprueban los contextos por la entrega observable, sin una clase derivada. Revisar que ninguna entrega pública tome un atajo directo por REST.
- El único nombre pendiente recorre alta, lista, prohibición de delegar de nuevo y baja de administradores. Los comandos pertenecen a Agent. Hay cobertura parcial en `delegated_admins_cannot_ban` y en las pruebas de comandos ocultos. Comprobar también que el admin concedido puede ejecutar uwulock en el mismo bot.
- Las pruebas de fallo de archivo usan datos corruptos y respuestas mal formadas en vez de excepciones inyectadas en Python. El cupo se comprueba directamente sin emitir 200 solicitudes. Los vídeos usan archivos locales. No se ejercitaron cortes reales de red, límites de Discord ni caducidad real de CDN.

| Prueba en Python | Archivo de la prueba Rust |
| --- | --- |
| `test_spanish_sounds` | [tagbot-uwu/tests/text.rs](../tagbot-uwu/tests/text.rs) |
| `test_every_message_changes_and_ends_in_a_face` | [tagbot-uwu/tests/text.rs](../tagbot-uwu/tests/text.rs) |
| `test_shouting_gets_loud_faces_and_decorations_vary` | [tagbot-uwu/tests/text.rs](../tagbot-uwu/tests/text.rs) |
| `test_japanese_words_interjections_and_honorifics` | [tagbot-uwu/tests/text.rs](../tagbot-uwu/tests/text.rs) |
| `test_discord_syntax_is_left_alone` | [tagbot-uwu/tests/text.rs](../tagbot-uwu/tests/text.rs) |
| `test_faces_never_turn_into_formatting` | [tagbot-uwu/tests/text.rs](../tagbot-uwu/tests/text.rs) |
| `test_durations` | [tagbot-uwulock/src/tests.rs](../tagbot-uwulock/src/tests.rs) |
| `test_bad_durations` | [tagbot-uwulock/src/tests.rs](../tagbot-uwulock/src/tests.rs) |
| `test_long_messages_are_split_and_names_are_accepted_by_discord` | [tagbot-uwulock/src/tests.rs](../tagbot-uwulock/src/tests.rs) |
| `test_admins_and_locks_are_stored` | [tagbot-core/tests/related.rs](../tagbot-core/tests/related.rs) |
| `test_only_the_main_admin_can_name_admins` | Montaje con Agent |
| `test_admins_lock_people_with_a_timer` | [tagbot-uwulock/tests/uwulock/cases.rs](../tagbot-uwulock/tests/uwulock/cases.rs) |
| `test_who_cannot_be_locked_or_unlock_themselves` | [tagbot-uwulock/tests/uwulock/cases.rs](../tagbot-uwulock/tests/uwulock/cases.rs) |
| `test_locks_expire_and_survive_a_restart` | [tagbot-app/tests/cases/policies.rs](../tagbot-app/tests/cases/policies.rs) |
| `test_commands_are_hidden_prefix_commands` | [tagbot-uwulock/tests/uwulock/cases.rs](../tagbot-uwulock/tests/uwulock/cases.rs) |
| `test_locked_messages_are_reposted_in_uwu_as_the_person` | [tagbot-uwulock/tests/uwulock.rs](../tagbot-uwulock/tests/uwulock.rs) |
| `test_what_is_left_alone` | [tagbot-uwulock/tests/uwulock.rs](../tagbot-uwulock/tests/uwulock.rs) |
| `test_replies_keep_a_link_and_an_old_webhook_is_reused` | [tagbot-uwulock/tests/uwulock.rs](../tagbot-uwulock/tests/uwulock.rs) |
| `test_a_deleted_webhook_is_replaced` | [tagbot-uwulock/tests/uwulock.rs](../tagbot-uwulock/tests/uwulock.rs) |
| `test_commands_do_not_evade_the_lock` | [tagbot-uwulock/tests/uwulock.rs](../tagbot-uwulock/tests/uwulock.rs) |
| `test_the_bot_replies_to_the_repost` | [tagbot-uwulock/tests/uwulock.rs](../tagbot-uwulock/tests/uwulock.rs) |
| `test_images_get_the_frame` | [tagbot-uwulock/tests/uwulock/pictures.rs](../tagbot-uwulock/tests/uwulock/pictures.rs) |
| `test_files_cannot_be_saved_in_tags` | [tagbot-uwulock/tests/uwulock/cases.rs](../tagbot-uwulock/tests/uwulock/cases.rs) |
| `test_frame_handles_gifs_odd_shapes_and_bad_files` | [tagbot-imaging/tests/images.rs](../tagbot-imaging/tests/images.rs) |
| `test_a_failed_repost_does_not_keep_the_original` | [tagbot-uwulock/tests/uwulock.rs](../tagbot-uwulock/tests/uwulock.rs) |
| `test_missing_webhook_retries_only_the_unsent_chunk` | [tagbot-uwulock/tests/uwulock.rs](../tagbot-uwulock/tests/uwulock.rs) |
| `test_nothing_is_posted_if_the_original_cannot_be_deleted` | [tagbot-uwulock/tests/uwulock.rs](../tagbot-uwulock/tests/uwulock.rs) |
| `test_the_original_is_deleted_before_anything_is_posted` | [tagbot-uwulock/tests/uwulock.rs](../tagbot-uwulock/tests/uwulock.rs) |
| `test_a_picture_of_text_becomes_text` | [tagbot-uwulock/tests/uwulock/pictures.rs](../tagbot-uwulock/tests/uwulock/pictures.rs) |
| `test_text_over_a_picture_is_repainted` | [tagbot-uwulock/tests/uwulock/pictures.rs](../tagbot-uwulock/tests/uwulock/pictures.rs) |
| `test_what_cannot_be_read_is_pixelated` | [tagbot-uwulock/tests/uwulock/pictures.rs](../tagbot-uwulock/tests/uwulock/pictures.rs) |
| `test_pictures_without_text_only_get_the_frame` | [tagbot-uwulock/tests/uwulock/pictures.rs](../tagbot-uwulock/tests/uwulock/pictures.rs) |
| `test_pictures_are_not_read_without_need` | [tagbot-uwulock/tests/uwulock/pictures.rs](../tagbot-uwulock/tests/uwulock/pictures.rs) |
| `test_readings_and_transparent_pictures` | [tagbot-uwulock/src/tests.rs](../tagbot-uwulock/src/tests.rs) |
| `test_moving_pictures_are_repainted_too` | [tagbot-uwulock/tests/uwulock/pictures.rs](../tagbot-uwulock/tests/uwulock/pictures.rs) |
| `test_long_voice_notes_can_be_converted` | [tagbot-uwulock/tests/uwulock/clips.rs](../tagbot-uwulock/tests/uwulock/clips.rs) |
| `test_voices_come_out_high_pitched` | [tagbot-uwulock/tests/uwulock/clips.rs](../tagbot-uwulock/tests/uwulock/clips.rs) |
| `test_videos` | [tagbot-uwulock/tests/uwulock/clips.rs](../tagbot-uwulock/tests/uwulock/clips.rs) |
| `test_an_unexpected_error_does_not_let_the_file_through` | [tagbot-uwulock/tests/uwulock/pictures.rs](../tagbot-uwulock/tests/uwulock/pictures.rs) |
| `test_an_error_while_changing_a_file_removes_it` | [tagbot-uwulock/tests/uwulock/pictures.rs](../tagbot-uwulock/tests/uwulock/pictures.rs) |
| `test_text_files_names_and_oversized_files` | [tagbot-uwulock/tests/uwulock/pictures.rs](../tagbot-uwulock/tests/uwulock/pictures.rs) |
| `test_disguised_text_does_not_pass` | [tagbot-uwu/tests/text.rs](../tagbot-uwu/tests/text.rs) |
| `test_sealing_keeps_what_discord_needs` | [tagbot-uwu/tests/text.rs](../tagbot-uwu/tests/text.rs) |
| `test_forwarded_messages` | [tagbot-uwulock/tests/uwulock/pictures.rs](../tagbot-uwulock/tests/uwulock/pictures.rs) |
| `test_stickers` | [tagbot-uwulock/tests/uwulock/pictures.rs](../tagbot-uwulock/tests/uwulock/pictures.rs) |
| `test_polls` | [tagbot-uwulock/tests/uwulock/cases.rs](../tagbot-uwulock/tests/uwulock/cases.rs) |
| `test_edited_messages` | [tagbot-uwulock/tests/uwulock/cases.rs](../tagbot-uwulock/tests/uwulock/cases.rs) |
| `test_letter_reactions_are_removed` | [tagbot-uwulock/tests/uwulock/cases.rs](../tagbot-uwulock/tests/uwulock/cases.rs) |
| `test_thread_names` | [tagbot-uwulock/tests/uwulock/cases.rs](../tagbot-uwulock/tests/uwulock/cases.rs) |
| `test_a_locked_admin_cannot_replace_their_lock` | [tagbot-uwulock/tests/uwulock/cases.rs](../tagbot-uwulock/tests/uwulock/cases.rs) |
| `test_the_bot_does_not_speak_for_them` | [tagbot-uwulock/tests/uwulock/pictures.rs](../tagbot-uwulock/tests/uwulock/pictures.rs) |
| `test_tags_cannot_be_written_from_buttons_or_the_web_either` | [tagbot-uwulock/tests/uwulock/cases.rs](../tagbot-uwulock/tests/uwulock/cases.rs) |
| `test_contexts_are_the_locked_kind` | [tagbot-uwulock/tests/uwulock/pictures.rs](../tagbot-uwulock/tests/uwulock/pictures.rs) |
| `test_links_that_may_show_a_picture` | [tagbot-uwulock/src/tests.rs](../tagbot-uwulock/src/tests.rs) |
| `test_a_link_to_a_picture_of_text_becomes_text` | [tagbot-uwulock/tests/uwulock/pictures.rs](../tagbot-uwulock/tests/uwulock/pictures.rs) |
| `test_a_gif_the_bot_cannot_download_is_checked_once_posted` | [tagbot-uwulock/tests/uwulock/pictures.rs](../tagbot-uwulock/tests/uwulock/pictures.rs) |
| `test_other_links` | [tagbot-uwulock/tests/uwulock/pictures.rs](../tagbot-uwulock/tests/uwulock/pictures.rs) |
| `test_a_link_to_a_picture_with_text_is_uploaded` | [tagbot-uwulock/tests/uwulock/pictures.rs](../tagbot-uwulock/tests/uwulock/pictures.rs) |
| `test_no_word_gets_through` | [tagbot-uwu/tests/text.rs](../tagbot-uwu/tests/text.rs) |
| `test_what_a_single_letter_or_a_link_shows` | [tagbot-uwu/tests/text.rs](../tagbot-uwu/tests/text.rs) |
| `test_long_messages_and_embeds_fit` | [tagbot-uwulock/src/tests.rs](../tagbot-uwulock/src/tests.rs) |
| `test_other_bots_do_not_speak_for_them` | [tagbot-uwulock/tests/uwulock/cases.rs](../tagbot-uwulock/tests/uwulock/cases.rs) |
| `test_messages_sent_while_the_bot_was_down_are_swept` | [tagbot-uwulock/tests/uwulock/cases.rs](../tagbot-uwulock/tests/uwulock/cases.rs) |
| `test_locked_people_cannot_write_tags_or_post_on_the_web` | [tagbot-uwulock/tests/uwulock/cases.rs](../tagbot-uwulock/tests/uwulock/cases.rs) |
| `test_letters_made_of_signs_and_drawings` | [tagbot-uwu/tests/text.rs](../tagbot-uwu/tests/text.rs) |
| `test_bots_that_post_as_the_person_or_tag_who_asked` | [tagbot-uwulock/tests/uwulock/cases.rs](../tagbot-uwulock/tests/uwulock/cases.rs) |
