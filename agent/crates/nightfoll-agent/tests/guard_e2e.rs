//! The destructive-action guard through the agent: a planner that guesses a quit must not
//! close anything, and quitting the host app asks first. Mock executor and mock model only.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply, MockState};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport, Route};
use serde_json::json;
use std::sync::Arc;

fn world() -> MockExecutor {
    MockExecutor::from_state(MockState {
        running: vec!["Code".into(), "WhatsApp".into(), "Finder".into()],
        installed: Some(vec![
            "Visual Studio Code".into(),
            "WhatsApp".into(),
            "Finder".into(),
        ]),
        ..MockState::default()
    })
}

async fn agent(mock: MockExecutor, model: &MockOpenAi, confirm: Answer, host: &[&str]) -> Agent {
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    // These tests are about the guard; the command gate has its own tests.
    cfg.chains.gate = false;
    cfg.planner.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 3000;
    cfg.planner.host.base_url = model.base_url();
    let inst = mock.state().installed;
    let a = Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock),
            confirmer: Arc::new(FixedConfirmer(confirm)),
            installed_override: inst,
            previous_installed: None,
        },
    )
    .await
    .unwrap();
    a.set_host_apps(host.iter().map(|s| s.to_string()).collect());
    a
}

async fn say(a: &Agent, text: &str) -> RequestReport {
    a.handle(Transcript::from_text(text)).await
}

fn quits(mock: &MockExecutor) -> usize {
    mock.calls().iter().filter(|c| c.name == "app_quit").count()
}

#[tokio::test]
async fn im_out_does_not_quit_the_editor() {
    let model = MockOpenAi::start().await;
    model.push(MockReply::ToolCalls(vec![(
        "app_quit".into(),
        json!({"app": "Code"}),
    )]));
    let mock = world();
    let a = agent(mock.clone(), &model, Answer::Yes, &[]).await;
    let r = say(&a, "I'm out.").await;
    assert_eq!(quits(&mock), 0, "{}", r.render());
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert!(r.message.contains("quit Code"), "{}", r.message);
    assert!(mock.state().running.contains(&"Code".to_string()));
}

#[tokio::test]
async fn a_close_verb_for_another_app_does_not_quit_the_guess() {
    let model = MockOpenAi::start().await;
    model.push(MockReply::ToolCalls(vec![(
        "app_quit".into(),
        json!({"app": "Code"}),
    )]));
    let mock = world();
    let a = agent(mock.clone(), &model, Answer::Yes, &[]).await;
    let r = say(&a, "could you close WhatsApp please").await;
    assert_eq!(quits(&mock), 0, "{}", r.render());
    assert_eq!(r.route, Route::Reply);
}

#[tokio::test]
async fn an_explicit_quit_runs() {
    let model = MockOpenAi::start().await;
    model.push(MockReply::ToolCalls(vec![(
        "app_quit".into(),
        json!({"app": "WhatsApp"}),
    )]));
    let mock = world();
    let a = agent(mock.clone(), &model, Answer::No, &[]).await;
    let r = say(&a, "Uh I said could you quit the WhatsApp app?").await;
    assert_eq!(quits(&mock), 1, "{}", r.render());
    assert!(r.succeeded(), "{}", r.render());
}

#[tokio::test]
async fn quitting_the_host_app_asks_first() {
    let host = ["Visual Studio Code"];
    // Declined: nothing quits even with the verb.
    let model = MockOpenAi::start().await;
    model.push(MockReply::ToolCalls(vec![(
        "app_quit".into(),
        json!({"app": "Code"}),
    )]));
    let mock = world();
    let a = agent(mock.clone(), &model, Answer::No, &host).await;
    let r = say(&a, "quit VS Code").await;
    assert_eq!(quits(&mock), 0, "{}", r.render());
    assert!(r.message.contains("left"), "{}", r.message);
    // Confirmed: it quits.
    let model = MockOpenAi::start().await;
    model.push(MockReply::ToolCalls(vec![(
        "app_quit".into(),
        json!({"app": "Code"}),
    )]));
    let mock = world();
    let a = agent(mock.clone(), &model, Answer::Yes, &host).await;
    let r = say(&a, "quit VS Code").await;
    assert!(quits(&mock) >= 1, "{}", r.render());
    assert!(!mock.state().running.contains(&"Code".to_string()));
}

#[tokio::test]
async fn a_misheard_app_name_reaches_the_running_app() {
    // Demo v3: "VS Xcode" failed with "no running application matches".
    let model = MockOpenAi::start().await;
    model.push(MockReply::ToolCalls(vec![(
        "window_maximize".into(),
        json!({"app": "VS Xcode"}),
    )]));
    let mock = world();
    let a = agent(mock.clone(), &model, Answer::Yes, &[]).await;
    let r = say(
        &a,
        "Could you please maximize the VS Xcode that we had minimized earlier?",
    )
    .await;
    let call = mock
        .calls()
        .into_iter()
        .find(|c| c.name == "window_maximize")
        .unwrap_or_else(|| panic!("{}", r.render()));
    assert_eq!(call.arguments["app"], "Code", "{}", r.render());
}
