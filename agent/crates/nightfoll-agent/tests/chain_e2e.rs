//! Requests with several steps through the agent: each step runs on its own, in order, on fresh
//! state, and the chain stops at the first step that did not go through. Mock executor and mock
//! model hosts only.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply, MockState, MockWindow};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport};
use serde_json::json;
use std::sync::Arc;

const LIST: &str = "e1 Window \"WhatsApp\" @0,0,900,700\n e2 Row \"Me | hi | 10:00\" @0,100,300,60\n e3 Row \"Mum | call me | 09:00\" @0,160,300,60\n";

fn world() -> MockExecutor {
    let mock = MockExecutor::from_state(MockState {
        running: vec!["Terminal".into(), "Finder".into()],
        windows: vec![MockWindow {
            app: "Terminal".into(),
            title: "Terminal".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["WhatsApp".into(), "Terminal".into(), "Finder".into()]),
        ui_tree: Some("e1 Window \"Terminal\" @0,0,900,700\n".into()),
        ..MockState::default()
    });
    mock.set_args_hook(Arc::new(|tool, args, s: &mut MockState| {
        if tool == "app_open" && args["app"] == "WhatsApp" {
            s.ui_tree = Some(LIST.into());
            s.running.push("WhatsApp".into());
        }
    }));
    mock
}

async fn agent(mock: MockExecutor, planner: Option<&MockOpenAi>) -> Agent {
    let mut cfg = Config::default();
    // These tests pin the per-chain check on a static mock machine; tasks have task_e2e.rs.
    cfg.chains.tasks = false;
    cfg.telemetry.enabled = false;
    cfg.planner.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 3000;
    cfg.safety.floor.click_pacing_ms = 0;
    cfg.perception.stream = false;
    cfg.perception.settle_ms = 1;
    cfg.perception.start_wait_ms = 1;
    cfg.perception.launch_wait_ms = 1;
    if let Some(p) = planner {
        cfg.planner.host.base_url = p.base_url();
    }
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

async fn say(a: &Agent, text: &str) -> RequestReport {
    a.handle(Transcript::from_text(text)).await
}

fn tools(mock: &MockExecutor) -> Vec<String> {
    mock.calls()
        .into_iter()
        .map(|c| c.name)
        .filter(|n| {
            !matches!(
                n.as_str(),
                "app_list_running" | "window_list" | "perception_poll" | "ui_tree"
            )
        })
        .collect()
}

#[tokio::test]
async fn open_an_app_then_click_inside_it_runs_in_order() {
    let mock = world();
    let a = agent(mock.clone(), None).await;
    let r = say(&a, "open WhatsApp and then click the chat called me").await;
    assert_eq!(tools(&mock), ["app_open", "ui_click"], "{}", r.render());
    let click = mock
        .calls()
        .into_iter()
        .find(|c| c.name == "ui_click")
        .unwrap();
    assert_eq!(click.arguments, json!({"ref": "e2"}), "{}", r.render());
    assert!(r.rules.iter().any(|x| x == "chain"), "{:?}", r.rules);
    assert_eq!(r.calls.len(), 2);
    assert!(r.message.contains("Opened"), "{}", r.message);
}

#[tokio::test]
async fn a_chain_stops_at_the_first_step_that_fails() {
    let planner = MockOpenAi::start().await;
    planner.push(MockReply::Text("I could not find Zorblax.".into()));
    let mock = world();
    let a = agent(mock.clone(), Some(&planner)).await;
    let r = say(&a, "open Zorblax and then scroll down and close Finder").await;
    let t = tools(&mock);
    assert!(
        !t.iter().any(|n| n == "ui_scroll" || n == "app_quit"),
        "{t:?}\n{}",
        r.render()
    );
    assert!(r.message.contains("stopped"), "{}", r.message);
}

#[tokio::test]
async fn a_click_in_a_named_app_brings_it_to_the_front_first() {
    let mock = world();
    // WhatsApp is running but Terminal is in front.
    mock.with_state(|s| {
        s.running.push("WhatsApp".into());
        s.ui_tree = Some(LIST.into());
    });
    let a = agent(mock.clone(), None).await;
    let r = say(&a, "could you open the chat called me in WhatsApp").await;
    let t = tools(&mock);
    assert_eq!(
        t.first().map(String::as_str),
        Some("app_focus"),
        "{t:?}\n{}",
        r.render()
    );
}

#[tokio::test]
async fn three_steps_run_in_the_order_they_were_said() {
    let mock = world();
    let a = agent(mock.clone(), None).await;
    let r = say(
        &a,
        "open WhatsApp, then click the chat called me and after that scroll down",
    )
    .await;
    assert_eq!(
        tools(&mock),
        ["app_open", "ui_click", "ui_scroll"],
        "{}",
        r.render()
    );
    assert_eq!(r.calls.len(), 3);
    assert!(r.calls.iter().all(|c| c.ok == Some(true)));
}

#[tokio::test]
async fn independent_commands_stay_one_plan() {
    // No step needs what an earlier one put on the screen: the fast path or the planner takes it.
    let mock = world();
    let a = agent(mock.clone(), None).await;
    let r = say(&a, "open WhatsApp and close Finder").await;
    assert!(!r.rules.iter().any(|x| x == "chain"), "{:?}", r.rules);
}

#[tokio::test]
async fn try_again_runs_the_request_before_it_again() {
    // Demo v3: "Could you please try again?" got "What would you like me to do?".
    let mock = world();
    let a = agent(mock.clone(), None).await;
    say(&a, "open WhatsApp").await;
    let r = say(&a, "Could you please try again?").await;
    let opens = tools(&mock).iter().filter(|n| *n == "app_open").count();
    assert_eq!(opens, 2, "{}", r.render());
}
