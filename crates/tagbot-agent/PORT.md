# Agente y administración de IA

`tagbot_agent::install(&mut builder, &state)` instala ambos cogs y registra `Arc<dyn AgentControl>`. Crear el builder con `state.builder()` para conservar el sellado. El montaje real también necesita UwuLock.

## Cobertura de la referencia

Las pruebas de Discord mantienen el nombre Python. Los dos proveedores se simulan en la interfaz HTTP local y los mensajes pasan por el enrutador y el Store reales.

- De `test_agent.py`, las pruebas de comando, ocupación y límite, devolución, presupuesto y controles, adjuntos, respuestas, registro, progreso, estado, escritura anticipada y cita con imagen se encuentran en `tests/cases/turns.rs` y `src/tests.rs`. La parte de `test_command_is_registered_and_listed_in_help` que requiere Help se ejecuta en `tagbot-bot::tests::assembly`.
- De `test_agent_openai.py`, `test_the_reply_goes_out_before_the_cost_is_counted` usa una barrera en la lectura del uso. Hay además pruebas de fallo al entregar, reinicio, sustitución de sesión, cambio de lock y dos solicitudes seguidas.
- De `test_aiadmin.py`, las seis pruebas de comandos e interrupción están en `tests/cases/admin.rs`. La prueba `global_ban_reaches_chat_images_and_agent` del binario comprueba los tres proveedores con un veto de otro servidor. Se ensayan también los alias y los permisos de administradores delegados.
- De `test_ai_guilds.py`, se prueban `test_ai_only_works_in_the_allowed_server` y `test_mentions_and_agent_replies_are_ignored_elsewhere` en lo relativo al agente. Los disparadores de Chat y las reservas de Images también los comprueban sus respectivos módulos.
- Los casos de entorno, definiciones, herramientas, HTTP, expiración y precios sin Discord ya están en tagbot-agentapi y tagbot-app. Las altas y bajas de vetos en SQLite están en tagbot-core. La política sin lista está en tagbot-app.
- `tools/golden/agent_discord.py` produce 100 estados, 100 citas y 198 respuestas con los métodos de Python. Reproducir con `cargo test -p tagbot-agent`.

## Cobro y cancelación

Hay seis permisos compartidos. La pareja servidor y persona ocupa una plaza lógica antes de esperar el semáforo. Si falla antes de recibir el resultado, se devuelve la petición. Los gestores siguen sujetos al presupuesto del servidor. El límite de sesión sale de la configuración, con 2 USD por defecto.

Claude devuelve el coste y luego se envía el resultado. OpenAI devuelve el turno y se entrega el resultado antes de consultar su uso, incluso si hay un fallo al enviarlo. El siguiente turno de la misma persona en ese servidor espera la liquidación para evitar reutilizar un coste desactualizado. Un reset puede adelantarse y el cobro solo toca la sesión si coincide el ID. La anotación diaria, los identificadores facturados y la actualización de la sesión comparten una transacción.

Un veto corta las preparaciones pendientes e intenta interrumpir en paralelo las sesiones en curso. Durante el cierre se intenta interrumpir durante 5 s, se espera hasta 10 s por el resultado y se concede un máximo de 10 s al cobro pendiente. El gateway tiene su propio límite total de 30 s. El gasto aún no informado puede recuperarse en otra consulta de los últimos 20 turnos de la misma sesión. Si no hay otra consulta o el turno sale de esa ventana, el gasto puede perderse. El presupuesto diario compara importes ya registrados, de modo que los turnos simultáneos de varias personas pueden rebasarlo.

El progreso empieza a los 8 s. El bucle Python duerme EVERY / 3, así que los refrescos son cada 2 s. Cada edición pasa por el gancho de la aplicación. Un 403 o 404 detiene las actualizaciones y deja continuar el turno. Si caduca el lock antes de la nota de presupuesto, se conserva el contenido visible. Se limpian también los nombres de salida y se comprueban los bytes reales. Los errores de comillas del objetivo de un comando oculto se interpretan como falta de objetivo para no revelar el comando a terceros.
