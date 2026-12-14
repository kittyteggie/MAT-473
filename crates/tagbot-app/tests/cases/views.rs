//! Casos de test_pagination.py y test_menus.py por el despachador real.
use std::time::Duration;
use tagbot_app::{App, Config, views::*};
use tagbot_discord::{testkit::*, *};

const CLICK: &str = "INTERACTION_CREATE";
fn rows(n: usize) -> Vec<TagRow> {
    (0..n)
        .map(|i| TagRow {
            name: format!("tag-{i:03}"),
            ..Default::default()
        })
        .collect()
}
async fn setup(n: usize) -> anyhow::Result<(Bot, Recorder)> {
    let (bot, r) = App::memory(Config::default())?.builder().test()?;
    let ctx = bot.context("MESSAGE_CREATE", message(",t list"));
    TagListView::new(rows(n), 42, 1)?.reply(&ctx).await?;
    Ok((bot, r))
}
#[test]
fn page_reference() {
    let data: Value = serde_json::from_str(include_str!("../golden/reference.json")).unwrap();
    for v in data["pages"].as_array().unwrap() {
        let rows = (0..v[0].as_u64().unwrap())
            .map(|i| TagRow {
                name: format!("*tag* @everyone {i}"),
                alias_of: (i % 2 == 1).then(|| "alias".to_owned()),
                imported: i % 3 == 0,
                note: if i % 4 == 0 {
                    "😀".into()
                } else {
                    String::new()
                },
            })
            .collect();
        let actual = match TagListView::new(rows, 42, v[1].as_i64().unwrap()) {
            Ok(mut page) => {
                page.numbered = v[2].as_bool().unwrap();
                page.order_note = "usos".into();
                page.embed()
            }
            Err(e) => json!(e.message),
        };
        assert_eq!(actual, v[3], "{v}");
    }
}
#[tokio::test]
async fn test_navigation_edits_same_message_and_disables_boundaries() -> anyhow::Result<()> {
    let (bot, r) = setup(45).await?;
    let c = r.take();
    let buttons = c[0].data()["components"][0]["components"]
        .as_array()
        .unwrap();
    assert_eq!(
        buttons
            .iter()
            .map(|b| b["label"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["Primera", "Anterior", "Siguiente", "Última"]
    );
    assert_eq!(buttons[0]["disabled"], true);
    assert_eq!(buttons[2]["disabled"], false);
    for (key, page) in [("next", 2), ("last", 3), ("previous", 2), ("first", 1)] {
        bot.dispatch(CLICK, click(10001, &format!("taglist:{key}")))
            .await;
        let c = r.take();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].body["type"], 7);
        let data = c[0].data();
        let embed = &data["embeds"][0];
        assert_eq!(
            embed["footer"]["text"],
            format!("Página {page}/3 · 45 tags")
        );
        assert_eq!(
            data["components"][0]["components"][2]["disabled"],
            page == 3
        );
        let s = embed["description"].as_str().unwrap();
        assert!(s.starts_with(&format!("tag-{:03}", (page - 1) * 20)));
        assert_eq!(s.lines().count(), if page == 3 { 5 } else { 20 });
    }
    bot.shutdown().await;
    Ok(())
}
#[tokio::test]
async fn test_single_page_controls_are_disabled_and_cached_click_is_clamped() -> anyhow::Result<()>
{
    let (bot, r) = setup(5).await?;
    assert!(
        r.take()[0].data()["components"][0]["components"]
            .as_array()
            .unwrap()
            .iter()
            .all(|b| b["disabled"] == true)
    );
    bot.dispatch(CLICK, click(10001, "taglist:next")).await;
    assert_eq!(
        r.take()[0].data()["embeds"][0]["footer"]["text"],
        "Página 1/1 · 5 tags"
    );
    bot.shutdown().await;
    Ok(())
}
#[tokio::test]
async fn test_other_users_cannot_change_list() -> anyhow::Result<()> {
    let (bot, r) = setup(45).await?;
    r.take();
    let mut c = click(10001, "taglist:next");
    c["member"]["user"] = user(43, "Eva");
    bot.dispatch(CLICK, c).await;
    assert!(r.take()[0].ephemeral());
    bot.dispatch(CLICK, click(10001, "taglist:next")).await;
    assert_eq!(
        r.take()[0].data()["embeds"][0]["footer"]["text"],
        "Página 2/3 · 45 tags"
    );
    bot.shutdown().await;
    Ok(())
}
#[tokio::test(start_paused = true)]
async fn test_timeout_disables_buttons_and_old_click_receives_explanation() -> anyhow::Result<()> {
    for deleted in [false, true] {
        let (bot, r) = setup(45).await?;
        if deleted {
            r.reply("channels/300/messages/10001", Err(Error::Http(404, 10008)))
        }
        r.take();
        tokio::time::advance(Duration::from_secs(181)).await;
        tokio::task::yield_now().await;
        let c = r.take();
        assert!(
            c[0].data()["components"][0]["components"]
                .as_array()
                .unwrap()
                .iter()
                .all(|b| b["disabled"] == true)
        );
        bot.dispatch(CLICK, click(10001, "taglist:next")).await;
        let c = r.take();
        assert!(c[0].ephemeral());
        assert_eq!(c[0].data()["embeds"][0]["description"], EXPIRED);
        bot.shutdown().await;
    }
    Ok(())
}
#[tokio::test]
async fn test_failed_edit_preserves_page_and_error_is_explained() -> anyhow::Result<()> {
    let (bot, r) = setup(45).await?;
    r.take();
    r.reply(
        "interactions/101/test/callback?with_response=true",
        Err(Error::Http(403, 0)),
    );
    bot.dispatch(CLICK, click(10001, "taglist:next")).await;
    let c = r.take();
    assert!(c[1].ephemeral());
    bot.dispatch(CLICK, click(10001, "taglist:next")).await;
    assert_eq!(
        r.take()[0].data()["embeds"][0]["footer"]["text"],
        "Página 2/3 · 45 tags"
    );
    bot.shutdown().await;
    Ok(())
}
#[tokio::test]
async fn test_concurrent_clicks_update_pages_in_order() -> anyhow::Result<()> {
    let (bot, r) = setup(100).await?;
    r.take();
    bot.submit(CLICK, click(10001, "taglist:next"));
    bot.submit(CLICK, click(10001, "taglist:next"));
    bot.idle().await;
    let pages = r
        .take()
        .into_iter()
        .filter_map(|c| {
            c.data()["embeds"][0]["footer"]["text"]
                .as_str()
                .map(str::to_owned)
        })
        .collect::<Vec<_>>();
    assert_eq!(pages, ["Página 2/5 · 100 tags", "Página 3/5 · 100 tags"]);
    bot.shutdown().await;
    Ok(())
}
#[tokio::test]
async fn owned_undo_and_text_modal() -> anyhow::Result<()> {
    let (bot, r) = setup(5).await?;
    r.take();
    let ctx = bot.context("MESSAGE_CREATE", message(""));
    let (_, view) = undo_view(&ctx, |manager| {
        Ok(messages::success("Listo", &manager.to_string()))
    });
    bot.attach(1, view);
    let mut wrong = click(1, "undo");
    wrong["member"]["user"] = user(43, "Luz");
    bot.dispatch(CLICK, wrong).await;
    assert!(r.take()[0].ephemeral());
    bot.dispatch(CLICK, click(1, "undo")).await;
    assert_eq!(r.take()[0].data()["components"], json!([]));
    bot.dispatch(CLICK, click(1, "undo")).await;
    assert!(r.take().is_empty());
    bot.attach(
        2,
        owned_view(&ctx).item("edit", |c| async move {
            text_modal(&c, "Editar", "Texto", "antes", true, |c, s| async move {
                c.send(s).await?;
                Ok(())
            })
            .await
        }),
    );
    bot.dispatch(CLICK, click(2, "edit")).await;
    let c = r.take();
    assert_eq!(
        c[0].data()["components"][0]["components"][0]["max_length"],
        4000
    );
    bot.dispatch(CLICK,interaction(5,json!({"custom_id":c[0].data()["custom_id"],"components":[ui::row(vec![json!({"type":4,"custom_id":"text","value":"después"})])]}))).await;
    assert_eq!(r.take()[0].data()["content"], "después");
    bot.shutdown().await;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn test_waiting_click_is_acknowledged_before_previous_edit_completes() -> anyhow::Result<()> {
    use futures::future::BoxFuture;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use tagbot_app::ports::Sealer;
    struct SlowEdit(AtomicBool);
    impl Sealer for SlowEdit {
        fn seal<'a>(
            &'a self,
            _: &'a Context,
            delivery: Delivery,
            out: Out,
            _: &'static str,
            _: bool,
        ) -> BoxFuture<'a, Result<Vec<Out>>> {
            Box::pin(async move {
                if delivery == Delivery::Update && !self.0.swap(true, Ordering::Relaxed) {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                Ok(vec![out])
            })
        }
    }
    let state = App::memory(Config::default())?;
    state.put_lock(200, 42, 1, None, "mock", false)?;
    let mut builder = state.builder();
    builder.state::<Arc<dyn Sealer>>(Arc::new(SlowEdit(AtomicBool::new(false))));
    let (bot, r) = builder.test()?;
    let ctx = bot.context("MESSAGE_CREATE", message(",t list"));
    TagListView::new(rows(100), 42, 1)?.reply(&ctx).await?;
    r.take();
    bot.submit(CLICK, click(10001, "taglist:next"));
    tokio::task::yield_now().await;
    bot.submit(CLICK, click(10001, "taglist:next"));
    tokio::task::yield_now().await;
    assert_eq!(r.take()[0].body["type"], 6);
    bot.idle().await;
    let calls = r.take();
    assert_eq!(calls[0].body["type"], 7);
    assert_eq!(
        calls[0].data()["embeds"][0]["footer"]["text"],
        "Página 2/5 · 100 tags"
    );
    assert_eq!(calls[1].method, Method::Patch);
    assert_eq!(
        calls[1].data()["embeds"][0]["footer"]["text"],
        "Página 3/5 · 100 tags"
    );
    bot.shutdown().await;
    Ok(())
}
