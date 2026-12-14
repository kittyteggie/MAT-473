//! test_uwulock.py: permisos, auditoría de aplicaciones, ediciones y recuperación.
use super::*;
fn admin(n: u64, who: u64, target: u64, command: &str, duration: &str) -> Value {
    let mut m = msg(n, &format!(",{command} <@{target}> {duration}"));
    m["author"] = user(who, "admin");
    m["mentions"] = json!([user(target, "Pepe")]);
    m
}
fn embed(calls: &[Call]) -> &Value {
    &calls
        .iter()
        .find(|c| c.path == "channels/300/messages")
        .unwrap()
        .data()["embeds"][0]
}
#[tokio::test]
async fn test_admins_lock_people_with_a_timer() {
    let r = Rig::new().await;
    r.app.remove_lock(200, USER).unwrap();
    assert!(r.send(admin(1, 42, USER, "uwulock", "")).await.is_empty());
    r.app.store.bot_admin_add(HELPER, OWNER).unwrap();
    let before = Utc::now();
    let calls = r.send(admin(2, HELPER, USER, "uwulock", "1h 30m")).await;
    assert!(
        embed(&calls)["description"]
            .as_str()
            .unwrap()
            .contains("solo funciona en los canales")
    );
    assert!(
        r.app.lock(200, USER).unwrap().unwrap().expires.unwrap()
            >= before + TimeDelta::seconds(5400)
    );
    let calls = r.send(admin(3, HELPER, USER, "uwulock", "mañana")).await;
    assert!(
        embed(&calls)["description"]
            .as_str()
            .unwrap()
            .contains("No entiendo el tiempo")
    );
    assert_eq!(
        embed(&r.send(admin(4, HELPER, USER, "uwulock", "")).await)["title"],
        "✅ uwulock cambiado"
    );
    let mut list = msg(5, ",uwulocks");
    list["author"] = user(HELPER, "Ana");
    assert!(
        embed(&r.send(list).await)["description"]
            .as_str()
            .unwrap()
            .contains("uwulock · sin fin")
    );
    assert_eq!(
        embed(&r.send(admin(6, HELPER, USER, "unlock", "")).await)["title"],
        "✅ uwulock quitado"
    );
    assert!(r.app.store.uwu_locks(None).unwrap().is_empty());
}
#[tokio::test]
async fn test_who_cannot_be_locked_or_unlock_themselves() {
    let r = Rig::new().await;
    r.app.store.bot_admin_add(HELPER, OWNER).unwrap();
    let calls = r.send(admin(1, HELPER, OWNER, "uwulock", "")).await;
    assert!(
        embed(&calls)["description"]
            .as_str()
            .unwrap()
            .contains("admin principal")
    );
    let mut m = admin(2, HELPER, HELPER, "uwulock", "");
    m["mentions"][0]["bot"] = json!(true);
    assert_eq!(
        embed(&r.send(m).await)["description"],
        "Los bots no escriben aquí."
    );
    r.send(admin(3, OWNER, HELPER, "uwulock", "")).await;
    r.send(admin(4, HELPER, HELPER, "uwuunlock", "")).await;
    assert!(r.app.locks.get(200, HELPER).is_some());
    r.send(admin(5, OWNER, HELPER, "unuwu", "")).await;
    assert!(r.app.locks.get(200, HELPER).is_none());
}
#[tokio::test]
async fn test_a_locked_admin_cannot_replace_their_lock() {
    let r = Rig::new().await;
    r.app.store.bot_admin_add(HELPER, OWNER).unwrap();
    for who in [HELPER, OWNER] {
        r.app.put_lock(200, who, OWNER, None, "uwu", false).unwrap();
        r.send(admin(who, who, who, "uwulock", "1h")).await;
        assert_eq!(
            r.app.locks.get(200, who).unwrap().expires.is_some(),
            who == OWNER
        );
    }
}
#[tokio::test]
async fn test_commands_are_hidden_prefix_commands() {
    let r = Rig::new().await;
    for name in [
        "uwulock",
        "uwuunlock",
        "uwulocks",
        "uwudelist",
        "uwudetext",
        "unlock",
        "uwunlock",
        "unuwu",
    ] {
        assert!(r.bot.get_command(name).unwrap().meta.hidden)
    }
    assert!(r.bot.slash_json().is_empty());
}

fn owner(mid: u64, text: &str) -> Value {
    let mut m = msg(mid, text);
    m["author"] = user(OWNER, "owner");
    m
}
fn edited(mid: u64, text: &str) -> Value {
    let mut m = msg(mid, text);
    m["edited_timestamp"] = json!(Utc::now());
    m
}
#[tokio::test]
async fn uwudelist_excludes_channel_until_repeated() {
    let r = Rig::new().await;
    let mut stranger = msg(899, ",uwudelist general");
    stranger["author"] = user(42, "Ana");
    assert!(r.send(stranger).await.is_empty());
    let calls = r.send(owner(900, ",uwudelist general")).await;
    assert_eq!(embed(&calls)["title"], "✅ uwudelist");
    assert_eq!(r.app.store.setting(200, "uwu_delist", "").unwrap(), "300");
    assert!(r.send(msg(901, "mensaje normal")).await.is_empty());
    r.bot.dispatch(UPDATE, edited(901, "otra cosa")).await;
    assert!(r.rest.take().is_empty());
    let calls = r.send(owner(902, ",uwudelist")).await;
    assert_eq!(embed(&calls)["title"], "uwudelist (1)");
    assert_eq!(embed(&calls)["description"], "<#300>");

    r.send(owner(903, ",uwudelist general")).await;
    assert_eq!(r.app.store.setting(200, "uwu_delist", "x").unwrap(), "");
    assert!(deleted(&r.send(msg(904, "mensaje normal")).await, 904));
}
#[tokio::test]
async fn uwudelist_covers_threads_and_bot_replies() {
    let r = Rig::with(config(), |b| {
        b.command(
            Command::port("about", |ctx| async move {
                ctx.reply("perro verde").await?;
                Ok(())
            })
            .unwrap(),
        );
    })
    .await;
    r.bot
        .dispatch(
            "THREAD_CREATE",
            json!({"id":"301","guild_id":"200","parent_id":"300","type":11,"name":"hilo","owner_id":"42"}),
        )
        .await;
    r.rest.take();
    let mut inside = msg(910, "mensaje normal");
    inside["channel_id"] = json!("301");
    let gone = |calls: &[Call]| calls.iter().any(|c| c.method == Method::Delete);
    assert!(gone(&r.send(inside.clone()).await));
    r.send(owner(911, ",uwudelist general")).await;
    inside["id"] = json!("912");
    assert!(r.send(inside).await.is_empty());
    let calls = r.send(msg(913, ",about")).await;
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].data()["content"], "perro verde");
}
// Tras reiniciar, el barrido repasa lo que llegó con el bot apagado.
async fn swept_after_restart(command: &str, text: &str) -> bool {
    let r = Rig::new().await;
    r.send(owner(1, command)).await;
    let app = r.app.clone();
    app.store.set_state("uwu_seen", "5").unwrap();
    let mut b = app.builder();
    tagbot_uwulock::install(&mut b, &app).unwrap();
    let (bot, rest) = b.test().unwrap();
    let mut late = msg(9, text);
    late["timestamp"] = json!(Utc::now() + TimeDelta::seconds(1));
    rest.reply("channels/300/messages?limit=100&after=5", Ok(json!([late])));
    rest.reply(CHANNEL, Ok(json!([hook(900)])));
    bot.submit("READY", json!({"user":user(999,"bot")}));
    bot.submit("GUILD_CREATE", channel_guild());
    bot.idle().await;
    deleted(&rest.take(), 9)
}
#[tokio::test]
async fn channel_lists_survive_a_restart_and_apply_to_the_sweep() {
    assert!(swept_after_restart(",uwulocks", "hola").await);
    assert!(!swept_after_restart(",uwudelist general", "hola").await);
    assert!(swept_after_restart(",uwudetext general", "hola").await);
    assert!(!swept_after_restart(",uwudetext general", "41").await);
}
#[tokio::test]
async fn uwudetext_leaves_only_plain_numbers_alone() {
    let r = Rig::new().await;
    assert!(deleted(&r.send(msg(920, "5")).await, 920));
    let calls = r.send(owner(921, ",uwudetext general")).await;
    assert_eq!(embed(&calls)["title"], "✅ uwudetext");
    for (n, text) in [(930, "1"), (931, "42"), (932, "500")] {
        let mut m = msg(n, text);
        m["channel_type"] = json!(0);
        assert!(r.send(m).await.is_empty(), "{text}");
    }
    let mut reply = msg(933, "43");
    reply["type"] = json!(19);
    reply["message_reference"] = json!({"type":0,"channel_id":"300","message_id":"932"});
    assert!(r.send(reply).await.is_empty());

    for (n, text) in [
        "0", "501", "1000", "007", "-5", "+5", "5.", "5 6", "5 hola", "5\n6", "٥", "５", "**5**",
        "hola",
    ]
    .into_iter()
    .enumerate()
    {
        let mid = 940 + n as u64;
        assert!(deleted(&r.send(msg(mid, text)).await, mid), "{text}");
    }
    for (n, (key, value)) in [
        ("embeds", json!([{"type":"rich","description":"hola"}])),
        ("poll", json!({"question":{"text":"hola"},"answers":[]})),
        (
            "sticker_items",
            json!([{"id":"1","name":"hola","format_type":3}]),
        ),
        (
            "message_reference",
            json!({"type":1,"channel_id":"300","message_id":"1"}),
        ),
        ("message_snapshots", json!([{"message":{"content":"hola"}}])),
        ("campo_nuevo", json!("hola")),
    ]
    .into_iter()
    .enumerate()
    {
        let mid = 960 + n as u64;
        let mut m = msg(mid, "5");
        m[key] = value;
        assert!(deleted(&r.send(m).await, mid), "{key}");
    }
    let file = r.attachment("hola.txt", b"hola".to_vec(), "text/plain");
    assert!(deleted(&r.attached(970, "5", vec![file]).await, 970));

    // El número ya publicado no sirve para colar otra cosa con una edición.
    r.bot.dispatch(UPDATE, edited(931, "44")).await;
    assert!(!deleted(&r.rest.take(), 931));
    r.bot.dispatch(UPDATE, edited(931, "hola")).await;
    assert!(deleted(&r.rest.take(), 931));

    r.send(owner(980, ",uwudetext general")).await;
    assert!(deleted(&r.send(msg(981, "5")).await, 981));
}
#[tokio::test]
async fn test_edited_messages() {
    let r = Rig::new().await;
    for (n, t) in [
        (1, Value::Null),
        (2, json!(Utc::now() - TimeDelta::hours(1))),
        (3, json!(Utc::now())),
    ] {
        let mut m = msg(n, "hola");
        m["edited_timestamp"] = t;
        r.bot.dispatch(UPDATE, m).await;
        assert_eq!(deleted(&r.rest.take(), n), n == 3);
    }
}
#[tokio::test]
async fn partial_edits_fetch_and_fail_closed() {
    let r = Rig::new().await;
    let mut m = msg(5, "secreto");
    m["edited_timestamp"] = json!(Utc::now());
    r.rest.reply("channels/300/messages/5", Ok(m));
    r.rest
        .reply("channels/300/messages/6", Err(Error::Http(500, 0)));
    for n in 5..=6 {
        r.bot
            .dispatch(
                UPDATE,
                json!({"guild_id":"200","channel_id":"300","id":n,"content":"secreto"}),
            )
            .await;
        let calls = r.rest.take();
        assert_eq!(calls[0].method, Method::Get);
        assert!(deleted(&calls, n));
        assert_eq!(posts(&calls).len(), usize::from(n == 5));
    }
}
#[tokio::test(start_paused = true)]
async fn concurrent_messages_edit_and_unlock() {
    let r = Rig::with(config(), |b| {
        b.command(Command::new("ask", |_| async { Ok(()) }))
    })
    .await;
    let mut m = msg(10, ",ask primero");
    m["attachments"] = json!([r.attachment("a.txt", b"hola".to_vec(), "text/plain")]);
    r.bot.submit(CREATE, m);
    tokio::task::yield_now().await;
    r.bot.submit(
        UPDATE,
        json!({"guild_id":"200","channel_id":"300","id":"10","content":"nuevo"}),
    );
    r.bot.submit(
        UPDATE,
        json!({"guild_id":"200","channel_id":"300","id":"10","content":"último"}),
    );
    r.bot.submit(CREATE, msg(13, ""));
    r.bot.submit(CREATE, msg(11, "segundo"));
    r.app.remove_lock(200, USER).unwrap();
    r.bot.idle().await;
    let calls = r.rest.take();
    let sent = posts(&calls);
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].data()["content"], seal("último", "uwu", &[]));
    assert_eq!(sent[1].data()["content"], seal("segundo", "uwu", &[]));
    assert_eq!(calls[0].path, "channels/300/messages/11");
    assert!(r.send(msg(12, "sin lock")).await.is_empty());
    r.mode("mock");
    r.bot.dispatch(UPDATE, msg(10, "aviso atrasado")).await;
    assert!(r.rest.take().is_empty());
}
#[tokio::test]
async fn test_letter_reactions_are_removed() {
    let r = Rig::new().await;
    for (emoji, u, expected) in [
        ("🔥", USER, false),
        ("🇭", 42, false),
        ("🇭", USER, true),
        ("🅰️", USER, true),
        ("💯", USER, false),
    ] {
        r.bot.dispatch("MESSAGE_REACTION_ADD",json!({"guild_id":200,"channel_id":300,"message_id":1,"user_id":u,"emoji":{"name":emoji}})).await;
        assert_eq!(r.rest.take().len(), usize::from(expected))
    }
}
#[tokio::test]
async fn test_thread_names() {
    let r = Rig::new().await;
    let mut t = json!({"guild_id":"200","id":"5","parent_id":"300","type":11,"name":"soy libre","owner_id":USER});
    r.bot.dispatch("THREAD_CREATE", t.clone()).await;
    assert_eq!(r.rest.take()[0].body["name"], "swoy wibwe");
    t["name"] = json!("swoy wibwe");
    r.bot.dispatch("THREAD_UPDATE", t).await;
    assert!(r.rest.take().is_empty());
    let mut notice = msg(3, "soy libre");
    notice["type"] = json!(18);
    assert!(deleted(&r.send(notice).await, 3));
    let mut m = msg(4, "texto");
    m["channel_id"] = json!("5");
    assert_eq!(
        posts(&r.send(m).await)[0].path,
        "webhooks/900/t?wait=true&thread_id=5"
    );
    r.rest.reply("channels/5", Err(Error::Http(403, 0)));
    r.bot
        .dispatch(
            "THREAD_UPDATE",
            json!({"id":"5","guild_id":"200","name":"otra vez"}),
        )
        .await;
    assert_eq!(r.rest.take()[0].method, Method::Patch);
}
#[tokio::test]
async fn test_polls() {
    let r = Rig::new().await;
    let mut m = msg(1, "");
    let now = Utc::now();
    m["timestamp"] = json!(now);
    m["poll"] = json!({"question":{"text":"¿Me liberan?"},"expiry":now+TimeDelta::hours(5),"allow_multiselect":true,
        "answers":[{"poll_media":{"text":"claro"}},{"poll_media":{"text":"no","emoji":{"name":"🔥"}}}]});
    let calls = r.send(m).await;
    let p = &body(&calls)["poll"];
    assert_eq!(p["question"]["text"], "¿Mwe wibewan?");
    assert_eq!(p["duration"], 5);
    assert_eq!(p["answers"][0]["poll_media"]["text"], "cwawo");
    assert_eq!(p["answers"][1]["poll_media"]["text"], "nyo");
    assert_eq!(p["answers"][1]["poll_media"]["emoji"]["name"], "🔥");
}
fn other(n: u64, text: &str) -> Value {
    let mut m = msg(n, text);
    m["author"] = user(777, "Otro");
    m["author"]["bot"] = json!(true);
    m
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_other_bots_do_not_speak_for_them() {
    let r = Rig::new().await;
    r.bot.submit(CREATE, msg(10, ".regional hola soy libre"));
    let mut reply = other(11, "");
    reply["message_reference"] = json!({"message_id":"10"});
    r.bot.submit(CREATE, reply);
    r.bot.submit(CREATE, other(12, "lo que sea"));
    r.bot.idle().await;
    let calls = r.rest.take();
    for i in 10..=12 {
        assert!(deleted(&calls, i))
    }
    for (i, u) in [(13, USER), (14, 42)] {
        let mut m = other(i, "");
        m["interaction_metadata"] = json!({"user":{"id":u}});
        assert_eq!(deleted(&r.send(m).await, i), u == USER);
    }
    r.send(msg(15, "no me van a callar nunca")).await;
    let mut m = other(16, "");
    m["embeds"] = json!([{"description":"No me van a callar NUNCA"}]);
    assert!(deleted(&r.send(m).await, 16));
    assert!(r.send(other(17, "Horario de la semana")).await.is_empty());
    for i in 18..20 {
        let mut m = other(i, "hola");
        m["message_reference"] = json!({"message_id":i+88});
        m["referenced_message"] = message("nekoask hola");
        assert!(r.send(m).await.is_empty());
    }
    r.send(msg(20, "nekoask traduce never")).await;
    let mut stranger = other(21, "copia de seguridad lista");
    stranger["author"]["id"] = json!("778");
    assert!(r.send(stranger).await.is_empty());
    assert!(deleted(&r.send(other(22, "nunca")).await, 22));
    let mut mine = other(23, "nunca");
    mine["webhook_id"] = json!("900");
    assert!(r.send(mine).await.is_empty());
    let mut edited = other(24, "");
    edited["edited_timestamp"] = json!(Utc::now());
    edited["components"] = json!([{"components":[{"content":"no me van a callar nunca"}]}]);
    r.bot.dispatch(UPDATE, edited).await;
    assert!(deleted(&r.rest.take(), 24));
}
#[tokio::test]
async fn test_bots_that_post_as_the_person_or_tag_who_asked() {
    let r = Rig::new().await;
    let mut m = msg(1, "hola");
    m["author"]["username"] = json!("pepe.99");
    m["member"]["nick"] = json!("Sami APP");
    r.send(m).await;
    let saved: Value = serde_json::from_str(&r.app.store.state("uwu_names", "").unwrap()).unwrap();
    assert_eq!(saved[format!("200:{USER}")], json!(["pepe99", "samiapp"]));
    for (i, name) in [(2, "Sami APP"), (3, "pepe.99"), (4, "Otra persona")] {
        let mut m = other(i, "CON ESTO PODEMOS");
        m["webhook_id"] = json!("5");
        m["author"]["username"] = json!(name);
        assert_eq!(deleted(&r.send(m).await, i), i != 4);
    }
    let mut m = other(5, "hola");
    m["components"] = json!([{"items":[{"accessory":{"custom_id":format!("say:{USER}:5")}}]}]);
    assert!(deleted(&r.send(m).await, 5));
}
#[tokio::test]
async fn test_messages_sent_while_the_bot_was_down_are_swept() {
    let app = App::memory(config()).unwrap();
    app.put_lock(200, USER, OWNER, None, "uwu", false).unwrap();
    app.store.set_state("uwu_seen", "5").unwrap();
    let mut b = app.builder();
    tagbot_uwulock::install(&mut b, &app).unwrap();
    let (bot, rest) = b.test().unwrap();
    let mut late = msg(9, "hola");
    late["timestamp"] = json!(Utc::now());
    let mut before = msg(7, "hola");
    before["timestamp"] = json!(Utc::now() - TimeDelta::hours(1));
    let mut clean = message("hola");
    clean["id"] = json!("8");
    rest.reply(
        "channels/300/messages?limit=100&after=5",
        Ok(json!([late, clean, before])),
    );
    rest.reply(CHANNEL, Ok(json!([hook(900)])));
    bot.submit("READY", json!({"user":user(999,"bot")}));
    bot.submit("GUILD_CREATE", channel_guild());
    bot.idle().await;
    let calls = rest.take();
    assert!(deleted(&calls, 9) && !deleted(&calls, 8) && !deleted(&calls, 7));
    assert_eq!(posts(&calls).len(), 1);
    bot.dispatch(CREATE, message("otro")).await;
    assert_eq!(app.store.state("uwu_seen", "").unwrap(), "100");
}

#[tokio::test]
async fn test_tags_cannot_be_written_from_buttons_or_the_web_either() {
    let r = Rig::new().await;
    let store = &r.app.store;
    assert!(
        store
            .create(200, "nuevo", "hola", USER, None, false)
            .is_err()
    );
    store.create(200, "suyo", "hola", 42, None, false).unwrap();
    r.app.put_lock(200, 42, OWNER, None, "mock", true).unwrap();
    assert!(store.edit(200, "suyo", "otra cosa", 42, false).is_err());
    assert!(store.rename(200, "suyo", "libre", 42, false).is_err());
    assert!(store.append(200, "suyo", "más", 42, false).is_err());
}
async fn blocked_writes(files: bool) {
    let r = Rig::with(config(), |b| {
        for name in ["tag", "tag create", "tag edit", "tag append", "tag import"] {
            b.command(
                Command::port(name, |_| async move {
                    panic!("un lock no debe entrar en el comando")
                })
                .unwrap(),
            );
        }
    })
    .await;
    for (n, name) in ["create", "edit", "append", "import"].iter().enumerate() {
        let mut m = msg(n as u64 + 1, &format!(",tag {name} nuevo hola"));
        if files {
            m["attachments"] = json!([r.attachment("x.txt", b"hola".to_vec(), "text/plain")]);
        }
        let calls = r.send(m).await;
        assert!(deleted(&calls, n as u64 + 1));
        assert_eq!(
            embed(&calls)["description"],
            seal(tagbot_app::LOCKED, "uwu", &[])
        );
    }
}
#[tokio::test(start_paused = true)]
async fn test_files_cannot_be_saved_in_tags() {
    blocked_writes(true).await
}
#[tokio::test]
async fn test_locked_people_cannot_write_tags_or_post_on_the_web() {
    blocked_writes(false).await
}

#[tokio::test]
async fn unresolved_bot_reference_is_checked() {
    let r = Rig::new().await;
    for (n, u) in [(100, USER), (101, 42), (102, 0)] {
        let mut answer = other(n, "hola");
        answer["message_reference"] = json!({"message_id":n+100});
        if u != 0 {
            let mut parent = msg(n + 100, "");
            parent["author"] = user(u, "Pepe");
            r.rest
                .reply(&format!("channels/300/messages/{}", n + 100), Ok(parent));
        }
        let calls = r.send(answer).await;
        assert_eq!(deleted(&calls, n), u != 42);
    }
}
#[tokio::test]
async fn unknown_fields_and_missing_guild() {
    let r = Rig::new().await;
    r.mode("mock");
    let mut m = msg(1, "123");
    m["new_discord_field"] = json!({"content":"soy libre"});
    let calls = r.send(m).await;
    assert!(deleted(&calls, 1));
    assert!(body(&calls).get("new_discord_field").is_none());
    let mut no_guild = msg(3, "hola");
    no_guild.as_object_mut().unwrap().remove("guild_id");
    assert!(deleted(&r.send(no_guild.clone()).await, 3));
    no_guild["channel_id"] = json!("99999");
    no_guild["id"] = json!("4");
    assert!(r.send(no_guild).await.is_empty());
    r.rest.reply("channels/300/messages/2", Ok(msg(2, "hola")));
    r.bot
        .dispatch(
            UPDATE,
            json!({"id":"2","channel_id":"300","content":"hola"}),
        )
        .await;
    assert!(deleted(&r.rest.take(), 2));
    let ctx = r.bot.context(CREATE, msg(7, ""));
    ctx.send(Out::default().components(vec![json!({"type":10,"content":"hola perro"})]))
        .await
        .unwrap();
    assert_eq!(
        r.rest.take()[0].body["components"][0]["content"],
        seal("hola perro", "mock", &[])
    );
    assert!(
        ctx.send(Out::default().components(vec![json!({"type":12,"items":[]})]))
            .await
            .is_err()
    );
    assert!(r.rest.take().is_empty());
}
#[tokio::test(start_paused = true)]
async fn edit_during_delete_retry_and_delayed_notice() {
    let r = Rig::new().await;
    r.rest
        .reply("channels/300/messages/1", Err(Error::Http(500, 0)));
    r.bot.submit(CREATE, msg(1, "primero"));
    tokio::task::yield_now().await;
    assert!(deleted(&r.rest.calls(), 1));
    r.bot.submit(
        UPDATE,
        json!({"id":"1","guild_id":"200","channel_id":"300","content":"último"}),
    );
    r.bot.idle().await;
    let calls = r.rest.take();
    assert_eq!(body(&calls)["content"], seal("último", "uwu", &[]));
    r.bot
        .dispatch(
            UPDATE,
            json!({"id":"1","guild_id":"200","channel_id":"300","content":"antes"}),
        )
        .await;
    assert!(r.rest.take().is_empty());
}
#[tokio::test]
async fn saved_names_survive_restart() {
    let r = Rig::new().await;
    r.send(msg(1, "hola")).await;
    let mut b = r.app.builder();
    tagbot_uwulock::install(&mut b, &r.app).unwrap();
    let (bot, rest) = b.test().unwrap();
    bot.dispatch("READY", json!({"user":user(999,"TagBot")}))
        .await;
    bot.dispatch("GUILD_CREATE", channel_guild()).await;
    let mut m = other(5, "hola");
    m["webhook_id"] = json!("7");
    m["author"]["username"] = json!("PEPE");
    bot.dispatch(CREATE, m).await;
    assert!(deleted(&rest.take(), 5));
}

#[tokio::test]
async fn review_partial_update_keeps_newer_gateway_material() {
    let r = Rig::new().await;
    r.mode("mock");
    let now = Utc::now();
    for (mid, offset, expected) in [(401, -1, "última edición"), (402, 1, "más reciente")] {
        let mut full = msg(mid, if offset < 0 { "123" } else { "más reciente" });
        full["edited_timestamp"] = json!(now + TimeDelta::seconds(offset));
        r.rest
            .reply(&format!("channels/300/messages/{mid}"), Ok(full));
        r.bot
            .dispatch(
                UPDATE,
                json!({"id":mid,"guild_id":200,"channel_id":300,
            "edited_timestamp":now,"content":"última edición"}),
            )
            .await;
        let calls = r.rest.take();
        assert!(deleted(&calls, mid));
        assert_eq!(body(&calls)["content"], seal(expected, "mock", &[]));
    }
}

#[tokio::test]
async fn review_pending_patch_preserves_author_and_first_command() {
    let r = Rig::new().await;
    r.bot
        .submit(CREATE, msg(410, ".regional una frase secreta"));
    r.bot.submit(
        UPDATE,
        json!({"id":410,"guild_id":200,"channel_id":300,
        "author":{"username":"Pepe"},"content":"última edición"}),
    );
    r.bot.submit(CREATE, other(411, "una frase secreta"));
    r.bot.idle().await;
    let calls = r.rest.take();
    assert!(deleted(&calls, 410));
    assert!(deleted(&calls, 411));
    assert_eq!(body(&calls)["content"], seal("última edición", "uwu", &[]));
}

#[tokio::test]
async fn review_bot_attribution_survives_edit_and_unlock() {
    let r = Rig::new().await;
    let mut reply = other(420, "respuesta");
    reply["components"] = json!([{"custom_id": format!("say:{USER}")}]);
    r.bot.submit(CREATE, reply);
    r.bot.submit(
        UPDATE,
        json!({"id":420,"guild_id":200,"channel_id":300,"components":[]}),
    );
    let mut slash = other(421, "respuesta");
    slash["interaction_metadata"] = json!({"user":{"id":USER}});
    r.bot.submit(CREATE, slash);
    r.bot.submit(
        UPDATE,
        json!({"id":422,"guild_id":200,"channel_id":300,"content":"hola"}),
    );
    r.rest
        .reply("channels/300/messages/422", Ok(msg(422, "hola")));
    r.app.remove_lock(200, USER).unwrap();
    r.bot.idle().await;
    let calls = r.rest.take();
    for n in 420..=422 {
        assert!(deleted(&calls, n), "{n}");
    }
    assert!(r.send(msg(423, "después")).await.is_empty());
}

#[tokio::test]
async fn review_partial_bot_edit_preserves_gateway_evidence() {
    let r = Rig::new().await;
    r.rest
        .reply("channels/300/messages/430", Ok(other(430, "pensando")));
    r.bot
        .dispatch(
            UPDATE,
            json!({"id":430,"guild_id":200,"channel_id":300,
        "components":[{"accessory":{"custom_id":format!("say:{USER}")}}]}),
        )
        .await;
    assert!(deleted(&r.rest.take(), 430));
}

#[tokio::test]
async fn review_malformed_identity_cannot_skip_moderation() {
    let r = Rig::new().await;
    let mut m = msg(440, "hola");
    m["webhook_id"] = json!("");
    r.rest
        .reply("channels/300/messages/440", Ok(msg(440, "hola")));
    assert!(deleted(&r.send(m).await, 440));
    let mut m = other(441, "respuesta");
    m["author"]["bot"] = json!("true");
    m["interaction_metadata"] = json!({"user":{"id":USER}});
    r.rest
        .reply("channels/300/messages/441", Err(Error::Http(500, 0)));
    assert!(deleted(&r.send(m).await, 441));
}

#[tokio::test]
async fn review_privacy_flag_on_chunks_and_deferral() {
    let r = Rig::new().await;
    for file in [false, true] {
        let mut raw = slash("tag", vec![]);
        raw["member"]["user"] = user(USER, "Pepe");
        let ctx = r.bot.context("INTERACTION_CREATE", raw);
        let mut out = Out::new(json!({"content":"hola perro ".repeat(400),"flags":64}));
        if file {
            out = out.file(File::new("dato.txt", b"hola".to_vec()));
        }
        ctx.send(out).await.unwrap();
        let calls = r.rest.take();
        assert!(calls.len() > 1 && calls.iter().all(Call::ephemeral));
    }
}

#[tokio::test]
async fn review_guildless_command_uses_cached_channel_for_reply() {
    let r = Rig::with(config(), |b| {
        b.command(Command::new("eco", |ctx| async move {
            ctx.reply("texto secreto").await?;
            Ok(())
        }))
    })
    .await;
    let mut m = msg(450, ",eco texto secreto");
    m.as_object_mut().unwrap().remove("guild_id");
    let calls = r.send(m).await;
    assert!(deleted(&calls, 450));
    let reply = calls
        .iter()
        .find(|c| c.path == "channels/300/messages")
        .unwrap();
    assert_eq!(reply.data()["content"], seal("texto secreto", "uwu", &[]));
}

#[tokio::test]
async fn review_unicode_15_names_and_custom_ids() {
    let r = Rig::new().await;
    r.send(msg(460, "hola")).await;
    // CPython 3.13 usa Unicode 15.1. U+11380 y U+10D40 aún no eran letra ni dígito.
    let mut hook = other(461, "mensaje");
    hook["webhook_id"] = json!("333");
    hook["author"]["username"] = json!("Pe\u{11380}pe");
    assert!(deleted(&r.send(hook).await, 461));
    let mut bot = other(462, "mensaje");
    bot["components"] = json!([{"custom_id":format!("say:{USER}\u{10d40}")}]);
    assert!(deleted(&r.send(bot).await, 462));
}

#[tokio::test]
async fn review_unrecognised_references_are_not_plain_text() {
    let r = Rig::new().await;
    r.mode("mock");
    for (i, reference) in [
        json!({"type":77}),
        json!({"type":"1"}),
        json!("desconocida"),
    ]
    .into_iter()
    .enumerate()
    {
        let mid = 470 + i as u64;
        let mut m = msg(mid, "123");
        m["message_reference"] = reference;
        assert!(deleted(&r.send(m).await, mid));
    }
}

#[tokio::test]
async fn review_no_raw_forward_or_unchecked_media_in_replies() {
    let r = Rig::new().await;
    let ctx = r.bot.context(CREATE, msg(480, ""));
    for body in [
        json!({"message_reference":{"type":1,"message_id":"99","channel_id":"300"}}),
        json!({"components":[{"type":"12","items":[{"media":{"url":"https://a.com/file.png"}}]}]}),
        json!({"components":[{"type":987,"media":{"url":"https://a.com/file.png"}}]}),
    ] {
        assert!(ctx.send(Out::new(body)).await.is_err());
        assert!(r.rest.take().is_empty());
    }
}

#[tokio::test]
async fn review_all_deliveries_and_errors() {
    let r = Rig::with(config(), |b| {
        b.command(Command::new("fallo", |_| async {
            Err(tagbot_core::TagError::new("texto secreto").into())
        }))
    })
    .await;
    let calls = r.send(msg(490, ",fallo")).await;
    assert_eq!(
        embed(&calls)["description"],
        seal("texto secreto", "uwu", &[])
    );
    let mut raw = click(491, "botón");
    raw["member"]["user"] = user(USER, "Pepe");
    let ctx = r.bot.context("INTERACTION_CREATE", raw);
    let text = "texto secreto";
    ctx.update(text).await.unwrap();
    ctx.send(text).await.unwrap();
    ctx.edit_original(text).await.unwrap();
    ctx.edit(300, 491, text).await.unwrap();
    ctx.channel_send(301, text).await.unwrap();
    r.rest.reply("users/@me/channels", Ok(json!({"id":"302"})));
    ctx.dm(OWNER, text).await.unwrap();
    let calls = r.rest.take();
    assert_eq!(calls.len(), 7);
    assert_eq!(calls[0].body["type"], 7);
    assert_eq!(calls[1].path, "webhooks/999/test?wait=true");
    assert_eq!(calls[2].path, "webhooks/999/test/messages/@original");
    assert_eq!(calls[3].path, "channels/300/messages/491");
    assert_eq!(calls[4].path, "channels/301/messages");
    assert_eq!(calls[6].path, "channels/302/messages");
    for call in calls.iter().filter(|c| c.path != "users/@me/channels") {
        assert_eq!(call.data()["content"], seal(text, "uwu", &[]));
    }
    ctx.edit_original("hola perro ".repeat(500)).await.unwrap();
    let calls = r.rest.take();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].method, Method::Patch);
    assert!(
        calls[0].data()["content"]
            .as_str()
            .unwrap()
            .encode_utf16()
            .count()
            <= 2000
    );
}

#[tokio::test]
async fn review_cache_miss_attempts_delete_without_reposting() {
    let r = Rig::new().await;
    let mut m = msg(497, "texto secreto");
    m["channel_id"] = json!("399");
    let calls = r.send(m).await;
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].method, Method::Delete);
    assert_eq!(calls[0].path, "channels/399/messages/497");
    assert!(r.send(msg(498, ",uwulocks")).await.is_empty());
    assert!(deleted(&r.send(msg(499, "otro canal")).await, 499));
}

#[tokio::test]
async fn review_conflicting_source_is_not_an_exemption() {
    let r = Rig::new().await;
    let mut m = msg(501, "hola");
    m["interaction_metadata"] = json!({"user":{"id":42}});
    r.rest
        .reply("channels/300/messages/501", Ok(msg(501, "hola")));
    assert!(deleted(&r.send(m).await, 501));
    let mut m = other(502, "hola");
    m["author"].as_object_mut().unwrap().remove("bot");
    m["interaction_metadata"] = json!({"user":{"id":USER}});
    let mut full = m.clone();
    full["author"]["bot"] = json!(true);
    r.rest.reply("channels/300/messages/502", Ok(full));
    assert!(deleted(&r.send(m).await, 502));
}

#[tokio::test]
async fn review_pending_bot_edit_uses_lock_when_edit_arrives() {
    let r = Rig::new().await;
    let mut m = other(503, "pensando");
    m["interaction_metadata"] = json!({"user":{"id":HELPER}});
    r.bot.submit(CREATE, m.clone());
    r.app
        .put_lock(200, HELPER, OWNER, None, "uwu", false)
        .unwrap();
    m["content"] = json!("respuesta");
    r.bot.submit(UPDATE, m);
    r.app.remove_lock(200, HELPER).unwrap();
    r.bot.idle().await;
    assert!(deleted(&r.rest.take(), 503));
}

#[tokio::test]
async fn review_preview_patch_cannot_hide_a_fresher_rest_edit() {
    let r = Rig::new().await;
    let mut m = msg(504, "última edición");
    m["edited_timestamp"] = json!(Utc::now());
    r.rest.reply("channels/300/messages/504", Ok(m));
    r.bot
        .dispatch(
            UPDATE,
            json!({"id":504,"channel_id":300,"guild_id":200,"edited_timestamp":null,"embeds":[]}),
        )
        .await;
    assert!(deleted(&r.rest.take(), 504));
}

#[tokio::test]
async fn sealed_wire_limits_and_component_metadata() {
    let r = Rig::new().await;
    r.mode("mock");
    let ctx = r.bot.context(CREATE, msg(810, ""));
    let secret = "perroverde";
    let e = json!({"description":"😀".repeat(600)});
    let rows = vec![
        json!({"type":1,"components":[{"type":2,"label":secret,"custom_id":"ok"},
        {"type":3,"placeholder":secret,"custom_id":"pick","options":[{"label":secret,"value":"1","description":secret}]}]}),
    ];
    for (count, extra) in [(10, ""), (11, "🍎")] {
        let mut embeds = vec![e.clone(); count];
        embeds[0]["description"] = json!(format!("{}{extra}", "😀".repeat(600)));
        let text = format!("{}{extra}", "😀".repeat(1000));
        ctx.send(Out::new(json!({"embeds":embeds,"content":text})).components(rows.clone()))
            .await
            .unwrap();
        let calls = r.rest.take();
        assert_eq!(calls.len(), if extra.is_empty() { 1 } else { 2 });
        assert_eq!(
            calls
                .iter()
                .map(|c| c.data()["content"].as_str().unwrap())
                .collect::<String>(),
            text
        );
        for call in &calls {
            assert!(
                call.data()["content"]
                    .as_str()
                    .unwrap()
                    .encode_utf16()
                    .count()
                    <= 2000
            );
        }
        let body = calls.last().unwrap().data();
        let embeds = body["embeds"].as_array().unwrap();
        assert_eq!(embeds.len(), 10);
        assert_eq!(
            embeds
                .iter()
                .map(tagbot_discord::messages::embed_len)
                .sum::<usize>(),
            6000
        );
        assert!(!body.to_string().contains(secret));
        assert_eq!(
            body["components"][0]["components"][1]["options"][0]["value"],
            "1"
        );
    }
    let mut raw = slash("tag", vec![]);
    raw["member"]["user"] = user(USER, "Pepe");
    raw["attachment_size_limit"] = json!(4);
    let ctx = r.bot.context("INTERACTION_CREATE", raw);
    let mut file = File::new("perroverde.txt", b"hola".to_vec());
    file.description = Some(secret.into());
    let e = json!({"author":{"name":secret,"icon_url":"https://a.invalid/perroverde"},"footer":{"text":secret,"icon_url":"attachment://perroverde.txt"},"image":{"url":"attachment://perroverde.txt"}});
    ctx.send(
        Out::embed(e)
            .file(file)
            .file(File::new("otro.txt", b"holaa".to_vec())),
    )
    .await
    .unwrap();
    let calls = r.rest.take();
    let last = calls.last().unwrap();
    assert_eq!(last.files.len(), 1);
    assert_eq!(last.files[0].data.len(), 4);
    assert!(!last.body.to_string().contains(secret));
    assert_eq!(
        last.data()["embeds"][0]["image"]["url"],
        format!("attachment://{}", last.files[0].filename)
    );
    assert_eq!(last.data()["content"], REMOVED);
}
