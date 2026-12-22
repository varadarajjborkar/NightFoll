//! A search typed in an app: sent with return, unless the list beside the box filtered while the
//! words were typed, when what is wanted is picked from it. Mock executor and mock model only.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply, MockState, MockWindow};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice};
use serde_json::json;
use std::sync::Arc;

const BOX: &str = "e1 Window \"Rolodex\" @0,0,900,700\n e2 SearchField \"Search\" @50,10,200,30";
const ALL: &str = "\n e3 Row \"Mum\" @0,100,300,60\n e4 Row \"Priya Sharma\" @0,160,300,60\n e5 Row \"Aryan Sethi\" @0,220,300,60";
const LEFT: &str = "\n e3 Row \"Priya Sharma\" @0,100,300,60";

async fn typed_and_sent(filters: bool) -> (usize, usize) {
    let mock = MockExecutor::from_state(MockState {
        running: vec!["Rolodex".into()],
        windows: vec![MockWindow {
            app: "Rolodex".into(),
            title: "Rolodex".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["Rolodex".into()]),
        ui_tree: Some(format!("{BOX}{ALL}")),
        ..MockState::default()
    });
    mock.set_hook(Arc::new(move |name, _, state| {
        if name == "ui_type" && filters {
            state.ui_tree = Some(format!("{BOX}{LEFT}"));
        }
    }));
    let model = MockOpenAi::start().await;
    model.set_fallback(|_| {
        MockReply::ToolCalls(vec![
            ("ui_click".into(), json!({"ref": "e2"})),
            ("ui_type".into(), json!({"text": "Priya"})),
        ])
    });
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.compose.enabled = false;
    cfg.planner.host.base_url = model.base_url();
    cfg.planner.host.timeout_ms = 3000;
    cfg.safety.floor.click_pacing_ms = 0;
    cfg.perception.settle_ms = 10;
    cfg.perception.start_wait_ms = 10;
    cfg.perception.settle_cap_ms = 50;
    let inst = mock.state().installed;
    let a = Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock.clone()),
            confirmer: Arc::new(FixedConfirmer(Answer::No)),
            installed_override: inst,
            previous_installed: None,
        },
    )
    .await
    .unwrap();
    a.handle(Transcript::from_text("search for Priya")).await;
    let count = |tool: &str| mock.calls().iter().filter(|c| c.name == tool).count();
    (count("ui_type"), count("ui_key"))
}

#[tokio::test]
async fn a_search_is_sent_with_return() {
    assert_eq!(typed_and_sent(false).await, (1, 1));
}

#[tokio::test]
async fn a_list_that_filters_while_typing_gets_no_return() {
    assert_eq!(typed_and_sent(true).await, (1, 0));
}
