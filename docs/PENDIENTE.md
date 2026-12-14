# Pendiente

Diferencias conocidas con Python y cabos sueltos que hay que cerrar antes de desplegar.
Quien cierre uno, que lo borre de aquí.

- **imaging**: `estimate_cost` devuelve `None` con una calidad desconocida (Python lanza KeyError).
- **net**: los proxies de entorno están desactivados a propósito (un proxy resolvería el nombre
  otra vez, sin validar la IP).
- **core**: `owner_id` y `source_id` de tags importados son `String` (NotSoBot admite no numéricos).
- **media / `,dl` real**: probado con YouTube (mismo archivo que Python, byte a byte en tamaño;
  3,9 s frente a 5,6 s con caché) y con un tuit ya borrado (mismo aviso). Faltan TikTok,
  Instagram y un vídeo de X que exista.
- **hecho con una copia de la base real (2026-12-14)**: los 4.159 contenidos distintos de los
  12.056 tags dan lo mismo en el motor de Python y en el de Rust (`tools/golden/engine_real_tags.py`);
  Rust abre la copia en 21 ms, solo añade el índice `tags_guild_created_name`, y Python la vuelve
  a abrir sin diferencias de filas; 31 de 32 respuestas de la API de la web coinciden (la otra
  falló en el doble de Discord del ensayo de Python, no en Rust).
- **ai / llamadas reales sin probar**: los clientes de Claude y OpenAI solo se han probado contra
  servidores locales. Antes de desplegar: una pregunta real con cada proveedor configurado
  (streaming, caché de 1 h, búsqueda web) y comparar el coste del registro con Python. Cuesta
  céntimos: avisar al usuario.
- **ai**: el lector web usa html5gum (HTML5) en vez de `HTMLParser`: HTML mal formado puede dar
  otro texto.
- **en producción desde 2026-12-14 14:49 (Lima)**: instalado con `instalar-2.0.0.sh`. Conectó
  en 2 s, renovó 3.957 URLs en 94 s, y respondió tags y `,uwulock` reales sin avisos ni
  errores. Falta ver con uso real: `,ask` (caché del proveedor y coste), imágenes, `,agent`,
  `,dl`, la web con sesión, reconexión tras un corte y un reinicio con locks activos.
- **agent / presupuesto diario**: varias personas a la vez pueden pasar del presupuesto diario
  antes de que lleguen sus costes, y un fallo entre el cobro del proveedor y la escritura en
  SQLite pierde ese uso. Igual que en Python; decidir si se endurece.
- **decidido por el dueño (2026-12-14)**: `,memory` con prefijo publica la ficha en el canal,
  como en Python; `{user:<id>}` sigue admitiendo personas de fuera del servidor (la prueba
  `explicit_user_lookup_stays_in_the_invoking_guild` queda ignorada a propósito).
- **media / registro**: cuando `ffprobe` falla al medir un formato remoto, la línea «Falló ffprobe»
  incluye parte de la URL del CDN con sus parámetros firmados. Recortarla al host.
- **visto en producción (2026-12-14)**: `,dl` de un vídeo vertical real (8,8 s, 1,9 MB), `,imagine`,
  rachas y la copia diaria funcionan. Siguen sin verse con uso real `,agent`, la web con sesión
  y una reconexión.
