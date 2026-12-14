//! Pruebas de tagbot/feed.py, votes.py y guess.py de test_bot.py.
use super::*;

fn start(t: &Test) -> Result<()> {
    for name in ["a", "b", "c"] {
        t.tag(name, name)?;
    }
    Ok(())
}
fn choice(c: &Call) -> &str {
    text(c).lines().last().unwrap()
}
fn feed(name: &str) -> Value {
    click(10001, &format!("feed:{name}"))
}
#[tokio::test]
async fn test_rs_sends_a_random_tag_with_feed_buttons() -> Result<()> {
    let t = Test::new().await?;
    start(&t)?;
    let out = t.cmd(",t rs").await;
    let first = choice(&out);
    assert_eq!(text(&out), format!("Mostrando tag: `{first}`\n{first}"));
    assert_eq!(controls(&out, 0)[0]["disabled"], true);
    assert_eq!(controls(&out, 0)[1]["label"], "#1");
    assert_eq!(t.get(first).uses, 1);
    t.finish().await
}
#[tokio::test]
async fn test_rs_keeps_going_in_the_same_message_and_can_go_back() -> Result<()> {
    let t = Test::new().await?;
    start(&t)?;
    let first = t.cmd(",t random").await;
    let second = t.one(feed("another")).await;
    assert_eq!(second.body["type"], 7);
    assert_ne!(text(&first), text(&second));
    assert_eq!(controls(&second, 0)[1]["label"], "#2");
    assert_eq!(second.data()["embeds"], json!([]));
    assert_eq!(second.data()["attachments"], json!([]));
    assert_eq!(text(&t.one(feed("previous")).await), text(&first));
    assert_eq!(text(&t.one(feed("another")).await), text(&second));
    let third = t.one(feed("another")).await;
    assert!(![text(&first), text(&second)].contains(&text(&third)));
    assert_eq!(t.get(choice(&third)).uses, 1);
    assert_eq!(t.get(choice(&first)).uses, 2);
    t.finish().await
}
#[tokio::test]
async fn test_rs_never_repeats_the_tag_it_just_showed() -> Result<()> {
    let t = Test::new().await?;
    t.tag("a", "a")?;
    t.tag("b", "b")?;
    let mut prev = t.cmd(",t rs").await;
    for _ in 0..20 {
        let next = t.one(feed("another")).await;
        assert_ne!(text(&prev), text(&next));
        prev = next;
    }
    t.finish().await
}
#[tokio::test]
async fn test_rs_confirms_the_click_first_when_the_next_tag_is_slow() -> Result<()> {
    let t = Test::new().await?;
    t.tag("a", "a")?;
    t.cmd(",t rs").await;
    t.app
        .store
        .edit(200, "a", "{attach:https://x.test/slow.png}", 42, false)?;
    t.bot.submit(CLICK, feed("another"));
    tokio::task::yield_now().await;
    t.bot.submit(CLICK, feed("up"));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(t.rest.calls()[0].body["type"], 6);
    t.bot.idle().await;
    let out = t.rest.take();
    assert_eq!(out.len(), 4);
    assert_eq!(out[1].body["type"], 6);
    assert_eq!(out[2].path, "webhooks/999/test/messages/@original");
    assert_eq!(out[2].files[0].filename, "slow.png");
    assert_eq!(controls(&out[3], 1)[1]["label"], "+1");
    t.finish().await
}
#[tokio::test]
async fn test_rs_only_answers_to_whoever_opened_it_and_expires_quietly() -> Result<()> {
    let t = Test::new().await?;
    start(&t)?;
    let first = t.cmd(",t rs").await;
    assert!(t.one(other(feed("another"))).await.ephemeral());
    tokio::time::pause();
    tokio::time::sleep(Duration::from_secs(301)).await;
    let expired = t.rest.take();
    assert_eq!(
        controls(&expired[0], 0)[0]["custom_id"],
        format!("vote:up:{}", t.get(choice(&first)).id)
    );
    assert!(desc(&t.one(feed("another")).await).contains("caducado"));
    t.finish().await
}
#[tokio::test]
async fn test_rs_skips_tags_that_cannot_be_shown() -> Result<()> {
    let t = Test::new().await?;
    start(&t)?;
    t.tag("bad", "{tag:no-existe}")?;
    let first = t.cmd(",t rs").await;
    let next = t.one(feed("another")).await;
    assert_ne!(text(&first), text(&next));
    t.app.store.remove(200, choice(&first), 42, false)?;
    let gone = t.interact(feed("previous")).await;
    assert_eq!(gone[0].body["type"], 7);
    assert!(gone[1].ephemeral() && desc(&gone[1]).contains("ya no se puede mostrar"));
    t.finish().await
}
#[tokio::test]
async fn test_rs_filters_nsfw_tags_by_channel_and_needs_tags() -> Result<()> {
    let t = Test::new().await?;
    assert!(desc(&t.cmd(",t rs").await).contains("No hay tags"));
    t.app
        .store
        .create(200, "picante", "secreto", 42, None, true)?;
    assert!(desc(&t.cmd(",t rs").await).contains("No hay tags"));
    let mut g = guild(200);
    g["channels"][0]["nsfw"] = json!(true);
    t.bot.dispatch("GUILD_CREATE", g).await;
    assert!(text(&t.cmd(",t rs").await).ends_with("secreto"));
    t.finish().await
}
#[tokio::test]
async fn test_rs_is_random_and_reserved() -> Result<()> {
    let t = Test::new().await?;
    assert_eq!(t.bot.get_command("t rs").unwrap().meta.name, "tag random");
    for s in tagbot_core::storage::RESERVED_NAMES {
        assert!(t.bot.get_command(&format!("tag {s}")).is_some());
    }
    t.finish().await
}
#[tokio::test]
async fn feed_votes_ignore_a_tag_deleted_while_on_screen() -> Result<()> {
    let t = Test::new().await?;
    let tag = t.tag("unico", "x")?;
    t.cmd(",t rs").await;
    t.app.store.remove(200, "unico", 42, false)?;
    let call = t.one(feed("up")).await;
    assert!(call.ephemeral());
    assert_eq!(desc(&call), "Ese tag ya no existe.");
    assert_eq!(t.app.store.vote_summary(&tag.id, 42)?, (0, 0, 0));
    t.finish().await
}
#[tokio::test]
async fn test_rs_has_vote_buttons_that_work_like_reddit() -> Result<()> {
    let t = Test::new().await?;
    start(&t)?;
    let first = t.cmd(",t rs").await;
    assert_eq!(controls(&first, 1)[1]["label"], "0");
    for (dir, score, up, down) in [
        ("up", "+1", 3, 2),
        ("up", "0", 2, 2),
        ("down", "-1", 2, 4),
        ("up", "+1", 3, 2),
    ] {
        let out = t.one(feed(dir)).await;
        let btn = controls(&out, 1);
        assert_eq!(btn[0]["style"], up);
        assert_eq!(btn[1]["label"], score);
        assert_eq!(btn[2]["style"], down);
    }
    assert_eq!(
        t.app.store.vote_summary(&t.get(choice(&first)).id, 42)?,
        (1, 0, 1)
    );
    t.finish().await
}
#[tokio::test]
async fn test_anyone_can_vote_on_a_random_tag_but_not_change_it() -> Result<()> {
    let t = Test::new().await?;
    start(&t)?;
    t.cmd(",t rs").await;
    let out = t.interact(other(feed("up"))).await;
    assert_eq!(controls(&out[0], 1)[0]["style"], 2);
    assert_eq!(controls(&out[0], 1)[1]["label"], "+1");
    assert!(out[1].ephemeral());
    assert!(t.one(other(feed("another"))).await.ephemeral());
    t.finish().await
}
#[tokio::test]
async fn test_rs_votes_go_to_the_tag_on_screen_and_scores_follow_the_navigation() -> Result<()> {
    let t = Test::new().await?;
    start(&t)?;
    t.cmd(",t rs").await;
    t.one(feed("up")).await;
    let second = t.one(feed("another")).await;
    assert_eq!(controls(&second, 1)[1]["label"], "0");
    let id = t.get(choice(&second)).id;
    t.app.store.vote(200, &id, 7, -1)?;
    assert_eq!(controls(&t.one(feed("down")).await, 1)[1]["label"], "-2");
    assert_eq!(
        controls(&t.one(feed("previous")).await, 1)[1]["label"],
        "+1"
    );
    assert_eq!(t.app.store.vote_summary(&id, 42)?, (0, 2, -1));
    t.finish().await
}
#[tokio::test]
async fn failed_feed_edit_keeps_votes_on_visible_tag() -> Result<()> {
    let t = Test::new().await?;
    start(&t)?;
    let first = t.cmd(",t rs").await;
    t.rest.reply(
        "interactions/101/test/callback?with_response=true",
        Err(Error::Http(500, 0)),
    );
    let out = t.interact(feed("another")).await;
    assert!(out[1].ephemeral());
    t.one(feed("down")).await;
    assert_eq!(
        t.app.store.vote_summary(&t.get(choice(&first)).id, 42)?,
        (0, 1, -1)
    );
    assert_eq!(t.app.store.stats(200)?.uses, 1);
    t.finish().await
}
#[tokio::test]
async fn test_every_tag_shown_carries_persistent_vote_buttons() -> Result<()> {
    let t = Test::new().await?;
    let tag = t.tag("Mi Tag", "contenido")?;
    for cmd in [",t \"mi tag\"", ",t show «mi tag»"] {
        let out = t.cmd(cmd).await;
        assert_eq!(text(&out), "Mostrando tag: `Mi Tag`\ncontenido");
        let buttons = controls(&out, 0);
        for (n, dir) in ["up", "score", "down"].iter().enumerate() {
            assert_eq!(buttons[n]["custom_id"], format!("vote:{dir}:{}", tag.id))
        }
        assert_eq!(buttons[1]["disabled"], true)
    }
    t.finish().await
}
#[tokio::test]
async fn test_vote_buttons_are_registered_and_rebuilt_from_the_custom_id() -> Result<()> {
    let t = Test::new().await?;
    for id in [
        "vote:score:z",
        "vote:up:",
        "vote:up:abc:def",
        &format!("vote:up:{}", "x".repeat(81)),
    ] {
        assert!(t.interact(click(7, id)).await.is_empty())
    }
    let tag = t.tag("x", "x")?;
    let out = t.interact(click(7, &format!("vote:down:{}", tag.id))).await;
    assert_eq!(controls(&out[0], 0)[1]["label"], "-1");
    t.finish().await
}
#[tokio::test]
async fn test_voting_from_a_tag_message_updates_the_score_for_everyone() -> Result<()> {
    let t = Test::new().await?;
    let tag = t.tag("x", "x")?;
    for (uid, dir, score, notice) in [
        (42, "up", "+1", "⬆️ Voto registrado."),
        (77, "up", "+2", "⬆️ Voto registrado."),
        (77, "down", "0", "⬇️ Voto registrado."),
        (42, "up", "-1", "Voto retirado."),
    ] {
        let i = click(7, &format!("vote:{dir}:{}", tag.id));
        let out = t.interact(if uid == 42 { i } else { other(i) }).await;
        assert_eq!(controls(&out[0], 0)[1]["label"], score);
        assert!(out[1].ephemeral());
        assert_eq!(desc(&out[1]), notice);
    }
    t.finish().await
}
#[tokio::test]
async fn test_voting_on_a_deleted_tag_or_outside_a_server_does_nothing() -> Result<()> {
    let t = Test::new().await?;
    let tag = t.tag("x", "x")?;
    let mut i = click(7, &format!("vote:up:{}", tag.id));
    i["guild_id"] = Value::Null;
    assert!(t.interact(i.clone()).await.is_empty());
    i["guild_id"] = json!("201");
    assert!(t.one(i.clone()).await.ephemeral());
    i["guild_id"] = json!("200");
    t.app.store.remove(200, "x", 42, false)?;
    assert_eq!(desc(&t.one(i).await), "Ese tag ya no existe.");
    assert_eq!(t.app.store.vote_summary(&tag.id, 42)?, (0, 0, 0));
    t.finish().await
}
#[tokio::test]
async fn test_aliases_vote_for_their_target_and_votes_reach_the_ranking() -> Result<()> {
    let t = Test::new().await?;
    let tag = t.tag("original", "texto")?;
    t.alias("apodo", &tag)?;
    let out = t.cmd(",t apodo").await;
    let up = &controls(&out, 0)[0]["custom_id"];
    assert_eq!(*up, format!("vote:up:{}", tag.id));
    t.interact(click(10001, up.as_str().unwrap())).await;
    let rank = t.app.store.vote_ranking(200, false, false)?;
    assert_eq!(rank[0].name, "original");
    assert_eq!(rank[0].score, 1);
    assert_eq!(controls(&t.cmd(",t original").await, 0)[1]["label"], "+1");
    t.finish().await
}
#[tokio::test]
async fn test_a_click_travels_the_real_discord_dispatch_path_to_the_vote_button() -> Result<()> {
    let t = Test::new().await?;
    t.tag("x", "x")?;
    let out = t.cmd(",t x").await;
    let id = controls(&out, 0)[0]["custom_id"].as_str().unwrap();
    let t2 = Test::with(t.app.clone()).await?;
    t.finish().await?;
    let out = t2.interact(click(10001, id)).await;
    assert_eq!(out[0].body["type"], 7);
    assert_eq!(controls(&out[0], 0)[1]["label"], "+1");
    assert!(out[1].ephemeral());
    t2.finish().await
}

fn seed(t: &Test) -> Result<()> {
    t.create("de kert", "A", KERT)?;
    t.create("de ana", "B", 77)?;
    Ok(())
}
#[test]
fn test_guess_defaults_point_at_kert() {
    let c = Config::default();
    assert_eq!(c.guess_user_id, Some(KERT));
    assert_eq!(c.guess_name, "Kert");
}
#[tokio::test]
async fn test_guess_shows_a_tag_without_its_name_or_author() -> Result<()> {
    let t = Test::new().await?;
    seed(&t)?;
    let out = t.cmd(",guess").await;
    assert!(text(&out).starts_with("🎲 ¿Quién creó este tag? ¿Fue Kert u otra persona?\n"));
    assert!(!text(&out).contains("Mostrando") && !text(&out).contains("de kert"));
    assert_eq!(controls(&out, 0)[0]["label"], "Fue Kert");
    assert_eq!(controls(&out, 0)[1]["label"], "Fue otra persona");
    assert_eq!(t.app.store.stats(200)?.uses, 0);
    t.finish().await
}
async fn play(correct: bool) -> Result<()> {
    let t = Test::new().await?;
    seed(&t)?;
    let out = t.cmd(",guess").await;
    let kert = choice(&out) == "A";
    let pick = if kert == correct {
        "guess:target"
    } else {
        "guess:other"
    };
    let calls = t.interact(click(10001, pick)).await;
    assert_eq!(calls.len(), 2);
    let sent = calls.iter().find(|c| c.body["type"] == 4).unwrap();
    let edit = calls
        .iter()
        .find(|c| c.path.ends_with("messages/10001"))
        .unwrap();
    assert_eq!(
        embed(sent)["title"],
        if correct {
            "✅ ¡Correcto!"
        } else {
            "❌ Fallaste"
        }
    );
    assert!(desc(sent).contains(if kert {
        "<@100000000000000001>"
    } else {
        "<@77>"
    }));
    assert!(
        embed(sent)["footer"]["text"]
            .as_str()
            .unwrap()
            .contains(if correct { "1/1 (100 %)" } else { "0/1 (0 %)" })
    );
    let buttons = controls(edit, 0);
    assert_eq!(buttons[usize::from(!kert)]["style"], 3);
    if !correct {
        assert_eq!(buttons[usize::from(kert)]["style"], 4);
    }
    assert!(buttons.iter().all(|b| b["disabled"] == true));
    assert!(t.interact(click(10001, pick)).await.is_empty());
    assert_eq!(t.app.store.guess_stats(200, 42)?, (i64::from(correct), 1));
    t.finish().await
}
#[tokio::test]
async fn test_guess_correct_answer_scores_once_and_reveals_the_author() -> Result<()> {
    play(true).await
}
#[tokio::test]
async fn test_guess_wrong_answer_marks_the_choice_and_names_the_real_author() -> Result<()> {
    play(false).await
}
#[tokio::test]
async fn test_guess_is_only_for_the_player_and_times_out_quietly() -> Result<()> {
    let t = Test::new().await?;
    seed(&t)?;
    t.cmd(",guess").await;
    assert!(t.one(other(click(10001, "guess:target"))).await.ephemeral());
    tokio::time::pause();
    tokio::time::sleep(Duration::from_secs(121)).await;
    assert_eq!(controls(&t.rest.take()[0], 0)[0]["disabled"], true);
    assert_eq!(t.app.store.guess_stats(200, 42)?, (0, 0));
    t.finish().await
}
#[tokio::test]
async fn test_guess_needs_tags_from_both_sides_and_hides_nsfw_ones() -> Result<()> {
    let t = Test::new().await?;
    t.create("solo", "x", 77)?;
    t.app
        .store
        .create(200, "picante", "texto", KERT, None, true)?;
    assert!(desc(&t.cmd(",guess").await).contains("hacen falta tags de Kert"));
    let mut g = guild(200);
    g["channels"][0]["nsfw"] = json!(true);
    t.bot.dispatch("GUILD_CREATE", g).await;
    t.bot.get_command("guess").unwrap().buckets.reset(42);
    assert!(text(&t.cmd(",guess").await).contains("¿Quién"));
    t.finish().await
}
#[tokio::test]
async fn test_guess_skips_tags_that_cannot_be_shown_and_can_be_disabled() -> Result<()> {
    let t = Test::new().await?;
    t.create("malo", "{tag:ausente}", KERT)?;
    t.tag("bien", "ok")?;
    assert_eq!(choice(&t.cmd(",guess").await), "ok");
    t.finish().await?;
    let t = Test::with(App::memory(Config {
        guess_user_id: None,
        ..Default::default()
    })?)
    .await?;
    assert!(desc(&t.cmd(",guess").await).contains("no está activado"));
    t.finish().await
}
#[tokio::test]
async fn test_guess_is_registered_and_documented() -> Result<()> {
    let t = Test::new().await?;
    assert_eq!(t.bot.get_command("guess").unwrap().meta.cog, "Tags");
    assert!(t.bot.slash_json().iter().any(|s| s["name"] == "guess"));
    t.finish().await
}
#[tokio::test]
async fn test_the_guess_game_keeps_its_own_buttons_and_rate_is_gone() -> Result<()> {
    let t = Test::new().await?;
    seed(&t)?;
    let out = t.one(slash("guess", vec![])).await;
    assert_eq!(controls(&out, 0).len(), 2);
    assert!(t.bot.get_command("rate").is_none());
    t.finish().await
}

#[tokio::test(start_paused = true)]
async fn overlapping_persistent_votes_defer_and_publish_the_latest_score() -> Result<()> {
    let t = Test::new().await?;
    let tag = t.tag("x", "x")?;
    let key = format!("vote:up:{}", tag.id);
    t.rest.set_latency(Duration::from_millis(500));
    t.bot.submit(CLICK, click(7, &key));
    tokio::task::yield_now().await;
    t.rest.set_latency(Duration::from_millis(10));
    t.bot.submit(CLICK, other(click(7, &key)));
    let mut third = click(7, &key);
    third["member"]["user"] = user(78, "Tercero");
    t.bot.submit(CLICK, third);
    t.bot.idle().await;
    let calls = t.rest.take();
    assert_eq!(calls.iter().filter(|c| c.body["type"] == 6).count(), 2);
    let scores = calls
        .iter()
        .filter_map(|c| c.data()["components"][0]["components"][1]["label"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(scores, ["+1", "+3"]);
    assert_eq!(calls.iter().filter(|c| c.ephemeral()).count(), 3);
    t.finish().await
}
