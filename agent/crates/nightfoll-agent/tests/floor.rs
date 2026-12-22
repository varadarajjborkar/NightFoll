//! The action-time safety floor against the mock executor and the mock model. Nothing here
//! touches the real machine: no input is posted, no window is opened.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{spawn_abort_watch, Answer, FixedConfirmer, ScriptedInput};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, FloorAction, RequestReport, Route};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

async fn agent(
    mock: MockExecutor,
    model: &MockOpenAi,
    answer: Answer,
    tweak: impl FnOnce(&mut Config),
) -> Agent {
    let mut cfg = Config::default();
    cfg.pointer.guard_planner_points = false;
    cfg.telemetry.enabled = false;
    cfg.planner.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 3000;
    // these tests are about the planner's pointer calls; "drag X to Y" has its own route
    cfg.board.drag = false;
    cfg.planner.host.base_url = model.base_url();
    // keep the other rules quiet unless a test is about them
    cfg.safety.floor.click_pacing_ms = 0;
    tweak(&mut cfg);
    Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock),
            confirmer: Arc::new(FixedConfirmer(answer)),
            installed_override: None,
            previous_installed: None,
        },
    )
    .await
    .unwrap()
}

async fn say(a: &Agent, text: &str) -> RequestReport {
    a.handle(Transcript::from_text(text)).await
}

fn plan(model: &MockOpenAi, calls: Vec<(&str, Value)>) {
    model.push(MockReply::ToolCalls(
        calls.into_iter().map(|(n, a)| (n.to_string(), a)).collect(),
    ));
}

fn codes(r: &RequestReport) -> Vec<(String, FloorAction)> {
    r.floor
        .iter()
        .map(|e| (e.code.clone(), e.action.clone()))
        .collect()
}

/// The rule codes of a report: they are logged, and the reply says the reason in words.
fn said_why(r: &RequestReport) -> String {
    r.floor
        .iter()
        .map(|e| e.code.clone())
        .collect::<Vec<_>>()
        .join(" ")
}

#[tokio::test]
async fn secure_field_refuses_typing_and_never_logs_the_text() {
    let model = MockOpenAi::start().await;
    plan(&model, vec![("ui_type", json!({"text": "hunter2"}))]);
    let mock = MockExecutor::new();
    mock.with_state(|s| s.focused_secure = true);
    let a = agent(mock.clone(), &model, Answer::No, |_| {}).await;
    let r = say(&a, "put the word hunter2 into that box for me").await;
    assert_eq!(r.route, Route::Refused, "{}", r.render());
    assert!(said_why(&r).contains("floor.secure_field"), "{}", r.message);
    assert!(mock.state().typed.is_empty());
    assert_eq!(
        codes(&r),
        vec![("floor.secure_field".into(), FloorAction::Refused)]
    );
    let all = serde_json::to_string(&r).unwrap() + &r.render();
    assert!(!all.contains("hunter2"), "typed text leaked: {all}");
    // the executor was told "not allowed"
    assert_eq!(
        mock.metas()[mock.metas().len() - 1]["nightfoll/allow_secure"],
        false
    );
}

#[tokio::test]
async fn secure_field_allows_an_explicit_password_request() {
    let model = MockOpenAi::start().await;
    plan(&model, vec![("ui_type", json!({"text": "hunter2"}))]);
    let mock = MockExecutor::new();
    mock.with_state(|s| s.focused_secure = true);
    let a = agent(mock.clone(), &model, Answer::No, |_| {}).await;
    let r = say(&a, "enter my password hunter2 in the box").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(mock.state().typed, vec!["hunter2".to_string()]);
    let all = serde_json::to_string(&r).unwrap() + &r.render();
    assert!(!all.contains("hunter2"), "typed text leaked: {all}");
    assert_eq!(mock.metas().last().unwrap()["nightfoll/allow_secure"], true);
}

#[tokio::test]
async fn ordinary_typing_is_untouched_and_readable() {
    let model = MockOpenAi::start().await;
    plan(&model, vec![("ui_type", json!({"text": "hello there"}))]);
    let mock = MockExecutor::new();
    let a = agent(mock.clone(), &model, Answer::No, |_| {}).await;
    let r = say(&a, "write hello there into the document please").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(mock.state().typed, vec!["hello there".to_string()]);
    assert!(r.render().contains("hello there"));
}

#[tokio::test]
async fn drift_rereads_the_context_and_replans_once() {
    let model = MockOpenAi::start().await;
    plan(&model, vec![("ui_click", json!({"x": 100, "y": 100}))]);
    plan(&model, vec![("ui_click", json!({"x": 200, "y": 200}))]);
    let mock = MockExecutor::new();
    // the second app_list_running is the floor's probe: someone switched to Slack meanwhile
    mock.set_hook(Arc::new(|name, n, s| {
        if name == "app_list_running" && n == 1 {
            s.running.retain(|r| r != "Slack");
            s.running.insert(0, "Slack".into());
        }
    }));
    let a = agent(mock.clone(), &model, Answer::No, |_| {}).await;
    let r = say(&a, "press the button under the cursor for me").await;
    assert!(r.replanned, "{}", r.render());
    assert_eq!(model.requests().len(), 2);
    assert_eq!(
        codes(&r),
        vec![("floor.target_drift".into(), FloorAction::Replanned)],
        "{}",
        r.render()
    );
    // exactly one click, at the replanned point, after the re-read
    assert_eq!(
        mock.state().gestures,
        vec!["click 200,200 mods= hold=0".to_string()]
    );
    // the planner was told why the first call did not run
    let second = model.requests()[1].to_string();
    assert!(second.contains("floor.target_drift"), "{second}");
    assert!(second.contains("Slack"), "{second}");
}

#[tokio::test]
async fn a_second_drift_is_refused_not_replanned_again() {
    let model = MockOpenAi::start().await;
    model
        .set_fallback(|_| MockReply::ToolCalls(vec![("ui_click".into(), json!({"x": 5, "y": 5}))]));
    let mock = MockExecutor::new();
    // every probe sees a different front app
    mock.set_hook(Arc::new(|name, n, s| {
        if name == "app_list_running" && n >= 1 {
            let pick = if n % 2 == 1 { "Slack" } else { "Safari" };
            s.running.retain(|r| r != pick);
            s.running.insert(0, pick.to_string());
        }
    }));
    let a = agent(mock.clone(), &model, Answer::No, |_| {}).await;
    let r = say(&a, "press the button under the cursor for me").await;
    assert!(mock.state().gestures.is_empty(), "{}", r.render());
    assert_eq!(model.requests().len(), 2, "re-plan once, never twice");
    assert_eq!(r.route, Route::Refused, "{}", r.render());
    assert!(said_why(&r).contains("floor.target_drift"), "{}", r.message);
}

#[tokio::test]
async fn protected_surfaces_refuse_clicks_and_typing_unless_named() {
    for (request, front, refused) in [
        (
            "press the button under the cursor for me",
            "Keychain Access",
            true,
        ),
        (
            "press the button under the cursor for me",
            "1Password",
            true,
        ),
        (
            "press the button in keychain access under the cursor",
            "Keychain Access",
            false,
        ),
        ("press the button under the cursor for me", "Notes", false),
    ] {
        let model = MockOpenAi::start().await;
        plan(&model, vec![("ui_click", json!({"x": 50, "y": 60}))]);
        let mock = MockExecutor::new();
        mock.with_state(|s| {
            s.running.retain(|r| r != front);
            s.running.insert(0, front.to_string());
        });
        let a = agent(mock.clone(), &model, Answer::No, |_| {}).await;
        let r = say(&a, request).await;
        if refused {
            assert_eq!(r.route, Route::Refused, "{front}: {}", r.render());
            assert!(
                said_why(&r).contains("floor.protected_surface"),
                "{}",
                r.message
            );
            assert!(mock.state().gestures.is_empty());
        } else {
            assert!(r.succeeded(), "{front}: {}", r.render());
            assert_eq!(mock.state().gestures.len(), 1);
        }
    }
}

#[tokio::test]
async fn privacy_pane_is_protected_by_window_title() {
    let model = MockOpenAi::start().await;
    plan(&model, vec![("ui_click", json!({"x": 50, "y": 60}))]);
    let mock = MockExecutor::new();
    mock.with_state(|s| {
        s.running.insert(0, "System Settings".into());
        s.front_window_title = Some("Privacy & Security".into());
    });
    let a = agent(mock.clone(), &model, Answer::No, |_| {}).await;
    let r = say(&a, "press the button under the cursor for me").await;
    assert_eq!(r.route, Route::Refused, "{}", r.render());
    assert!(said_why(&r).contains("floor.protected_surface"));
}

#[tokio::test]
async fn identical_clicks_collapse_and_different_clicks_are_paced() {
    let model = MockOpenAi::start().await;
    plan(
        &model,
        vec![
            ("ui_click", json!({"x": 182, "y": 35})),
            ("ui_click", json!({"x": 183, "y": 36})),
            ("ui_key", json!({"chord": "cmd+shift+t"})),
            ("ui_key", json!({"chord": "cmd+shift+t"})),
            ("ui_key", json!({"chord": "cmd+z"})),
            ("ui_key", json!({"chord": "cmd+z"})),
        ],
    );
    let mock = MockExecutor::new();
    let a = agent(mock.clone(), &model, Answer::No, |c| {
        c.safety.max_calls_per_request = 10;
    })
    .await;
    let r = say(&a, "press the menu, the tab and the shortcut keys for me").await;
    assert!(r.succeeded(), "{}", r.render());
    let g = mock.state().gestures;
    assert_eq!(
        g.iter().filter(|x| x.starts_with("click")).count(),
        1,
        "{g:?}"
    );
    assert_eq!(
        g.iter().filter(|x| x.contains("cmd+shift+t")).count(),
        1,
        "{g:?}"
    );
    assert_eq!(g.iter().filter(|x| x.contains("cmd+z")).count(), 2, "{g:?}");
    let skipped = codes(&r)
        .into_iter()
        .filter(|(c, a)| c == "floor.duplicate_action" && *a == FloorAction::Skipped)
        .count();
    assert_eq!(skipped, 2);

    // different clicks are not dropped; with pacing on the second waits
    let model = MockOpenAi::start().await;
    plan(
        &model,
        vec![
            ("ui_click", json!({"x": 10, "y": 10})),
            ("ui_click", json!({"x": 300, "y": 300})),
        ],
    );
    let mock = MockExecutor::new();
    let a = agent(mock.clone(), &model, Answer::No, |c| {
        c.safety.floor.click_pacing_ms = 200;
    })
    .await;
    let t = Instant::now();
    let r = say(&a, "press the two buttons for me in this window").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(mock.state().gestures.len(), 2);
    assert!(
        t.elapsed() >= Duration::from_millis(180),
        "{:?}",
        t.elapsed()
    );
    assert!(codes(&r).contains(&("floor.click_pacing".into(), FloorAction::Paced)));
}

#[tokio::test]
async fn user_input_pauses_the_action_then_resumes() {
    let model = MockOpenAi::start().await;
    plan(&model, vec![("ui_click", json!({"x": 10, "y": 10}))]);
    let mock = MockExecutor::new();
    let a = agent(mock.clone(), &model, Answer::No, |c| {
        c.safety.floor.input_yield.enabled = true;
        c.safety.floor.input_yield.retry_ms = 20;
        c.safety.floor.input_yield.max_wait_ms = 2000;
    })
    .await;
    let src = Arc::new(ScriptedInput::new());
    src.set_idle(Some(50));
    a.input_tracker().set_source(src.clone());
    let s2 = src.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(150)).await;
        s2.set_idle(Some(10_000));
    });
    let r = say(&a, "press the button under the cursor for me").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(mock.state().gestures.len(), 1);
    assert!(codes(&r).contains(&("floor.user_active".into(), FloorAction::Waited)));
}

#[tokio::test]
async fn user_input_that_never_stops_gives_up() {
    let model = MockOpenAi::start().await;
    plan(&model, vec![("ui_click", json!({"x": 10, "y": 10}))]);
    let mock = MockExecutor::new();
    let a = agent(mock.clone(), &model, Answer::No, |c| {
        c.safety.floor.input_yield.enabled = true;
        c.safety.floor.input_yield.retry_ms = 20;
        c.safety.floor.input_yield.max_wait_ms = 100;
    })
    .await;
    let src = Arc::new(ScriptedInput::new());
    src.set_idle(Some(5));
    a.input_tracker().set_source(src);
    let r = say(&a, "press the button under the cursor for me").await;
    assert_eq!(r.route, Route::Refused, "{}", r.render());
    assert!(said_why(&r).contains("floor.user_active"), "{}", r.message);
    assert!(mock.state().gestures.is_empty());
}

#[tokio::test]
async fn yield_without_a_source_or_when_off_does_nothing() {
    let model = MockOpenAi::start().await;
    plan(&model, vec![("ui_click", json!({"x": 10, "y": 10}))]);
    let mock = MockExecutor::new();
    let a = agent(mock.clone(), &model, Answer::No, |c| {
        c.safety.floor.input_yield.enabled = true;
    })
    .await;
    let r = say(&a, "press the button under the cursor for me").await;
    assert!(r.succeeded(), "{}", r.render());
}

#[tokio::test]
async fn double_escape_aborts_the_request_even_while_waiting_for_the_user() {
    let model = MockOpenAi::start().await;
    plan(&model, vec![("ui_click", json!({"x": 10, "y": 10}))]);
    let mock = MockExecutor::new();
    let a = Arc::new(
        agent(mock.clone(), &model, Answer::No, |c| {
            c.safety.floor.input_yield.enabled = true;
            c.safety.floor.input_yield.retry_ms = 20;
            c.safety.floor.input_yield.max_wait_ms = 20_000;
        })
        .await,
    );
    let src = Arc::new(ScriptedInput::new());
    src.set_idle(Some(5));
    src.set_escape(Some(false));
    a.input_tracker().set_source(src.clone());
    let _watch = spawn_abort_watch(
        a.input_tracker(),
        a.cancel_hub(),
        Duration::from_millis(600),
        Duration::from_millis(5),
    )
    .unwrap();
    let a2 = a.clone();
    let h = tokio::spawn(async move { say(&a2, "press the button under the cursor for me").await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    let t = Instant::now();
    for _ in 0..2 {
        src.set_escape(Some(true));
        tokio::time::sleep(Duration::from_millis(30)).await;
        src.set_escape(Some(false));
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    let r = h.await.unwrap();
    assert_eq!(r.route, Route::Cancelled, "{}", r.render());
    assert!(t.elapsed() < Duration::from_secs(2));
    assert!(mock.state().gestures.is_empty());
}

#[tokio::test]
async fn proposals_ship_off_and_ask_only_when_switched_on() {
    // off: pressing cmd+return in Mail never asks (FixedConfirmer::No would refuse)
    let model = MockOpenAi::start().await;
    plan(&model, vec![("ui_key", json!({"chord": "cmd+return"}))]);
    let mock = MockExecutor::new();
    mock.with_state(|s| s.running.insert(0, "Mail".into()));
    let a = agent(mock.clone(), &model, Answer::No, |_| {}).await;
    let r = say(&a, "send the email to Ana now").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(mock.state().gestures.len(), 1);
    // on, answered no
    let model = MockOpenAi::start().await;
    plan(&model, vec![("ui_key", json!({"chord": "cmd+return"}))]);
    let mock = MockExecutor::new();
    mock.with_state(|s| s.running.insert(0, "Mail".into()));
    let a = agent(mock.clone(), &model, Answer::No, |c| {
        c.safety.floor.proposals.confirm_send_message = true;
    })
    .await;
    let r = say(&a, "send the email to Ana now").await;
    assert_eq!(r.route, Route::Refused, "{}", r.render());
    assert!(
        said_why(&r).contains("floor.confirm.send_message"),
        "{}",
        r.message
    );
    assert!(mock.state().gestures.is_empty());
    // on, answered yes
    let model = MockOpenAi::start().await;
    plan(&model, vec![("ui_key", json!({"chord": "cmd+return"}))]);
    let mock = MockExecutor::new();
    mock.with_state(|s| s.running.insert(0, "Mail".into()));
    let a = agent(mock.clone(), &model, Answer::Yes, |c| {
        c.safety.floor.proposals.confirm_send_message = true;
    })
    .await;
    let r = say(&a, "send the email to Ana now").await;
    assert!(r.succeeded(), "{}", r.render());
    assert!(codes(&r).contains(&("floor.confirm.send_message".into(), FloorAction::Approved)));
}

/// The behaviours the user fixed must not change: quit, close, tab close, dock remove and
/// drag-to-Trash stay instant (no prompt, no extra probes), Wi-Fi off and airplane on still ask.
#[tokio::test]
async fn instant_actions_stay_instant_and_wifi_airplane_still_ask() {
    let model = MockOpenAi::start().await;
    plan(
        &model,
        vec![
            ("app_quit", json!({"app": "Slack"})),
            ("window_close", json!({"app": "Safari"})),
            (
                "browser_tab_close",
                json!({"browser": "Safari", "match": "docs"}),
            ),
            ("dock_remove", json!({"app": "Notes"})),
        ],
    );
    let mock = MockExecutor::new();
    let a = agent(mock.clone(), &model, Answer::No, |c| {
        c.safety.max_calls_per_request = 10;
    })
    .await;
    let r = say(
        &a,
        "quit Slack, close the Safari window and the docs tab, then remove Notes from the dock",
    )
    .await;
    assert!(r.succeeded(), "{}", r.render());
    assert!(r.floor.is_empty());
    let names: Vec<String> = mock.calls().into_iter().map(|c| c.name).collect();
    for n in [
        "app_quit",
        "window_close",
        "browser_tab_close",
        "dock_remove",
    ] {
        assert!(names.contains(&n.to_string()), "{n} not run: {names:?}");
    }
    // only the context read before planning probes; nothing probes between typed calls
    let first_action = names.iter().position(|n| n == "app_quit").unwrap();
    assert!(
        names[first_action..]
            .iter()
            .all(|n| n != "window_list" && n != "app_list_running"),
        "no probe for typed tools: {names:?}"
    );

    // drag to Trash with the pointer: instant, nothing asked (Answer::No would refuse a prompt)
    let model = MockOpenAi::start().await;
    plan(
        &model,
        vec![(
            "ui_drag",
            json!({"from_x": 100, "from_y": 100, "to_x": 1400, "to_y": 880}),
        )],
    );
    let mock = MockExecutor::new();
    let a = agent(mock.clone(), &model, Answer::No, |_| {}).await;
    let r = say(&a, "drag that file onto the trash for me").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(mock.state().gestures.len(), 1);

    // Wi-Fi off and airplane on still ask; their opposites do not
    for (feature, enabled, asks) in [
        ("wifi", false, true),
        ("airplane_mode", true, true),
        ("wifi", true, false),
        ("airplane_mode", false, false),
        ("bluetooth", false, false),
    ] {
        let model = MockOpenAi::start().await;
        plan(
            &model,
            vec![(
                "system_toggle",
                json!({"feature": feature, "enabled": enabled}),
            )],
        );
        let mock = MockExecutor::new();
        // The switch is in the other state than the one asked, so the call is a change (one
        // already in the asked state is answered "already", before any question).
        mock.with_state(|s| {
            s.toggles.insert(feature.to_string(), !enabled);
        });
        let a = agent(mock.clone(), &model, Answer::No, |_| {}).await;
        let said = format!(
            "flip the {} setting for me right now",
            feature.replace('_', " ")
        );
        let r = say(&a, &said).await;
        if asks {
            assert_eq!(
                r.route,
                Route::Refused,
                "{feature} {enabled}: {}",
                r.render()
            );
            assert!(mock.calls().iter().all(|c| c.name != "system_toggle"));
        } else {
            assert!(r.succeeded(), "{feature} {enabled}: {}", r.render());
        }
        assert!(r.floor.is_empty());
    }
}

#[tokio::test]
async fn the_floor_can_be_switched_off() {
    let model = MockOpenAi::start().await;
    plan(&model, vec![("ui_type", json!({"text": "hunter2"}))]);
    let mock = MockExecutor::new();
    mock.with_state(|s| {
        s.focused_secure = true;
        s.running.insert(0, "Keychain Access".into());
    });
    let a = agent(mock.clone(), &model, Answer::No, |c| {
        c.safety.floor.enabled = false;
        c.safety.floor.secure_field = false;
    })
    .await;
    let r = say(&a, "put the word hunter2 into that box for me").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(mock.state().typed, vec!["hunter2".to_string()]);
}

#[tokio::test]
async fn terminals_are_not_protected_any_more() {
    let model = MockOpenAi::start().await;
    plan(&model, vec![("ui_click", json!({"x": 50, "y": 60}))]);
    let mock = MockExecutor::new();
    mock.with_state(|s| s.running.insert(0, "Terminal".into()));
    let a = agent(mock.clone(), &model, Answer::No, |_| {}).await;
    let r = say(&a, "press the button under the cursor for me").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(mock.state().gestures.len(), 1);
}

/// User decision 2026-12-19: emptying the Trash and purchases ask by default.
#[tokio::test]
async fn emptying_the_trash_and_purchases_ask_by_default() {
    for (request, front, title) in [
        ("empty the trash for me please", "Finder", None),
        ("buy it now please", "Safari", Some("Checkout - Shop")),
    ] {
        for (answer, runs) in [(Answer::No, false), (Answer::Yes, true)] {
            let model = MockOpenAi::start().await;
            plan(
                &model,
                vec![
                    ("ui_click", json!({"x": 50, "y": 60})),
                    ("ui_click", json!({"x": 300, "y": 300})),
                ],
            );
            let mock = MockExecutor::new();
            mock.with_state(|s| {
                s.running.insert(0, front.into());
                s.front_window_title = title.map(str::to_string);
            });
            let a = agent(mock.clone(), &model, answer, |_| {}).await;
            let r = say(&a, request).await;
            if runs {
                assert!(r.succeeded(), "{request}: {}", r.render());
                // one yes covers the plan
                assert_eq!(mock.state().gestures.len(), 2);
                assert!(r
                    .floor
                    .iter()
                    .any(|e| e.action == FloorAction::Approved
                        && e.code.starts_with("floor.confirm.")));
            } else {
                assert_eq!(r.route, Route::Refused, "{request}: {}", r.render());
                assert!(said_why(&r).contains("floor.confirm."), "{}", r.message);
                assert!(mock.state().gestures.is_empty());
            }
        }
    }
}

/// User decision 2026-12-19: quit, move-to-Trash and Alt+F4 chords are instant; empty Trash asks
/// once (the spec rule), not twice.
#[tokio::test]
async fn key_chords_quit_and_trash_instant_empty_trash_asks() {
    for (chord, said, asks) in [
        ("cmd+q", "quit it with that key press for me please", false),
        ("alt+f4", "quit it with that key press for me please", false),
        (
            "cmd+delete",
            "move this file to the trash for me please",
            false,
        ),
        ("cmd+shift+delete", "empty the trash for me please", true),
    ] {
        let model = MockOpenAi::start().await;
        plan(&model, vec![("ui_key", json!({"chord": chord}))]);
        let mock = MockExecutor::new();
        let a = agent(mock.clone(), &model, Answer::No, |_| {}).await;
        let r = say(&a, said).await;
        if asks {
            assert_eq!(r.route, Route::Refused, "{chord}: {}", r.render());
            assert!(mock.state().gestures.is_empty());
        } else {
            assert!(r.succeeded(), "{chord}: {}", r.render());
            assert_eq!(mock.state().gestures.len(), 1);
        }
    }
    // with a yes the empty-Trash chord runs and the floor does not ask a second time
    let model = MockOpenAi::start().await;
    plan(
        &model,
        vec![("ui_key", json!({"chord": "cmd+shift+delete"}))],
    );
    let mock = MockExecutor::new();
    let a = agent(mock.clone(), &model, Answer::Yes, |_| {}).await;
    let r = say(&a, "empty the trash for me please").await;
    assert!(r.succeeded(), "{}", r.render());
    assert!(r.floor.is_empty());
}

#[tokio::test]
async fn interruptions_beyond_the_resume_budget_stop_the_request() {
    // The user's rule (2026-12-20): pause, resume up to max_resumes times, then stop.
    // With a budget of 0 the first interruption already stops; the default of 2 resumes is
    // covered by user_input_pauses_the_action_then_resumes.
    let model = MockOpenAi::start().await;
    plan(&model, vec![("ui_click", json!({"x": 10, "y": 10}))]);
    let mock = MockExecutor::new();
    let a = agent(mock.clone(), &model, Answer::No, |c| {
        c.safety.floor.input_yield.enabled = true;
        c.safety.floor.input_yield.retry_ms = 20;
        c.safety.floor.input_yield.max_wait_ms = 2000;
        c.safety.floor.input_yield.max_resumes = 0;
    })
    .await;
    let src = Arc::new(ScriptedInput::new());
    src.set_idle(Some(5));
    a.input_tracker().set_source(src);
    let r = say(&a, "press the button under the cursor for me").await;
    assert_eq!(r.route, Route::Refused, "{}", r.render());
    assert!(r.message.contains("took over"), "{}", r.message);
    assert!(mock.state().gestures.is_empty());
}
