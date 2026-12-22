//! The demo of 2026-12-22: a complaint or an acknowledgement never acts, a request wrapped in a
//! complaint still runs, and a tab close by history takes the agent's own tab or asks. Mock
//! executor and mock model only; none of the sentences is one of the demo's.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply, MockState, MockWindow};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport, Route};
use serde_json::{json, Value};
use std::sync::Arc;

const PAGE: &str = "e1 Window \"Recipes\" @0,30,1440,860\n e2 Button \"Save\" @10,100,80,30\n e3 Link \"Home\" @100,100,80,30\n e4 Link \"Last week\" @200,100,80,30";

fn state(app: &str) -> MockState {
    MockState {
        running: vec![app.into(), "Finder".into()],
        windows: vec![MockWindow {
            app: app.into(),
            title: "Recipes".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec![app.into(), "Finder".into()]),
        ui_tree: Some(PAGE.into()),
        ..MockState::default()
    }
}

async fn agent(mock: MockExecutor, model: &MockOpenAi) -> Agent {
    let mut cfg = Config::default();
    cfg.planner.host.base_url = model.base_url();
    cfg.planner.host.timeout_ms = 3000;
    cfg.telemetry.enabled = false;
    cfg.executor.call_timeout_ms = 3000;
    cfg.safety.floor.click_pacing_ms = 0;
    cfg.perception.settle_ms = 10;
    cfg.perception.start_wait_ms = 10;
    cfg.perception.settle_cap_ms = 50;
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

async fn say(a: &Agent, t: &str) -> RequestReport {
    a.handle(Transcript::from_text(t)).await
}

fn acts(m: &MockExecutor) -> Vec<(String, Value)> {
    m.calls()
        .into_iter()
        .filter(|c| {
            matches!(c.name.as_str(), n if n.starts_with("ui_") && n != "ui_tree" && n != "ui_screenshot")
                || c.name.starts_with("browser_tab_close")
                || c.name.starts_with("app_quit")
                || c.name.starts_with("window_close")
        })
        .map(|c| (c.name, c.arguments))
        .collect()
}

/// A model that would click whatever it is asked.
async fn clicking() -> MockOpenAi {
    let model = MockOpenAi::start().await;
    model.set_fallback(|_| MockReply::ToolCalls(vec![("ui_click".into(), json!({"ref": "e2"}))]));
    model
}

#[tokio::test]
async fn a_complaint_or_an_acknowledgement_never_acts() {
    for app in ["Safari", "Notes"] {
        let model = clicking().await;
        let m = MockExecutor::from_state(state(app));
        let a = agent(m.clone(), &model).await;
        for said in [
            "why is it pressing such odd things, this is so bad",
            "it is not choosing what I said",
            "you keep opening the wrong one",
            "All right.",
            "Yeah, okay.",
            "Cool, thank you.",
        ] {
            let r = say(&a, said).await;
            assert!(acts(&m).is_empty(), "{app} {said}: {}", r.render());
        }
    }
}

#[tokio::test]
async fn a_request_wrapped_in_a_complaint_still_runs() {
    for said in [
        "Why is it so bad? Anyways, close this tab.",
        "You keep doing the wrong thing, honestly. Please close this tab.",
        "this is really slow, close this tab",
    ] {
        let model = MockOpenAi::start().await;
        model.set_fallback(|_| MockReply::ToolCalls(vec![("browser_tab_close".into(), json!({}))]));
        let m = MockExecutor::from_state(state("Safari"));
        let a = agent(m.clone(), &model).await;
        let r = say(&a, said).await;
        assert!(
            m.calls().iter().any(|c| c.name == "browser_tab_close"),
            "{said}: {}",
            r.render()
        );
    }
}

#[tokio::test]
async fn a_tab_close_by_history_never_takes_a_tab_it_did_not_open() {
    let model = MockOpenAi::start().await;
    model.set_fallback(|_| {
        MockReply::ToolCalls(vec![("browser_tab_close".into(), json!({"index": -1}))])
    });
    let m = MockExecutor::from_state(state("Safari"));
    let a = agent(m.clone(), &model).await;
    for said in [
        "close the previous tab",
        "shut the tab you had opened earlier",
    ] {
        let r = say(&a, said).await;
        assert_eq!(r.route, Route::Reply, "{said}: {}", r.render());
        assert!(r.message.contains("Which tab"), "{said}: {}", r.message);
        assert!(acts(&m).is_empty(), "{said}: {:?}", acts(&m));
    }
}
