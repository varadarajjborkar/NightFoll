//! A request goes on until the screen shows it: the step after the first plan, the stops, and the
//! presses that must not happen. Mock machine and scripted model.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply, MockState, MockWindow};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport};
use serde_json::{json, Value};
use std::sync::Arc;

const FORM: &str = "e1 RadioButton \"Countdown\" @100,40,120,28\n e2 TextField \"How long\" @100,200,90,40\n e3 Button \"Start\" @100,300,100,36\n e4 Button \"Delete all\" @300,300,100,36";

async fn run(said: &str, looks: Vec<Value>) -> (RequestReport, Vec<(String, Value)>) {
    run_on(FORM, said, looks).await
}

async fn run_on(
    tree: &str,
    said: &str,
    looks: Vec<Value>,
) -> (RequestReport, Vec<(String, Value)>) {
    let state = MockState {
        running: vec!["Kitchen Clock".into()],
        windows: vec![MockWindow {
            app: "Kitchen Clock".into(),
            title: "Clock".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["Kitchen Clock".into()]),
        ui_tree: Some(tree.into()),
        ..MockState::default()
    };
    let mock = MockExecutor::from_state(state);
    let llm = MockOpenAi::start().await;
    llm.push(MockReply::ToolCalls(vec![(
        "ui_click".into(),
        json!({"ref": "e1"}),
    )]));
    for l in looks {
        llm.push(MockReply::Text(l.to_string()));
    }
    let mut cfg = Config::default();
    cfg.planner.host.base_url = llm.base_url();
    cfg.planner.host.timeout_ms = 3000;
    cfg.telemetry.enabled = false;
    cfg.executor.call_timeout_ms = 3000;
    cfg.perception.settle_ms = 10;
    cfg.perception.start_wait_ms = 10;
    cfg.perception.settle_cap_ms = 50;
    let mut a = Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock.clone()),
            confirmer: Arc::new(FixedConfirmer(Answer::No)),
            installed_override: mock.state().installed,
            previous_installed: None,
        },
    )
    .await
    .unwrap();
    a.set_finish_requests(true);
    let r = a.handle(Transcript::from_text(said)).await;
    let acts = mock
        .calls()
        .into_iter()
        .filter(|c| ["ui_click", "ui_key", "ui_type", "menubar_click"].contains(&c.name.as_str()))
        .map(|c| (c.name, c.arguments))
        .collect();
    (r, acts)
}

fn look(left: &str, next: &str, on: usize, text: &str) -> Value {
    json!({"have": "the timers tab", "left": left, "next": next, "on": on, "text": text})
}

#[tokio::test]
async fn the_steps_after_the_first_run_until_nothing_is_left() {
    let (r, acts) = run(
        "Set a kitchen timer for 4 minutes",
        vec![
            look("the minutes", "type", 2, "4"),
            look("start it", "click", 3, ""),
            look("", "none", 0, ""),
        ],
    )
    .await;
    let names: Vec<_> = acts
        .iter()
        .map(|(n, a)| format!("{n} {}", a["ref"].as_str().unwrap_or("")))
        .collect();
    assert_eq!(
        names,
        ["ui_click e1", "ui_type e2", "ui_click e3"],
        "{}",
        r.render()
    );
}

#[tokio::test]
async fn nothing_more_runs_when_the_screen_shows_it_done() {
    let (r, acts) = run(
        "Set a kitchen timer for 4 minutes",
        vec![look("", "click", 3, "")],
    )
    .await;
    assert_eq!(
        (acts.len(), acts[0].1["ref"].as_str()),
        (1, Some("e1")),
        "{}",
        r.render()
    );
}

#[tokio::test]
async fn a_delete_nobody_asked_for_and_a_second_press_of_the_same_thing_do_not_run() {
    for on in [4, 1] {
        let (r, acts) = run(
            "Set a kitchen timer for 4 minutes",
            vec![look("something", "click", on, "")],
        )
        .await;
        assert_eq!(
            (acts.len(), acts[0].1["ref"].as_str()),
            (1, Some("e1")),
            "{}",
            r.render()
        );
    }
}

/// The first request after a start, or after the user went to another window: nothing of the
/// screen was read before, and the button is there all the same.
#[tokio::test]
async fn a_button_of_the_page_comes_before_the_menu_bar_also_when_nothing_was_read_yet() {
    if test_platform() != nf_core_types::Platform::MacOs {
        return;
    }
    let tree = "e1 Window \"Hub\" @0,38,1440,860\n e2 Link \"Issues\" @430,120,60,28\n e3 Link \"Notifications\" @1200,120,40,28\n e4 Link \"Explore\" @500,120,70,28";
    let (r, acts) = run_on(tree, "show me my notifications", vec![]).await;
    assert_eq!(
        acts.first().map(|a| a.0.as_str()),
        Some("ui_click"),
        "{r:?}"
    );
    assert_eq!(acts[0].1["ref"], "e3", "{acts:?}");

    let (r, acts) = run_on(FORM, "show me my notifications", vec![]).await;
    assert_eq!(
        acts.first().map(|a| a.0.as_str()),
        Some("menubar_click"),
        "{r:?}"
    );
}

#[tokio::test]
async fn an_app_is_opened_and_not_its_icon_in_a_file_window() {
    let state = MockState {
        running: vec!["Finder".into()],
        windows: vec![MockWindow {
            app: "Finder".into(),
            title: "Applications".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["Finder".into(), "Calendar".into()]),
        ui_tree: Some(
            "e1 Window \"Applications\" @260,120,920,436\n e2 Group \"Calendar\" @419,287,190,23\n \
             e3 Image \"Calendar\" @419,289,18,18"
                .into(),
        ),
        ..MockState::default()
    };
    let mock = MockExecutor::from_state(state);
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    let mut a = Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock.clone()),
            confirmer: Arc::new(FixedConfirmer(Answer::No)),
            installed_override: mock.state().installed,
            previous_installed: None,
        },
    )
    .await
    .unwrap();
    a.set_finish_requests(true);
    let r = a.handle(Transcript::from_text("open Calendar")).await;
    let ran: Vec<String> = r.calls.iter().map(|c| c.tool.clone()).collect();
    assert_eq!(ran, ["app_open"], "{}", r.render());
}
