//! The one-letter questions in the agent: off nothing changes, in the shadow nothing follows, and
//! only a sure answer counts. Mock machine and scripted model.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply, MockState, MockWindow};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, LetterMode, Letters, RequestReport};
use serde_json::{json, Value};
use std::sync::Arc;

const CLOCK: &str = "e1 RadioButton \"Countdown\" @100,40,120,28\n e2 Button \"Refuse everything\" @100,300,140,36\n e3 Button \"Delete all\" @300,300,100,36\n e4 TextField \"How long\" @100,200,90,40";
const AFTER: &str =
    "e1 RadioButton \"Countdown\" @100,40,120,28\n e9 StaticText \"Countdown page\" @100,90,200,28";

fn tops(p: &[(&str, f64)]) -> MockReply {
    let top: Vec<Value> = p
        .iter()
        .map(|(t, p)| json!({"token": t, "logprob": p.ln()}))
        .collect();
    MockReply::Json(
        json!({"choices": [{"message": {"role": "assistant", "content": p[0].0},
        "logprobs": {"content": [{"token": p[0].0, "logprob": p[0].1.ln(), "top_logprobs": top}]}}]}),
    )
}

/// A model that is `sure` that all is done and that the button called `want` is meant; its long
/// answers press Countdown and then find nothing left.
fn model(m: &MockOpenAi, sure: f64, want: &'static str) {
    m.set_fallback(move |r: &Value| {
        let msgs = r["messages"].as_array().unwrap();
        let sys = msgs[0]["content"].as_str().unwrap().to_string();
        if sys.contains("Say with one letter") {
            return tops(&[("P", sure), ("N", 1.0 - sure)]);
        }
        if sys.contains("You choose the one control") {
            let l = sys.lines().find(|l| l.ends_with(want)).unwrap();
            return tops(&[(&l[..1], sure), ("n", 1.0 - sure)]);
        }
        if sys.contains("Answer with one word") {
            return tops(&[("done", sure), ("more", 1.0 - sure)]);
        }
        if sys.contains("one step at a time") {
            return MockReply::Text(
                json!({"have": "", "left": "", "next": "none", "on": 0, "text": ""}).to_string(),
            );
        }
        MockReply::ToolCalls(vec![("ui_click".into(), json!({"ref": "e1"}))])
    });
}

struct Ran {
    rep: RequestReport,
    pressed: Vec<String>,
    /// Requests to the model: one letter, the long look, the planner.
    asked: (usize, usize, usize),
    /// Whether the screen was read after the last act.
    read_after: bool,
}

async fn run(said: &str, sure: f64, want: &'static str, letters: Letters) -> Ran {
    let mock = MockExecutor::from_state(MockState {
        running: vec!["Kitchen Clock".into()],
        windows: vec![MockWindow {
            app: "Kitchen Clock".into(),
            title: "Clock".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["Kitchen Clock".into()]),
        ui_tree: Some(CLOCK.into()),
        ..MockState::default()
    });
    // A press leads to another screen.
    mock.set_args_hook(Arc::new(|name: &str, _: &Value, s: &mut MockState| {
        if name == "ui_click" {
            s.ui_tree = Some(AFTER.into());
        }
    }));
    let llm = MockOpenAi::start().await;
    model(&llm, sure, want);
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
    a.set_letters(letters);
    // The sentence over a form (NIGHTFOLL_PARTS) is on beside them, as in the build.
    a.set_parts(true);
    let rep = a.handle(Transcript::from_text(said)).await;
    let r = llm.requests();
    let sys = |r: &Value| {
        r["messages"][0]["content"]
            .as_str()
            .unwrap_or("")
            .to_string()
    };
    let letter = r.iter().filter(|r| r["max_tokens"] == 1).count();
    let long = r
        .iter()
        .filter(|r| r["max_tokens"] != 1 && sys(r).contains("one step at a time"))
        .count();
    let calls: Vec<String> = mock.calls().into_iter().map(|c| c.name).collect();
    let last_act = calls
        .iter()
        .rposition(|n| n.starts_with("browser_") || n == "ui_click" || n == "app_open");
    let read_after = last_act.is_some_and(|i| calls[i..].iter().any(|n| n == "ui_tree"));
    Ran {
        read_after,
        pressed: mock
            .calls()
            .into_iter()
            .filter(|c| c.name == "ui_click")
            .map(|c| c.arguments["ref"].as_str().unwrap_or("?").to_string())
            .collect(),
        asked: (
            letter,
            long,
            r.iter().filter(|r| r.get("tools").is_some()).count(),
        ),
        rep,
    }
}

fn done(m: LetterMode) -> Letters {
    Letters {
        done: m,
        ..Letters::default()
    }
}

fn pick(m: LetterMode) -> Letters {
    Letters {
        pick: m,
        ..Letters::default()
    }
}

const TIMER: &str = "Set a kitchen timer for 4 minutes";

#[tokio::test]
async fn off_no_letter_is_asked() {
    let r = run(TIMER, 0.99, "Refuse everything", Letters::default()).await;
    assert_eq!((r.asked.0, r.asked.1), (0, 1), "{}", r.rep.render());
}

#[tokio::test]
async fn a_sure_letter_saves_the_long_look() {
    let r = run(TIMER, 0.99, "Refuse everything", done(LetterMode::On)).await;
    assert_eq!((r.asked.0, r.asked.1), (1, 0), "{}", r.rep.render());
    assert!(r.rep.rules.iter().any(|x| x == "finish.letter_done"));
    assert_eq!(r.pressed, ["e1"]);
}

#[tokio::test]
async fn an_unsure_letter_and_the_shadow_leave_the_long_look_in_place() {
    for (sure, m) in [(0.8, LetterMode::On), (0.99, LetterMode::Shadow)] {
        let r = run(TIMER, sure, "Refuse everything", done(m)).await;
        assert_eq!((r.asked.0, r.asked.1), (1, 1), "{}", r.rep.render());
        assert!(r
            .rep
            .looks
            .iter()
            .any(|l| l.starts_with("letter done: p 0.")));
        assert!(!r.rep.rules.iter().any(|x| x == "finish.letter_done"));
    }
}

#[tokio::test]
async fn a_sure_pick_presses_without_the_planner_and_the_shadow_only_writes_it_down() {
    let said = "click on the thing that turns it all down";
    let on = run(
        "press the refusal option",
        0.99,
        "Refuse everything",
        pick(LetterMode::On),
    )
    .await;
    assert_eq!(
        on.pressed.first().map(String::as_str),
        Some("e2"),
        "{}",
        on.rep.render()
    );
    assert_eq!(on.asked.2, 0, "the planner was not needed");
    let shadow = run(
        "press the refusal option",
        0.99,
        "Refuse everything",
        pick(LetterMode::Shadow),
    )
    .await;
    assert!(
        shadow
            .rep
            .looks
            .iter()
            .any(|l| l.contains("letter pick: e2")),
        "{:?}",
        shadow.rep.looks
    );
    assert!(shadow.asked.2 >= 1);
    // "it" names nothing: such a request never reaches the letters.
    let it = run(said, 0.99, "Refuse everything", pick(LetterMode::On)).await;
    assert_eq!(it.asked.0, 0);
}

#[tokio::test]
async fn a_pick_that_deletes_unasked_does_not_count() {
    let r = run(
        "press the refusal option",
        0.99,
        "Delete all",
        pick(LetterMode::On),
    )
    .await;
    assert!(!r.pressed.contains(&"e3".to_string()), "{}", r.rep.render());
    assert!(!r.rep.rules.iter().any(|x| x == "letter.pick"));
}

fn enough(m: LetterMode) -> Letters {
    Letters {
        enough: m,
        ..Letters::default()
    }
}

const SITE: &str = "open Chrome and go to youtube.com";

#[tokio::test]
async fn what_the_rules_know_to_be_over_is_not_looked_after() {
    let off = run(SITE, 0.99, "Refuse everything", Letters::default()).await;
    assert_eq!(off.asked, (0, 1, 0), "{}", off.rep.render());
    let on = run(SITE, 0.99, "Refuse everything", enough(LetterMode::On)).await;
    assert_eq!(on.asked, (0, 0, 0), "{}", on.rep.render());
    assert!(on.rep.rules.iter().any(|x| x == "finish.enough"));
    assert_eq!(on.rep.message, off.rep.message);
    // Only the model is left out: the page that was opened is still waited for and read.
    assert!(on.read_after, "{:?}", on.rep.render());
    let shadow = run(SITE, 0.99, "Refuse everything", enough(LetterMode::Shadow)).await;
    assert_eq!(shadow.asked, off.asked);
    assert!(shadow.rep.looks.iter().any(|l| l == "enough: whole"));
    assert_eq!(shadow.rep.rules, off.rep.rules);
}

#[tokio::test]
async fn a_form_is_looked_after_whatever_the_rules_say() {
    let r = run(TIMER, 0.99, "Refuse everything", enough(LetterMode::On)).await;
    assert_eq!((r.asked.0, r.asked.1), (0, 1), "{}", r.rep.render());
    assert!(!r.rep.rules.iter().any(|x| x == "finish.enough"));
}
