//! A ref read before the plan opened another app is found again on the screen that came up, or
//! not used at all. Mock executor and mock model only.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply, MockState, MockWindow};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice};
use serde_json::{json, Value};
use std::sync::Arc;

const BEFORE: &str =
    "e1 Window \"Ledger\" @0,0,900,700\n e2 Button \"Totals\" @50,10,90,30\n e3 Button \"New entry\" @150,10,90,30";

/// Runs `said` with a planner that answers `plan`, on a mock whose screen becomes `after` when an
/// app is opened. Returns the clicked refs, the typed texts and what was said.
async fn run(said: &str, plan: Vec<(&str, Value)>, after: &str) -> (Vec<String>, usize, String) {
    let mock = MockExecutor::from_state(MockState {
        running: vec!["Ledger".into()],
        windows: vec![MockWindow {
            app: "Ledger".into(),
            title: "Ledger".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["Ledger".into(), "Pinboard".into(), "Safari".into()]),
        ui_tree: Some(BEFORE.into()),
        ..MockState::default()
    });
    let after = after.to_string();
    mock.set_hook(Arc::new(move |name, _, state| {
        if name == "app_open" || name == "app_focus" {
            state.ui_tree = Some(after.clone());
        }
    }));
    let model = MockOpenAi::start().await;
    let plan: Vec<(String, Value)> = plan.into_iter().map(|(n, a)| (n.into(), a)).collect();
    model.set_fallback(move |_| MockReply::ToolCalls(plan.clone()));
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
    let rep = a.handle(Transcript::from_text(said)).await;
    let calls = mock.calls();
    let clicked = calls
        .iter()
        .filter(|c| c.name == "ui_click")
        .filter_map(|c| c.arguments.get("ref")?.as_str().map(str::to_string))
        .collect();
    let typed = calls.iter().filter(|c| c.name == "ui_type").count();
    (clicked, typed, rep.message)
}

fn open_then_click() -> Vec<(&'static str, Value)> {
    vec![
        ("app_open", json!({"app": "Pinboard"})),
        ("ui_click", json!({"ref": "e3"})),
    ]
}

#[tokio::test]
async fn an_old_ref_is_found_again_by_name_on_the_new_screen() {
    let after = "e1 Window \"Pinboard\" @0,0,900,700\n e2 Button \"Share\" @50,10,90,30\n e3 Button \"Delete all\" @150,10,90,30\n e4 Button \"New entry\" @250,10,90,30";
    let (clicked, _, _) = run(
        "I want to jot something down on my pinboard",
        open_then_click(),
        after,
    )
    .await;
    assert_eq!(clicked, ["e4"]);
}

#[tokio::test]
async fn a_thing_that_is_not_on_the_new_screen_is_not_clicked() {
    let after = "e1 Window \"Pinboard\" @0,0,900,700\n e2 Button \"Share\" @50,10,90,30\n e3 Button \"Delete all\" @150,10,90,30";
    let (clicked, _, said) = run(
        "I want to jot something down on my pinboard",
        open_then_click(),
        after,
    )
    .await;
    assert_eq!(clicked, Vec::<String>::new());
    assert!(said.contains("do not see"), "{said}");
}

#[tokio::test]
async fn a_search_after_opening_uses_the_box_that_came_up() {
    let after = "e1 Window \"Pinboard\" @0,0,900,700\n e2 Button \"Share\" @50,10,90,30\n e3 Button \"Delete all\" @150,10,90,30\n e7 SearchField \"Search\" @250,10,200,30";
    let plan = vec![
        ("app_open", json!({"app": "Pinboard"})),
        ("ui_click", json!({"ref": "e3"})),
        ("ui_type", json!({"text": "desk lamps"})),
    ];
    let (clicked, typed, _) = run("search for desk lamps in my pinboard", plan, after).await;
    assert_eq!((clicked, typed), (vec!["e7".to_string()], 1));
}

#[tokio::test]
async fn a_search_after_opening_a_browser_with_no_page_goes_by_address() {
    let after = "e1 Window \"Start\" @0,0,900,700\n e3 SearchField \"Search\" @150,10,90,30";
    let plan = vec![
        ("app_open", json!({"app": "Safari"})),
        ("ui_click", json!({"ref": "e3"})),
        ("ui_type", json!({"text": "desk lamps"})),
    ];
    let (clicked, typed, _) = run("search for desk lamps in Safari please", plan, after).await;
    assert_eq!((clicked, typed), (Vec::new(), 0));
}
