//! tagbot/aiadmin.py y controles comunes de test_ai_guilds.py.
use super::*;

pub(super) fn owner(s: &str) -> Value {
    let mut m = message(s);
    m["author"] = user(OWNER, "Jefa");
    let mut bot = user(VICTIM + 1, "Robot");
    bot["bot"] = json!(true);
    m["mentions"] = json!([user(VICTIM, "Luz"), user(OWNER, "Jefa"), bot]);
    m
}

#[tokio::test]
async fn test_only_the_owner_can_ban_and_others_get_no_answer() {
    let h = Harness::default().await;
    for cmd in [
        ",aiban Luz",
        ",aibans",
        ",aiunban Luz",
        ",admin",
        ",admins",
        ",admin dar Luz",
        ",aiban \"incompleto",
    ] {
        assert!(h.command(cmd).await.is_empty(), "{cmd}");
    }
    let e = h
        .owner(&format!(",aiban <@{VICTIM}> spam de imágenes"))
        .await;
    assert_eq!(e["title"], "✅ IA bloqueada");
    assert!(
        e["description"]
            .as_str()
            .unwrap()
            .contains("spam de imágenes")
    );
    assert!(h.state.ai_banned(VICTIM).unwrap());
    let e = h.owner(&format!(",aiban {VICTIM} otro")).await;
    assert!(
        e["description"]
            .as_str()
            .unwrap()
            .contains("motivo actualizado")
    );
    let e = h.owner(",aibans").await;
    assert_eq!(e["title"], "Bloqueos de IA (1)");
    assert!(e["description"].as_str().unwrap().contains("otro"));
    assert_eq!(
        h.owner(&format!(",aiunban {VICTIM}")).await["title"],
        "✅ IA desbloqueada"
    );
    assert!(!h.state.ai_banned(VICTIM).unwrap());
    assert_eq!(
        h.owner(",aibans").await["description"],
        "Nadie tiene la IA bloqueada."
    );
}

#[tokio::test]
async fn test_admins_and_bots_cannot_be_banned_and_bad_targets_are_explained() {
    let h = Harness::default().await;
    for (target, text) in [
        (OWNER.to_string(), "administrador"),
        ((VICTIM + 1).to_string(), "Los bots"),
        ("nadie".into(), "No encuentro"),
        ("".into(), ",aiban @persona"),
    ] {
        let e = h.owner(&format!(",aiban {target}")).await;
        assert!(e["description"].as_str().unwrap().contains(text), "{e}");
    }
    assert!(h.state.store.ai_bans().unwrap().is_empty());
}

#[tokio::test]
async fn delegated_admins_cannot_ban() {
    let h = Harness::default().await;
    assert_eq!(h.owner(",admin").await["title"], "Admins del bot");
    assert_eq!(
        h.owner(&format!(",admin dar {VICTIM}")).await["title"],
        "✅ Admin añadido"
    );
    assert!(h.state.is_bot_admin(VICTIM).unwrap());
    let mut m = message(",aibans");
    m["author"] = user(VICTIM, "Luz");
    h.bot.dispatch(CREATE, m).await;
    assert!(h.rest.take().is_empty());
    assert_eq!(h.owner(",admins").await, h.owner(",admin lista").await);
    assert_eq!(
        h.owner(&format!(",admin rm {VICTIM}")).await["title"],
        "✅ Admin quitado"
    );
    assert!(!h.state.is_bot_admin(VICTIM).unwrap());
}

#[tokio::test]
async fn test_ban_commands_are_hidden_prefix_commands() {
    let h = Harness::default().await;
    for name in [
        "aiban",
        "aiunban",
        "aibans",
        "admin",
        "admins",
        "admin add",
        "admin remove",
        "admin list",
    ] {
        assert!(h.bot.get_command(name).unwrap().meta.hidden);
        assert!(!h.bot.slash_json().iter().any(|j| j["name"] == name));
    }
}

#[tokio::test]
async fn test_banning_stops_a_running_agent_task() {
    #[derive(Default)]
    struct Control(Mutex<Vec<u64>>);
    impl AgentControl for Control {
        fn interrupt_user(&self, u: u64) -> BoxFuture<'_, ()> {
            Box::pin(async move { self.0.lock().push(u) })
        }
    }
    let control = Arc::new(Control::default());
    let h = Harness::new(
        Fake::default(),
        |_| {},
        |b| b.state::<Arc<dyn AgentControl>>(control.clone()),
    )
    .await;
    h.owner(&format!(",aiban {VICTIM}")).await;
    assert_eq!(*control.0.lock(), [VICTIM]);
}

#[tokio::test]
async fn test_banned_people_cannot_use_any_ai_feature() {
    let h = Harness::default().await;
    h.state.store.ai_ban(42, OWNER, "").unwrap();
    for cmd in [
        ",agent haz",
        ",agente estado",
        ",agent stop",
        ",agent reset",
    ] {
        assert_eq!(
            h.command(cmd).await[0].data()["embeds"][0]["description"],
            "No puedes usar las funciones de IA."
        );
    }
    h.bot
        .dispatch("INTERACTION_CREATE", slash("agent", vec![]))
        .await;
    assert!(h.rest.take()[0].ephemeral());
    assert!(h.fake.calls.lock().is_empty());
}

#[tokio::test]
async fn test_mentions_and_agent_replies_from_banned_people_are_ignored() {
    let h = Harness::default().await;
    h.state.store.ai_ban(42, OWNER, "").unwrap();
    h.state.store.agent_message_add(777, 200, 42, 14).unwrap();
    h.bot.dispatch(CREATE, reply(777, "sigue")).await;
    assert!(h.rest.calls().is_empty() && h.fake.calls.lock().is_empty());
}

#[tokio::test]
async fn test_mentions_and_agent_replies_are_ignored_elsewhere() {
    let h = Harness::new(Fake::default(), |c| c.ai_guilds = [201].into(), |_| {}).await;
    h.state.store.agent_message_add(777, 200, 42, 14).unwrap();
    h.bot.dispatch(CREATE, reply(777, "sigue")).await;
    assert!(h.rest.calls().is_empty());
    assert_eq!(
        h.command(",agent hola").await[0].data()["embeds"][0]["description"],
        "La IA no está disponible en este servidor."
    );
    assert!(h.fake.calls.lock().is_empty());
}

#[tokio::test]
async fn test_ai_only_works_in_the_allowed_server() {
    let h = Harness::new(Fake::default(), |c| c.ai_guilds = [200].into(), |_| {}).await;
    h.state
        .store
        .set_setting(200, "chat_channels", "301,299")
        .unwrap();
    assert_eq!(
        h.command(",agent hola").await[0].data()["embeds"][0]["description"],
        "Aquí no me dejan usar la IA: solo en <#299>, <#301>."
    );
    h.bot
        .dispatch(
            "THREAD_CREATE",
            json!({"id":"303","type":11,"guild_id":"200","parent_id":"301"}),
        )
        .await;
    let mut m = message(",agent hola");
    m["channel_id"] = json!("303");
    h.bot.dispatch(CREATE, m).await;
    assert_eq!(h.today().runs, 1);
    h.rest.take();
    h.state.store.set_setting(200, "chat", "off").unwrap();
    assert_eq!(
        h.command(",agent hola").await[0].data()["embeds"][0]["description"],
        "La IA está desactivada en este servidor."
    );
}
