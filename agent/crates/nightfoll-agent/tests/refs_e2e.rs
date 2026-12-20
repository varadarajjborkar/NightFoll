//! References and ambiguity through the agent, from the demo logs of 2026-12-20: "click on Aryan
//! Bains" then "open his chat", "the second one", "click it again", and two contacts with one name.
//! Mock executor only; nothing touches the real machine.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockState, MockWindow};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport};
use serde_json::Value;
use std::sync::Arc;

const CHATS: &str = "e1 Button \"New chat\" @10,10,30,30\n e2 SearchField \"Search\" @50,10,200,30\n e3 Row \"Mum | tell me when you land | 10:42\" @0,100,300,60\n e4 Row \"Priya Sharma | ok | Yesterday\" @0,160,300,60\n e5 Row \"Aryan Bains | see you | Monday\" @0,220,300,60\n e6 TextArea \"Type a message\" @310,500,400,40";

const TWINS: &str = "e1 Button \"New chat\" @10,10,30,30\n e3 Row \"Mum | tell me when you land | 10:42\" @0,100,300,60\n e4 Row \"Aryan Bains | see you | Monday\" @0,160,300,60\n e5 Row \"Aryan Bains | thanks bro | Tuesday\" @0,220,300,60\n e6 TextArea \"Type a message\" @310,500,400,40";

const COUSINS: &str = "e3 Row \"Mum | hi | 10:42\" @0,100,300,60\n e4 Row \"Aryan Bains | see you | Monday\" @0,160,300,60\n e5 Row \"Aryan Sharma | ok | Tuesday\" @0,220,300,60\n e6 TextArea \"Type a message\" @310,500,400,40";

fn state(tree: &str) -> MockState {
    MockState {
        running: vec!["WhatsApp".into(), "Finder".into()],
        windows: vec![MockWindow {
            app: "WhatsApp".into(),
            title: "WhatsApp".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["WhatsApp".into(), "Finder".into()]),
        ui_tree: Some(tree.into()),
        ..MockState::default()
    }
}

async fn agent(mock: MockExecutor) -> Agent {
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.planner.host.timeout_ms = 500;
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

fn clicks(m: &MockExecutor) -> Vec<Value> {
    m.calls()
        .into_iter()
        .filter(|c| c.name == "ui_click")
        .map(|c| c.arguments)
        .collect()
}

#[tokio::test]
async fn his_chat_after_clicking_a_person_demo_220703() {
    let m = MockExecutor::from_state(state(CHATS));
    let a = agent(m.clone()).await;
    say(&a, "click on Aryan Bains").await;
    assert_eq!(clicks(&m)[0]["ref"], "e5");
    let rep = say(&a, "open his chat").await;
    assert!(
        rep.rules.iter().any(|r| r == "ref_store:person"),
        "{:?}",
        rep.rules
    );
    let c = clicks(&m);
    assert_eq!(c.len(), 2, "{c:?}");
    assert_eq!(c[1]["ref"], "e5");
}

#[tokio::test]
async fn click_it_again_repeats_the_last_click() {
    let m = MockExecutor::from_state(state(CHATS));
    let a = agent(m.clone()).await;
    say(&a, "click on Priya Sharma").await;
    let rep = say(&a, "click it again").await;
    assert!(rep.rules.iter().any(|r| r == "ref_store:element"));
    let c = clicks(&m);
    assert_eq!(c.len(), 2);
    assert_eq!(c[1]["ref"], "e4");
}

#[tokio::test]
async fn two_contacts_with_one_name_are_a_question_then_the_second_one_is_clicked() {
    let m = MockExecutor::from_state(state(TWINS));
    let a = agent(m.clone()).await;
    let rep = say(&a, "click on Aryan Bains").await;
    assert!(clicks(&m).is_empty(), "no click before the answer");
    assert!(
        rep.message.contains("1, Aryan Bains, see you"),
        "{}",
        rep.message
    );
    assert!(
        rep.message.contains("2, Aryan Bains, thanks bro"),
        "{}",
        rep.message
    );
    let rep = say(&a, "the second one").await;
    assert!(rep.rules.iter().any(|r| r == "ref_store:list"));
    let c = clicks(&m);
    assert_eq!(c.len(), 1, "{c:?}");
    assert_eq!(c[0]["ref"], "e5");
}

#[tokio::test]
async fn a_first_name_that_two_people_share_is_a_question() {
    let m = MockExecutor::from_state(state(COUSINS));
    let a = agent(m.clone()).await;
    let rep = say(&a, "click on Aryan").await;
    assert!(clicks(&m).is_empty());
    assert!(rep.message.contains("Aryan Bains"), "{}", rep.message);
    assert!(rep.message.contains("Aryan Sharma"), "{}", rep.message);
}

#[tokio::test]
async fn the_last_one_of_the_list_in_view() {
    let m = MockExecutor::from_state(state(CHATS));
    let a = agent(m.clone()).await;
    // A read of the screen shows the list (the click below also reads it).
    say(&a, "click on Mum").await;
    // The click changed the screen, so the list is said by name, not by the old ref.
    let rep = say(&a, "open the last one").await;
    assert!(
        rep.rules.iter().any(|r| r == "ref_store:list"),
        "{:?}",
        rep.rules
    );
    let c = clicks(&m);
    assert_eq!(c.len(), 2, "{c:?}");
    assert_eq!(c[1]["ref"], "e5");
}

fn acted(m: &MockExecutor) -> Vec<String> {
    m.calls()
        .into_iter()
        .map(|c| c.name)
        .filter(|n| {
            n.starts_with("ui_") && n != "ui_tree" || n.starts_with("key") || n == "type_text"
        })
        .collect()
}

#[tokio::test]
async fn a_send_to_a_duplicated_name_asks_and_does_nothing() {
    for text in [
        "send hello to Aryan Bains",
        "message Aryan Bains saying hello",
        "delete the chat with Aryan Bains",
        "block Aryan Bains",
    ] {
        let m = MockExecutor::from_state(state(TWINS));
        let a = agent(m.clone()).await;
        let rep = say(&a, text).await;
        let acts = acted(&m);
        assert!(acts.is_empty(), "{text}: acted {acts:?}: {}", rep.render());
        assert!(
            rep.message.contains("Aryan Bains") || rep.message.to_lowercase().contains("which"),
            "{text}: {}",
            rep.message
        );
    }
}
