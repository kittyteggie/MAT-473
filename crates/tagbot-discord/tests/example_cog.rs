//! Un cog pequeño basado en tagbot/tags.py, pagination.py y votes.py.
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};
use tagbot_discord::{testkit::*, ui::*, *};
use tokio::time::{advance, sleep};

#[derive(Default)]
struct Counters {
    expired: AtomicUsize,
    messages: AtomicUsize,
}
const CLICK: &str = "INTERACTION_CREATE";

fn install(b: &mut Builder) -> Result {
    b.state(Counters::default());
    b.listen("MESSAGE_CREATE", |ctx| async move {
        ctx.bot
            .state::<Counters>()?
            .messages
            .fetch_add(1, Ordering::Relaxed);
        Ok(())
    });
    b.command(Command::new("saluda", |ctx| async move {
        ctx.reply("¡Hola!").await?;
        Ok(())
    }));
    b.command(Command::port("guess", |ctx| async move {
        let owner = ctx.user_id();
        let view = View::new(Duration::from_secs(10))
            .interaction_check(move |c| async move {
                if c.user_id() == owner {
                    return Ok(true);
                }
                c.send(Out::from("No es tu turno.").ephemeral()).await?;
                Ok(false)
            })
            .item("next", |c| async move {
                c.update("Otro tag").await?;
                Ok(())
            })
            .item("pick", |c| async move {
                let choice = c
                    .values()
                    .first()
                    .and_then(Value::as_str)
                    .ok_or(Error::Input)?;
                c.send(Out::from(choice).ephemeral()).await?;
                Ok(())
            })
            .item("edit", |c| async move {
                c.open_modal(
                    "Editar",
                    vec![text_input("text", "Texto", true)],
                    Duration::from_secs(60),
                    |submit| async move {
                        submit
                            .send(Out::from(submit.input("text").ok_or(Error::Input)?).ephemeral())
                            .await?;
                        Ok(())
                    },
                )
                .await
            })
            .on_timeout(|bot, _| async move {
                bot.state::<Counters>()?
                    .expired
                    .fetch_add(1, Ordering::Relaxed);
                Ok(())
            });
        let rows = vec![
            row(vec![
                button("next", "Siguiente", 1),
                button("edit", "Editar", 2),
            ]),
            row(vec![select(
                "pick",
                vec![json!({"label":"Sí","value":"sí"})],
            )]),
        ];
        ctx.send_view(Out::from("¿Quién?").components(rows), view)
            .await?;
        Ok(())
    })?);
    b.dynamic_item(
        r"vote:(?P<direction>up|down):(?P<tag>[^\s:]{1,80})",
        View::persistent(|ctx| async move {
            ctx.update(format!(
                "Voto {}",
                ctx.args["tag"].as_str().ok_or(Error::Input)?
            ))
            .await?;
            ctx.send(Out::from("Voto registrado.").ephemeral()).await?;
            Ok(())
        }),
    )?;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn example_cog() -> Result {
    let mut b = Builder::default();
    install(&mut b)?;
    let (bot, r) = b.test()?;
    bot.dispatch("MESSAGE_CREATE", message(",saluda")).await;
    assert_eq!(r.take()[0].data()["content"], "¡Hola!");
    let mut dm = message(",guess");
    dm["guild_id"] = Value::Null;
    bot.dispatch("MESSAGE_CREATE", dm).await;
    assert_eq!(
        r.take()[0].data()["embeds"][0]["description"],
        "Esto solo funciona dentro de un servidor."
    );
    bot.dispatch(CLICK, slash("guess", vec![])).await;
    let calls = r.take();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].body["type"], 4);
    assert_eq!(calls[0].data()["components"][1]["components"][0]["type"], 3);
    bot.dispatch("MESSAGE_CREATE", message(",guess")).await;
    assert_eq!(
        r.take()[0].data()["embeds"][0]["description"],
        "Espera 4.0 segundos antes de repetir el comando."
    );
    assert_eq!(bot.state::<Counters>()?.messages.load(Ordering::Relaxed), 3);
    let mut foreign = click(10003, "next");
    foreign["member"]["user"] = user(77, "Luz");
    bot.dispatch(CLICK, foreign).await;
    assert!(r.take()[0].ephemeral());
    bot.dispatch(CLICK, click(10003, "next")).await;
    assert_eq!(r.take()[0].body["type"], 7);
    advance(Duration::from_secs(8)).await;
    let mut pick = click(10003, "pick");
    pick["data"]["values"] = json!(["sí"]);
    pick["data"]["component_type"] = json!(3);
    bot.dispatch(CLICK, pick).await;
    assert_eq!(r.take()[0].data()["content"], "sí");
    bot.dispatch(CLICK, click(10003, "edit")).await;
    let v = r.take();
    assert_eq!(v[0].body["type"], 9);
    let input = interaction(
        5,
        json!({"custom_id":v[0].data()["custom_id"],"components":[row(vec![json!({"type":4,"custom_id":"text","value":"¡hecho!"})])]}),
    );
    bot.dispatch(CLICK, input.clone()).await;
    assert_eq!(r.take()[0].data()["content"], "¡hecho!");
    bot.dispatch(CLICK, input).await;
    assert!(r.take().is_empty());
    advance(Duration::from_secs(11)).await;
    tokio::task::yield_now().await;
    assert_eq!(bot.state::<Counters>()?.expired.load(Ordering::Relaxed), 1);
    bot.dispatch(CLICK, click(10003, "next")).await;
    assert!(r.take().is_empty());
    bot.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn test_a_click_travels_the_real_discord_dispatch_path_to_the_vote_button() -> Result {
    let mut b = Builder::default();
    install(&mut b)?;
    let (bot, r) = b.test()?;
    bot.dispatch(CLICK, click(7, "vote:score:abc")).await;
    assert!(r.take().is_empty());
    bot.dispatch(CLICK, click(7, "vote:up:abc")).await;
    let calls = r.take();
    assert_eq!(calls[0].body["type"], 7);
    assert_eq!(calls[0].data()["content"], "Voto abc");
    assert!(calls[1].ephemeral());
    assert_eq!(calls[1].path, "webhooks/999/test?wait=true");
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn test_waiting_click_is_acknowledged_before_previous_edit_completes() -> Result {
    let (bot, r) = Builder::default().test()?;
    bot.attach(
        10,
        View::new(Duration::from_secs(180)).item("next", |c| async move {
            if c.user_id() == 42 {
                sleep(Duration::from_secs(1)).await
            }
            c.update(c.user_id().to_string()).await?;
            Ok(())
        }),
    );
    bot.submit(CLICK, click(10, "next"));
    tokio::task::yield_now().await;
    let mut other = click(10, "next");
    other["member"]["user"] = user(43, "Eva");
    bot.submit(CLICK, other);
    tokio::task::yield_now().await;
    assert_eq!(r.calls()[0].body["type"], 6);
    bot.idle().await;
    let calls = r.take();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[1].body["type"], 7);
    assert_eq!(calls[1].data()["content"], "42");
    assert_eq!(calls[2].method, Method::Patch);
    assert_eq!(calls[2].path, "webhooks/999/test/messages/@original");
    assert_eq!(calls[2].data()["content"], "43");
    bot.shutdown().await;
    Ok(())
}
#[tokio::test(start_paused = true)]
async fn test_slash_show_defers_when_the_tag_is_slow() -> Result {
    let mut b = Builder::default();
    b.command(Command::port("tag show", |ctx| async move {
        sleep(Duration::from_secs(2)).await;
        ctx.send("listo").await?;
        Ok(())
    })?);
    let (bot, r) = b.test()?;
    bot.dispatch(
        CLICK,
        slash(
            "tag",
            vec![json!({"type":1,"name":"show","options":[{"name":"name","value":"x"}]})],
        ),
    )
    .await;
    let calls = r.take();
    assert_eq!(calls[0].body["type"], 5);
    assert!(!calls[0].ephemeral());
    assert_eq!(calls[1].path, "webhooks/999/test?wait=true");
    Ok(())
}
#[tokio::test(start_paused = true)]
async fn private_defer_and_split_hook() -> Result {
    let mut b = Builder::default();
    b.command(Command::port("web", |ctx| async move {
        sleep(Duration::from_secs(3)).await;
        ctx.send(
            Out::from("enlace")
                .ephemeral()
                .file(File::new("foto.jpg", vec![42])),
        )
        .await?;
        Ok(())
    })?);
    b.send_hook(|_, _, mut out| async move {
        out.body["content"] = json!("sellado");
        Ok(vec!["primero".into(), out])
    });
    let (bot, r) = b.test()?;
    bot.dispatch(CLICK, slash("web", vec![])).await;
    let v = r.take();
    assert_eq!(v.len(), 3);
    assert!(v.iter().all(Call::ephemeral));
    assert!(v.iter().all(|c| !c.authenticated));
    assert_eq!(v[2].data()["content"], "sellado");
    assert_eq!(&*v[2].files[0].data, &[42]);
    Ok(())
}
