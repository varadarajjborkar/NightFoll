//! The speech vocabulary built from the agent's caches, against the mock executor.

use nf_config::Config;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockPerception, MockState, MockWindow};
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

const CHATS: &str = "e1 Window \"WhatsApp\" @0,0,1200,800\n e2 Button \"New chat\" @10,10,30,30\n e3 SearchField \"Search\" @50,10,200,30\n e4 Row \"Aaryan Bains | okay see you tomorrow at the usual place | 8:02\" @100,100,300,56\n e5 Row \"Me | hello | 9:12\" @100,160,300,56\n e6 Row \"Mum | tell me when you land | 10:42\" @100,220,300,56\n e7 TextArea \"Type a message\" @310,500,400,40";
const MAILS: &str = "e1 Window \"Inbox\" @0,0,1200,800\n e2 Row \"Priya Sharma | Quarterly report | 9:01\" @100,100,600,52\n e3 Row \"Bhavya Kapoor | Lunch | 8:40\" @100,160,600,52\n e4 Button \"Compose\" @10,10,80,30";

async fn streaming_agent(tree: &str) -> (Agent, MockExecutor) {
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.context.machine = true;
    let mut st = state();
    st.running = vec!["WhatsApp".into(), "Mail".into()];
    st.windows = vec![MockWindow {
        app: "WhatsApp".into(),
        title: "WhatsApp".into(),
        display: 1,
        focused: true,
        ..Default::default()
    }];
    st.tabs.clear();
    st.tab_urls.clear();
    st.ui_tree = Some(tree.into());
    st.perception = Some(MockPerception {
        settle_after: 1,
        ..MockPerception::default()
    });
    let mock = MockExecutor::from_state(st);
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
    (a, mock)
}

fn tree_reads(m: &MockExecutor) -> usize {
    m.calls().iter().filter(|c| c.name == "ui_tree").count()
}

#[tokio::test]
async fn names_on_the_screen_are_known_before_the_first_request() {
    let (a, mock) = streaming_agent(CHATS).await;
    // No request has run: the refresh alone reads the screen in front.
    a.refresh_vocab().await;
    let v = a.vocab_snapshot();
    let names: Vec<&str> = v.terms().iter().map(|t| t.text.as_str()).collect();
    assert!(
        names.contains(&"Aaryan Bains") && names.contains(&"Me"),
        "{names:?}"
    );
    // The long preview text of a row and the typed-message box are not names.
    assert!(!names
        .iter()
        .any(|n| n.contains("usual place") || n.contains("Type a message")));
    let c = Corrector::new(CorrectorConfig::default());
    for (heard, read) in [
        ("click on Ryan Bains", "click on Aaryan Bains"),
        (
            "could you please click on uh R in Bains",
            "could you please click on uh Aaryan Bains",
        ),
        ("select my jet", "select Me chat"),
        ("click on my jet", "click on Me chat"),
        (
            "open the chat of aryan bains",
            "open the chat of Aaryan Bains",
        ),
    ] {
        assert_eq!(c.correct(heard, &v).text, read, "{heard}");
    }
    // A quiet screen is not walked again by the next refresh.
    let reads = tree_reads(&mock);
    a.refresh_vocab().await;
    a.refresh_vocab().await;
    assert_eq!(tree_reads(&mock), reads, "no change reported, no new read");
    // Ordinary speech and a name that is not there are left alone.
    for s in [
        "scroll down a little",
        "tell me when you land",
        "open the Zorblax chat",
    ] {
        assert_eq!(c.correct(s, &v).text, s);
    }
}

#[tokio::test]
async fn a_changed_screen_brings_its_own_names() {
    let (a, mock) = streaming_agent(CHATS).await;
    a.refresh_vocab().await;
    mock.with_state(|s| {
        s.ui_tree = Some(MAILS.into());
        s.perception
            .as_mut()
            .unwrap()
            .push("window", "Mail", "Inbox", 0.9);
    });
    a.refresh_vocab().await;
    let v = a.vocab_snapshot();
    let c = Corrector::new(CorrectorConfig::default());
    // A second app, different names: the same layer reads them.
    assert_eq!(
        c.correct("open the mail from pria sharma", &v).text,
        "open the mail from Priya Sharma"
    );
    assert_eq!(
        c.correct("open Bavya Kapoor", &v).text,
        "open Bhavya Kapoor"
    );
}
