# Revisión de uwulock frente a TagBot 1.50.2

Se revisaron las reglas de las versiones 1.41–1.50.2, los tres módulos Python, las pruebas de referencia, la caché, el despacho y el gancho de App. Los casos nuevos se llaman `review_*` en [cases.rs](tests/uwulock/cases.rs) y [pictures.rs](tests/uwulock/pictures.rs).

## Hallazgos por impacto

1. **Pendiente en Discord y App.** Al faltar `guild_id` en un comando de un canal de servidor conocido, el listener recupera el servidor y borra el mensaje, pero el comando conserva el evento sin corregir. El gancho devuelve la respuesta literal. En Python ambos usan el servidor del mensaje. En el transporte de prueba se vio «texto secreto» sin transformar. Resolver el servidor antes de separar comando y listeners, sin atribuir los MD a un servidor. Reproducir con `cargo test -p tagbot-uwulock --test uwulock review_guildless -- --ignored`. No se comprobó con tráfico real.
2. **Corregido en events.rs y audit.rs.** Un GET atrasado sustituía la edición que sí traía el texto o el botón. Ahora completa los datos del evento y prevalece si muestra una versión posterior. Un parche de vista previa con fecha nula tampoco puede ocultar una edición posterior. Python revisaba el mensaje del evento.
3. **Corregido en events.rs.** Un parche en cola podía borrar el ID del autor, el comando original o la atribución de un bot antes de examinarlos. Se preserva la identidad, se audita el original y se publica la última versión disponible. La procedencia incoherente se comprueba por REST.
4. **Corregido en events.rs y audit.rs.** Python comprueba la atribución antes de esperar en red. En Rust se podía perder el lock durante la espera de otro mensaje o la consulta del autor. Los bots y eventos incompletos conservan los locks del servidor al entrar. Las ediciones pendientes recogen también los vigentes cuando llegan.
5. **Corregido en send.rs.** Un envío marcado privado sólo con el bit 64 del JSON podía confirmar la interacción o publicar los primeros fragmentos en público. Se aplica la privacidad desde el primer envío, como con la opción de Python.
6. **Corregido en repost.rs.** Con permisos vacíos por falta de caché se abandonaba el original. Para mensajes que requieren cambios se intenta sólo el borrado, como al fallar la consulta en Python. Si Discord lo deniega, el mensaje permanece. Con permisos conocidos insuficientes se mantiene el aviso.
7. **Corregido en audit.rs y tagbot-uwu.** Letras y dígitos añadidos después de Unicode 15.1 alteraban nombres e identificadores de botones respecto a CPython 3.13. Se reutilizan sus tablas de caracteres. No cambió la transformación del texto.
8. **Corregido en text.rs, repost.rs y send.rs.** La ruta JSON aceptaba referencias de tipo desconocido como texto simple y permitía publicar reenvíos directos o componentes sin conversor. Se fuerza la revisión del original y se rechazan esos envíos. Python reconstruye las copias entrantes y usa objetos tipados.
9. **Corregido en repost.rs.** Durante DELETE, cambiar una descripción o quitar otro archivo descartaba incluso los adjuntos intactos. Se reutilizan sólo los bytes cuya identidad sigue comprobada. Python podía publicar la versión anterior completa.
10. **Corregido en media.rs.** Un nombre de URL decodificado con comillas o controles podía invalidar toda la petición multipart de Rust. Se sustituyen esos caracteres al renombrar.

## Cobertura y decisiones

- Se cotejaron permisos, comandos y duración, ambos modos, escrituras, llamadas al bot, texto sin cambios, reacciones, hilos, nombres, botones anidados, referencias, ecos, avisos de hilo y barrido de READY. Las pruebas cubren reintentos de DELETE, webhook reemplazado, orden de dos mensajes, baja del lock y recuperación con SQLite en memoria.
- Se verificaron las entregas de Context, errores, seguimientos, MD desde el servidor, actualizaciones, edición original y de canal, referencias al primer fragmento, límites UTF-16, embeds, encuestas, stickers y reenvíos. Mantener el primer fragmento de una edición larga evita que el framework publique el resto como mensajes nuevos. Se pierde la cola. Eliminar mensajes de tipo desconocido puede descartar avisos que Python deja.
- Visión simulada en bucle local y ffmpeg real con material sintético. Se comprobaron texto, adjuntos corruptos o grandes, fotos, GIF, presentaciones, voz, vídeo, enlaces y limpieza tras agotar el tiempo. La reserva diaria se prueba por separado. Los fallos de lectura pixelan y los de conversión quitan el archivo. La equivalencia visual y los límites efectivos de Discord siguen sin verificación en vivo.
- API de instalación sin cambios. Se exportan `tagbot_uwu::is_alphanumeric` e `is_decimal`. El camino normal de personas sin lock no copia el índice. Los bots, eventos incompletos y ediciones en cola sí pagan el coste de consultar los locks. No se midió rendimiento.

## Pruebas finales sin red externa

Pasaron 91 pruebas. Ejecutada aparte, la única ignorada falló por la respuesta literal del punto 1. Pasaron `cargo fmt --check` y Clippy con `--all-targets -- -D warnings` para ambos crates. Se reprodujeron 1396 casos de uwulock, 26 405 entradas de texto con doce transformaciones y dos comprobaciones de aleatoriedad por entrada, y 2172 bloques de Unicode.

```text
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.49s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.85s
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s
test result: ok. 68 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 5.19s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

## Límites que ya existen en Python

- Sin permisos de gestión o tras un DELETE fallido puede quedar el original. La descarga y la gracia de comandos lo mantienen visible temporalmente. Una caída entre borrar y publicar pierde la copia. El marcador global, la ventana de 120 s y el límite de 2000 mensajes por canal dejan huecos.
- Un GIF temporal se ve antes del OCR. Una petición de publicación sin respuesta o una limpieza fallida puede dejarlo. Tras verificar un GIF se puede volver a mostrar su URL. El contenido remoto puede cambiar.
- El muestreo de hasta doce cuadros y los falsos negativos del OCR pueden dejar texto visible. Pixelar a catorce píxeles conserva detalle en imágenes diminutas. Los originales admitidos tras la lectura pueden contener metadatos u otras pistas. Se conserva la extensión.
- El eco depende de cinco mensajes, ventanas de 12 y 20 s, nombres conocidos y comandos aprendidos. Una interacción o referencia atribuida a otra persona puede terminar la comprobación antes de comparar el texto. Los controles clásicos, destinos e iconos de embeds y los archivos y enlaces de módulos ajenos a ECHOES se consideran del bot. Un lock vencido antes de responder deja la respuesta sin sellar.
