//! Event-driven screen reads: with a change stream the tree is read once and reused until the
//! stream reports a change or an action ran; a planner that asks for the screen it was just given
//! gets no second read. Mock executor and mock model host only.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{
    test_platform, MockExecutor, MockOpenAi, MockPerception, MockReply, MockState, MockWindow,
};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice};
use serde_json::json;
use std::sync::Arc;

const CHATS: &str = "e1 Button \"New chat\" @10,10,30,30\n e2 SearchField \"Search\" @50,10,200,30\n e3 Row \"Mum | tell me when you land | 10:42\" @0,100,300,60\n e4 Row \"Priya Sharma | ok | Yesterday\" @0,160,300,60\n e5 Row \"Aryan Bains | see you | Monday\" @0,220,300,60\n e6 TextArea \"Type a message\" @310,500,400,40";

fn state(stream: bool) -> MockState {
    MockState {
        running: vec!["WhatsApp".into(), "Finder".into()],
        windows: vec![MockWindow {
            app: "WhatsApp".into(),
            title: "WhatsApp".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["WhatsApp".into(), "Finder".into()]),
        ui_tree: Some(CHATS.into()),
        perception: stream.then(|| MockPerception {
            settle_after: 1,
            ..MockPerception::default()
        }),
        ..MockState::default()
    }
}

async fn agent(mock: MockExecutor, planner: Option<&MockOpenAi>, clean_ms: u64) -> Agent {
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.planner.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 3000;
    cfg.safety.floor.click_pacing_ms = 0;
    cfg.perception.poll_ms = 5;
    cfg.perception.start_wait_ms = 20;
    cfg.perception.settle_ms = 20;
    cfg.perception.settle_cap_ms = 100;
    cfg.perception.tree_clean_ms = clean_ms;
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

fn count(mock: &MockExecutor, tool: &str) -> usize {
    mock.calls().iter().filter(|c| c.name == tool).count()
}

#[tokio::test]
async fn a_quiet_screen_is_read_once_and_a_change_reads_it_again() {
    let mock = MockExecutor::from_state(state(true));
    // A model that answers: one that cannot be reached is waited for, past the age of the tree.
    let model = MockOpenAi::start().await;
    let a = agent(mock.clone(), Some(&model), 8000).await;
    // Reads without acting on the screen: asking for a thing that is not there.
    for _ in 0..3 {
        a.handle(Transcript::from_text("click on Zebra Quartz"))
            .await;
    }
    let quiet = count(&mock, "ui_tree");
    assert_eq!(
        quiet, 1,
        "three requests on a quiet screen read the tree once"
    );
    // The stream reports a change: the next request reads again.
    mock.with_state(|s| {
        s.perception
            .as_mut()
            .unwrap()
            .push("window", "WhatsApp", "Other chat", 0.9);
    });
    a.handle(Transcript::from_text("click on Zebra Quartz"))
        .await;
    assert_eq!(count(&mock, "ui_tree"), 2);
}

#[tokio::test]
async fn an_action_makes_the_next_read_fresh() {
    let mock = MockExecutor::from_state(state(true));
    let a = agent(mock.clone(), None, 8000).await;
    a.handle(Transcript::from_text("click on Priya Sharma"))
        .await;
    assert_eq!(count(&mock, "ui_tree"), 1);
    assert_eq!(count(&mock, "ui_click"), 1);
    a.handle(Transcript::from_text("click on Aryan Bains"))
        .await;
    assert_eq!(count(&mock, "ui_tree"), 2, "the click changed the screen");
}

#[tokio::test]
async fn without_the_setting_every_request_reads() {
    let mock = MockExecutor::from_state(state(true));
    let a = agent(mock.clone(), None, 0).await;
    for _ in 0..3 {
        a.handle(Transcript::from_text("click on Zebra Quartz"))
            .await;
    }
    assert_eq!(count(&mock, "ui_tree"), 3);
}

#[tokio::test]
async fn a_planner_that_keeps_asking_for_the_screen_is_stopped_after_one_read() {
    let model = MockOpenAi::start().await;
    model.set_fallback(|_| MockReply::ToolCalls(vec![("ui_tree".into(), json!({}))]));
    let mock = MockExecutor::from_state(state(false));
    let a = agent(mock.clone(), Some(&model), 8000).await;
    let rep = a
        .handle(Transcript::from_text("find the thing that says archive"))
        .await;
    let names: Vec<String> = mock.calls().iter().map(|c| c.name.clone()).collect();
    assert!(count(&mock, "ui_tree") <= 2, "{names:?} {:?}", rep.calls);
    assert!(
        model.requests().len() <= 3,
        "planner rounds: {}",
        model.requests().len()
    );
}
