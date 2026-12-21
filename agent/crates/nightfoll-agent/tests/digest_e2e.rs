//! The screen digest and tool retrieval through the agent, against the mock executor and a mock
//! planner host. Nothing here touches the real machine. Off by default; on with
//! `Agent::set_digest_mode`.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply, MockState, MockWindow};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport};
use serde_json::{json, Value};
use std::sync::Arc;

const MAIL: &str = "e1 Window \"Inbox\" @100,40,1280,800\n e2 Button \"Archive\" @200,52,70,28\n e3 SearchField \"Search\" @900,52,200,28\n e4 Row \"Anita Desai | Quarterly report | 10:30 AM\" @360,130,900,52 [selected]\n e5 Row \"Rahul Verma | Lunch on Friday? | 9:12 AM\" @360,186,900,52\n e6 Row \"Acme Billing | Your invoice is ready | Yesterday\" @360,242,900,52\n e7 Row \"Priya Sharma | Re: design review | Mon\" @360,298,900,52";

async fn agent(mock: MockExecutor, planner: &MockOpenAi, mode: &str) -> Agent {
    let mut cfg = Config::default();
    cfg.pointer.guard_planner_points = false;
    cfg.pointer.verify = false;
    cfg.telemetry.enabled = false;
    cfg.planner.host.timeout_ms = 3000;
    cfg.planner.host.base_url = planner.base_url();
    cfg.executor.call_timeout_ms = 3000;
    cfg.safety.floor.click_pacing_ms = 0;
    let inst = mock.state().installed;
    let mut a = Agent::new(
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
    .unwrap();
    a.set_digest_mode(mode);
    a
}

fn state() -> MockState {
    MockState {
        running: vec!["Mail".into(), "Finder".into()],
        windows: vec![MockWindow {
            app: "Mail".into(),
            title: "Inbox".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["Mail".into(), "Finder".into()]),
        ui_tree: Some(MAIL.into()),
        ..MockState::default()
    }
}

async fn say(a: &Agent, text: &str) -> RequestReport {
    a.handle(Transcript::from_text(text)).await
}

fn tool_names(req: &Value) -> Vec<String> {
    req["tools"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|t| t["function"]["name"].as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn off_by_default_nothing_changes() {
    let planner = MockOpenAi::start().await;
    planner.push(MockReply::Text("Which one?".into()));
    let a = agent(MockExecutor::from_state(state()), &planner, "off").await;
    say(&a, "do the thing with the second one").await;
    let req = &planner.requests()[0];
    let user = req["messages"][1]["content"].as_str().unwrap();
    assert!(!user.contains("[screen]"), "{user}");
    assert!(tool_names(req).len() > 40, "full catalogue offered");
}

#[tokio::test]
async fn the_digest_goes_in_the_prompt_the_tools_are_trimmed_and_ids_become_refs() {
    let planner = MockOpenAi::start().await;
    planner.push(MockReply::ToolCalls(vec![(
        "ui_click".into(),
        json!({"ref": "l3"}),
    )]));
    let mock = MockExecutor::from_state(state());
    let a = agent(mock.clone(), &planner, "both").await;
    let r = say(&a, "take care of the third one for me").await;
    let req = &planner.requests()[0];
    let user = req["messages"][1]["content"].as_str().unwrap();
    assert!(user.contains("[screen]"), "{user}");
    assert!(
        user.contains("list: 4 rows") && user.contains("l3 \"Acme Billing"),
        "{user}"
    );
    let tools = tool_names(req);
    assert!(tools.contains(&"ui_click".to_string()), "{tools:?}");
    assert!(
        !tools.contains(&"audio_set_volume".to_string()) && tools.len() < 20,
        "{tools:?}"
    );
    // The planner cited the digest id; the executor got the ref of that row.
    let click = mock
        .calls()
        .into_iter()
        .find(|c| c.name == "ui_click")
        .unwrap_or_else(|| panic!("no click: {}", r.render()));
    assert_eq!(click.arguments["ref"], "e6", "{}", r.render());
}

#[tokio::test]
async fn retrieval_alone_keeps_the_prompt_without_the_digest() {
    let planner = MockOpenAi::start().await;
    planner.push(MockReply::Text("ok".into()));
    let a = agent(MockExecutor::from_state(state()), &planner, "retrieval").await;
    say(&a, "the volume is somewhat too high, sort that out").await;
    let req = &planner.requests()[0];
    let user = req["messages"][1]["content"].as_str().unwrap();
    assert!(!user.contains("[screen]\n"), "{user}");
    assert!(tool_names(req).contains(&"audio_change_volume".to_string()));
}

#[tokio::test]
async fn one_screen_block_when_the_request_also_asks_for_the_screen() {
    // "what is on the screen" makes the old [screen] block appear too; with the digest on there
    // must be a single block (the digest), with it off the old one stays.
    for (mode, ids) in [("both", true), ("off", false)] {
        let planner = MockOpenAi::start().await;
        planner.push(MockReply::Text("Mail is open.".into()));
        let a = agent(MockExecutor::from_state(state()), &planner, mode).await;
        say(&a, "what is on the screen right now").await;
        let req = &planner.requests()[0];
        let user = req["messages"][1]["content"].as_str().unwrap();
        assert_eq!(user.matches("[screen]").count(), 1, "{mode}: {user}");
        assert_eq!(user.contains("l1 \""), ids, "{mode}: {user}");
    }
}

#[tokio::test]
async fn fast_path_only_tools_stay_out_of_the_planner_prompt() {
    for mode in ["both", "retrieval", "off"] {
        let planner = MockOpenAi::start().await;
        planner.push(MockReply::Text("Which two?".into()));
        let a = agent(MockExecutor::from_state(state()), &planner, mode).await;
        say(
            &a,
            "arrange the windows side by side, one on the left and one on the right",
        )
        .await;
        let tools = tool_names(&planner.requests()[0]);
        assert!(
            !tools.contains(&"window_arrange".to_string()),
            "{mode}: {tools:?}"
        );
    }
}
