# AGENTS.md

Este repo lo escriben sobre todo agentes. Esto es lo que necesitas saber para tocarlo sin romper
nada. Léelo entero la primera vez: es corto para lo que evita.

## Qué es

MAT-473, un bot de Discord en Rust (twilight 0.18 para el gateway, reqwest para REST, tokio,
SQLite). Es un port de un bot de Python (discord.py) que **no está en el repo**: lo que hacía
quedó grabado en archivos golden y las pruebas lo comparan. El bot habla español y está en
producción en un servidor real, con gente que lo usa todo el día.

## Órdenes

```bash
cargo test -p <crate>                                   # el crate que tocaste
cargo test --workspace                                  # todo, sin red, unos 3 minutos
cargo clippy --workspace --all-targets -- -D warnings   # tiene que salir limpio
cargo fmt --all
cargo run -p tagbot-bot -- --check                      # valida el .env sin conectar a Discord
cargo build --release -p tagbot-bot                     # el binario de producción (LTO, tarda)
```

`YTDLP=<ruta>` activa las pruebas con yt-dlp real; sin él se omiten solas. `ffmpeg` e ImageMagick
tienen que estar instalados para las pruebas de medios. La prueba que compara el texto dibujado con
Pillow necesita las fuentes con las que se grabó (en Debian: `fonts-dejavu-extra` y
`fonts-liberation-sans-narrow`); sin ellas se omite.

No pongas el directorio de compilación en `/tmp`: en muchas máquinas es memoria RAM y se llena.

## Mapa

```
crates/tagbot-bot         el binario: configuración, montaje de módulos, señales
crates/tagbot-tags        ,t y subcomandos, fichas, feed, ,guess, votos, ,about
crates/tagbot-chat        ,ask, menciones, respuestas en directo, ,memory
crates/tagbot-uwulock     ,uwulock: borrar, volver a publicar, leer imágenes, vigilar otros bots
crates/tagbot-visual      ,imagine ,edit ,mashup ,interrogate · ,dl ,convert y los efectos
crates/tagbot-agent       ,agent · ,aiban ,admin
crates/tagbot-community   ,perfil ,pagar ,tienda ,top ,ajustes ,uso ,help
crates/tagbot-site        la web (servidor axum, índice, render) y ,web

crates/tagbot-app         App (config, Store, clientes), políticas, interfaces entre módulos, vistas comunes
crates/tagbot-discord     gateway, REST, comandos, contexto, botones/menús/formularios, kit de pruebas

crates/tagbot-core        Store: toda la base de datos, copias, importador de NotSoBot, lectura del .env
crates/tagbot-web         WebStore: la parte de la base que usa la web
crates/tagbot-engine      el intérprete de los scripts de tags
crates/tagbot-uwu         el texto de uwulock: uwu, burla, quitar disfraces
crates/tagbot-net         HTTP saliente (solo direcciones públicas), caché de adjuntos
crates/tagbot-ai          clientes de Claude y OpenAI, prompt, limpieza de respuestas, calculadora
crates/tagbot-agentapi    clientes de los agentes alojados y su contabilidad
crates/tagbot-imaging     imágenes con OpenAI, preparación de imágenes, marco de uwulock
crates/tagbot-media       ffmpeg, ImageMagick, yt-dlp, texto dibujado
crates/tagbot-py          random.Random y formato de float idénticos a CPython

tools/golden/             los scripts que grabaron el bot de Python (registro; no se pueden ejecutar aquí)
tools/perf/               repetición de eventos y medidas
deploy/                   unidad de systemd e instalador
docs/                     arquitectura, pendientes y las notas del port
```

Las dependencias van solo hacia abajo: binario → módulos de comandos → `tagbot-app` →
`tagbot-discord` y dominio. **Los módulos de comandos no dependen unos de otros.**

Lecturas obligadas antes de tocar un módulo de comandos:
`crates/tagbot-discord/DESIGN.md` (comandos, respuestas, vistas, pruebas; trae una chuleta de
discord.py a este marco) y `crates/tagbot-app/DESIGN.md` (estado compartido e interfaces).

## Quiero…

**…cambiar lo que hace un comando.** Busca su manejador en el crate del módulo (están
registrados en la función `install`). Cambia, y prueba con dispatch (ver «Pruebas»).

**…añadir un comando o cambiar su firma, alias o permisos.** El catálogo de comandos está
congelado en `crates/tagbot-discord/src/commands.json` (prefijo: nombre, alias, firma, cooldown,
si es oculto, tema de ayuda) y `slash.json` (lo que se registra en Discord). El binario compara
lo montado con esos dos archivos al arrancar y **se niega a conectar si no coinciden**
(`tagbot_bot::verify`). Así que: (1) añade o edita la entrada en `commands.json`, y en
`slash.json` si es slash; (2) regístralo con `Command::port("nombre", manejador)?` en el `install`
del módulo; (3) si es visible, ponlo en la página de `,help` que toque (`tagbot-community`), o
falla la prueba que exige que todo comando visible salga en la ayuda; (4) pasa
`cargo test -p tagbot-bot`. Antes de añadir un comando, mira si cabe como botón o menú de uno que
ya existe: aquí se prefiere eso.

**…que un módulo use algo de otro.** No añadas la dependencia. Define o usa una interfaz en
`crates/tagbot-app/src/ports.rs` (`Sealer`, `Images`, `AgentControl`, `Help`), regístrala en el
`install` de quien la ofrece y pídela con `ctx.bot.state::<Arc<dyn Trait>>()?`. Si añades una
interfaz nueva, súmala a `tagbot_app::check_features`.

**…tocar la base de datos.** `Store` (core) y `WebStore` (web). Las consultas con índice van
directas; lo que recorre tablas (listas, búsquedas, rankings, feeds, copias) va por el lector
aparte (`Db::scan`) o en `spawn_blocking`. Las escrituras de tags comprueban el lock dentro de la
transacción: no muevas esa comprobación fuera. Puedes añadir índices; no cambies tablas ni el
formato de lo guardado (fechas ISO como las escribe Python, IDs como texto).

**…tocar textos que ve la gente.** No, salvo que el encargo sea ese. Son parte del
comportamiento y hay golden que los comparan letra a letra.

**…tocar uwulock.** Lee `crates/tagbot-uwulock/PORT.md` y `REVIEW.md` antes. La regla es fallar
cerrado: campo que falta, tipo desconocido o lectura que falla significan que el original no se
queda. Toda respuesta del bot a alguien con lock pasa por el gancho de envío de `Context`; si
sacas texto de esa persona por otro lado (etiqueta de un menú, nombre de archivo, texto dibujado
en una imagen, valor por defecto de un formulario) tienes que sellarlo tú. Los usuarios atacan
esto por deporte: cualquier rama permisiva nueva la van a encontrar.

**…tocar algo que gasta dinero** (chat, imágenes, agente). Reserva antes de llamar al proveedor,
devuelve si falla o se cancela, y comprueba `ai_allowed` y `ai_banned` en cada entrada, también
en las que no son comandos (menciones, respuestas, funciones de tags, herramientas del modelo).
El cuerpo de la petición al proveedor del chat es idéntico byte a byte al de Python a propósito:
el proveedor cachea el prefijo y un byte distinto multiplica el coste por diez. Hay golden que lo
vigilan (`crates/tagbot-chat`, `crates/tagbot-ai`).

## Reglas

- **Identificadores en inglés; comentarios, registro y todo lo que se ve en Discord, en español.**
  Conserva los comentarios que explican un porqué: muchos cuentan algo que salió mal en producción.
- **Los golden son la especificación.** Si falla uno, está mal el código. Solo se edita un golden
  cuando el cambio de comportamiento es lo que se pidió: los casos afectados, uno por uno, y
  diciéndolo en el resumen. Nunca se borra un caso para que pase.
- **Toda respuesta sale por `Context`** (`ctx.reply`, `ctx.send`, `ctx.update`, `ctx.dm`…), nunca
  directa por `Rest`.
- **Una interacción se contesta con una sola llamada** siempre que se pueda, y antes de 3
  segundos. Si el clic espera detrás de otro en la misma vista, primero se confirma (`defer`).
- **Nada bloquea el runtime.** SQLite que recorre, archivos, imágenes, regex pesadas y esperas de
  subprocesos van a `spawn_blocking`. Ningún lock cruza un `.await`.
- **Sin `unsafe`. Sin `unwrap`/`expect`** sobre nada que venga de la entrada, la red, Discord o la
  base. Un pánico en un manejador no puede ser posible.
- **Semántica de Python a propósito**: cortar texto por caracteres (no bytes), `round` a par,
  formato de float, `random.Random`, espacios en blanco de `str.split`. Vive en `tagbot-py` y en
  el módulo `py` de cada crate: úsalos, no el equivalente más parecido de Rust.
- **Una petición saliente a una URL que escribió alguien** va por el cliente de `tagbot-net`,
  nunca por un `reqwest::Client` nuevo: es lo que impide llegar a la red interna.
- **No añadas texto de relleno** a las interfaces del bot (ayudas, consejos, confirmaciones).
- **Dependencias nuevas**: primero lo que ya hay en el workspace; si hace falta otra, licencia
  permisiva y justificada en el resumen. Después, regenera `docs/DEPENDENCIAS.md`
  (`cargo metadata --format-version 1 | python3 tools/licenses.py > docs/DEPENDENCIAS.md`).

## Pruebas

- **Los comandos se prueban con dispatch**, no llamando al manejador: el análisis de argumentos
  es parte de lo que se rompe.

  ```rust
  let (bot, rest) = builder.test()?;
  bot.dispatch("MESSAGE_CREATE", message(",t add saludo hola")).await;
  assert_eq!(rest.take()[0].data()["content"], "…");
  ```

  `crates/tagbot-discord/tests/example_cog.rs` tiene un ejemplo de cada cosa (prefijo, slash,
  cooldown, botón, menú, formulario, botón persistente).
- **Sin red.** Nada de Discord, Anthropic u OpenAI reales. Para los proveedores, servidores
  locales como en las pruebas de `tagbot-ai` y `tagbot-agentapi`.
- **Un arreglo lleva una prueba que falla sin él.** Si el fallo está en un cruce entre módulos,
  la prueba va en `crates/tagbot-bot/tests` (ahí se montan todos).
- **Carreras**: el runtime es multihilo. Lo que en Python era «no hay await entre comprobar y
  escribir» aquí no existe: comprobar y escribir van en la misma transacción.
- Si dices que algo va más rápido, mídelo: `tools/perf` repite un flujo de eventos realista.

## Lo que no se sube nunca

`.env`, tokens, claves, bases de datos de un servidor real, IDs reales de personas o servidores
de Discord, URLs firmadas del CDN de Discord, rutas de tu máquina. Los datos de prueba usan IDs
inventados (`100000000000000001`, `123456789012345678`…). En el registro no van cuerpos de
peticiones, cuerpos de error de los proveedores ni URLs con tokens.

## Lo que no se hace sin que te lo pidan

Desplegar, reiniciar el servicio, tocar `/opt`, llamar a APIs de pago, publicar o hacer push,
cambiar el esquema de la base, reescribir textos del bot, «limpiar» los golden.

## Al terminar

1. `cargo fmt --all`, pruebas del crate tocado, clippy del workspace. Si tocaste `tagbot-app`,
   `tagbot-discord` o `tagbot-core`, pasa `cargo test --workspace`: todo cuelga de ellos.
2. Un commit por cambio, mensaje en español, en imperativo y corto («Sellar las etiquetas del
   menú de versiones»).
3. Resumen sin adornos: qué cambió, qué ejecutaste y con qué resultado, qué golden editaste y
   por qué, y qué no pudiste comprobar (lo que solo se ve contra Discord real, por ejemplo).
   Si algo falla o quedó a medias, dilo así.
