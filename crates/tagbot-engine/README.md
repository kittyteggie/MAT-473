# Motor de tags

Cada ejecución empieza con `Engine::new(context, arguments)?` o `Engine::default()`.
`context` es el objeto JSON de la versión Python. Conserva el orden de usuarios y canales
porque afecta a las elecciones aleatorias. El adaptador recibe los identificadores de Discord
como `u64` y los identificadores locales de tags como texto.

## Integración

- `needs_services(script)` detecta posibles consultas. Incluye las ramas condicionales, las
  consultas de usuario que podrían fallar en la caché y `eval`, que puede crear otra llamada.
  Las llamadas a `ignore` y `note` dejan su contenido sin ejecutar.
- Los tags sencillos se pueden evaluar en el hilo actual. Para E/S o trabajo intensivo, el
  llamador usa un trabajador con `engine.with_services(&adapter).into_result(script)`.
  El máximo de referencia es `RENDER_WORKERS` (24). `render` devuelve una referencia al
  resultado y mantiene el estado del motor para inspección.
- El adaptador implementa `Services::tag_lookup`, `storage` y `external`. Esta última recibe
  el nombre canónico, los argumentos ya evaluados y el motor. Puede usar `add_file`,
  `result.file_links`, `generated`, `image_ops`, `network_requests` y `network_bytes`.
  Los límites de descargas y generación de imágenes se aplican en el adaptador.
- El motor comprueba su plazo al entrar en cada evaluación y al volver de cada servicio.
  El adaptador debe cancelar la E/S a los 150 segundos (`SERVICE_TIMEOUT`) y usar
  `service_timeout_error()`. Una función síncrona bloqueada no se puede interrumpir desde el
  intérprete. El llamador obtiene `engine.cancellation_flag()` antes de enviar la tarea.
  Si la cancela o vence `RENDER_TIMEOUT` (180 segundos), pone ese indicador a `true`.
  Para el vencimiento externo devuelve `render_timeout_error()`. Dentro del motor los
  errores de tiempo, profundidad, operaciones y tamaño de salida llevan `Kind::Limit`.
- La semilla se obtiene del sistema al primer uso. Para reproducir una ejecución se inyecta
  `with_random(tagbot_py::Random::from_u64(seed))` y se fija `engine.now` en segundos Unix.
  En el oráculo, UUIDv4 se alimenta con 128 bits del mismo generador para hacer la comparación
  determinista. El UUIDv4 original usa entropía independiente.

## Compatibilidad de math

Se analiza la expresión completa antes de recorrer el AST. Así, en `1/0 + 🙂` el error es
`Expresión matemática inválida.` aunque la división aparezca primero. Se usan las clases
XID de Unicode 15.1 de Python 3.13, con normalización NFKC de los nombres. Los comentarios
y las cadenas pueden contener emojis. Solo se evalúan números, `pi`, `e` y la lista
de operadores de `safe_math`. No se ejecuta código Python.

La gramática de base sigue siendo la de RustPython 0.4. En construcciones ajenas a la
aritmética, por ejemplo cadenas f con sintaxis reciente de Python, el análisis puede fallar
en otra fase y cambiar el mensaje entre expresión inválida y operación no admitida.

## Compatibilidad de replace

La operación usa `fancy-regex` 0.21 sin distinguir mayúsculas. Admite grupos `(?P<n>...)`
y `(?<n>...)`, referencias en el patrón `\1`, `(?P=n)` y `\g<n>`, aserciones, grupos
atómicos y las clases Unicode que ofrece la biblioteca. Se traducen `\h`, `[[:alpha:]]`,
`\Z` y el ancla `$` antes de un salto de línea final. Se reintenta una coincidencia no
vacía en el mismo punto después de una vacía, como en `regex.finditer`.

Se distinguen las llaves literales, los intervalos de repetición y los costes de edición
del módulo `regex`. Por ejemplo, `{audio}` es texto y `{imagen}` es un coste mal formado que
empieza por `i`. Las clases, los escapes y los comentarios se leen antes de interpretar las
llaves. Se traducen costes simples sobre un carácter, como `a{i}`, `a{d}`, `x{e}` y `a{s<=1}`.

Las plantillas del tag conservan la expansión de JavaScript de `functions.py`.
Se reconocen `$$`, `$&`, el dólar seguido de acento grave, `$'`, `$1` a `$99` y
`$<nombre>`. En esta posición `\1` y `\g<nombre>` son texto literal. Para plantillas
que sí usan referencias de Python se ofrece `regex_replace_python` por separado.

| Caso | Resultado |
| --- | --- |
| Grafemas `\X`, listas `\L<...>`, reinicio de numeración `(?\|...)`, versiones explícitas `(?V0)` y `(?V1)`, modos `a L r b f p w`, caracteres por nombre `\N{…}`, costes de edición sobre grupos, ecuaciones, filtros y límites inferiores de coste | Se rechazan con el error de expresión inválida. |
| Recursión o subrutinas de Python, verbos de control, propiedades Unicode ausentes, aserciones hacia atrás con subexpresiones que requieren retroceso | Se acepta únicamente la sintaxis que compila la biblioteca. Un fallo de compilación da el error de expresión inválida. |
| Plegado Unicode especial, algunas propiedades POSIX, conjuntos anidados y grupos repetidos con el mismo nombre | Rigen las reglas de la biblioteca si el patrón compila. Pueden cambiar los caracteres, las capturas o las posiciones elegidas, incluso interpretarse como texto literal. |
| Combinaciones de costes de edición con inserciones, aserciones o texto posterior | Se aproximan con alternativas y repeticiones. La región sustituida puede cambiar respecto a la búsqueda por distancia de edición de Python. |
| Ecuación sin coste final como `a{2d<}` | El `ValueError` de Python se traduce en `Argumentos inválidos para {replace}.` El tag conserva el nombre original, incluido el alias. |
| Más de 100 000 retrocesos por búsqueda, programa de más de 100 000 instrucciones, límite de 2 MiB por autómata delegado, o más de 25 ms observados entre búsquedas | Se devuelve el error de expresión inválida. El tiempo se comprueba entre búsquedas y puede sobrepasar el plazo durante una sola búsqueda. |
| Más de 100 000 caracteres producidos | `El resultado de replace supera 100.000 caracteres.` |

El error de expresión inválida es `La expresión de replace es inválida o agotó 25 ms.`
Es un `TagError` que `iferror` puede recuperar, igual que en Python.

## Reproducción

Desde `python-ref`, ejecutar con la venv de desarrollo los scripts `../tools/golden/engine_tables.py`,
`../tools/golden/engine_cases.py` y `../tools/golden/engine_bench.py`. El primero genera las
tablas de nombres y Unicode, el segundo los casos diferenciales y el tercero las entradas y
los tiempos Python. En la raíz, usar `cargo fmt -p tagbot-engine`, `cargo test -p tagbot-engine`
y `cargo bench -p tagbot-engine --bench render` con el directorio de compilación del motor.
Los tiempos incluyen crear el motor y producir el resultado. Los servicios de prueba no
hacen E/S. La variante `uncached` omite la caché de scripts y conserva la de fórmulas.

### Pruebas aleatorias

Los archivos temporales se reproducen sin sustituir los casos fijos de `tests/golden`.
Desde `python-ref` con la venv de desarrollo y `CARGO_TARGET_DIR` absoluto se puede ejecutar

```sh
PYTHONPATH=. python -B ../tools/golden/engine_fuzz.py "$CARGO_TARGET_DIR/scripts.json" 25000 413 --all-functions
PYTHONPATH=. python -B ../tools/golden/engine_fuzz_boundaries.py math "$CARGO_TARGET_DIR/math.json" 20000 413
PYTHONPATH=. python -B ../tools/golden/engine_fuzz_boundaries.py regex "$CARGO_TARGET_DIR/regex.json" 20000 413
```

En la raíz del proyecto, repetir para cada archivo con

```sh
ENGINE_FUZZ="$CARGO_TARGET_DIR/math.json" cargo test -p tagbot-engine --test differential -- --ignored --exact fuzz
```

La opción `--all-functions` añade los nombres generados y los que llevan punto. Al omitirla
se reproduce la secuencia del generador original. Los casos directos comparan valores,
mensajes de error y posiciones de sustitución mediante la plantilla `[$&]`.
