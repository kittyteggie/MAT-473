# Arquitectura

Un proceso, un binario (`tagbot-bot`), un archivo SQLite. Todo corre sobre tokio; Discord se
habla con el gateway de twilight y un cliente REST propio sobre reqwest.

## Capas

```
tagbot-bot                      el binario
  └─ módulos de comandos        tags · chat · uwulock · site · visual · agent · community
       └─ tagbot-app            estado compartido, políticas, interfaces entre módulos
            ├─ tagbot-discord   gateway, REST, comandos, componentes, kit de pruebas
            └─ dominio          core · web · engine · uwu · net · ai · agentapi · imaging · media · py
```

Cada flecha va solo hacia abajo. Los módulos de comandos no se conocen entre sí: lo que uno
necesita de otro (sellar una respuesta, generar una imagen, parar un agente, el texto de la
ayuda) lo pide por una interfaz de `crates/tagbot-app/src/ports.rs`, y el binario registra quién
la ofrece.

## Crates

### Dominio (sin tipos de Discord)

| Crate | De qué se ocupa |
|---|---|
| `tagbot-core` | `Store`: toda la base de datos principal (tags, historial, votos, puntos, locks, cupos, sesiones del agente), copias de seguridad, el importador de NotSoBot y los ayudantes para leer el `.env`. |
| `tagbot-web` | `WebStore`: la parte de la base que usa la web (sesiones, comentarios, seguidores, colecciones, índice de tags) y sus ajustes. |
| `tagbot-engine` | El intérprete de los scripts de tags, sus 197 funciones y el paso de LaTeX y tablas a texto de Discord. |
| `tagbot-uwu` | La transformación de texto de uwulock: uwu, burla y quitar disfraces (letras parecidas, leet, morse, texto al revés…). |
| `tagbot-net` | El cliente HTTP saliente, que solo llega a direcciones públicas, la caché de adjuntos de Discord y la renovación de sus URLs. |
| `tagbot-ai` | Los clientes de Claude y OpenAI para el chat, el prompt, la limpieza de respuestas, la calculadora y el lector de páginas web. |
| `tagbot-agentapi` | Los clientes de Claude Managed Agents y OpenAI Agents para `,agent`, con su contabilidad de costes. |
| `tagbot-imaging` | El cliente de imágenes de OpenAI, la preparación de imágenes para los modelos y el marco rosa de uwulock. |
| `tagbot-media` | Los efectos y conversiones con ffmpeg e ImageMagick, el texto dibujado sobre imágenes y las descargas con yt-dlp. |
| `tagbot-py` | Lo que hay que copiar de Python bit a bit: `random.Random` y el formato de los float. |

### Marco y capa compartida

| Crate | De qué se ocupa |
|---|---|
| `tagbot-discord` | La conexión con Discord, la caché, el registro de comandos de prefijo y slash, el contexto de respuesta, botones, menús y formularios, y el Discord falso de las pruebas. Guía: [DESIGN.md](../crates/tagbot-discord/DESIGN.md). |
| `tagbot-app` | `App` (configuración, `Store`, clientes, caché), quién puede usar la IA, el índice de locks, el gancho que sella las respuestas, las vistas comunes y `TagServices`, que conecta el motor de tags con Discord y la red. Guía: [DESIGN.md](../crates/tagbot-app/DESIGN.md). |

### Módulos de comandos

| Crate | Comandos |
|---|---|
| `tagbot-tags` | `,t` y sus subcomandos, fichas, feed, `,guess`, votos, `,about`. |
| `tagbot-chat` | `,ask`, menciones y respuestas al bot, `,memory`. |
| `tagbot-uwulock` | `,uwulock` y todo lo que pasa después: borrar, volver a publicar, leer imágenes, vigilar a otros bots. |
| `tagbot-visual` | `,imagine`, `,edit`, `,mashup`, `,interrogate`, `,dl`, `,convert` y los efectos. |
| `tagbot-agent` | `,agent`, `,aiban` y `,admin`. |
| `tagbot-community` | `,perfil`, `,pagar`, `,tienda`, `,top`, `,ajustes`, `,uso`, `,help`. |
| `tagbot-site` | La web (servidor, índice, render) y `,web`. |

## Un mensaje, de principio a fin

1. El gateway entrega el evento como JSON. `tagbot-discord` actualiza la caché y pasa el evento
   por los filtros de cada módulo, que son síncronos y no reservan memoria: casi todos los
   mensajes acaban aquí, en unos 3 µs.
2. Si es un comando, se analizan los argumentos como lo hacía discord.py y se lanza su manejador
   en una tarea. Los módulos que escuchan mensajes (uwulock, puntos, chat, agente) reciben el
   suyo en tareas aparte.
3. El manejador lee y escribe en SQLite. Las consultas con índice van directas; los recorridos
   largos (búsquedas, rankings, feeds, copias) usan un segundo lector para no frenar a las demás.
4. La respuesta sale por `Context`. Si quien la recibe tiene un lock, el gancho de envío la pasa
   por uwulock antes de mandarla.

## Datos

- `data/tags.sqlite3`: todo. Mismo esquema que el bot de Python, más un índice.
- `data/backups/`: una copia diaria.
- `data/web-media/`: archivos subidos desde la web.

## Notas de la migración

El port de Python a Rust se hizo en dos etapas y varias revisiones. Lo que se escribió entonces
sigue en el repositorio por si sirve de contexto:

- [PORTING.md](PORTING.md): las normas de trabajo del port.
- [PENDIENTE.md](PENDIENTE.md): lo que queda abierto.
- [Reparto de la segunda etapa](../crates/tagbot-app/STAGE2.md) y
  [montaje](../crates/tagbot-bot/INTEGRATION.md).
- Revisiones: [uwulock](../crates/tagbot-uwulock/REVIEW.md), [IA y gasto](../crates/tagbot-chat/REVIEW.md),
  [web, tags y puntos](../crates/tagbot-site/REVIEW.md), [ejecución y velocidad](../tools/perf/REVIEW.md)
  y [su continuación](../tools/perf/FOLLOWUP.md).
