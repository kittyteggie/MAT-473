# Revisión de gasto y privacidad de IA frente a Python 1.50.2

Se revisaron Chat, Agent, Visual, AI, AgentAPI e Imaging con la referencia congelada, SQLite local, Discord simulado y proveedores de bucle local. Los ejemplos en dólares usan los precios del código. No representan una factura verificada.

## Hallazgos por impacto

| Estado | Lugar y diferencia con Python | Exposición y medida |
|---|---|---|
| Parcial | Chat y Agent, presupuesto diario por servidor. Python solo mira el gasto registrado al entrar. | No existe un máximo monetario estricto para llamadas simultáneas. Chat vuelve a comprobar al salir de la cola y entre rondas, contando lo ya consumido. Agent vuelve a comprobar al adquirir plaza. Siguen pudiendo solaparse 16 chats y 6 ejecuciones de agente, además de liquidaciones pendientes. Se conservó el paralelismo. |
| Corregido | Chat, `Request::reserve` y `Charge`. Python también deja pasar varias preguntas con una sola plaza libre. | Una ráfaga podía saltarse el límite hasta vaciar la cola. Ahora las reservas y el paso a uso confirmado se sincronizan por servidor y persona. Los errores liberan la plaza y conservan el gasto de rondas ya recibidas. Una salida OpenAI de 6000 tokens cuesta $0.06 antes de entradas y herramientas. |
| Corregido | Chat, `memory::memory`. En Python y en el port, el prefijo ignora la marca efímera. | Hasta 25 notas visibles en el canal. Con datos, el prefijo usa MD al titular. Si falla, solo se indica cómo usar /memory. Slash sigue siendo privado. La conversación normal sigue siendo pública y el modelo podría mencionar datos del interlocutor. |
| Corregido | AI, Imaging, AgentAPI y Chat, diagnósticos HTTP y SSE. Python también registra detalles remotos. | Los rechazos podían copiar claves o enlaces firmados al diario. Se omiten cuerpos, excepciones de transporte con URL y razones libres de veto en el registro. Se ocultan detalles reconocibles como sensibles en errores para Discord. |
| Corregido | Agent, `execute`, `stop` y ambos `run_guarded`. Python podía dejar trabajo en cola o enviar el mensaje después de interrumpir. | Hasta una sesión de Claude ($2 por defecto) o un turno de OpenAI sin tope remoto. Stop y veto cancelan preparativos. Ante pérdida del flujo se intenta interrumpir. Un EOF sin estado terminal de Claude conserva el uso parcial. El proveedor puede haber aceptado ya la petición. |
| Corregido | AgentAPI, `settle_and_record`. Python guardaba marcadores antes del cargo y recortaba 50 ID por orden alfabético. | Se podía omitir un pago completo tras una caída o sumar otra vez hasta 20 turnos por lectura. Un COMMIT guarda marcadores, importe y sesión. Se protege la página actual y se recuerdan búsquedas cobradas antes de recibir tokens ($0.01 cada una). |
| Parcial | OpenAI Agents, igual que Python, relee una vez tras 2 s si falta el uso y recupera uso atrasado en la siguiente página de 20. | Si no vuelve a consultarse la sesión, se puede perder el importe de un turno. El límite de sesión de OpenAI se comprueba después del turno. No limita ese turno en el proveedor. Claude sí recibe céntimos y ahora descarta sesiones que ya alcanzaron el tope local, incluso si se redujo en configuración. |
| Pendiente de Core | Agent, `Reservation::drop` usa `agent_record` del día actual, como Python. | Una devolución cruzando medianoche UTC puede insertar −1 y permitir un turno extra. Reproducción ignorada `failed_agent_run_crossing_midnight_refunds_the_original_day`. Core debe ofrecer `agent_record_on` y Agent conservar la fecha de reserva. Images ya guarda esa fecha en App. |
| Corregido | Chat, `on_message`. El marcador histórico de chat podía aparecer en texto del agente, también en Python. | Una continuación podía disparar dos proveedores. El registro de mensajes de Agent tiene prioridad en respuestas sin mención. |
| Corregido | Chat, `converse`, `learn` y `keep_warm`. Python no revalida el veto ni el presupuesto al extraer notas o renovar. | Se evitan llamadas posteriores al veto o al límite y se corta el HTTP al cerrar. Como en Python, la renovación sin salida se registra en el diario y no se atribuye a una persona en SQLite. |
| Corregido | AgentAPI, `Http::request`. Python y Rust confiaban en el tamaño anunciado antes de descargar. | Memoria potencialmente sin límite. Se cortan los artefactos al superar 10 000 000 bytes reales, incluso sin Content-Length. |
| Corregido | Chat, `deliver`, y Agent, `Progress::track`. Python solo reenvía tras 404 y sigue intentando actualizar el progreso. | Ante fallo HTTP o timeout de edición final se intenta un envío completo. Un 403 o 404 de progreso detiene las ediciones. Una respuesta HTTP perdida puede dejar una copia adicional. Ningún reenvío repite IA. |

## Equivalencias comprobadas

- Las rutas de comando, mención, nombre, respuesta y continuación aplican servidor, veto, canal y excepciones de gestor. Las imágenes de comandos, tags y herramientas comparten la reserva transaccional de App. Se mantienen cooldown por comando, tres operaciones por tag, una imagen entregada por turno y cinco descripciones por unidad de límite personal.
- Se compararon 512 cuerpos con Python, incluidos streaming y renovación. Sistema y herramientas permanecen fijos por configuración y disponibilidad de imágenes. El orden de canal, conversación, citado, archivos, notas, imágenes y hora de Lima se revisó también en el montaje de Discord simulado.
- Claude mantiene TTL de una hora en sistema, marca transitoria en el cuerpo normal, mínimo de 16000 tokens y renovación de cero sin marca global ni beta de respaldo. OpenAI usa Responses sin almacenamiento, 6000 tokens por defecto y el esfuerzo configurado. Se comprobaron cabeceras beta y autorización contra la referencia local.
- Hay ocho rondas de herramientas y una final, una repetición por marcas internas, una degradación de razonamiento vacío y un respaldo por envío. Claude admite tres continuaciones adicionales y dos reintentos HTTP. OpenAI Chat repite una vez. Los eventos de OpenAI Agents conservan la clave de idempotencia.
- Las huellas Python por defecto de agente, entorno y plantilla son `d72721df766e3961`, `cf1e6b88bdfd82d4` y `e19fa2dbff27bf63`. La prueba arranca con estos valores en bot_state sin llamadas de definición. No se leyó la configuración real.
- Se verificaron precios por millón, lectura y creación de caché, búsqueda, código, contenedor y redondeo a céntimos. chat_usage, agent_usage e image_usage usan USD y día UTC. Las imágenes siguen siendo estimaciones de $0.016, $0.063 o $0.25 y $0.01 por descripción.
- Las entradas externas pasan por TagHttp o TagServices con límites. El lector de canales comprueba permisos de ambos participantes y NSFW en canales externos. Context desactiva todos los pings en envíos y ediciones. Chat también neutraliza everyone y here. Los permisos reales y los límites de frecuencia de Discord requieren una prueba separada.

## Prueba mínima solo con permiso del titular

1. Usar datos sintéticos, claves de prueba, SQLite desechable y un límite de gasto del proveedor. Desactivar memoria, imágenes, herramientas y respaldo para la primera prueba. No iniciar el gateway ni sincronizar comandos.
2. Con el cliente configurado, pedir «Responde solo OK» dos veces con idénticos sistema y herramientas. Comparar modelo, esfuerzo, texto final, tokens nuevos, de lectura y de creación con la consola del proveedor. En Claude probar streaming y una renovación de cero tokens. Detenerse ante cualquier discrepancia.
3. Presupuestar aparte una búsqueda ($0.01 más tokens en esta configuración), una imagen de calidad baja y un turno de agente que solo conteste OK. El contenedor mediano suma al menos $0.03 según la fórmula local. Confirmar el cobro tardío tras reiniciar sin crear otra definición. No se garantiza un total de pocos céntimos con caché fría ni con agentes.

## Verificación local
341 pruebas pasaron, una ignorada y reproducida por separado. Formato y Clippy con todos los objetivos y `-D warnings` pasaron. Al contar cada lista de primer nivel, los corpus de Python suman 22 170 filas en AI, 1477 en AgentAPI, 398 en Agent, 388 en Chat, 796 en Imaging y 466 en Visual.
Los siguientes resultados de `cargo test --offline` corresponden a las suites con pruebas, en orden de Agent, AgentAPI, AI, Chat, Imaging y Visual.
```text
test result: ok. 5 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 33 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.66s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 28 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 4.08s
test result: ok. 49 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.21s
test result: ok. 30 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 4.05s
test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s
test result: ok. 78 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.31s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.55s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.47s
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.28s
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.34s
test result: ok. 51 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.35s
```
