# Cambios

## 2.0.0

El bot entero reescrito en Rust. Mismos comandos, mismos textos, mismo `.env`, misma base de datos
(se puede volver a 1.50.2 con `volver-a-1.50.2.sh`: Python abre lo que escribe Rust y al revés).
Las versiones anteriores eran el bot de Python, que no está en este repositorio.

Medido sin red contra 1.50.2, con los mismos eventos:

- Un mensaje que no es para el bot: 3 µs (antes 34). `,t nombre` de texto: 26 µs (antes 228).
  Un mensaje de alguien con uwulock: 25 µs (antes 236).
- Arranque hasta estar listo: 25 ms (antes 840). Memoria en reposo: 40 MB (antes 120).
- mika.onl: feed al azar 0,09 ms (antes 0,79); «nuevos» 0,10 ms (antes 2,2) con un índice nuevo.
- Lo que se nota en Discord lo sigue marcando la red: cada respuesta es una llamada a Discord.

Cambia a propósito:

- `,about` dice Rust y twilight.
- Con uwulock ya no hay autocompletado ni formularios rellenados, y `caption`/`meme` dibujan el
  texto ya cambiado. Los menús (versiones de un tag, notas de memoria) también salen cambiados.
- Las versiones y el formulario de un tag NSFW no se enseñan en un canal normal.
- Quien sale del servidor pierde la sesión de la web; los permisos se vuelven a mirar a los 10 min.
- Límite diario de `,ask` por persona: una ráfaga ya no lo salta. Las devoluciones de cupo
  (imágenes, agente) van al día en que se reservó.
- Un tag anidado que falla ya no deja su almacenamiento abierto al tag padre.
- `yt-dlp` vive en su propio entorno (`/opt/discord-tagbot/.yt-dlp`).
- `tagbot-bot --check` valida el `.env` sin conectar.

Por dentro: 18 crates en `crates/` (ver `docs/PORTING.md`, `crates/tagbot-discord/DESIGN.md`,
`crates/tagbot-app/DESIGN.md`). Lo pendiente y lo que falta probar con Discord real está en
`docs/PENDIENTE.md`.
