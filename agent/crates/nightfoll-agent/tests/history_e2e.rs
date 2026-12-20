//! The long-horizon history wired through the agent, against the mock executor and the mock
//! model host. Off by default; nothing here touches the real machine.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_history::{History, Obs};
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply, MockState};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport, Route};
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const MIN: i64 = 60;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn config(dir: &Path, on: bool, url: &str) -> Config {
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.planner.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 3000;
    cfg.fastpath.enabled = false;
    cfg.planner.host.base_url = url.into();
    cfg.history.enabled = on;
    cfg.history.path = dir.join("history.db").display().to_string();
    cfg.history.utc_offset_min = Some(0);
    cfg
}

async fn agent(cfg: Config) -> Agent {
    let mock = MockExecutor::from_state(MockState {
        running: vec!["Safari".into()],
        installed: Some(vec!["Safari".into()]),
        ..MockState::default()
    });
    Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock),
            confirmer: Arc::new(FixedConfirmer(Answer::No)),
            installed_override: Some(vec!["Safari".into()]),
            previous_installed: None,
        },
    )
    .await
    .unwrap()
}

async fn say(a: &Agent, text: &str) -> RequestReport {
    a.handle(Transcript::from_text(text)).await
}

fn prompt(model: &MockOpenAi) -> String {
    let reqs = model.requests();
    let last = reqs.last().expect("a planner request");
    last["messages"].as_array().unwrap().last().unwrap()["content"]
        .as_str()
        .unwrap()
        .to_string()
}

/// Seed a diary the way an earlier day would have: one unfinished research task hours ago.
fn seed(dir: &Path, with_shop: bool) {
    let cfg = config(dir, true, "http://127.0.0.1:1");
    let mut h = History::open(&cfg.history, &cfg.history_file()).unwrap();
    let t = now();
    h.observe(&Obs::request(
        t - 400 * MIN,
        "open the PagedAttention paper on arxiv",
    ))
    .unwrap();
    for i in 0..10 {
        h.observe(
            &Obs::window(
                t - (395 - 9 * i) * MIN,
                "Google Chrome",
                &format!("Page {i}"),
            )
            .with_url("https://arxiv.org/abs/2309.06180?x=1"),
        )
        .unwrap();
    }
    if with_shop {
        for i in 0..8 {
            h.observe(
                &Obs::window(
                    t - (200 - 6 * i) * MIN,
                    "Google Chrome",
                    &format!("Item {i}"),
                )
                .with_url("https://shop.example.org/cart"),
            )
            .unwrap();
        }
    }
    h.observe(&Obs::window(t - 60 * MIN, "Slack", "general"))
        .unwrap();
}

#[tokio::test]
async fn history_is_off_by_default_and_creates_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let model = MockOpenAi::start().await;
    model.push(MockReply::Text("ok".into()));
    let a = agent(config(dir.path(), false, &model.base_url())).await;
    let r = say(&a, "continue that").await;
    assert!(r.history.is_none());
    assert!(!prompt(&model).contains("history"), "{}", prompt(&model));
    assert!(!dir.path().join("history.db").exists());
}

#[tokio::test]
async fn continue_that_puts_the_baton_card_in_the_planner_prompt() {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path(), false);
    let model = MockOpenAi::start().await;
    model.push(MockReply::Text("ok".into()));
    let a = agent(config(dir.path(), true, &model.base_url())).await;
    let r = say(&a, "continue that").await;
    let p = prompt(&model);
    assert!(p.contains("history baton"), "{p}");
    assert!(
        p.contains("arxiv.org/abs/2309.06180") && !p.contains("x=1"),
        "{p}"
    );
    let h = r.history.expect("history info");
    assert_eq!(h.decision, "inject");
    assert!(h.tokens > 0 && h.tokens <= 900, "{h:?}");
}

#[tokio::test]
async fn a_request_that_names_its_target_gets_nothing_added() {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path(), false);
    let model = MockOpenAi::start().await;
    model.push(MockReply::Text("ok".into()));
    let a = agent(config(dir.path(), true, &model.base_url())).await;
    let r = say(&a, "open apple.com").await;
    let p = prompt(&model);
    assert!(!p.contains("history"), "{p}");
    let h = r.history.expect("history info");
    assert_eq!((h.decision.as_str(), h.tokens), ("nothing", 0), "{h:?}");
}

#[tokio::test]
async fn a_tie_is_asked_of_the_user_without_calling_the_planner() {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path(), true);
    let model = MockOpenAi::start().await;
    let a = agent(config(dir.path(), true, &model.base_url())).await;
    let r = say(&a, "continue that").await;
    assert_eq!(r.route, Route::Reply);
    assert!(r.message.starts_with("Do you mean"), "{}", r.message);
    assert!(model.requests().is_empty(), "the planner was not called");
}

#[tokio::test]
async fn requests_are_recorded_and_history_can_be_cleared_by_voice() {
    let dir = tempfile::tempdir().unwrap();
    let model = MockOpenAi::start().await;
    model.push(MockReply::Text("ok".into()));
    let a = agent(config(dir.path(), true, &model.base_url())).await;
    say(&a, "what is the weather like").await;
    let cfg = config(dir.path(), true, "http://127.0.0.1:1");
    let h = History::open(&cfg.history, &cfg.history_file()).unwrap();
    let rows = format!("{:?}", h.store().recent_requests(5).unwrap());
    assert!(rows.contains("what is the weather like"), "{rows}");
    drop(h);
    let r = say(&a, "clear my history").await;
    assert_eq!(r.route, Route::Reply);
    assert_eq!(r.message, "History cleared.");
    let h = History::open(&cfg.history, &cfg.history_file()).unwrap();
    assert_eq!(h.store().counts().unwrap(), (0, 0));
    assert!(model.requests().len() == 1, "clearing is not planned");
}
