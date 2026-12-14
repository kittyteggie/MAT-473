# Cómo instalar y probar un módulo de TagBot

[Reparto, dependencias y pruebas de integración](STAGE2.md) · [Marco de Discord](../tagbot-discord/DESIGN.md) · [Interfaces compartidas](src/ports.rs)

## Contrato de instalación

Cada crate de comandos exporta `pub fn install(b: &mut Builder, state: &Arc<App>) -> tagbot_discord::Result`. Así puede construir sus clientes y registrar sus manejadores en una sola pasada. La composición es síncrona y sin red. Los consumidores buscan a los proveedores al ejecutar el comando, por lo que el orden de instalación es libre. Si hace falta iniciar trabajo asíncrono, usar un listener de READY con inicio único y cancelación. Dejar el arranque del servidor web y de las copias al binario.

```rust
use std::sync::Arc;
use tagbot_app::{App, app};
use tagbot_discord::{Builder, Command, Context, Error, Result};

pub fn install(b: &mut Builder, _state: &Arc<App>) -> Result {
    b.command(Command::port("about", about)?);
    Ok(())
}

async fn about(ctx: Context) -> Result {
    let state = app(&ctx)?;
    let guild = ctx.guild_id().ok_or(Error::GuildOnly)?;
    ctx.reply(format!("Meta de hoy: {}", state.goal(guild)?)).await?;
    Ok(())
}
```

El ejemplo ilustra el contrato. El comando real `about` pertenece a Tags y conserva su embed original. Para montar el bot, crear una sola vez `let state = App::open(load_config(&env)?)?` y después `let mut b = state.builder();`. También existe `tagbot_app::install(&mut b, state.clone())` para un builder con el prefijo ya configurado. Usar una de las dos formas. Ambas registran `Arc<App>`, el control de escrituras, el gancho de envío y la respuesta para listas caducadas. `app(&ctx)?` devuelve `&Arc<App>`. Con solo el bot usar `bot.state::<Arc<App>>()?`. Clonar el Arc para una tarea. Guardar el estado privado del módulo con su tipo propio. Evitar referencias fuertes de regreso al Bot desde el estado que él guarda.

El binario carga el entorno en `tagbot_core::config::Env` tras leer dotenv. `Config::default()` equivale al constructor Python. `load_config` también infiere proveedores, nombres del agente y servidor web. Mantener el token de Discord fuera de Config. `App::open` abre SQLite, instala el guard, restaura los locks, crea los clientes reutilizables `tag_http` e `image_client`, la caché `media_cache`, el patrón de nombre y `started_at`. Crear el estado antes del bucle o en un trabajador. Para Web usar `WebStore::new(state.store.db())` y el mismo `state.store` para escribir tags. Db comparte el escritor y un lector WAL de solo lectura para los recorridos independientes. Dentro de una transacción, incluso los recorridos usan el escritor. No abrir un Store nuevo, que perdería el guard.

## Un proveedor por interfaz

El mapa de tipos del framework ya resuelve el registro. Se guarda el tipo exacto `Arc<dyn Trait>`. La coerción explícita importa. Un ejemplo completo de registro y de consumo sería el siguiente.

```rust
use futures::future::BoxFuture;
use std::sync::Arc;
use tagbot_app::ports::AgentControl;
use tagbot_discord::{Builder, Context, Result};

struct Running(tokio::sync::mpsc::Sender<u64>);
impl AgentControl for Running {
    fn interrupt_user(&self, user: u64) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if self.0.send(user).await.is_err() {
                tracing::warn!("No se pudo parar el agente de {user}");
            }
        })
    }
}
fn register(b: &mut Builder, running: Arc<Running>) {
    b.state::<Arc<dyn AgentControl>>(running);
}
async fn after_ban(ctx: &Context, user: u64) -> Result {
    ctx.bot.state::<Arc<dyn AgentControl>>()?.interrupt_user(user).await;
    Ok(())
}
```

| Interfaz | Proveedor | Consumidor y contrato |
|---|---|---|
| `ports::Sealer` | UwuLock | App pide `seal(ctx, delivery, out, mode, files)`. Devolver los fragmentos en orden, con los adjuntos y controles donde corresponda. El framework transmite, preserva la privacidad y usa la entrega solicitada en el último fragmento. |
| `ports::Images` | Images | TagServices llama a `tag_function` con el motor prestado y las URL ya separadas. Chat llama a `chat_image`. Ambas usan el mismo cupo. |
| `ports::AgentControl` | Agent | AIAdmin llama a `interrupt_user` tras persistir el veto. Copiar las sesiones activas de esa persona en todos los servidores antes de esperar en red. Un fallo de interrupción se registra y el veto sigue vigente. |
| `ports::Help` | Community | Tags pide `help_embed(&ctx.bot, ctx.guild_id(), "tags")`. Chat pide `commands_text(&ctx.bot, g)`, incluido el catálogo de la tienda y los párrafos de chat/service.py. El tema de errores ya está en `command.meta.topic`. |

Registrar las cuatro interfaces en el montaje completo, incluso si faltan claves. `check_features(&bot)?` verifica que existen en el ensayo con `Builder::test()`. Un montaje parcial sirve para pruebas. Si falta Sealer, una respuesta a una persona con lock falla cerrada. Si falta Images, el tag devuelve el aviso original. No sobrescribir el gancho de App. La ruta de respaldo de Agent usa `ctx.channel_send` y pasa por él. Dentro de Sealer jamás llamar a otro envío con el mismo contexto. `files` es verdadero para Tags, Chat, Images, Media, Agent y contextos sin comando. Examinar `Delivery` y conservar los identificadores de componentes. Las ediciones incrementales deben partir siempre del texto sin transformar. No usar REST directo para contestar al usuario.

## Políticas, pagos y locks

- `ai_allowed(g)` acepta un ID o una opción. Una lista vacía incluye MD. `ai_banned(u)?` e `is_bot_admin(u)?` aceptan ambos y consultan el Store. Distinguir el administrador principal de `config.ai_admins` de un administrador delegado. `find_person(&ctx, target, command).await?` se invoca después del permiso para que un comando oculto siga oculto.
- Chat y Agent comparten `name_pattern`, `guild_enabled(g)?`, `allowed_channels(g)?` y `channel_allowed(g, c, parent)?`. Pasar el padre de un hilo, no la categoría de un canal normal. Los permisos del gestor y los límites de gasto siguen en los comandos. Puntos, Ajustes y Ayuda usan `goal(g)?` y `parse_goal`.
- Images usa `check_images_ready(g, u)?`, luego `let slot = state.reserve_images(g, u, 1, 0)?;` justo antes del gasto. Para describir usar 0 y 1. Tras recibir el resultado, `slot.charge(cost)?`. Si falla o se cancela, Drop devuelve la reserva. El coste y la devolución se anotan en el día UTC reservado. No devolverla dos veces. El error de usuario viene como `StoreError::Tag`. Al implementar Images conservar el TagError y registrar por separado los errores internos. El proveedor aplica el límite de tres operaciones de imagen por tag, administra `engine.image_ops`, `engine.generated` y `engine.add_file`. Chat comprueba `state.config.images.enabled() && state.images_enabled_in(g)?` al ofrecer su herramienta. El OCR de moderación de uwumedia.py tiene límite propio y usa `image_client.describe_with` y `store.image_record` como en Python.
- `uwu_mode(g, u)` y `locks.get(g, u)` consultan memoria, sin SQLite. Devuelven None al vencer el plazo. `lock(g, u)?` además purga de SQLite un lock caducado. `locks.keys()` da las parejas activas. `Lock` contiene `mode` («uwu» o «mock»), `bought`, `since` y `expires` en UTC. Para moderar usar `put_lock(g, u, admin, seconds, mode, bought)?` o `remove_lock(g, u)?`. No mutar la tabla por separado. El guard instalado con `Store::set_write_guard` captura únicamente el índice. `Builder::global_check` rechaza create, edit, append e import antes de convertir argumentos. Después de descargar usar `state.import_tags(&bytes, g, u, replace)?` desde spawn_blocking. Repite el guard y serializa el lote con los cambios de lock porque el importador de core escribe SQL directamente.
- Para la tienda usar `lock_transaction`. La función recibe la vista transaccional y el lock vigente. Hacer ahí las comprobaciones finales, el gasto y la decisión, sin llamadas a red ni al Store exterior. Una excepción revierte el pago y el índice se publica tras COMMIT. El ejemplo recorta los mensajes y muestra solo la compra de libertad.

```rust
use tagbot_app::{App, LockChange};
fn buy_freedom(app: &App, g: u64, u: u64, price: i64) -> tagbot_core::StoreResult<bool> {
    let (paid, _) = app.lock_transaction(g, u, |tx, lock| {
        if !lock.is_some_and(|l| l.bought) || !tx.tegc_spend(g, u, price, "libre")? {
            return Ok((false, LockChange::Keep));
        }
        Ok((true, LockChange::Remove))
    })?;
    Ok(paid)
}
```

Para comprar un lock usar `LockChange::Put { locked_by, expires, mode, bought: true }`. Calcular el vencimiento a partir del lock recibido dentro del cierre. Para un escudo, consumirlo y usar Keep. Los lectores del índice jamás toman la conexión dentro del guard. Para varias escrituras de tags que deban ser atómicas, usar `state.store.transaction(|tx| ...)` y escribir solo a través de tx. Llevar consultas largas, importaciones, copias y tratamiento de imágenes a `spawn_blocking`.

## Motor y red

```rust
use tagbot_app::{TagServices, render_async, message_options};
use tagbot_discord::{Context, Out, Result, Value};
use tagbot_core::Tag;

async fn render(ctx: &Context, context: Value, arguments: String, mut used: Vec<Tag>,
                name: &str, source: String) -> Result<(Out, Vec<Tag>)> {
    let rendered = render_async(TagServices::new(ctx)?, context, arguments, source).await?;
    used.extend(rendered.used);
    let old = used.iter().any(|tag| tag.imported);
    Ok((message_options(&rendered.result, old, Some(name), None)?, used))
}
```

Tags resuelve la cadena inicial, verifica NSFW en **toda** la cadena antes del render, construye el contexto de tags.py y llama a `ctx.remember_tag` primero con la entrada y luego con el nombre almacenado. El juego pasa `None, Some(lead)` para ocultar el nombre. TagServices resuelve cada llamada anidada por ID, ID importado o nombre, comprueba NSFW y devuelve esas filas en `used`. Contar usos después del envío exitoso. La presentación escapa enlaces, limita UTF-16, conserva el original y adjunta tag.txt si hace falta. Los votos y la edición de feeds pertenecen a Tags.

Crear un TagServices por ejecución. Usar `render_async` para unir el motor síncrono y Tokio. El adaptador espera E/S en un trabajador bloqueante, nunca llamar a `Services::external` directamente sobre un hilo del runtime. Hay 24 permisos, 180 s totales y hasta 150 s por servicio. Cancelar el futuro corta la espera de red y activa la bandera cooperativa del motor. La caché local se indexa por URL y límite. La compartida solo reúne adjuntos de Discord y contabiliza los bytes de cada ejecución. Precargar varios adjuntos con una instancia y `Engine::default()` por URL mediante `services.download(url, &mut budget, limit).await`. Para Media usar `services.refresh_url(url, Some(url)).await`. Para renovación por lotes usar `tagbot_net::refresh_urls` con `&Refresh(ctx.bot.rest())`. En pruebas `with_http` admite un `Arc<dyn services::TagHttp>`. Para probar el comando completo, registrar `b.state::<Arc<dyn services::TagHttp>>(fake)` antes de `b.test()`. TagServices::new lo detecta con Bot::try_state sin hacer DNS. Los filtros de red reales siguen en tagbot-net.

El sitio usa `TagServices::web(state.clone(), bot.rest().clone(), guild_id, offline)` y el mismo `render_async`. Aplicar externamente WEB_TIMEOUT, el límite de ocho, validación inicial NSFW y MAX_ARGS. El adaptador omite escrituras de variables, devuelve `attached` como objetos URL/spoiler/name, limita descargas a text y textfromhtml, y marca `deferred` sin red en modo offline. Manejar `Kind::DiscordOnly` y `Kind::Transient` por separado. La presentación web, la caché de revisiones y la política de reintentos pertenecen al sitio.

## Componentes y utilidades

- `views::owned_view(&ctx).item(...)` devuelve un View con comprobación del dueño, aviso de errores y retirada de botones a los 300 s. `owned_view_with_timeout` acepta otro plazo. `undo_view(&ctx, |manager| ...)` devuelve filas y View. `text_modal(&click, title, label, default, long, |submit, text| async move { ... }).await` permite 64 o 4000 caracteres. Volver a comprobar permisos al pulsar y al enviar el formulario.
- `views::TagListView::new(rows, owner, page)?` recibe `Vec<TagRow>` y página i64. Convertir las filas de listing con `into_iter().map(Into::into).collect()`. Ajustar `title`, `query`, `numbered` y `order_note`, luego `list.reply(&ctx).await?`. La vista confirma clics en espera, conserva la página tras errores y desactiva botones a los 180 s. Una interacción tardía recibe el aviso de caducidad.
- Para ServerListView usar `base_view(&ctx)`, añadir los cuatro handlers `taglist:first`, `taglist:previous`, `taglist:next`, `taglist:last` y los selectores. Clonar el modelo, llamar a `navigate("next")` o `move_to(n)`, construir filas con `controls(false)` más las propias, usar `shown()` para recuperar y `embed()` para la lista. Publicar el nuevo modelo solo después de `click.update(...).await?`. El framework ya serializa las interacciones.
- `message_json`, `message_media`, `message_image_urls` y `avatar_url(user, member, guild)` reciben JSON de Discord. `util` exporta los patrones MENTION, CUSTOM_EMOJI y UNICODE_EMOJI y `twemoji_url`. Para fullmatch verificar ambos extremos del match. `EarlyTyping::run(&ctx, async { ... }).await` solapa el primer aviso con el trabajo de prefijo y confirma un slash antes del trabajo. También hay `start`, `ready` para esperar el primer aviso sin dejar de escribir, y `finish`. Usar las funciones de `tagbot_discord::messages` para user_data, embeds y errores, y Bot para find_member. El framework ya implementa ambos manejadores de errores de bot.py, READY y presencia.

## Prueba sin conexión

```rust
#[tokio::test]
async fn command_uses_real_store() -> anyhow::Result<()> {
    use tagbot_app::{App, Config};
    use tagbot_discord::testkit::*;
    let state = App::memory(Config::default())?;
    state.store.set_setting(200, "streak_goal", "17")?;
    let mut b = state.builder();
    install(&mut b, &state)?;
    let (bot, rest) = b.test()?;
    bot.dispatch("MESSAGE_CREATE", message(",about")).await;
    assert_eq!(rest.take()[0].data()["content"], "Meta de hoy: 17");
    bot.shutdown().await;
    Ok(())
}
```

Usar el install del primer ejemplo. Cuando importen permisos, despachar primero READY con usuario 999 y luego GUILD_CREATE con `guild(200)`. El rol base de la muestra tiene 3072 y necesita el bit 65536 para leer historial. `Recorder::reply` usa rutas sin barra inicial. Los clics incluyen el ID de mensaje y el custom_id real. Ver las [pruebas del adaptador](tests/cases/services.rs), [vistas](tests/cases/views.rs) y [locks y cuotas](tests/cases/policies.rs). Regenerar desde python-ref con `PYTHONPATH=. $TAGBOT_PYTHON -B ../tools/golden/app_reference.py`. El corpus incluye 288 presentaciones, 37 configuraciones y 60 páginas.

## Límites conocidos para la integración

- El motor recibe `Tag.owner_id: u64` y el Store conserva texto. Un autor importado no numérico queda como 0 solo en el contexto anidado. Para conservarlo exactamente hay que ampliar el tipo del motor. No se cambia el dato original.
- Los enteros de configuración y la meta aceptan dígitos ASCII. Python también admite decimales de otros alfabetos. Las URL explícitas de funciones multimedia se validan incluso antes de la primera descarga. El cliente de red entrega nombres de cabeceras en minúsculas. La elección de extensiones MIME infrecuentes y de nombres codificados en Content-Disposition puede diferir de mimetypes y email.message. El adaptador comprueba los permisos del bot y de la persona incluso con caché incompleta y deniega si faltan datos.
- Se normalizan los embeds con JSON. Pueden diferir la conversión de valores complejos a texto, los formatos de timestamp ajenos a RFC 3339 y los objetos mal formados que discord.py tolera. Los formularios de texto expiran a los 15 minutos para acotar el registro de callbacks. Las listas caducadas conservan un aviso mediante el patrón dinámico, incluso tras un reinicio.
- Los envíos y ediciones de Context comparten el gancho. En Python algunos callbacks de interacción lo omitían. Al probar los módulos reales, revisar que el sellado no transforme dos veces una respuesta ni altere controles, enlaces privados o adjuntos propios.
- Core consulta el guard de escritura dentro de la transacción. El guard lee solo el índice en memoria y no debe volver a tomar la conexión. El lote importado tiene su propia protección en App.
- `App::lock` purga los vencidos al leerlos. La consulta rápida y el guard solo los ignoran, para evitar reentrar en SQLite. La sustitución de un lock vencido conserva en disco el nuevo lock. El orden de escritura de Python podía borrar el recién creado.
