# tools/golden

Los scripts con los que se grabó el comportamiento del bot de Python 1.50.2 en los archivos
`crates/*/tests/golden/`. Importan ese código (`import tagbot`) desde una carpeta `python-ref/`
que no se publica, así que aquí sirven de registro: qué entradas se usaron y cómo se obtuvo cada
archivo.

`engine_fuzz.py` y `engine_real_tags.py` generan casos nuevos para el motor de tags y también
necesitan esa referencia.
