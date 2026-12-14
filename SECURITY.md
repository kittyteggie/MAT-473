# Seguridad

si encontraste algo serio no abras un issue publico: usa **Security → Report a vulnerability**
en este repo (aviso privado de GitHub) y cuenta que pasa y como repetirlo.

lo que mas interesa:

- **llegar a la red interna** desde un tag o desde el lector web del chat (`crates/tagbot-net`)
- **la web**: sesiones, permisos, subidas (`crates/tagbot-site`)
- **gastar plata ajena**: saltarse los limites de la IA, las imagenes o `,agent`
- **privacidad**: notas de memoria que le lleguen a otra persona, pings a todos, claves en el registro
- **uwulock**: no es seguridad de verdad, pero si logras que pase el texto original, avisa

si montas tu propio bot: el `.env` lleva el token y las claves (permisos `640`, fuera del repo),
ponle limite de gasto tambien en el proveedor, y la web escucha en `127.0.0.1` asi que publicala
detras de un tunel o un proxy con HTTPS.
