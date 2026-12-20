//! The speech vocabulary built from the agent's caches, against the mock executor.

use nf_config::Config;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockState, MockWindow};
use nf_vocab::{Corrector, CorrectorConfig, Source};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice};
use std::sync::Arc;

fn state() -> MockState {
    MockState {
        running: vec!["Comet".into(), "Visual Studio Code".into()],
        windows: vec![MockWindow {
            app: "Comet".into(),
            title: "Funny cats - YouTube Shorts".into(),
            display: 1,
            focused: true,
            ..Default::default()
        }],
        tabs: vec!["Funny cats - YouTube Shorts".into()],
        tab_urls: vec!["https://www.youtube.com/shorts/x".into()],
        installed: Some(vec![
            "Comet".into(),
            "Visual Studio Code".into(),
            "Chess".into(),
        ]),
        ..MockState::default()
    }
}

async fn agent() -> Agent {
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.context.machine = true;
    cfg.perception.stream = false;
    let mock = MockExecutor::from_state(state());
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

#[tokio::test]
async fn the_snapshot_lists_running_installed_and_visible_names() {
    let a = agent().await;
    let before = a.vocab_snapshot();
    assert!(before.terms().iter().any(|t| t.text == "Chess"));
    assert!(before.terms().iter().any(|t| t.text == "YouTube Shorts"));
    a.refresh_vocab().await;
    let v = a.vocab_snapshot();
    let find = |name: &str| v.terms().iter().find(|t| t.text == name).map(|t| t.source);
    assert_eq!(find("Comet"), Some(Source::Visible));
    assert_eq!(find("Visual Studio Code"), Some(Source::Running));
    assert_eq!(find("Chess"), Some(Source::Installed));
    assert!(find("Shorts").is_some());
}

#[tokio::test]
async fn the_snapshot_repairs_the_demo_mishearings() {
    let a = agent().await;
    a.refresh_vocab().await;
    let v = a.vocab_snapshot();
    let c = Corrector::new(CorrectorConfig::default());
    let r = c.correct("open the comment browser", &v);
    assert_eq!(r.text, "open the Comet browser");
    let r = c.correct("open VS Xcode", &v);
    assert_eq!(r.text, "open VS Code");
    let r = c.correct("scroll the shots", &v);
    assert_eq!(r.text, "scroll the Shorts");
}
