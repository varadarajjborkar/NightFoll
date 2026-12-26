//! A multi-step task through the agent: a ledger, every step checked on the screen, one replan
//! with the failure in the prompt, a stop that says where, and the evidence log. A mock machine
//! plays a small editor (open, type, save sheet) through the executor hook.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply, MockState, MockWindow};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport};
use serde_json::{json, Value};
use std::sync::Arc;

const FINDER: &str = "e1 Window \"Finder\" @0,0,900,700";

fn editor_tree(title: &str, text: &str, sheet: bool) -> String {
    let mut t = format!(
        "e1 Window \"{title}\" @0,0,900,700\n e2 TextArea \"Text\" =\"{text}\" @20,40,860,600 [focused]"
    );
    if sheet {
        t.push_str("\n e3 Sheet \"Save\" @300,300,400,200\n  e4 Button \"Save\" @320,450,80,30\n  e5 Button \"Cancel\" @420,450,80,30");
    }
    t
}

/// A machine with a text editor that opens, takes typing, shows a save sheet on cmd+s and saves
/// when the sheet's Save button is clicked.
fn machine(save_works: bool) -> MockExecutor {
    machine_with(save_works, false)
}

/// `eat_first_typing`: the first `ui_type` reaches nothing (focus was elsewhere).
fn machine_with(save_works: bool, eat_first_typing: bool) -> MockExecutor {
    let mock = MockExecutor::from_state(MockState {
        running: vec!["Finder".into()],
        installed: Some(vec!["TextEdit".into(), "Finder".into()]),
        ui_tree: Some(FINDER.into()),
        front_window_title: Some("Finder".into()),
        windows: vec![MockWindow {
            app: "Finder".into(),
            title: "Finder".into(),
            focused: true,
            ..MockWindow::default()
        }],
        ..MockState::default()
    });
    let text = Arc::new(std::sync::Mutex::new(String::new()));
    let sheet = Arc::new(std::sync::Mutex::new(false));
    let saved = Arc::new(std::sync::Mutex::new(false));
    let typings = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    mock.set_args_hook(Arc::new(move |tool, args, s: &mut MockState| {
        let mut txt = text.lock().unwrap();
        let mut sh = sheet.lock().unwrap();
        let mut sv = saved.lock().unwrap();
        let set = |s: &mut MockState, title: &str, t: &str, sheet: bool| {
            s.front_window_title = Some(title.into());
            s.ui_tree = Some(editor_tree(title, t, sheet));
            s.windows = vec![MockWindow {
                app: "TextEdit".into(),
                title: title.into(),
                focused: true,
                ..MockWindow::default()
            }];
        };
        match tool {
            "app_open" if args["app"] == "TextEdit" => {
                s.running = vec!["TextEdit".into(), "Finder".into()];
                set(s, "Untitled", "", false);
            }
            "ui_type"
                if eat_first_typing
                    && typings.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 => {}
            "ui_type" => {
                txt.push_str(args["text"].as_str().unwrap_or(""));
                let title = if *sv {
                    "Untitled.txt \u{2014} Edited"
                } else {
                    "Untitled \u{2014} Edited"
                };
                set(s, title, &txt, false);
            }
            "ui_key" if args["chord"] == "cmd+s" => {
                if save_works {
                    *sh = true;
                    set(s, "Untitled \u{2014} Edited", &txt, true);
                }
            }
            "ui_click" if *sh && args["ref"] == "e4" => {
                *sh = false;
                *sv = true;
                set(s, "Untitled.txt", &txt, false);
            }
            _ => {}
        }
    }));
    mock
}

async fn agent(mock: MockExecutor, model: &MockOpenAi) -> Agent {
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.planner.host.base_url = model.base_url();
    cfg.planner.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 3000;
    cfg.safety.floor.click_pacing_ms = 0;
    cfg.perception.settle_ms = 10;
    cfg.perception.start_wait_ms = 10;
    cfg.perception.launch_wait_ms = 10;
    cfg.perception.settle_cap_ms = 50;
    cfg.chains.settle_ms = 1;
    cfg.fastpath.enabled = false;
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

/// The model of a small editor session: what to call depends on the step the prompt says is in
/// hand, never on how many times the model was asked.
fn editor_model(req: &Value, text: &str, save_clicks: bool) -> MockReply {
    let user = req["messages"]
        .as_array()
        .and_then(|m| m.iter().rev().find(|x| x["role"] == "user"))
        .and_then(|x| x["content"].as_str())
        .unwrap_or("");
    let call = |n: &str, a: Value| MockReply::ToolCalls(vec![(n.to_string(), a)]);
    if user.contains("now 1 of") {
        call("app_open", json!({"app": "TextEdit"}))
    } else if user.contains("now 2 of") {
        call("ui_type", json!({"text": text}))
    } else if user.contains("now 3 of") && user.contains("last try failed") && save_clicks {
        call("ui_click", json!({"ref": "e4"}))
    } else {
        call("ui_key", json!({"chord": "cmd+s"}))
    }
}

fn user_messages(model: &MockOpenAi) -> Vec<String> {
    model
        .requests()
        .iter()
        .filter_map(|r| {
            r["messages"].as_array().and_then(|m| {
                m.iter()
                    .rev()
                    .find(|x| x["role"] == "user")
                    .and_then(|x| x["content"].as_str().map(str::to_string))
            })
        })
        .collect()
}

#[tokio::test]
async fn a_task_is_checked_step_by_step_and_the_planner_sees_the_task_block() {
    let mock = machine(true);
    let model = MockOpenAi::start().await;
    model.set_fallback(|r| editor_model(r, "buy milk", false));
    let a = agent(mock.clone(), &model).await;
    let r = say(&a, "open TextEdit, type buy milk, save it").await;
    let log = r.task.clone().unwrap_or_default();
    assert!(
        r.message.starts_with("Done, all 3 steps"),
        "{} {log}",
        r.message
    );
    assert!(
        log.contains("step 3/3 [done]") && log.contains("evidence:"),
        "{log}"
    );
    // the save sheet a save step brings up is answered with its own Save button
    assert!(log.contains("answered with its Save button"), "{log}");
    assert!(r.succeeded(), "{}", r.render());
    // the planner saw the ledger: the goal, the done steps with evidence, the step in hand
    let msgs = user_messages(&model);
    let third = msgs
        .iter()
        .find(|m| m.contains("now 3 of 3"))
        .expect("task block");
    assert!(
        third.contains("done 1:") && third.contains("done 2:"),
        "{third}"
    );
    assert!(third.contains("save it"), "{third}");
}

#[tokio::test]
async fn a_failed_step_is_planned_again_once_with_the_failure_in_the_prompt() {
    // the first typing goes nowhere; the second try, told why, lands
    let mock = machine_with(true, true);
    let model = MockOpenAi::start().await;
    model.set_fallback(|r| editor_model(r, "buy milk", false));
    let a = agent(mock.clone(), &model).await;
    let r = say(&a, "open TextEdit, type buy milk, save it").await;
    let log = r.task.clone().unwrap_or_default();
    assert!(
        r.message.starts_with("Done, all 3 steps"),
        "{} {log}",
        r.message
    );
    assert!(log.contains("replanned after"), "{log}");
    let msgs = user_messages(&model);
    assert!(
        msgs.iter().any(|m| m.contains("last try failed")),
        "{msgs:?}"
    );
    // one try that went nowhere and one replan: never a third
    assert_eq!(mock.state().typed, ["buy milk", "buy milk"], "{log}");
}

#[tokio::test]
async fn a_step_that_keeps_failing_stops_the_task_and_says_where() {
    let mock = machine(false);
    let model = MockOpenAi::start().await;
    // save is pressed again and again but the sheet never opens
    model.set_fallback(|r| editor_model(r, "hi", false));
    let a = agent(mock.clone(), &model).await;
    let r = say(&a, "open TextEdit, type hi, save it, close it").await;
    assert!(
        r.message.starts_with("Stopped at step 3 of 4 (save it):"),
        "{} {}",
        r.message,
        r.task.clone().unwrap_or_default()
    );
    assert!(
        r.message
            .contains("Done so far: open TextEdit, typed \"hi\"."),
        "{}",
        r.message
    );
    assert!(!r.succeeded());
    let log = r.task.unwrap_or_default();
    assert!(log.contains("step 4/4 [skipped]"), "{log}");
    // nothing after the stop ran
    assert!(mock.calls().iter().all(|c| c.name != "window_close"));
    let _: Option<Value> = None;
}

#[tokio::test]
async fn a_stop_word_cancels_a_running_task_and_another_request_waits_for_it() {
    let mock = machine(true);
    let model = MockOpenAi::start().await;
    model.set_delay(std::time::Duration::from_millis(300));
    model.set_fallback(|r| editor_model(r, "hi", true));
    let a = Arc::new(agent(mock.clone(), &model).await);
    let a2 = a.clone();
    let task = tokio::spawn(async move { say(&a2, "open TextEdit, type hi, save it").await });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(a.task_active());
    let queued = a
        .hear_during_task("until you do that, open Comet and play the video")
        .unwrap();
    assert!(
        queued.starts_with("Queued: \"open Comet and play the video\""),
        "{queued}"
    );
    let said = a.hear_during_task("stop").unwrap();
    assert!(said.contains("stopping"), "{said}");
    let r = task.await.unwrap();
    assert!(!r.succeeded(), "{}", r.render());
    assert!(!a.task_active());
    // the queued request is handed back to run after, and not run in between
    assert_eq!(a.take_queued(), ["open Comet and play the video"]);
    assert!(a.hear_during_task("stop").is_none());
}

/// The looks after the steps of a task whose last one is a press, as the model read them.
async fn looks_of_a_task(checklist: bool) -> Vec<String> {
    let mock = machine(true);
    let model = MockOpenAi::start().await;
    model.set_fallback(|r| {
        let sys = r["messages"][0]["content"].as_str().unwrap_or("");
        if sys.contains("one step at a time") {
            return MockReply::Text(
                json!({"have": "", "left": "", "next": "none", "on": 0, "text": ""}).to_string(),
            );
        }
        let user = r["messages"].to_string();
        if user.contains("now 3 of") {
            return MockReply::ToolCalls(vec![("ui_click".into(), json!({"ref": "e2"}))]);
        }
        editor_model(r, "buy milk", false)
    });
    let mut a = agent(mock, &model).await;
    a.set_finish_requests(true);
    a.set_checklist(checklist);
    say(&a, "open TextEdit, type buy milk, set the margin to wide").await;
    user_messages(&model)
        .into_iter()
        .filter(|m| m.starts_with("They asked:"))
        .collect()
}

#[tokio::test]
async fn the_look_after_a_step_sees_the_list_only_when_it_is_told_to() {
    let with = looks_of_a_task(true).await;
    assert!(!with.is_empty(), "no look was taken");
    for m in &with {
        assert!(m.contains("Do only the line \"now\""), "{m}");
        assert!(m.contains("of 3: "), "{m}");
    }
    for m in looks_of_a_task(false).await {
        assert!(!m.contains("Do only the line"), "{m}");
    }
}
