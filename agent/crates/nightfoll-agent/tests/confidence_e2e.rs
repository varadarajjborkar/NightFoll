//! The planner confidence gate through the agent: a tool choice below the threshold is one
//! specific question, a "yes" runs the plan that waited, a sure choice runs at once.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply, MockState};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, Route};
use serde_json::json;
use std::sync::Arc;

/// A planner reply that calls `app_open` with the first token of the tool name at probability `p`.
fn choice(app: &str, p: f64) -> MockReply {
    let toks = vec![
        json!({"token": "<tool_call>\n", "logprob": 0.0}),
        json!({"token": "<function=", "logprob": 0.0}),
        json!({"token": "app", "logprob": p.ln()}),
        json!({"token": "_open", "logprob": 0.0}),
        json!({"token": ">", "logprob": 0.0}),
    ];
    MockReply::Json(json!({"choices": [{
        "message": {"role": "assistant", "content": null, "tool_calls": [{
            "id": "c1", "type": "function",
            "function": {"name": "app_open", "arguments": json!({"app": app}).to_string()}}]},
        "finish_reason": "tool_calls",
        "logprobs": {"content": toks}}]}))
}

async fn agent(mock: MockExecutor, planner: &MockOpenAi) -> Agent {
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.planner.stream = false;
    cfg.planner.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 3000;
    cfg.fastpath.enabled = false;
    cfg.planner.host.base_url = planner.base_url();
    let inst = mock.state().installed;
    Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock),
            confirmer: Arc::new(FixedConfirmer(Answer::No)),
            installed_override: inst,
            previous_installed: None,
        },
    )
    .await
    .unwrap()
}

// One test: the threshold is read from the environment, which is shared by the whole process.
#[tokio::test]
async fn an_unsure_tool_choice_asks_and_a_yes_runs_it() {
    std::env::set_var("NIGHTFOLL_CONF_MIN", "0.8");
    let state = MockState {
        running: vec!["Finder".into()],
        installed: Some(vec!["Finder".into(), "Notes".into(), "Mail".into()]),
        ..MockState::default()
    };
    let planner = MockOpenAi::start().await;
    planner.push(choice("Notes", 0.35));
    planner.push(choice("Mail", 0.97));
    let mock = MockExecutor::from_state(state);
    let a = agent(mock.clone(), &planner).await;
    let opens = |m: &MockExecutor| m.calls().iter().filter(|c| c.name == "app_open").count();

    let r = a
        .handle(Transcript::from_text("get me the notes thing"))
        .await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert!(r.message.contains("Do you want me to"), "{}", r.message);
    assert_eq!(opens(&mock), 0);
    assert!(r.planner.as_ref().unwrap().tool_conf.unwrap() < 0.4);

    let r = a.handle(Transcript::from_text("yes")).await;
    assert!(
        r.rules.iter().any(|x| x == "confidence_accept"),
        "{}",
        r.render()
    );
    assert_eq!(opens(&mock), 1, "{}", r.render());

    // a sure choice runs at once, and a "yes" with nothing waiting is not a plan
    let r = a
        .handle(Transcript::from_text("get me the mail thing"))
        .await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(opens(&mock), 2);
    std::env::remove_var("NIGHTFOLL_CONF_MIN");
}
