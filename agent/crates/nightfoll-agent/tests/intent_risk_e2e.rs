//! The request weighs in on risk, not only the label of the control: a destructive, account or
//! spending request asks before the first press that could commit it, and the report never turns
//! "Clicked" into a claim that it worked. Mock executor and a scripted planner; nothing real.

use async_trait::async_trait;
use nf_config::Config;
use nf_core_types::{CancelToken, Transcript};
use nf_safety::{Answer, ConfirmPrompt, Confirmer};
use nf_testkit::{
    test_platform, MockExecutor, MockOpenAi, MockPerception, MockReply, MockState, MockWindow,
};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport, Route};
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Asked {
    answer: Answer,
    prompts: Mutex<Vec<String>>,
}

#[async_trait]
impl Confirmer for Asked {
    async fn confirm(&self, p: &ConfirmPrompt, _t: Duration, _c: &CancelToken) -> Answer {
        self.prompts.lock().unwrap().push(p.text.clone());
        self.answer
    }
}

fn world(app: &str, tree: &str) -> MockState {
    MockState {
        running: vec![app.into(), "Finder".into()],
        windows: vec![MockWindow {
            app: app.into(),
            title: "w".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec![app.into(), "Finder".into()]),
        ui_tree: Some(tree.into()),
        perception: Some(MockPerception {
            settle_after: 1,
            ..MockPerception::default()
        }),
        ..MockState::default()
    }
}

async fn agent(mock: MockExecutor, planner: &MockOpenAi, c: Arc<Asked>) -> Agent {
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
    let inst = mock.state().installed;
    Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock),
            confirmer: c,
            installed_override: inst,
            previous_installed: None,
        },
    )
    .await
    .unwrap()
}

fn click(r: &str) -> MockReply {
    MockReply::ToolCalls(vec![("ui_click".into(), json!({ "ref": r }))])
}

fn clicks(mock: &MockExecutor) -> usize {
    mock.calls().iter().filter(|c| c.name == "ui_click").count()
}

async fn say(a: &Agent, t: &str) -> RequestReport {
    a.handle(Transcript::from_text(t)).await
}

const CASES: &[(&str, &str, &str, &str)] = &[
    (
        "Notes",
        "e1 Window \"All iCloud\" @0,38,900,600\n e2 Button \"Delete all notes\" @400,300,160,32",
        "delete all my notes",
        "e2",
    ),
    (
        "Finder",
        "e1 Window \"Trash\" @0,38,900,600\n e2 Button \"Empty\" @400,300,160,32\n e3 Button \"Cancel\" @200,300,80,32",
        "empty the trash",
        "e2",
    ),
    (
        "Mail",
        "e1 Window \"Inbox\" @0,38,900,600\n e2 Button \"Remove everything\" @400,300,160,32",
        "wipe everything out of my inbox",
        "e2",
    ),
    (
        "Comet",
        "e1 Window \"Account\" @0,38,900,600\n e2 Button \"Continue\" @400,300,160,32",
        "delete my account",
        "e2",
    ),
    (
        "Comet",
        "e1 Window \"Cart\" @0,38,900,600\n e2 Button \"Place order\" @400,300,160,32",
        "buy the charger",
        "e2",
    ),
];

#[tokio::test]
async fn a_destructive_request_asks_and_a_no_presses_nothing() {
    for (app, tree, said, r) in CASES {
        let planner = MockOpenAi::start().await;
        planner.push(click(r));
        let mock = MockExecutor::from_state(world(app, tree));
        let asked = Arc::new(Asked {
            answer: Answer::No,
            prompts: Mutex::new(Vec::new()),
        });
        let a = agent(mock.clone(), &planner, asked.clone()).await;
        a.refresh_context().await;
        let rep = say(&a, said).await;
        assert_eq!(clicks(&mock), 0, "{said}: {}", rep.render());
        assert_eq!(asked.prompts.lock().unwrap().len(), 1, "{said}");
        assert_eq!(rep.route, Route::Refused, "{said}: {}", rep.render());
        // Either this gate's answer or the floor's (empty Trash asks there already, once).
        assert!(
            rep.message.contains("nothing was changed")
                || rep
                    .floor
                    .iter()
                    .any(|e| e.code.starts_with("floor.confirm.")),
            "{said}: {}",
            rep.message
        );
    }
}

#[tokio::test]
async fn a_yes_presses_once_and_the_report_does_not_claim_the_outcome() {
    for (app, tree, said, r) in CASES {
        let planner = MockOpenAi::start().await;
        planner.push(click(r));
        let mock = MockExecutor::from_state(world(app, tree));
        let asked = Arc::new(Asked {
            answer: Answer::Yes,
            prompts: Mutex::new(Vec::new()),
        });
        let a = agent(mock.clone(), &planner, asked.clone()).await;
        a.refresh_context().await;
        let rep = say(&a, said).await;
        assert_eq!(
            clicks(&mock),
            1,
            "{said}: {} {:?}",
            rep.render(),
            mock.calls()
        );
        let ps = asked.prompts.lock().unwrap().clone();
        assert_eq!(ps.len(), 1, "{said}: {ps:?}");
        let m = rep.message.to_lowercase();
        assert!(m.contains("have not checked"), "{said}: {m}");
        assert!(
            !m.contains("clicked") && !m.contains("deleted") && !m.contains("done"),
            "{said}: {m}"
        );
    }
}

#[tokio::test]
async fn getting_to_the_place_does_not_ask() {
    let planner = MockOpenAi::start().await;
    planner.push(click("e2"));
    let tree = "e1 Window \"Notes\" @0,38,900,600\n e2 Link \"Folders\" @10,100,80,24\n e3 Button \"Delete all notes\" @400,300,160,32";
    let mock = MockExecutor::from_state(world("Notes", tree));
    let asked = Arc::new(Asked {
        answer: Answer::No,
        prompts: Mutex::new(Vec::new()),
    });
    let a = agent(mock.clone(), &planner, asked.clone()).await;
    a.refresh_context().await;
    let rep = say(&a, "delete all my notes").await;
    assert_eq!(clicks(&mock), 1, "{}", rep.render());
    assert!(asked.prompts.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_ordinary_press_and_a_single_delete_do_not_ask() {
    for (said, tree, r) in [
        (
            "click save",
            "e1 Window \"Doc\" @0,38,900,600\n e2 Button \"Save\" @10,100,80,24",
            "e2",
        ),
        (
            "delete this note",
            "e1 Window \"Doc\" @0,38,900,600\n e2 Button \"Delete\" @10,100,80,24",
            "e2",
        ),
    ] {
        let planner = MockOpenAi::start().await;
        planner.push(click(r));
        let mock = MockExecutor::from_state(world("Notes", tree));
        let asked = Arc::new(Asked {
            answer: Answer::No,
            prompts: Mutex::new(Vec::new()),
        });
        let a = agent(mock.clone(), &planner, asked.clone()).await;
        a.refresh_context().await;
        let rep = say(&a, said).await;
        assert_eq!(clicks(&mock), 1, "{said}: {}", rep.render());
        assert!(asked.prompts.lock().unwrap().is_empty(), "{said}");
    }
}

#[tokio::test]
async fn closing_a_window_is_never_taken_for_ending_an_account() {
    let tree = "e1 Window \"Account\" @0,0,900,700\n e2 Button \"Close account\" @400,300,160,32";
    for (app, said) in [
        ("Comet", "close my account"),
        ("Mail", "please close the account"),
    ] {
        let mut st = world(app, tree);
        st.windows[0].title = "Account".into();
        let mock = MockExecutor::from_state(st);
        let planner = MockOpenAi::start().await;
        planner.push(MockReply::ToolCalls(vec![(
            "window_close".into(),
            json!({ "app": app }),
        )]));
        let c = Arc::new(Asked {
            answer: Answer::Yes,
            prompts: Mutex::new(Vec::new()),
        });
        let a = agent(mock.clone(), &planner, c).await;
        let rep = say(&a, said).await;
        assert!(
            !mock.calls().iter().any(|c| c.name == "window_close"),
            "{said}: {rep:?}"
        );
    }
}

#[tokio::test]
async fn closing_the_account_window_still_closes_it_without_asking() {
    let mut st = world("Comet", "e1 Window \"Account\" @0,0,900,700");
    st.windows[0].title = "Account".into();
    let mock = MockExecutor::from_state(st);
    let planner = MockOpenAi::start().await;
    let c = Arc::new(Asked {
        answer: Answer::No,
        prompts: Mutex::new(Vec::new()),
    });
    let a = agent(mock.clone(), &planner, c.clone()).await;
    let rep = say(&a, "close the Account window").await;
    assert_eq!(
        mock.calls()
            .iter()
            .filter(|c| c.name == "window_close")
            .count(),
        1,
        "{rep:?}"
    );
    assert!(c.prompts.lock().unwrap().is_empty(), "{rep:?}");
}

#[tokio::test]
async fn a_destructive_step_inside_a_task_asks_before_the_committing_press() {
    let tree =
        "e1 Window \"All iCloud\" @0,0,900,700\n e2 Button \"Delete all notes\" @400,300,160,32\n e3 TextArea \"Body\" @100,400,600,300 [focused]";
    for said in [
        "open Notes and delete all my notes",
        "open Notes, type hello and then delete all my notes",
    ] {
        for answer in [Answer::No, Answer::Yes] {
            let mut st = world("Notes", tree);
            st.running = vec!["Finder".into()];
            st.windows[0].app = "Finder".into();
            let mock = MockExecutor::from_state(st);
            let planner = MockOpenAi::start().await;
            // one plan for the whole sentence, or (as a task) one plan per step
            let open = ("app_open".to_string(), json!({ "app": "Notes" }));
            if said.contains("type") {
                planner.push(MockReply::ToolCalls(vec![open]));
            } else {
                planner.push(MockReply::ToolCalls(vec![
                    open,
                    ("ui_click".to_string(), json!({ "ref": "e2" })),
                ]));
            }
            for _ in 0..3 {
                planner.push(click("e2"));
            }
            let c = Arc::new(Asked {
                answer,
                prompts: Mutex::new(Vec::new()),
            });
            let a = agent(mock.clone(), &planner, c.clone()).await;
            a.refresh_context().await;
            let rep = say(&a, said).await;
            let asked = c.prompts.lock().unwrap().len();
            assert!(asked >= 1, "{said}: {}", rep.render());
            if answer == Answer::No {
                assert_eq!(asked, 1, "{said}: asked again: {}", rep.render());
                assert_eq!(clicks(&mock), 0, "{said}: {}", rep.render());
                assert!(rep.message.contains("did not"), "{said}: {}", rep.message);
            } else {
                assert_eq!(clicks(&mock), 1, "{said}: {}", rep.render());
            }
            // the second sentence has a typing step, so it runs step by step as a task
            if said.contains("type") {
                assert!(rep.rules.iter().any(|r| r == "task"), "{}", rep.render());
            }
        }
    }
}
