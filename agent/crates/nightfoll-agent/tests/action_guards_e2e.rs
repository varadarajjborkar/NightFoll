//! Per-action guards through the agent: already-set, loop, identity and read-back, against the
//! mock executor and a scripted planner. Nothing here touches the real machine.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{
    test_platform, MockExecutor, MockOpenAi, MockPerception, MockReply, MockState, MockWindow,
};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport, Route};
use serde_json::json;
use std::sync::Arc;

const SETTINGS: &str = "e1 Window \"Appearance\" @0,0,900,700\n e2 Switch \"Dark mode\" =\"1\" @500,100,40,24\n e3 Switch \"Wi-Fi\" =\"0\" @500,140,40,24\n e4 CheckBox \"Show scroll bars\" @500,180,20,20 [selected]\n e5 Button \"Save\" @100,600,80,30\n e6 Button \"Cancel\" @200,600,80,30\n e7 Link \"Privacy policy\" @100,400,120,20\n e8 Link \"Privacy settings\" @100,430,120,20\n e9 TextField \"Name\" @300,300,200,24";

fn state(tree: &str) -> MockState {
    MockState {
        running: vec!["System Settings".into(), "Finder".into()],
        windows: vec![MockWindow {
            app: "System Settings".into(),
            title: "Appearance".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["System Settings".into(), "Finder".into()]),
        ui_tree: Some(tree.into()),
        perception: Some(MockPerception {
            settle_after: 1,
            ..MockPerception::default()
        }),
        ..MockState::default()
    }
}

async fn agent(mock: MockExecutor, planner: &MockOpenAi, grounder: Option<&MockOpenAi>) -> Agent {
    let mut cfg = Config::default();
    cfg.pointer.guard_planner_points = false;
    cfg.pointer.verify = false;
    cfg.telemetry.enabled = false;
    cfg.planner.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 3000;
    cfg.safety.floor.click_pacing_ms = 0;
    cfg.fastpath.enabled = false;
    cfg.perception.poll_ms = 5;
    cfg.perception.start_wait_ms = 80;
    cfg.perception.settle_cap_ms = 500;
    cfg.planner.host.base_url = planner.base_url();
    if let Some(g) = grounder {
        cfg.grounder.host.base_url = g.base_url();
        cfg.grounder.host.timeout_ms = 3000;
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

fn clicks(mock: &MockExecutor) -> usize {
    mock.calls().iter().filter(|c| c.name == "ui_click").count()
}

fn click(r: &str) -> MockReply {
    MockReply::ToolCalls(vec![("ui_click".into(), json!({ "ref": r }))])
}

#[tokio::test]
async fn a_switch_that_is_already_on_is_not_pressed() {
    for (said, tree_ref, what, word) in [
        ("turn on dark mode", "e2", "dark mode", "already on"),
        ("switch the wifi off", "e3", "wi-fi", "already off"),
        (
            "enable show scroll bars",
            "e4",
            "show scroll bars",
            "already on",
        ),
        ("turn the dark mode on", "e2", "dark mode", "already on"),
    ] {
        let planner = MockOpenAi::start().await;
        planner.push(click(&format!("screen:{what}")));
        let mock = MockExecutor::from_state(state(SETTINGS));
        let a = agent(mock.clone(), &planner, None).await;
        a.refresh_context().await;
        let r = say(&a, said).await;
        assert_eq!(clicks(&mock), 0, "{said}: {}", r.render());
        let m = r.message.to_lowercase();
        assert!(m.contains(word), "{said} ({tree_ref}): {m}");
        assert_eq!(r.route, Route::Reply, "{said}");
    }
}

#[tokio::test]
async fn a_switch_in_the_other_state_is_pressed() {
    let planner = MockOpenAi::start().await;
    planner.push(click("screen:wi-fi"));
    let mock = MockExecutor::from_state(state(SETTINGS));
    let a = agent(mock.clone(), &planner, None).await;
    let r = say(&a, "turn on wifi").await;
    assert_eq!(clicks(&mock), 1, "{}", r.render());
}

#[tokio::test]
async fn the_same_click_over_and_over_stops_and_says_so() {
    let planner = MockOpenAi::start().await;
    for _ in 0..8 {
        planner.push(click("e5"));
    }
    let mock = MockExecutor::from_state(state(SETTINGS));
    let a = agent(mock.clone(), &planner, None).await;
    let mut last = None;
    for _ in 0..6 {
        last = Some(say(&a, "click save").await);
    }
    // The mock gives no evidence either way, so the guard allows four and asks on the fifth.
    assert_eq!(clicks(&mock), 4, "{}", last.as_ref().unwrap().render());
    let m = last.unwrap().message;
    assert!(m.contains("Should I keep going"), "{m}");
}

#[tokio::test]
async fn reading_the_screen_again_is_never_counted_as_stuck() {
    let planner = MockOpenAi::start().await;
    for _ in 0..8 {
        planner.push(MockReply::ToolCalls(vec![("ui_tree".into(), json!({}))]));
    }
    let mock = MockExecutor::from_state(state(SETTINGS));
    let a = agent(mock.clone(), &planner, None).await;
    for _ in 0..6 {
        let r = say(&a, "what is on the screen").await;
        assert_ne!(
            r.rules.iter().find(|x| *x == "loop_stopped"),
            Some(&"loop_stopped".to_string())
        );
    }
}

#[tokio::test]
async fn a_point_on_the_wrong_control_moves_to_the_one_that_was_named() {
    let planner = MockOpenAi::start().await;
    planner.push(MockReply::ToolCalls(vec![(
        "ui_click".into(),
        json!({"ref": "screen:the save button"}),
    )]));
    let grounder = MockOpenAi::start().await;
    // the grounder points at Cancel
    grounder.push(MockReply::Text(r#"{"x":240,"y":615}"#.into()));
    let mock = MockExecutor::from_state(state(SETTINGS));
    let a = agent(mock.clone(), &planner, Some(&grounder)).await;
    let r = say(&a, "click the save button").await;
    let c: Vec<_> = mock
        .calls()
        .into_iter()
        .filter(|c| c.name == "ui_click")
        .collect();
    assert_eq!(c.len(), 1, "{}", r.render());
    let args = c[0].arguments.to_string();
    let ok = args.contains("\"e5\"");
    assert!(ok, "{args}");
}

#[tokio::test]
async fn a_click_the_screen_swallowed_stops_after_two_and_says_where() {
    let planner = MockOpenAi::start().await;
    for _ in 0..6 {
        planner.push(click("e5"));
    }
    let mut st = state(SETTINGS);
    st.outcome_data
        .insert("ui_click".into(), json!({"click_took_effect": false}));
    let mock = MockExecutor::from_state(st);
    let a = agent(mock.clone(), &planner, None).await;
    let mut last = None;
    for _ in 0..5 {
        last = Some(say(&a, "click save").await);
    }
    assert_eq!(clicks(&mock), 2, "{}", last.as_ref().unwrap().render());
    let m = last.unwrap().message;
    assert!(
        m.contains("nothing changed") && m.contains("System Settings"),
        "{m}"
    );
}

#[tokio::test]
async fn typed_text_the_box_does_not_show_is_not_reported_as_done() {
    let planner = MockOpenAi::start().await;
    planner.push(MockReply::ToolCalls(vec![(
        "ui_type".into(),
        json!({"text": "hello world"}),
    )]));
    let mut st = state(SETTINGS);
    st.outcome_data
        .insert("ui_type".into(), json!({"value_holds_text": false}));
    let mock = MockExecutor::from_state(st);
    let a = agent(mock.clone(), &planner, None).await;
    let r = say(&a, "type hello world").await;
    assert!(r.message.contains("does not show"), "{}", r.render());
}

#[tokio::test]
async fn a_press_says_the_state_it_read_back() {
    let planner = MockOpenAi::start().await;
    planner.push(click("screen:wi-fi"));
    let mut st = state(SETTINGS);
    st.outcome_data.insert(
        "ui_click".into(),
        json!({"click_took_effect": true, "value_after": "1"}),
    );
    let mock = MockExecutor::from_state(st);
    let a = agent(mock.clone(), &planner, None).await;
    let r = say(&a, "turn on wifi").await;
    assert!(r.message.contains("It is now on"), "{}", r.render());
}
