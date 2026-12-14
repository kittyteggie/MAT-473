# Revisión de mika.onl, tags y puntos frente a Python 1.50.2
Revisión local de site, web, tags, net, engine y community. Se compararon las rutas y sus controles con web/server.py, los contratos consumidos por los JS y los flujos de Discord con el código Python. Sin datos de producción ni llamadas a servicios reales. El informe original de la etapa 2 describe el estado anterior a estos cambios.

## Hallazgos por impacto

1. **Corregido en engine/src/lib.rs, nested.** Como en Python, un fallo al analizar los argumentos del hijo dejaba activo su ámbito al recuperar el error. Ahora se valida antes de cambiar de contexto, incluidas las claves de almacenamiento. Prueba en bounds.rs. En differential.rs se conserva el oráculo Python y se comprueba explícitamente la única divergencia de texto de ese corpus (caso 4750, ahora devuelve el nombre del padre).
2. **Corregido en site/src/people.rs y web/src/store/session.rs.** La caché del gateway podía renovar permisos indefinidamente y Python también reutilizaba la ficha anterior al fallar Discord. El plazo de 600 s empieza al recibir la ficha. Caducada, se consulta a Discord, un fallo transitorio devuelve 503 y una baja confirmada revoca las sesiones. La renovación comprueba en la misma sentencia que la sesión sigue vigente. Pruebas de caducidad, fallo temporal, baja, cierre y canje simultáneo.
3. **Corregido en tags/src/info.rs.** Python protegía el código en raw, pero las versiones y el modal podían enseñar texto NSFW en un canal normal. Se ocultan las opciones y se vuelven a comprobar al pulsar, incluso en menús anteriores al cambio de marca. Prueba en menus.rs.
4. **Corregido en tags/src/{lib,info,write,votes,feed}.rs.** El buscador acepta también IDs de origen. Una ficha antigua podía apuntar a otra importación y las operaciones por nombre podían competir con un renombrado entre lecturas. Se comprueba el ID interno en la transacción. Como Python, el feed podía votar tras un borrado. Ahora aplica el control de los botones persistentes. Pruebas de ficha obsoleta y voto tras borrar.
5. **Pendiente en tagbot-app/src/services/discord.rs, find_user.** Igual que services.py, una consulta por ID admite el perfil público global si no figura en la caché del servidor. La política estricta solicitada necesita comprobar pertenencia en el adaptador. Se dejó la prueba ignorada explicit_user_lookup_stays_in_the_invoking_guild en tags/tests/cases/commands.rs y se verificó que falla por la consulta global. Los canales y el historial sí se resuelven dentro del servidor.
6. **Corregido en site/src/server.rs y social.rs.** Como Python, se consultaba la visibilidad antes de esperar el cuerpo de votos, comentarios y reacciones. Ahora se consulta después. Otra persona o un cuerpo inválido podían consumir una ronda del juego. Ahora se consume una vez y solo por su jugador. Pruebas con cuerpo diferido y dos sesiones.
7. **Corregido en community/src/points.rs.** Un trabajador anterior a medianoche que terminara después de otro del día nuevo podía retroceder last_day y repetir premios. Python procesaba el cálculo sin ceder el turno. La prueba invierte el orden en medianoche de Lima. Se conserva el punto por mensaje, sin recalcular retroactivamente una meta anterior.
8. **Corregido en net/src/http.rs.** Al redirigir al mismo host y puerto explícito con otro esquema, Python y Rust conservaban Authorization y Cookie. Ahora los limita al mismo origen completo. Prueba con cambio de esquema, host y puerto.
9. **Corregido en site/src/assets.rs.** Python seguía enlaces simbólicos y Rust solo rechazaba el archivo enlazado. Se rechaza también un web-media enlazado al leer o publicar. Prueba Unix. El directorio padre debe ser privado del bot. El chequeo y la apertura son pasos separados.
10. **Corregido en site/src/feed.rs y web/src/store/feed.rs.** Python comparaba el ID de autor como texto. Rust perdía autores no numéricos o confundía ceros iniciales. Prueba de los tres casos conservando IDs JSON de tipo cadena.
11. **Corregido en site/src/{server,cog,people}.rs.** Las purgas de sesiones y enlaces recorren tablas sin índice de caducidad. Pasaron a trabajadores en HTTP y Discord. Se probó el canje simultáneo y se conservaron las pruebas de cierre y creación de enlaces.
12. **Cambio concurrente en Discord.** Ahora se confirma antes de subir cualquier archivo. Se adaptaron las pruebas en tags/tests/cases/media.rs para exigir confirmación pública y envío posterior, incluso con caché. Las respuestas rápidas de texto siguen siendo directas.

## Equivalencias y límites

- 45 rutas Python, con 39 de API. El ensayo de las 36 privadas exige sesión, cabeceras exactas incluidas CSP y HSTS, y rechazo de escrituras sin Origin. Me, login y logout son públicos. Se conserva la comprobación de host de Python y JSON salvo DELETE y upload. El origen público y Host deben llegar correctamente desde el túnel.
- Enlaces aleatorios de 32 bytes, SHA-256 en SQLite, canje atómico, 10 minutos, sesión de 30 días y renovación diaria. Cookie HttpOnly, SameSite=Lax, Path=/ y Secure con HTTPS. Sin redirección HTTP del sitio. El frontend conserva los 15 archivos de Python byte por byte. Se inspeccionaron los accesos a campos de tarjetas, perfiles, comentarios, actividad, juego y colecciones. No se ejecutó el navegador.
- JSON limitado a 64 KiB incluso sin longitud conocida. Se conservan paginación, clases de feed, límites de búsqueda y argumentos. Los tipos anómalos y números Unicode siguen teniendo las diferencias de REPORT.md. JSON se serializa con serde_json y los textos del DOM no usan innerHTML.
- Subidas de 25 MiB con las nueve firmas de Python, nombre aleatorio, publicación temporal sin sobrescribir y segunda comprobación de cuota. Se conserva el umbral previo de 40 archivos o 300 MiB, por lo que la última subida puede superar los bytes. /m/ es público con MIME fijo, nosniff, sandbox y rangos. Las firmas no validan el archivo completo.
- Se conservaron la lectura de fuente oculta salvo NSFW y las excepciones de uwulock de Python para votar, seguir, preferencias, borrar o quitar. Creación, edición, comentarios, subidas y altas en colecciones vuelven a validar el lock al publicar. Alias y llamadas anidadas comprueban toda la cadena. Se revisaron autor, gestor, bloqueo, nombres reservados e importación y exportación.
- Unfurl, metadatos y comprobación de medios usan Site::fetch y el cliente de net. El refresco de adjuntos usa REST de Discord. Sin otro cliente de descargas en producción. Se validan las direcciones resueltas y cada salto, sin proxy de entorno, con límites antes y después de descomprimir.
- El camino inline de Discord ya se limita a 4096 bytes y sustituciones sencillas. Bucles, regex y servicios pasan a render_async con 24 permisos y plazo de 180 s. Web añade ocho permisos y 20 s de ejecución. Hay 450 operaciones y 32 niveles. El plazo de regex es cooperativo, no interrumpe una compilación o búsqueda en curso.
- Pagos, compras y premios usan transacciones. El filtro de mensajes descarta en memoria y conserva 15 s de actividad, sin recorrido por usuario. Clasificación, listas, ranking, importación y exportación pasan a trabajadores. Hay mutex asíncronos por vista durante la edición para ordenar clics, sin retener la conexión. Consultas indexadas en línea aún pueden esperar a otro escritor. No se midió la latencia bajo carga.

## Antes del cambio

- Probar el túnel HTTPS, Origin y Host, cookies y logout en dos dispositivos, rangos y reproducción de archivos, CSP y actualización del service worker.
- Con cuentas de prueba comprobar cambios de rol, salida del servidor, reconexión, permisos de hilos NSFW, formularios abiertos, enlaces privados y sellado de respuestas.
- Verificar con Discord adjuntos firmados, clics en cola, caducidad, votos tras reinicio y tiempos de respuesta de slash con archivos. Comparar los scripts reales con una copia autorizada antes de migrar.

Cargo en las seis crates con --offline y target-site, 364 correctas, dos ignoradas (oráculo opcional de fuzz y consulta global comprobada aparte). 17.538 entradas en los JSON de referencia. Clippy --all-targets -- -D warnings, fmt --check y Node 2/2 correctos. Nuevas API WebStore::feed_for_owner y renew_if_active. Sin cambios de esquema ni dependencias.
```text
test result: ok. 52 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.11s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 4 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.12s
test result: ok. 26 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.14s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s
test result: ok. 98 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.21s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 100 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 1.84s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 4.36s
test result: ok. 36 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
