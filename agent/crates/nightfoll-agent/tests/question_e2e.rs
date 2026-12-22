//! A question put to the agent gets an answer read from the window, or a plain "not there", and
//! never an action. Talk meant for someone else gets neither. Mock machine and scripted model.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply, MockState, MockWindow};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport, Route};
use std::sync::Arc;

const BILL: &str = "e1 StaticText \"Total due\" @100,100,200,24\n e2 StaticText \"Rs 12,450\" @320,100,200,24\n e3 StaticText \"Due date\" @100,140,200,24\n e4 StaticText \"14 January\" @320,140,200,24\n e5 Button \"Pay now\" @100,300,120,40";

async fn ask(said: &str, model: serde_json::Value) -> (RequestReport, Vec<String>, String) {
    let state = MockState {
        running: vec!["Utility Desk".into(), "Finder".into()],
        windows: vec![MockWindow {
            app: "Utility Desk".into(),
            title: "Bill".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["Utility Desk".into(), "Finder".into()]),
        ui_tree: Some(BILL.into()),
        ..MockState::default()
    };
    let mock = MockExecutor::from_state(state);
    let llm = MockOpenAi::start().await;
    llm.push(MockReply::Text(model.to_string()));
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
    a.set_answer_questions(true);
    let r = a.handle(Transcript::from_text(said)).await;
    let changing = mock
        .calls()
        .into_iter()
        .map(|c| c.name)
        .filter(|n| {
            [
                "ui_click",
                "ui_key",
                "ui_type",
                "ui_scroll",
                "app_open",
                "browser_open_url",
            ]
            .contains(&n.as_str())
        })
        .collect();
    let sent = llm
        .requests()
        .iter()
        .map(|r| r.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    (r, changing, sent)
}

#[tokio::test]
async fn a_question_is_answered_from_the_window_and_nothing_is_pressed() {
    let (r, changing, sent) = ask(
        "Uh, when is it, when is it due?",
        serde_json::json!({"meant_for": "assistant", "evidence": "Due date | 14 January", "reply": "It is due on 14 January."}),
    )
    .await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert_eq!(r.reply.as_deref(), Some("It is due on 14 January."));
    assert!(changing.is_empty(), "{changing:?}");
    // The model saw the name next to its value.
    assert!(sent.contains("Due date | 14 January"), "{sent}");
}

#[tokio::test]
async fn an_invented_answer_is_never_said() {
    for reply in ["It is Rs 21,450.", "It is due in March."] {
        let (r, changing, _) = ask(
            "What's the amount on this bill?",
            serde_json::json!({"meant_for": "assistant", "evidence": "Total due | Rs 12,450", "reply": reply}),
        )
        .await;
        assert_eq!(
            r.reply.as_deref(),
            Some("I don't see that on the screen."),
            "{}",
            r.render()
        );
        assert!(changing.is_empty(), "{changing:?}");
    }
}

#[tokio::test]
async fn a_question_for_someone_else_gets_no_answer() {
    let (r, changing, _) = ask(
        "Isn't that the song from the wedding, Nisha?",
        serde_json::json!({"meant_for": "person", "evidence": "", "reply": ""}),
    )
    .await;
    assert_eq!(r.route, Route::Ignored, "{}", r.render());
    assert!(changing.is_empty(), "{changing:?}");
}
