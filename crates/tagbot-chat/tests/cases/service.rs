//! Port de tests/test_chat.py, rondas, razonamiento, reintentos y presentación.
use super::*;
#[tokio::test]
async fn test_tool_rounds_are_capped() -> Result<()> {
    let t = Test::new().await?;
    for _ in 0..8 {
        t.tools(&[("calculator", json!({"expression":"1+1"}))])
    }
    t.answer("final");
    let c = t.ask("hola").await;
    assert_eq!(last(&c)["content"], "final");
    assert_eq!(t.bodies().len(), 9);
    assert!(t.last().get("tools").is_none());
    assert_eq!(
        t.last()["input"].as_array().unwrap().last().unwrap()["content"],
        "Responde ahora con lo que ya tienes, sin más herramientas."
    );
    Ok(())
}
#[tokio::test]
async fn test_an_answer_with_internal_marks_is_asked_again() -> Result<()> {
    let t = Test::new().await?;
    for answer in ["Hola.", "antml:x>1\n\nHola."] {
        t.answer("antml:reasoning_effort>10");
        t.answer(answer);
        assert_eq!(last(&t.ask("x").await)["content"], "Hola.");
    }
    assert_eq!(t.bodies().len(), 4);
    assert_eq!(t.bodies()[0], t.bodies()[1]);
    assert_eq!(t.app.store.chat_today(200, 42)?.tokens, 440);
    Ok(())
}
#[tokio::test]
async fn test_empty_answer_is_retried_without_reasoning_then_reported() -> Result<()> {
    let t = Test::config(|c| c.chat.reasoning_hard = "high".into()).await?;
    t.answer("<think>pensando</think>");
    t.answer("Ahora sí");
    assert_eq!(last(&t.ask("calcula 2+3").await)["content"], "Ahora sí");
    assert_eq!(t.bodies()[0]["reasoning"]["effort"], "high");
    assert_eq!(t.last()["reasoning"]["effort"], "low");
    t.answer("");
    t.answer("");
    assert!(description(&t.ask("calcula 2+3").await).contains("no devolvió"));
    t.answer("");
    assert!(description(&t.ask("hola").await).contains("no devolvió"));
    assert_eq!(t.bodies().len(), 5);
    Ok(())
}
#[tokio::test]
async fn test_reasoning_rejection_is_temporary() -> Result<()> {
    let t = Test::new().await?;
    t.error(StatusCode::BAD_REQUEST, "Reasoning no disponible");
    t.answer("a");
    t.answer("b");
    t.answer("c");
    t.ask("hola").await;
    t.ask("hola").await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(901)).await;
    tokio::time::resume();
    t.ask("hola").await;
    assert_eq!(
        t.bodies()
            .iter()
            .map(|b| b.get("reasoning").is_some())
            .collect::<Vec<_>>(),
        [true, false, false, true]
    );
    Ok(())
}
#[tokio::test]
async fn test_the_fallback_model_is_used_when_the_main_one_does_not_respond() -> Result<()> {
    let t = Test::config(|c| c.chat.fallback_model = "modelo-b".into()).await?;
    t.error(StatusCode::NOT_FOUND, "modelo no disponible");
    t.answer("bien");
    assert_eq!(last(&t.ask("hola").await)["content"], "bien");
    assert_eq!(t.last()["model"], "modelo-b");
    Ok(())
}
#[tokio::test]
async fn test_fresh_questions_force_the_native_search_on_the_first_round_only() -> Result<()> {
    let t = Test::new().await?;
    t.tools(&[("calculator", json!({"expression":"2+2"}))]);
    t.answer("sí");
    t.ask("noticias de hoy").await;
    assert_eq!(t.bodies()[0]["tool_choice"]["type"], "web_search");
    assert_eq!(t.last()["tool_choice"], "auto");
    Ok(())
}
#[tokio::test]
async fn test_forcing_is_skipped_without_search_and_degrades_if_the_model_rejects_it() -> Result<()>
{
    let t = Test::new().await?;
    t.error(StatusCode::BAD_REQUEST, "tool_choice no disponible");
    t.answer("sí");
    t.ask("noticias de hoy").await;
    assert_eq!(t.bodies()[0]["tool_choice"]["type"], "web_search");
    assert_eq!(t.last()["tool_choice"], "auto");
    let t = Test::config(|c| c.chat.web_search = false).await?;
    t.answer("sí");
    t.ask("noticias de hoy").await;
    assert_eq!(t.last()["tool_choice"], "auto");
    Ok(())
}
#[tokio::test]
async fn test_latex_in_the_answer_is_turned_into_plain_text() -> Result<()> {
    let t = Test::new().await?;
    t.answer("Sea\n\\[\nI=\\int_0^\\pi \\frac{x}{2}\\,dx\n\\]\nPor tanto \\boxed{I=\\pi}");
    let c = t.ask("resuelve la integral").await;
    assert_eq!(
        last(&c)["content"],
        "Sea\n\n```\nI=∫₀^π x/2 dx\n```\n\nPor tanto [I=π]"
    );
    Ok(())
}
#[tokio::test]
async fn test_final_answers_are_polished() -> Result<()> {
    let t = Test::new().await?;
    t.answer("<think>xxx</think>Hola @everyone [1]");
    assert_eq!(last(&t.ask("x").await)["content"], "Hola @\u{200b}everyone");
    Ok(())
}
#[tokio::test]
async fn test_only_hard_questions_get_medium_reasoning() -> Result<()> {
    let t = Test::new().await?;
    for (q, mode) in [("¿cuánto es 7 * 5 + 19?", "medium"), ("hola", "low")] {
        t.answer("bien");
        t.ask(q).await;
        let b = t.last();
        assert_eq!(b["reasoning"]["effort"], mode);
        assert_eq!(b["max_output_tokens"], 6000);
        assert!(b.get("temperature").is_none())
    }
    let requests = t.bodies();
    assert_eq!(requests[0]["instructions"], requests[1]["instructions"]);
    assert_eq!(requests[0]["tools"], requests[1]["tools"]);
    assert_ne!(
        requests[0]["input"][0]["content"],
        requests[1]["input"][0]["content"]
    );
    Ok(())
}

#[tokio::test]
async fn failed_retry_keeps_usage_and_releases_the_request_slot() -> Result<()> {
    let t = Test::config(|c| c.chat.daily_limit = 1).await?;
    t.answer("antml:reasoning_effort>10");
    t.error(StatusCode::BAD_REQUEST, "inválido");
    t.ask("hola").await;
    let usage = t.app.store.chat_today(200, 42)?;
    assert_eq!((usage.requests, usage.tokens), (0, 110));
    assert!((usage.cost - 0.000205).abs() < 1e-9);
    t.answer("sí");
    t.ask("hola").await;
    let usage = t.app.store.chat_today(200, 42)?;
    assert_eq!((usage.requests, usage.tokens), (1, 220));
    Ok(())
}

#[tokio::test]
async fn usage_already_incurred_blocks_an_over_budget_retry() -> Result<()> {
    let t = Test::config(|c| c.chat.daily_budget = 0.0002).await?;
    t.answer("antml:reasoning_effort>10");
    let calls = t.ask("hola").await;
    assert!(description(&calls).contains("presupuesto"));
    assert_eq!(t.bodies().len(), 1);
    let usage = t.app.store.chat_today(200, 42)?;
    assert_eq!((usage.requests, usage.tokens), (0, 110));
    assert!((usage.cost - 0.000205).abs() < 1e-9);
    Ok(())
}
