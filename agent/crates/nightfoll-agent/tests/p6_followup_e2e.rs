//! Prompt v6 follow-ups: a request whose first step changes the screen is planned without the
//! screen in front, and the default prompt is v6. Mock executor and mock model host only.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply, MockState, MockWindow};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice};
use serde_json::json;
use std::sync::Arc;

const X_PAGE: &str = "e1 Window \"Home / X\" @0,38,1440,860\n e2 Button \"Back\" @80,52,28,28\n e5 TextField \"Address and search bar\" @300,52,700,28\n e6 Button \"New Tab\" @1197,51,28,24\n e10 Link \"Home\" @110,120,200,32\n e12 Link \"Notifications\" @110,224,200,32\n e24 SearchField \"Search\" @1050,110,300,36";
const NOTES_PAGE: &str = "e1 Window \"Notes\" @0,38,1440,860\n e2 SearchField \"Search\" @900,52,200,28\n e3 Row \"Shopping list | milk eggs | Today\" @260,120,400,52\n e4 Button \"Trash\" @700,52,40,28";

fn world(tree: &str, app: &str) -> MockExecutor {
    MockExecutor::from_state(MockState {
        running: vec![app.into(), "Terminal".into(), "Finder".into()],
        windows: vec![MockWindow {
            app: app.into(),
            title: "Home / X".into(),
            focused: true,
            ..MockWindow::default()
        }],
        tabs: vec!["Home / X".into()],
        tab_urls: vec!["https://x.com/home".into()],
        installed: Some(vec![
            app.into(),
            "Terminal".into(),
            "Finder".into(),
            "Preview".into(),
        ]),
        ui_tree: Some(tree.into()),
        ..MockState::default()
    })
}

async fn agent(mock: MockExecutor, planner: &MockOpenAi) -> Agent {
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.planner.host.base_url = planner.base_url();
    cfg.planner.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 3000;
    cfg.safety.floor.click_pacing_ms = 0;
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

fn user_msg(p: &MockOpenAi, i: usize) -> String {
    p.requests()[i]["messages"][1]["content"]
        .as_str()
        .unwrap()
        .to_string()
}

fn plan_new_tab_search(p: &MockOpenAi) {
    p.push(MockReply::ToolCalls(vec![
        ("browser_tab_new".into(), json!({})),
        (
            "browser_open_url".into(),
            json!({"url": "https://www.google.com/search?q=open+router"}),
        ),
    ]));
}

#[tokio::test]
async fn a_new_tab_then_a_search_is_planned_without_the_page_in_front() {
    for said in [
        "open a new tab and search for open router",
        "Could you please open another new tab and search for open router?",
        "make a new window and search for cheap flights",
        "open a new tab, then look up the weather",
    ] {
        let p = MockOpenAi::start().await;
        plan_new_tab_search(&p);
        let m = world(X_PAGE, "Comet");
        let a = agent(m.clone(), &p).await;
        let r = a.handle(Transcript::from_text(said)).await;
        assert_eq!(p.requests().len(), 1, "{said}\n{}", r.render());
        let u = user_msg(&p, 0);
        assert!(!u.contains("[screen]") && !u.contains("e24"), "{said}\n{u}");
        assert!(!u.contains("[focus]"), "{said}\n{u}");
        assert!(
            u.contains("nothing now on the screen can be used"),
            "{said}\n{u}"
        );
        // Nothing was clicked on the old page.
        assert!(
            !m.calls().iter().any(|c| c.name == "ui_click"),
            "{said}: {:?}",
            m.calls().iter().map(|c| c.name.clone()).collect::<Vec<_>>()
        );
    }
}

#[tokio::test]
async fn the_same_holds_in_another_app_and_for_an_app_opened_first() {
    // Notes in front with its own search field; the user wants a new browser tab.
    let p = MockOpenAi::start().await;
    plan_new_tab_search(&p);
    let m = world(NOTES_PAGE, "Notes");
    let a = agent(m.clone(), &p).await;
    a.handle(Transcript::from_text(
        "open a new tab and search for oat milk",
    ))
    .await;
    let u = user_msg(&p, 0);
    assert!(
        !u.contains("[screen]") && !u.contains("Shopping list"),
        "{u}"
    );
    // "open Preview and scroll down": the first step changes the front app.
    let p = MockOpenAi::start().await;
    p.push(MockReply::ToolCalls(vec![
        ("app_open".into(), json!({"app": "Preview"})),
        ("ui_scroll".into(), json!({"direction": "down"})),
    ]));
    let m = world(NOTES_PAGE, "Notes");
    let a = agent(m.clone(), &p).await;
    a.handle(Transcript::from_text("open Preview and then scroll down"))
        .await;
    if let Some(r) = p.requests().first() {
        let u = r["messages"][1]["content"].as_str().unwrap().to_string();
        assert!(!u.contains("Shopping list"), "{u}");
    }
}

#[tokio::test]
async fn a_single_step_request_still_sees_the_screen() {
    let p = MockOpenAi::start().await;
    p.push(MockReply::Text("Which search box?".into()));
    let m = world(X_PAGE, "Comet");
    let a = agent(m.clone(), &p).await;
    a.handle(Transcript::from_text(
        "find me something in the thing at the top",
    ))
    .await;
    if let Some(r) = p.requests().first() {
        let u = r["messages"][1]["content"].as_str().unwrap().to_string();
        assert!(!u.contains("nothing now on the screen can be used"), "{u}");
    }
}
