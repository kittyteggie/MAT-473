//! Parte de tests/test_site.py que ejercita tagbot/web/store.py. Las decisiones de
//! permisos, render y entrega de avisos corresponden al servidor, al índice y al cog.
use chrono::{TimeDelta, Utc};
use serde_json::json;
use tagbot_core::db::Db;
use tagbot_web::store::*;

const G: u64 = 111111111111111111;
const ANA: u64 = 222222222222222222;
const BEA: u64 = 333333333333333333;
const CREATED: &str = "2026-05-04T18:00:00+00:00";

fn site() -> Result<(Db, WebStore)> {
    let db = Db::memory()?;
    db.lock().execute_batch(include_str!("golden/schema.sql"))?;
    let w = WebStore::new(db.clone())?;
    Ok((db, w))
}

fn tag(db: &Db, name: &str, owner: u64, content: &str) -> Result<()> {
    db.lock().execute(
        "INSERT INTO tags (id,guild_id,name,name_key,content,owner_id,created)
        VALUES(?1,?2,?1,?1,?3,?4,?5)",
        (name, G.to_string(), content, owner.to_string(), CREATED),
    )?;
    Ok(())
}

fn vote(db: &Db, name: &str, user: u64) -> Result<()> {
    db.lock().execute(
        "INSERT INTO tag_votes VALUES (?,?,?,1,?)",
        (name, G.to_string(), user.to_string(), stamp(utcnow())),
    )?;
    Ok(())
}

fn classify(w: &WebStore, name: &str, kind: &str) -> Result<()> {
    w.index_put(
        name,
        CREATED,
        "ok",
        IndexOptions {
            kind,
            ..Default::default()
        },
    )
}

#[test]
fn test_login_link_is_single_use() -> Result<()> {
    let (_, w) = site()?;
    let token = w.create_login(G, ANA)?;
    assert_eq!(w.clone().redeem_login(&token)?, Some((G, ANA)));
    assert_eq!(w.redeem_login(&token)?, None);
    Ok(())
}

#[test]
fn test_login_link_for_another_device() -> Result<()> {
    let (_, w) = site()?;
    let first = w.create_session(G, ANA)?;
    let token = w.create_login(G, ANA)?;
    assert_eq!(w.redeem_login(&token)?, w.session(&first)?);
    Ok(())
}

#[test]
fn test_logout_everywhere_also_cancels_unused_login_links() -> Result<()> {
    let (_, w) = site()?;
    let active = w.create_session(G, ANA)?;
    let link = w.create_login(G, ANA)?;
    assert_eq!(w.end_sessions(G, ANA)?, 1);
    assert!(w.redeem_login(&link)?.is_none());
    assert!(w.session(&active)?.is_none());
    Ok(())
}

#[test]
fn test_leaving_the_server_ends_sessions() -> Result<()> {
    let (_, w) = site()?;
    w.create_session(G, ANA)?;
    w.create_session(G, ANA)?;
    let other = w.create_session(G, BEA)?;
    assert_eq!(w.end_sessions(G, ANA)?, 2);
    assert_eq!(w.end_sessions(G, ANA)?, 0);
    assert_eq!(w.session(&other)?, Some((G, BEA)));
    Ok(())
}

#[test]
fn renewal_after_expiry_or_logout_is_rejected() -> Result<()> {
    let (db, w) = site()?;
    let token = w.create_session(G, ANA)?;
    db.lock().execute(
        "UPDATE web_sessions SET expires='2000-01-01T00:00:00+00:00'",
        [],
    )?;
    assert!(!w.renew_if_active(&token)?);
    assert_eq!(w.session(&token)?, None);
    let live = w.create_session(G, ANA)?;
    w.end_session(&live)?;
    assert!(!w.renew_if_active(&live)?);
    Ok(())
}

#[test]
fn test_sessions_in_use_do_not_expire() -> Result<()> {
    let (db, w) = site()?;
    let token = w.create_session(G, ANA)?;
    db.lock().execute(
        "UPDATE web_sessions SET expires='2999-01-01T00:00:00+00:00'",
        [],
    )?;
    assert_eq!(w.session_info(&token)?, Some((G, ANA, false)));
    let near = stamp(Utc::now() + TimeDelta::days(3));
    db.lock()
        .execute("UPDATE web_sessions SET expires=?", [&near])?;
    assert_eq!(w.session_info(&token)?, Some((G, ANA, true)));
    w.renew_session(&token)?;
    assert!(
        db.lock()
            .query_row("SELECT expires FROM web_sessions", [], |r| r
                .get::<_, String>(0))?
            > near
    );
    db.lock().execute(
        "UPDATE web_sessions SET expires='2000-01-01T00:00:00+00:00'",
        [],
    )?;
    assert!(w.session(&token)?.is_none());
    Ok(())
}

#[test]
fn test_feed_skips_nsfw_and_aliases() -> Result<()> {
    let (db, w) = site()?;
    for (name, owner) in [("uno", ANA), ("dos", BEA), ("alias", ANA), ("picante", ANA)] {
        tag(&db, name, owner, "")?
    }
    db.lock().execute_batch("UPDATE tags SET alias_of='dos' WHERE id='alias'; UPDATE tags SET nsfw=1 WHERE id='picante';")?;
    let deck = w.deck(G)?;
    assert_eq!(
        deck.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        ["dos", "uno"]
    );
    assert_eq!(deck[0].owner_id, OwnerId::Discord(BEA));
    Ok(())
}

#[test]
fn test_votes_are_shared_with_the_bot() -> Result<()> {
    let (db, w) = site()?;
    tag(&db, "voto", BEA, "x")?;
    vote(&db, "voto", ANA)?;
    let row = w.tag(G, "voto", ANA)?.unwrap();
    assert_eq!((row.ups, row.downs, row.mine), (1, 0, 1));
    Ok(())
}

#[test]
fn test_comments_and_permissions() -> Result<()> {
    let (db, w) = site()?;
    tag(&db, "charla", BEA, "x")?;
    let created = w.add_comment(G, "charla", ANA, " buenísimo ")?;
    assert_eq!(created.content, "buenísimo");
    let other = w.add_comment(G, "charla", BEA, "gracias")?;
    assert_eq!(w.comment(other.id)?.unwrap().comment.user_id, BEA);
    w.delete_comment(created.id)?;
    let comments = w.comments("charla", 200)?;
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].content, "gracias");
    Ok(())
}

#[test]
fn test_follow_and_following_feed() -> Result<()> {
    let (db, w) = site()?;
    tag(&db, "de-bea", BEA, "hola")?;
    tag(&db, "de-ana", ANA, "hola")?;
    w.follow(G, ANA, BEA, true)?;
    assert_eq!(
        json!(w.follow_info(G, BEA, ANA)?),
        json!({"followers":1,"following":0,"followed":true})
    );
    assert_eq!(w.following_feed(G, ANA, 0, 20, "")?, ["de-bea"]);
    assert!(matches!(
        w.follow(G, ANA, ANA, true),
        Err(StoreError::Tag(_))
    ));
    Ok(())
}

#[test]
fn test_reactions_toggle() -> Result<()> {
    let (_, w) = site()?;
    w.react(G, "risa", ANA, "😂")?;
    assert_eq!(json!(w.reactions("risa", ANA)?), json!([{"😂":1},["😂"]]));
    w.react(G, "risa", ANA, "😂")?;
    assert_eq!(json!(w.reactions("risa", ANA)?), json!([{}, []]));
    assert!(matches!(
        w.react(G, "risa", ANA, "🍕"),
        Err(StoreError::Tag(_))
    ));
    Ok(())
}

#[test]
fn test_collections() -> Result<()> {
    let (db, w) = site()?;
    tag(&db, "guardame", BEA, "x")?;
    w.index_put(
        "guardame",
        CREATED,
        "ok",
        IndexOptions {
            thumb: "https://example.com/a.png",
            ..Default::default()
        },
    )?;
    let id = w.create_collection(G, ANA, " Favs ")?;
    w.toggle_item(id, "guardame")?;
    let item = w.collection(G, id)?.unwrap();
    assert_eq!(item.name, "Favs");
    assert_eq!(item.size, 1);
    let list = w.collections(G, ANA, Some("guardame"))?;
    assert_eq!(list[0].has, Some(true));
    assert_eq!(list[0].cover, w.collection_cover(id)?);
    assert_eq!(w.collection_feed(id, 0, 20, "")?, ["guardame"]);
    assert!(!w.toggle_item(id, "guardame")?);
    Ok(())
}

#[test]
fn test_views_and_trending() -> Result<()> {
    let (db, w) = site()?;
    tag(&db, "visto", BEA, "x")?;
    for _ in 0..2 {
        w.view(G, "visto", ANA)?;
        assert_eq!(w.views("visto")?, 1);
    }
    assert_eq!(w.trending(G, 7, 50, 0, "")?, ["visto"]);
    assert_eq!((w.totals(G)?.views, w.stats(G)?.tags), (1, 1));
    assert_eq!(w.creators(G, 30)?[0].owner_id, OwnerId::Discord(BEA));
    Ok(())
}

#[test]
fn test_guess_round() -> Result<()> {
    let (db, w) = site()?;
    for owner in [
        ANA,
        BEA,
        500000000000000000,
        500000000000000001,
        500000000000000002,
    ] {
        for n in 0..3 {
            tag(&db, &format!("{owner}-{n}"), owner, "x")?
        }
    }
    assert_eq!(w.guess_owners(G, 3)?.len(), 5);
    assert_eq!(w.guess_result(G, ANA, true)?.streak, 1);
    assert_eq!(w.guess_top(G, 20)?[0].correct, 1);
    Ok(())
}

#[test]
fn test_comment_and_milestone_notifications() -> Result<()> {
    let (db, w) = site()?;
    tag(&db, "popular", BEA, "x")?;
    for n in 90..94 {
        vote(&db, "popular", n)?
    }
    w.add_comment(G, "popular", ANA, "top")?;
    vote(&db, "popular", ANA)?;
    let row = w.tag(G, "popular", ANA)?.unwrap();
    assert_eq!(row.ups - row.downs, 5);
    assert!(w.milestone("popular", 5)?);
    assert!(!w.milestone("popular", 5)?);
    Ok(())
}

#[test]
fn test_prefs_and_profile_badges() -> Result<()> {
    let (db, w) = site()?;
    for i in 0..10 {
        tag(&db, &format!("t{i}"), ANA, "x")?
    }
    for key in [
        "notify_all",
        "notify_comments",
        "notify_mentions",
        "notify_votes",
        "notify_follows",
    ] {
        assert_eq!(w.pref(G, ANA, key, "on")?, "on")
    }
    w.set_pref(G, ANA, "notify_votes", "off")?;
    assert_eq!(w.pref(G, ANA, "notify_votes", "on")?, "off");
    assert_eq!(w.profile(G, ANA)?.tags, 10);
    Ok(())
}

#[test]
fn test_liked_feed_and_content_search() -> Result<()> {
    let (db, w) = site()?;
    tag(&db, "uno", BEA, "el gato dormilón")?;
    tag(&db, "dos", BEA, "otra cosa")?;
    for name in ["uno", "dos"] {
        classify(&w, name, "text")?
    }
    vote(&db, "uno", ANA)?;
    assert_eq!(w.liked_feed(G, ANA, 0, 20, "")?, ["uno"]);
    let search = |query| {
        w.feed(
            G,
            "uses",
            FeedOptions {
                query,
                ..Default::default()
            },
        )
    };
    assert_eq!(search("dormil")?, ["uno"]);
    assert_eq!(search("do")?, ["dos", "uno"]);
    Ok(())
}

#[test]
fn test_activity_inbox() -> Result<()> {
    let (db, w) = site()?;
    tag(&db, "mio", ANA, "x")?;
    w.add_comment(G, "mio", BEA, "jaja")?;
    vote(&db, "mio", BEA)?;
    w.follow(G, BEA, ANA, true)?;
    w.add_comment(G, "mio", ANA, "gracias")?;
    assert_eq!(w.unread(G, ANA)?, 3);
    let mut events = w.activity(G, ANA, 60)?;
    events.sort_by(|a, b| a.kind.cmp(&b.kind));
    assert_eq!(
        events.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(),
        ["comment", "follow", "vote"]
    );
    assert_eq!(events[0].actor, Some(BEA));
    assert_eq!((events[2].actor, events[2].n), (None, 1));
    w.mark_read(G, ANA, "")?;
    assert_eq!(w.unread(G, ANA)?, 0);
    Ok(())
}

#[test]
fn test_mentions_in_comments() -> Result<()> {
    let (db, w) = site()?;
    let cleo = 555555555555555555;
    tag(&db, "debate", BEA, "x")?;
    w.create_session(G, cleo)?;
    assert!(w.known_people(G)?.contains(&cleo));
    w.add_comment(
        G,
        "debate",
        ANA,
        &format!("mira <@{cleo}> y <@{BEA}> y <@{ANA}>"),
    )?;
    let events = w.activity(G, cleo, 60)?;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, "mention");
    assert_eq!(w.activity(G, BEA, 60)?[0].kind, "comment");
    assert!(w.activity(G, ANA, 60)?.is_empty());
    Ok(())
}

#[test]
fn test_stale_results_do_not_overwrite_a_newer_classification() -> Result<()> {
    let (db, w) = site()?;
    tag(&db, "cambia", ANA, "antes")?;
    let old = w.tag(G, "cambia", 0)?.unwrap();
    db.lock().execute(
        "UPDATE tags SET content='https://example.com/a.png',edited='nuevo'",
        [],
    )?;
    w.index_put(
        "cambia",
        "nuevo",
        "ok",
        IndexOptions {
            kind: "image",
            ..Default::default()
        },
    )?;
    w.index_put(
        "cambia",
        &old.tag.created,
        "dead",
        IndexOptions {
            kind: "text",
            ..Default::default()
        },
    )?;
    assert_eq!(w.index_get("cambia")?.unwrap().kind, "image");
    Ok(())
}

#[test]
fn test_runtime_discord_only_tags_are_rechecked() -> Result<()> {
    let (db, w) = site()?;
    tag(&db, "hijo", ANA, "hola")?;
    tag(&db, "padre", ANA, "{tag:hijo}")?;
    w.index_put("padre", CREATED, "discord", Default::default())?;
    assert!(w.index_due(G, 50)?.is_empty());
    db.lock()
        .execute("UPDATE web_index SET next='2000-01-01T00:00:00+00:00'", [])?;
    let due = w.index_due(G, 50)?;
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].tag.id, "padre");
    classify(&w, "padre", "text")?;
    assert_eq!(w.index_get("padre")?.unwrap().status, "ok");
    Ok(())
}

#[test]
fn test_kind_filter_applies_to_every_feed() -> Result<()> {
    let (db, w) = site()?;
    let id = w.create_collection(G, ANA, "c")?;
    for (name, kind) in [("texto", "text"), ("foto", "image")] {
        tag(&db, name, BEA, "x")?;
        classify(&w, name, kind)?;
        vote(&db, name, ANA)?;
        w.toggle_item(id, name)?;
    }
    w.follow(G, ANA, BEA, true)?;
    assert_eq!(w.liked_feed(G, ANA, 0, 20, "text")?, ["texto"]);
    assert_eq!(w.following_feed(G, ANA, 0, 20, "text")?, ["texto"]);
    assert_eq!(w.collection_feed(id, 0, 20, "text")?, ["texto"]);
    Ok(())
}

#[test]
fn test_collections_count_and_release_hidden_tags() -> Result<()> {
    let (db, w) = site()?;
    let col = w.create_collection(G, ANA, "c")?;
    for name in ["sigue", "oculto"] {
        tag(&db, name, BEA, "hola")?;
        w.toggle_item(col, name)?;
    }
    db.lock()
        .execute("UPDATE tags SET nsfw=1 WHERE id='oculto'", [])?;
    assert_eq!(w.collections(G, ANA, None)?[0].size, 1);
    assert!(!w.toggle_item(col, "oculto")?);
    Ok(())
}

#[test]
fn test_long_preview_keys_and_gifv_links() -> Result<()> {
    let (_, w) = site()?;
    let long = format!("media:https://example.com/{}", "a".repeat(2000));
    w.save_unfurl(
        &long,
        &json!([{"type":"image","url":"https://example.com/1.png"}]),
        9e12,
    )?;
    assert_eq!(
        w.unfurl(&long)?.unwrap().1[0]["url"],
        "https://example.com/1.png"
    );
    assert!(w.unfurl(&(long + "b"))?.is_none());
    Ok(())
}

#[test]
fn test_activity_counter_matches_the_inbox() -> Result<()> {
    let (db, w) = site()?;
    tag(&db, "visible", ANA, "x")?;
    tag(&db, "oculto", ANA, "x")?;
    w.add_comment(G, "visible", BEA, "uno")?;
    w.add_comment(G, "oculto", BEA, "dos")?;
    db.lock()
        .execute("UPDATE tags SET nsfw=1 WHERE id='oculto'", [])?;
    let items = w.activity(G, ANA, 60)?;
    assert_eq!((items.len(), w.unread(G, ANA)?), (1, 1));
    w.add_comment(G, "visible", BEA, "tres")?;
    w.mark_read(G, ANA, &items[0].created)?;
    assert_eq!(w.unread(G, ANA)?, 1);
    Ok(())
}

#[test]
fn test_index_handles_empty_edit_dates_and_reimports() -> Result<()> {
    let (db, w) = site()?;
    tag(&db, "uno", ANA, "anterior")?;
    db.lock().execute("UPDATE tags SET edited=''", [])?;
    let old = w.tag(G, "uno", 0)?.unwrap();
    let record_old = || {
        w.index_put(
            "uno",
            old.tag.stamp(),
            "dead",
            IndexOptions {
                content: Some(&old.tag.content),
                ..Default::default()
            },
        )
    };
    record_old()?;
    assert!(w.index_missing(G, 500)?.is_empty());
    db.lock().execute("UPDATE tags SET content='nuevo'", [])?;
    assert!(w.index_get("uno")?.is_none());
    record_old()?;
    assert!(w.index_get("uno")?.is_none());
    w.index_put(
        "uno",
        "",
        "ok",
        IndexOptions {
            content: Some("nuevo"),
            ..Default::default()
        },
    )?;
    assert_eq!(w.index_get("uno")?.unwrap().status, "ok");
    Ok(())
}

#[test]
fn test_weekly_summary_retries_failure_and_awards_only_once() -> Result<()> {
    let (db, w) = site()?;
    tag(&db, "uno", ANA, "hola")?;
    w.view(G, "uno", BEA)?;
    assert_eq!(w.trending(G, 7, 40, 0, "")?, ["uno"]);
    assert_eq!(w.awards(G, ANA)?, 0);
    assert!(w.award(G, "2026-W19", ANA, "uno")?);
    assert!(!w.award(G, "2026-W19", ANA, "uno")?);
    assert_eq!(w.awards(G, ANA)?, 1);
    Ok(())
}

#[test]
fn test_discord_only_tags_are_left_out() -> Result<()> {
    let (db, w) = site()?;
    tag(&db, "normal", ANA, "hola")?;
    for (name, content) in [("ia", "{imagine:un gato}"), ("lattach", "{lattach}")] {
        tag(&db, name, ANA, content)?;
        w.index_put(name, CREATED, "discord", Default::default())?;
    }
    assert_eq!(w.feed(G, "new", Default::default())?, ["normal"]);
    assert_eq!(
        w.feed(
            G,
            "uses",
            FeedOptions {
                query: "a",
                ..Default::default()
            }
        )?,
        ["normal"]
    );
    assert_eq!(w.profile(G, ANA)?.tags, 1);
    assert_eq!(w.stats(G)?.tags, 1);
    Ok(())
}

#[test]
fn test_a_tag_that_always_errors_is_hidden_at_once() -> Result<()> {
    let (db, w) = site()?;
    tag(&db, "roto", ANA, "{attach:esto no es una url}")?;
    w.index_put("roto", CREATED, "error", Default::default())?;
    assert_eq!(w.index_get("roto")?.unwrap().status, "error");
    assert!(w.deck(G)?.is_empty());
    Ok(())
}

#[test]
fn test_index_classifies_kind_and_thumbnail_without_network() -> Result<()> {
    let (db, w) = site()?;
    let image = "https://cdn.discordapp.com/attachments/1/2/foto.png?ex=1&is=2&hm=3";
    tag(&db, "foto", ANA, image)?;
    tag(&db, "frase", ANA, "hola a todos")?;
    tag(&db, "clip", BEA, "https://example.com/v.mp4")?;
    w.index_put(
        "foto",
        CREATED,
        "ok",
        IndexOptions {
            kind: "image",
            thumb: image,
            count: 1,
            ..Default::default()
        },
    )?;
    classify(&w, "frase", "text")?;
    classify(&w, "clip", "video")?;
    let foto = w.tag(G, "foto", BEA)?.unwrap();
    assert_eq!(foto.thumb, image);
    assert_eq!(foto.media_count, 1);
    assert_eq!(
        w.feed(
            G,
            "new",
            FeedOptions {
                kind: "text",
                ..Default::default()
            }
        )?,
        ["frase"]
    );
    assert_eq!(
        json!(w.kinds(G, None)?),
        json!({"image":1,"text":1,"video":1})
    );
    Ok(())
}

#[test]
fn test_page_media_is_cached_in_the_database() -> Result<()> {
    let (db, w) = site()?;
    let key = "media:https://tenor.com/view/gato-gif-1";
    let media = json!([{"type":"image","url":"https://example.com/gato.gif"}]);
    w.save_unfurl(key, &media, 9e12)?;
    drop(w);
    assert_eq!(WebStore::new(db)?.unfurl(key)?, Some((9e12, media)));
    Ok(())
}

#[test]
fn test_verification_hides_dead_media_and_edit_brings_the_tag_back() -> Result<()> {
    let (db, w) = site()?;
    tag(&db, "roto", ANA, "https://example.com/x.png")?;
    w.index_put(
        "roto",
        CREATED,
        "dead",
        IndexOptions {
            verified: true,
            ..Default::default()
        },
    )?;
    let entry = w.index_get("roto")?.unwrap();
    assert_eq!(entry.status, "dead");
    assert_eq!(entry.verified, 1);
    assert!(w.feed(G, "new", Default::default())?.is_empty());
    db.lock().execute(
        "UPDATE tags SET content='ya funciona',edited='2026-05-05'",
        [],
    )?;
    assert_eq!(w.feed(G, "new", Default::default())?, ["roto"]);
    Ok(())
}

#[test]
fn test_verification_keeps_the_tag_when_it_cannot_tell() -> Result<()> {
    let (db, w) = site()?;
    tag(
        &db,
        "foto",
        ANA,
        "https://cdn.discordapp.com/attachments/1/2/foto.png?ex=1&is=2&hm=3",
    )?;
    classify(&w, "foto", "image")?;
    let old = w.index_get("foto")?.unwrap();
    w.index_postpone("foto", CREATED, TimeDelta::minutes(15))?;
    let new = w.index_get("foto")?.unwrap();
    assert_eq!(new.status, "ok");
    assert_eq!(new.verified, 0);
    assert_eq!(new.checked, old.checked);
    assert!(new.next < old.next);
    Ok(())
}

#[test]
fn test_render_during_edit_uses_the_new_revision() -> Result<()> {
    let (db, w) = site()?;
    tag(&db, "uno", ANA, "original")?;
    let old = w.tag(G, "uno", 0)?.unwrap();
    db.lock()
        .execute("UPDATE tags SET content='nuevo', edited='2026-05-05'", [])?;
    let new = w.tag(G, "uno", 0)?.unwrap();
    for row in [new, old] {
        w.index_put(
            "uno",
            row.tag.stamp(),
            "ok",
            IndexOptions {
                content: Some(&row.tag.content),
                ..Default::default()
            },
        )?;
    }
    assert_eq!(w.index_get("uno")?.unwrap().stamp, "2026-05-05");
    Ok(())
}

#[test]
fn test_dm_notices_follow_the_general_switch_and_each_kind() -> Result<()> {
    let (_, w) = site()?;
    w.set_pref(G, ANA, "notify_mentions", "off")?;
    assert_eq!(w.pref(G, ANA, "notify_all", "on")?, "on");
    w.set_pref(G, ANA, "notify_mentions", "on")?;
    w.set_pref(G, ANA, "notify_all", "off")?;
    assert_eq!(w.pref(G, ANA, "notify_mentions", "on")?, "on");
    assert_eq!(w.pref(G, ANA, "notify_all", "on")?, "off");
    assert_eq!(w.pref(G, BEA, "notify_all", "on")?, "on");
    Ok(())
}

#[test]
fn test_web_avisos_command_by_kind() -> Result<()> {
    let (_, w) = site()?;
    w.set_pref(G, ANA, "notify_mentions", "off")?;
    assert_eq!(w.pref(G, ANA, "notify_mentions", "on")?, "off");
    w.set_pref(G, ANA, "notify_all", "off")?;
    assert_eq!(w.pref(G, ANA, "notify_all", "on")?, "off");
    w.set_pref(G, ANA, "notify_votes", "on")?;
    w.set_pref(G, ANA, "notify_all", "on")?;
    assert_eq!(w.pref(G, ANA, "notify_all", "on")?, "on");
    assert_eq!(w.pref(G, ANA, "notify_mentions", "on")?, "off");
    Ok(())
}

#[test]
fn wal_snapshots_end_before_the_next_feed_or_vote() {
    let dir = tempfile::tempdir().unwrap();
    let store = tagbot_core::Store::open(dir.path().join("test.db")).unwrap();
    let db = store.db();
    let web = WebStore::new(db.clone()).unwrap();
    // La primera consulta actualiza el esquema local del lector tras el DDL.
    assert!(
        web.feed(G, "new", FeedOptions::default())
            .unwrap()
            .is_empty()
    );
    let plan: String = db.scan().query_row(
        "EXPLAIN QUERY PLAN SELECT id FROM tags WHERE guild_id=? ORDER BY created DESC, name_key LIMIT 12",
        [G.to_string()], |r| r.get(3),
    ).unwrap();
    assert!(plan.contains("tags_guild_created_name"), "{plan}");
    let first = store.create(G, "uno", "hola", ANA, None, false).unwrap();
    let feed = || web.feed(G, "new", FeedOptions::default()).unwrap();
    assert_eq!(feed().as_slice(), std::slice::from_ref(&first.id));
    let second = store
        .transaction(|tx| {
            let tag = tx.create(G, "dos", "hola", ANA, None, false)?;
            // Lectura dentro de la transacción frente al último estado confirmado.
            assert_eq!(tx.listing(G, "", None, None, false)?.len(), 2);
            assert_eq!(feed().as_slice(), std::slice::from_ref(&first.id));
            Ok(tag)
        })
        .unwrap();
    assert_eq!(feed().len(), 2);
    assert_eq!(store.shuffle_names(G, false).unwrap(), ["uno", "dos"]);
    assert_eq!(store.guess_candidates(G).unwrap()[0].id, first.id);
    store.vote(G, &first.id, BEA, 1).unwrap();
    assert_eq!(
        web.feed(G, "top", FeedOptions::default()).unwrap()[0],
        first.id
    );
    assert_eq!(web.tag(G, &first.id, BEA).unwrap().unwrap().mine, 1);
    store.vote(G, &first.id, BEA, -1).unwrap();
    assert_eq!(
        web.feed(G, "top", FeedOptions::default()).unwrap()[0],
        second.id
    );
    let rows = web.tags(G, &[first.id], BEA).unwrap();
    assert_eq!((rows[0].mine, rows[0].downs), (-1, 1));
    store.close().unwrap();
    assert!(store.all(G).is_err());
    assert!(web.deck(G).is_err());
}
