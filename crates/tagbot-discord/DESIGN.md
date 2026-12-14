# Porting a cog to tagbot-discord

Start with [the runnable example](tests/example_cog.rs). It installs commands, a listener, a view, a modal and a persistent vote button on the same builder that production uses. [Reference tests](tests/reference.rs) exercise the real TagBot signatures. [Runtime tests](tests/runtime.rs) cover REST, permissions, events and error handling.

## Boundaries

Use one crate per independently owned feature family. Put related views, services and tests beside their cog. For instance, paginate and vote in the Tags crate, keep the shopping UI with Points, and give the Web server its own crate. Keep the domain crates independent of Discord. The dependency graph can stay acyclic.

```text
binary → feature crates → app → tagbot-discord → tagbot-core
                            ↘ other domain crates
```

Make a small shared `app` crate own `App`, including config, Store, AI access policy, media cache, clients and a thread-safe lock index. The binary constructs one `Arc<App>`, calls `b.state(app.clone())` and invokes each feature's `install(&mut Builder) -> Result`. In handlers use `ctx.bot.state::<Arc<App>>()?` with exactly that type. A newtype separates two instances of the same service. The map is immutable after construction. Store each feature's private state separately or capture an `Arc` in its callbacks. Avoid having App retain a strong Bot reference because Bot owns the state map.

Share the lock index between UwuLock, the send hook, AI policy and `Store::set_write_guard`. Capture the index alone in the guard to avoid a reference cycle. Check the lock at write time for button, command and Web writes. A send hook cannot protect the database. `Bot::remember_repost(original, replacement)` keeps the last 500 reply redirects.

The binary owns configuration, backups, signals, Web startup and cleanup. Pass the configured literal prefix to `Builder::new`. `Builder::run(token, guild_id, cancellation_token)` constructs a pooled reqwest REST client and uses Twilight for the gateway, gets the bot ID, bulk overwrites application commands globally or in that single guild, then runs one shard. A cancelled token closes the shard, stops background work and gives finite handlers 30 seconds to drain before cancelling their futures. Track blocking workers separately because dropping their futures cannot interrupt synchronous work. Finish app cleanup and close the Store after run returns, including on error. A second READY can follow a lost session. Start periodic work once, and run the lock sweep on every READY.

**Only run a fully assembled build against Discord.** Bulk overwrite removes commands absent from the builder. For the port, use `Builder::test` or `Builder::build(Rest::with_client(local_client))`. Compare `bot.slash_json()` with `SLASH`, filtering out `web` when disabled, before deploying. Web is registered only when enabled with a guild ID. Production REST serializes each learned bucket per major resource. A 429 uses the JSON or header delay. Bot calls retry 500, 502, 504 and 524. Webhooks also retry other 5xx responses. The limit is five attempts within two minutes including queueing, or the shorter interaction deadline. `Rest::with_client` retains Twilight's own retry behaviour for existing injected clients.

Keep HTTP request tracing filtered for `twilight_http` because its span paths can include interaction and webhook tokens.

## Registering commands

```rust
use tagbot_discord::{Builder, Command, Context, Error, Result, json};

pub fn install(b: &mut Builder) -> Result {
    b.command(Command::port("tag", show)?);
    b.command(Command::port("tag show", show)?.autocomplete(complete));
    Ok(())
}

async fn show(ctx: Context) -> Result {
    let name = ctx.args["name"].as_str().ok_or(Error::Input)?;
    ctx.remember_tag(name);
    ctx.reply(format!("Mostrando tag: {name}")).await?;
    Ok(())
}

async fn complete(ctx: Context) -> Result {
    let current = ctx.focused().ok_or(Error::Input)?;
    let s = current["value"].as_str().unwrap_or_default();
    ctx.choices(vec![json!({"name": s, "value": s})]).await
}
```

This example illustrates the API. The real tag group opens help for a missing name and delegates to the engine otherwise. Resolve autocomplete against the current guild, filter it and omit empty choices. `choices` caps the response at 25. Attach the handler to **each** command whose option has `autocomplete: true`.

* `Command::port` looks up the canonical qualified name from [commands.json](src/commands.json). It supplies the original aliases, cog, hidden flag, help, topic, signature, description, converters, defaults, checks and static cooldown. Media's guild check comes from its Python `cog_check`. The four image commands need `.dynamic_cooldown(|ctx| ...)` returning `Option<(u32, f64)>` with the rate and window in seconds. Return `None` to disable the limit. Use `.check(|ctx| async move { ... })` for an additional async check. All checks run before cooldown and parsing.
* Register the parent and each subcommand separately. All three Python groups use `invoke_without_command=True`. `,t add x hola` invokes `tag create` directly. Its parent check and cooldown do **not** run. Keep `Tags.scope` and its explicit manager tests. `,t "add"` falls back to the group. The root prefix must start at byte zero with the command immediately after it. No mention prefix, case folding or whitespace skipping after the prefix. Unknown commands are silent. `ctx.invoked_with` records the actual leaf alias, important for format conversions.
* Prefix arguments use the 17 discord.py quote pairs, including «», and the original escaping rules. An ASCII apostrophe is literal. Keyword-only rest arguments preserve internal whitespace and quotes. Optional unions rewind on failed conversion or malformed quoting. Defaulted non-unions still reject bad input. Attachments advance separately from text. Extra arguments are ignored. `Kind::Int` accepts signed decimal i64. Snowflakes in text follow the Python converter's 15–20 digits. Use realistic IDs in converter tests.
* `ctx.args` is a JSON object keyed by parameter name. Missing optional values carry their Python default, including null. Members contain a nested `user`. User, channel and attachment parameters contain the resolved object. `ctx.message()` borrows the message or builds the hybrid's synthetic message with empty content and resolved attachments. `ctx.raw` always holds the original event data. Use `id(&value)` for string or integer snowflakes and `u64` in Rust APIs.
* [slash.json](src/slash.json) is the full offline output of discord.py's command tree, including choices, contexts, option order, nulls and the message menu. Register `Command::port("Guardar como tag", save)?` and read `ctx.args["target"]`. Keep permission checks in the handler where Python performs them. The menu has no prefix route.
* For an entirely new command, use `Command::new("name", handler)`, set `cmd.meta.params = vec![Param::new("text", Kind::Text).rest()]` and fill in `cmd.meta`. `.optional(json!(""))` declares a default, `.optional(Value::Null)` enables backtracking. `.slash(spec)` adds a raw application-command definition. Supply one top-level spec with its options and separately register the matching qualified handlers. Reserve the imported names for `Command::port`.
* `ctx.bot.get_command("t add")` resolves aliases. `ctx.bot.commands()` iterates unique registrations in unspecified order, including the menu. Sort for display. `match_prefix` is a cheap lookup for chat triggers. `Buckets::take(user, rate, seconds)` and `reset(user)` support Media's manually shared, refundable cooldown. Framework cooldowns use the message or interaction snowflake timestamp per command and user across guilds. Manual buckets and synthetic IDs without timestamp bits use Tokio’s monotonic clock.

## Replies and errors

Every ordinary reply, edit, followup, DM and error goes through `Context`. `Out` owns a JSON body, files with shared bytes and a visibility flag. Passing a string sends plain text. `Out::new(json!({...}))` supports all Discord message fields including polls, stickers, flags and multiple embeds. Use `Out::embed(messages::success("Hecho", ""))` for one embed. Add `.file(File::new("texto.txt", bytes).spoiler())` or set the file description directly. Mentions default to `parse: []` and `replied_user: false`. Prefix replies ignore ephemeral just as Python does. Never include a private login link in a prefix response.

```rust
b.send_hook(|ctx, delivery, out| async move {
    let app = ctx.bot.state::<Arc<App>>()?;
    app.seal_if_locked(&ctx, delivery, out).await
});
```

The app function in this sketch returns `Result<Vec<Out>>`. Return `vec![out]` unchanged for an unlocked user, or the sealed chunks. The final chunk uses the requested delivery. Earlier chunks are sends. An error or empty list suppresses the original. Never call a sending method recursively in this hook. It can call `ctx.defer` before slow file work. Keep the Python `ECHOES` rule for Tags, Chat, Images, Media, Agent and absent commands. Use `Delivery` to distinguish a new response from a component update or a streaming edit, and avoid sealing content twice. The low-level `Rest` API has no actor and bypasses this hook. Reserve webhook execution for UwuLock's already converted reposts and keep domain replies on Context.

`ctx.send` returns the message JSON. The first interaction response requests `with_response=true` to get the message in one call. Later sends use the followup webhook. `ctx.reply` adds a non-pinging reference for a prefix command, following reposts with `fail_if_not_exists=false`. `ctx.update` replies with type 7 or edits the original after a defer. `ctx.edit_original` always patches the original. `ctx.edit(channel, message, out)` edits ordinary bot messages. Use an interaction webhook to edit ephemeral messages. Set `components: []` to clear controls, `attachments: []` to clear files and `content: null` to clear text.

The shared acknowledgement mutex prevents double callbacks across cloned contexts. The callback budget starts at dispatch and expires after three seconds. Uploads defer first. Followups expire after 15 minutes. A private first send after a public type 5 defer removes the public placeholder before sending and fails closed if removal fails. For slow public work call `ctx.defer(false).await?`, for private work call `ctx.defer(true).await?`. A public component defer uses type 6. Visibility of a deferred command's first followup is fixed by Discord at defer time. The automatic fallback is 2.3 s and private for commands, with a public 1.5 s fallback for `tag show`. Override `cmd.defer_after` and `cmd.defer_ephemeral` if needed. Explicitly defer at the Python call site where practical. Slow autocomplete falls back to empty choices. A modal has to be the first response. Open it promptly.

Use `?` with `TagError` and `StoreError`. The original Spanish TagError survives the conversion. SQL, IO and internal errors produce a generic notice. `Error::Input` includes command usage and help topic, `GuildOnly`, `MissingPermissions`, `MissingAttachment`, `Cooldown` and `Http(status, discord_code)` follow messages.py. Call `ctx.remember_tag` before rendering, replacing the typed name with the stored spelling when known. Listener failures are logged. In a listener, send the appropriate notice explicitly if the Python listener did.

## Views and modals

```rust
use std::time::Duration;
use tagbot_discord::{Context, Out, Result, messages, ui::*};

async fn page(ctx: Context) -> Result {
    let owner = ctx.user_id();
    let channel = ctx.channel_id();
    let original = ctx.clone();
    let view = View::new(Duration::from_secs(180))
        .interaction_check(move |click| async move {
            if click.user_id() == owner { return Ok(true) }
            click.send_ephemeral(messages::notice(
                "Esto lo controla quien escribió el comando."
            )).await;
            Ok(false)
        })
        .item("next", |click| async move {
            click.update("Página 2").await?;
            Ok(())
        })
        .on_timeout(move |_, message| {
            let ctx = original.clone();
            async move {
                ctx.edit(channel, message, Out::default().components(vec![])).await?;
                Ok(())
            }
        });
    let controls = vec![row(vec![button("next", "Siguiente", 1)])];
    ctx.send_view(Out::from("Página 1").components(controls), view).await?;
    Ok(())
}
```

A view maps custom IDs to callbacks for one message. The rows on the wire and the handlers are separate. Use `bot.attach(message_id, view)` after `reply` or an edit, `stop_view` to unregister. A replacement cancels the old timer. Accepted clicks renew the timeout. By default callbacks serialize per view. A queued click defers before waiting for its turn. Timeout waits for the active callback. Use `.concurrent()` only for independently synchronized items. Keep page state in an Arc, commit it after a successful edit or roll it back on failure. Use `.on_error(|ctx, error| async move { ... })` for feature-specific notices.

`select`, `user_select` and `channel_select` build types 3, 5 and 8. Add `default_values`, `channel_types` or disabled state to the returned JSON. Read `ctx.values()` and `ctx.raw["data"]["resolved"]`. `ctx.open_modal(title, inputs, timeout, callback)` creates a random ID, limits submission to the opener and consumes the callback once. Pass `text_input(id, label, paragraph)` values with optional fields such as `value` and `max_length`. The submit context reads `input(id)`. For votes use `b.dynamic_item(pattern, View::persistent(callback))?`. The regex is compiled once and matched against the whole ID. Named captures become `ctx.args`. Validate guild, tag and authorization on every click. Only the pattern lives in memory. See [the example](tests/example_cog.rs) for the complete flow.

## Listeners, cache and tasks

```rust
b.listen("MESSAGE_UPDATE", |ctx| async move {
    let payload = &*ctx.raw;
    // Los cambios pueden ser parciales. El cog decide cuándo recuperar el mensaje entero.
    inspect_edit(&ctx, payload).await
});
```

`ctx.raw` is the gateway dispatch's `d` as `Arc<Value>`. Keep it for message snapshots (nested `message`), unknown component fields, flags, interaction metadata, webhooks, polls and stickers. Absent fields are not proof of safety. For partial edits use `ctx.bot.rest().message(channel, message)` as necessary. The cache intentionally does not hold a message history. Enforce the lock policy on incomplete input or failed fetches in UwuLock.

`MESSAGE_CREATE` reaches all listeners including for bot and webhook messages. Only non-bot authors enter prefix routing. Edits never re-run a command. Cache updates happen inline in gateway order. Commands and listeners then run in independent tasks with no completion ordering. Do not rely on a listener to finish before a command sends. `listen_if(event, predicate, callback)` runs a cheap synchronous filter before allocating a handler context. Never perform I/O in the predicate. The ordinary listener for UwuLock must still check other bots. Use `MESSAGE_REACTION_ADD`, `THREAD_CREATE` and `THREAD_UPDATE` for the other lock paths. `ctx.before` contains the previous cached thread on update. `READY` waits for announced guilds or two seconds of inactivity. `RESUMED` is separate.

`bot.cache().guild(g)` returns an Arc with `info`, `channel(s)`, `role` and `member(s)`. No privileged member or presence intent. Treat the member list as partial. `bot.find_member(g, u)` uses cache then REST and returns None only on 404. `bot.query_members(g, query, limit)` uses a nonce and one gateway chunk, up to 100. `guild.permissions(u, member, None)` gives guild permissions. Supply `Some(channel)` for channel overwrites. `bot.bot_permissions` uses the cached bot member. Missing permission data denies access. `guild.is_nsfw(channel)` follows a thread's parent as discord.py 2.7.1 does. `messages::upload_limit` gives guild limits in bytes. Tags apply their own 20–50 MiB clamp.

| discord.py | Rust |
|---|---|
| Cog.listener, bot.get_context | `b.listen("MESSAGE_CREATE", f)`, `bot.context(event, data)` |
| bot.wait_for | `let wait = bot.wait_for(event, duration, predicate)` subscribes immediately, then `wait.await?`. The 512-event buffer reports lag as an error. |
| tasks.loop | `bot.background(async move { let mut t = tokio::time::interval(period); loop { t.tick().await; ... } })`. First tick is immediate. Guard startup across READY events. |
| create_task | `bot.spawn(future)` for finite work, `bot.background` for cancellation on shutdown. Move CPU and long DB work into `spawn_blocking`. |
| ctx.typing | Hold `let _typing = ctx.typing().await?` through work. Sends typing every five seconds or defers an interaction. |
| interaction.response.is_done, send_message, followup.send | `ctx.responded().await` and `ctx.send(out).await?` |
| interaction.response.edit_message, send_modal | `ctx.update(out).await?` and `ctx.open_modal(...)` |
| author.send, channel.send | `ctx.dm(user, out)` and `ctx.channel_send(channel, out)` |
| channel.history, fetch_message | `rest.history(channel, limit, before, after)` for one page, `rest.message(c, m)`. After pages are oldest first. |
| Message.delete, reactions | `rest.delete(format!("channels/{c}/messages/{m}"))`, `rest.react(c, m, emoji, None)` adds, `Some(user)` removes |
| webhooks | `rest.webhooks(c)`, `create_webhook(c, name)`, `webhook(id, token, thread, message, out)`. No message ID sends, an ID with no body fetches, both edit. |
| bot.http.request | `rest.request(Method::Post, "attachments/refresh-urls", body)`. Paths are relative to the Discord API version. |
| discord.Embed, discord.File | `Value` with `messages::notice/success/failure`, `messages::embed_len` and `File`. Count message UTF-16 units separately. |
| MemberConverter, UserConverter | `ctx.convert(Kind::Member, text).await?` or `Kind::User`. `Kind::Channel` resolves cached channels by ID, mention or name. |

## Offline tests

```rust
#[tokio::test]
async fn ping() -> tagbot_discord::Result {
    use tagbot_discord::{Builder, Command, testkit::*};
    let mut b = Builder::default();
    b.command(Command::port("about", |ctx| async move {
        ctx.reply("OK").await?;
        Ok(())
    })?);
    let (bot, rest) = b.test()?;
    bot.dispatch("MESSAGE_CREATE", message(",ping")).await;
    assert_eq!(rest.take()[0].data()["content"], "OK");
    bot.shutdown().await;
    Ok(())
}
```

Fixtures are mutable JSON. Defaults are guild 200, channel 300, author 42 and application 999. Seed `READY` before `GUILD_CREATE` since READY clears cached guilds. Override the exact fields your feature depends on. `interaction`, `slash` and `click` create payloads. `Recorder::reply(path, result)` queues exact-path results including failures. Unscripted message sends allocate IDs starting at 10001, GETs generally return 404. `Recorder::members` seeds member queries. `calls` snapshots, `take` drains. Assert on `Call::data()`, `ephemeral()`, `files` and raw `body`. The recorder shares real routing and payload preparation. Only the transport is replaced. Loopback tests exercise the production REST transport, the injectable Twilight client and the Twilight gateway. Use `Recorder::set_latency(duration)` for a delay per simulated request. The recorder has no rate limiter.

`dispatch` submits then waits for all finite jobs. For races use `submit` then `idle`. Never call `idle`, `dispatch` or `shutdown` from a tracked job waiting for itself. Background timers are excluded. Use Tokio's `test-util` dev feature, `#[tokio::test(start_paused = true)]`, `advance` and a yield for timeout tests. Assertions in tracked fake handlers propagate at idle.

Regenerate the frozen catalog and differential corpus from `python-ref` with `PYTHONDONTWRITEBYTECODE=1 $TAGBOT_PYTHON ../tools/golden/discord_reference.py`. The script uses in-memory SQLite and disables command sync and Web startup. It produces 935 quote cases, 732 argument cases and 16 message cases. Run `cargo test -p tagbot-discord`, `cargo clippy -p tagbot-discord --all-targets -- -D warnings` and `cargo bench --profile dev -p tagbot-discord --bench routing -- --quick` with the target directory assigned by PORTING.md.
