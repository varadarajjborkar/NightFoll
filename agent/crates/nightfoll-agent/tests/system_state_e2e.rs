//! System switches set through the system path read their state first, and a named control that
//! is not on the screen is said to be missing instead of pressing another one. Mock executor and
//! a scripted planner; nothing here touches the real machine.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{
    test_platform, MockExecutor, MockOpenAi, MockPerception, MockReply, MockState, MockWindow,
};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport, Route};
use serde_json::json;
use std::sync::Arc;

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

fn sys(name: &str, args: serde_json::Value) -> MockReply {
    MockReply::ToolCalls(vec![(name.into(), args)])
}

fn ran(mock: &MockExecutor, tool: &str) -> usize {
    mock.calls().iter().filter(|c| c.name == tool).count()
}

#[tokio::test]
async fn a_system_switch_already_in_the_asked_state_is_not_set() {
    let mut st = state(FORM);
    st.dark_mode = true;
    st.toggles.insert("bluetooth".into(), true);
    for (said, call, tool, word) in [
        (
            "turn on dark mode",
            sys("display_set_dark_mode", json!({"enabled": true})),
            "display_set_dark_mode",
            "already on",
        ),
        (
            "switch bluetooth on",
            sys(
                "system_toggle",
                json!({"feature":"bluetooth","enabled":true}),
            ),
            "system_toggle",
            "already on",
        ),
        (
            "turn off wifi please",
            sys("system_toggle", json!({"feature":"wifi","enabled":false})),
            "system_toggle",
            "already off",
        ),
        (
            "turn on night shift",
            sys("display_set_night_light", json!({"enabled": true})),
            "display_set_night_light",
            "",
        ),
    ] {
        let planner = MockOpenAi::start().await;
        planner.push(call);
        let mock = MockExecutor::from_state(st.clone());
        let a = agent(mock.clone(), &planner, None).await;
        a.refresh_context().await;
        let r = say(&a, said).await;
        if word.is_empty() {
            // Night Shift has no getter and is not on this screen: it is set, not asked about.
            assert_eq!(ran(&mock, tool), 1, "{said}: {}", r.render());
            continue;
        }
        assert_eq!(ran(&mock, tool), 0, "{said}: {}", r.render());
        assert!(
            r.message.to_lowercase().contains(word),
            "{said}: {}",
            r.message
        );
        assert_eq!(r.route, Route::Reply, "{said}");
    }
}

#[tokio::test]
async fn a_system_switch_in_the_other_state_is_set_without_asking() {
    let mut st = state(FORM);
    st.dark_mode = false;
    st.toggles.insert("bluetooth".into(), true);
    for (said, call, tool) in [
        (
            "turn on dark mode",
            sys("display_set_dark_mode", json!({"enabled": true})),
            "display_set_dark_mode",
        ),
        (
            "turn bluetooth off",
            sys(
                "system_toggle",
                json!({"feature":"bluetooth","enabled":false}),
            ),
            "system_toggle",
        ),
    ] {
        let planner = MockOpenAi::start().await;
        planner.push(call);
        let mock = MockExecutor::from_state(st.clone());
        let a = agent(mock.clone(), &planner, None).await;
        a.refresh_context().await;
        let r = say(&a, said).await;
        assert_eq!(ran(&mock, tool), 1, "{said}: {}", r.render());
    }
    // The state it ends in is the asked one.
    let planner = MockOpenAi::start().await;
    planner.push(sys("display_set_dark_mode", json!({"enabled": true})));
    let mock = MockExecutor::from_state(st);
    let a = agent(mock.clone(), &planner, None).await;
    say(&a, "turn on dark mode").await;
    assert!(mock.state().dark_mode);
}

#[tokio::test]
async fn a_switch_with_no_getter_is_read_from_the_screen() {
    // AirDrop has no system getter; the Control Center tile and the Settings switch are the same.
    let tree = "e1 Window \"Sharing\" @0,0,900,700\n e2 Switch \"AirDrop\" =\"1\" @500,100,40,24\n e3 Switch \"Night Shift\" =\"0\" @500,140,40,24";
    for (said, call, tool, skipped) in [
        (
            "turn on airdrop",
            sys(
                "control_center",
                json!({"action":"toggle","item":"airdrop","enabled":true}),
            ),
            "control_center",
            true,
        ),
        (
            "turn off night shift",
            sys("display_set_night_light", json!({"enabled": false})),
            "display_set_night_light",
            true,
        ),
        (
            "turn on night shift",
            sys("display_set_night_light", json!({"enabled": true})),
            "display_set_night_light",
            false,
        ),
        (
            "turn off airdrop",
            sys(
                "control_center",
                json!({"action":"toggle","item":"airdrop","enabled":false}),
            ),
            "control_center",
            false,
        ),
    ] {
        let planner = MockOpenAi::start().await;
        planner.push(call);
        let mock = MockExecutor::from_state(state(tree));
        let a = agent(mock.clone(), &planner, None).await;
        a.refresh_context().await;
        let r = say(&a, said).await;
        // Pressed on the screen or set through the system: either way once, or not at all.
        let acted = ran(&mock, tool) + clicks(&mock);
        assert_eq!(acted, usize::from(!skipped), "{said}: {}", r.render());
        if skipped {
            assert!(r.message.contains("already"), "{said}: {}", r.message);
        }
    }
}

const FORM: &str = "e1 Window \"General\" @0,0,900,700\n e2 CheckBox \"Check for new messages automatically\" =\"1\" @520,120,48,28\n e3 CheckBox \"Show contact photos\" =\"0\" @520,168,48,28\n e4 CheckBox \"Load remote content in messages\" =\"0\" @520,264,48,28";

#[tokio::test]
async fn a_control_that_is_not_on_the_screen_is_said_to_be_missing() {
    for (said, tree, wrong) in [
        ("enable the VPN", FORM, "e3"),
        ("turn on do not track", FORM, "e4"),
        ("tick the newsletter box", "e1 Window \"Create account\" @0,0,900,700\n e2 CheckBox \"Remember me\" =\"1\" @1,1,40,20\n e3 CheckBox \"Accept cookies\" =\"0\" @1,40,40,20", "e3"),
    ] {
        let planner = MockOpenAi::start().await;
        planner.push(click(wrong));
        let mock = MockExecutor::from_state(state(tree));
        let a = agent(mock.clone(), &planner, None).await;
        a.refresh_context().await;
        let r = say(&a, said).await;
        assert_eq!(clicks(&mock), 0, "{said}: {}", r.render());
        let m = r.message.to_lowercase();
        assert!(m.contains("could not find") && m.contains("pressed nothing"), "{said}: {m}");
        assert!(m.contains(" in ") && m.contains("i looked at"), "where it looked: {m}");
    }
}

#[tokio::test]
async fn a_wrong_pick_goes_to_the_control_that_was_named() {
    let planner = MockOpenAi::start().await;
    planner.push(click("e3"));
    let mock = MockExecutor::from_state(state(FORM));
    let a = agent(mock.clone(), &planner, None).await;
    a.refresh_context().await;
    let r = say(&a, "tick load remote content in messages").await;
    let calls = mock.calls();
    let c = calls
        .iter()
        .find(|c| c.name == "ui_click")
        .expect("a click");
    assert_eq!(c.arguments["ref"], "e4", "{}", r.render());
}

#[tokio::test]
async fn an_ordinal_result_never_clicks_the_browser_chrome() {
    // Safari after a search: the tree shows the toolbar and tab bar, none of the web content.
    let tree = "e1 Window \"penguin\" @0,30,960,632\n e2 Button \"Back\" @10,35,30,24\n e3 TextField \"Search or enter website name\" @200,35,400,24\n e4 Button \"New Tab\" @894,35,30,24\n e5 Tab \"penguin\" @100,70,200,24";
    for said in [
        "open the first result",
        "click on the second result",
        "open the top result",
    ] {
        let planner = MockOpenAi::start().await;
        // The planner has nothing better than a toolbar button to offer.
        planner.push(click("e4"));
        let mock = MockExecutor::from_state(state(tree));
        let a = agent(mock.clone(), &planner, None).await;
        a.refresh_context().await;
        let r = say(&a, said).await;
        let clicked: Vec<String> = mock
            .calls()
            .iter()
            .filter(|c| c.name == "ui_click")
            .map(|c| c.arguments.to_string())
            .collect();
        assert!(
            !clicked
                .iter()
                .any(|c| c.contains("\"e4\"") || c.contains("\"e2\"")),
            "{said}: {clicked:?} {}",
            r.render()
        );
    }
}

#[tokio::test]
async fn a_rule_that_reads_no_screen_still_checks_the_switch_before_setting_it() {
    let tree = "e1 Window \"Displays\" @0,0,900,700\n e2 Switch \"Night Shift\" =\"1\" @500,100,40,24\n e3 Switch \"AirDrop\" =\"0\" @500,140,40,24";
    for (said, word) in [
        ("please turn night shift on", "already on"),
        ("can you turn off airdrop", "already off"),
    ] {
        let mock = MockExecutor::from_state(state(tree));
        let planner = MockOpenAi::start().await;
        let mut cfg = Config::default();
        cfg.telemetry.enabled = false;
        cfg.perception.poll_ms = 5;
        cfg.perception.start_wait_ms = 80;
        cfg.perception.settle_cap_ms = 500;
        cfg.planner.host.base_url = planner.base_url();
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
        let rep = say(&a, said).await;
        assert_eq!(rep.route, Route::Reply, "{said}: {rep:?}");
        assert_eq!(
            ran(&mock, "display_set_night_light") + ran(&mock, "control_center"),
            0,
            "{said}: {rep:?}"
        );
        assert!(format!("{rep:?}").contains(word), "{said}: {rep:?}");
    }
}
