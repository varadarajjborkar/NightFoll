//! End to end: fast path, planner, safety and executor wired together against
//! the mock executor and the mock OpenAI server. Nothing here touches the real
//! machine.

use nf_config::Config;
use nf_config::ZoomMode;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockConfig, MockExecutor, MockOpenAi, MockReply, MockScreen};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, Route};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

async fn agent_with(mock: MockExecutor, url: Option<String>, answer: Answer) -> Agent {
    let mut cfg = Config::default();
    cfg.pointer.guard_planner_points = false;
    cfg.telemetry.enabled = false;
    cfg.planner.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 3000;
    // these tests are about the planner's pointer tools; "drag X to Y" has its own route
    cfg.board.drag = false;
    if let Some(u) = url {
        cfg.planner.host.base_url = u;
    }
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

async fn say(a: &Agent, text: &str) -> nightfoll_agent::RequestReport {
    a.handle(Transcript::from_text(text)).await
}

#[tokio::test]
async fn fast_path_runs_without_touching_the_planner() {
    let model = MockOpenAi::start().await;
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), Some(model.base_url()), Answer::No).await;
    let r = say(&a, "turn the volume down 20%").await;
    assert_eq!(r.route, Route::Fast);
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(mock.state().volume, 30);
    assert!(model.requests().is_empty());
    let names: Vec<_> = r.stages.iter().map(|s| s.stage.as_str()).collect();
    assert_eq!(names, ["context_read", "fastpath", "safety", "executor"]);
    assert!(r.first_action_ms.is_some());
}

#[tokio::test]
async fn compound_fast_path_runs_in_order() {
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), None, Answer::No).await;
    let r = say(&a, "open Notes and turn the volume up by 10").await;
    assert_eq!(r.route, Route::Fast);
    // Prompt v6 reads the page in front first (a control named "Notes" would win the ladder); the
    // actions then run in the order spoken.
    let calls: Vec<_> = mock
        .calls()
        .into_iter()
        .filter(|c| c.name != "ui_tree")
        .collect();
    assert_eq!(calls[0].name, "app_open");
    assert_eq!(calls[1].name, "audio_change_volume");
    assert_eq!(mock.state().volume, 60);
}

#[tokio::test]
async fn planner_path_validates_and_executes() {
    let model = MockOpenAi::start().await;
    model.push(MockReply::ToolCalls(vec![
        ("app_open".into(), json!({"app": "Notes"})),
        ("audio_set_volume".into(), json!({"percent": 15})),
    ]));
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), Some(model.base_url()), Answer::No).await;
    let r = say(&a, "open notes and keep the sound very low please").await;
    assert_eq!(r.route, Route::Planner, "{}", r.render());
    assert!(r.succeeded());
    assert_eq!(mock.state().volume, 15);
    let p = r.planner.as_ref().unwrap();
    assert_eq!(p.attempts, 1);
    assert!(p.ttft_ms.is_some());
    let req = &model.requests()[0];
    let user = req["messages"][1]["content"].as_str().unwrap();
    assert!(user.contains("frontmost: Finder"), "{user}");
    // Recent actions reach the next planner request.
    model.push(MockReply::Text("Done.".into()));
    say(&a, "what did you just do with the sound please explain").await;
    let user2 = model.requests()[1]["messages"][1]["content"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(user2.contains("audio_set_volume"), "{user2}");
}

#[tokio::test]
async fn planner_text_reply_is_reported() {
    let model = MockOpenAi::start().await;
    model.push(MockReply::Text("Which tab do you mean?".into()));
    let a = agent_with(MockExecutor::new(), Some(model.base_url()), Answer::No).await;
    let r = say(&a, "get rid of that thing").await;
    assert_eq!(r.route, Route::Reply);
    assert_eq!(r.message, "Which tab do you mean?");
    assert!(r.calls.is_empty());
}

#[tokio::test]
async fn invalid_planner_output_is_repaired_once() {
    let model = MockOpenAi::start().await;
    model.push(MockReply::ToolCalls(vec![(
        "audio_set_volume".into(),
        json!({"percent": 900}),
    )]));
    model.push(MockReply::ToolCalls(vec![(
        "audio_set_volume".into(),
        json!({"percent": 90}),
    )]));
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), Some(model.base_url()), Answer::No).await;
    let r = say(&a, "make the sound super loud").await;
    assert!(r.succeeded(), "{}", r.render());
    assert!(r.planner.as_ref().unwrap().repaired);
    assert_eq!(mock.state().volume, 90);
}

#[tokio::test]
async fn confirm_gate_blocks_on_no_and_runs_on_yes() {
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), None, Answer::No).await;
    let r = say(&a, "lock the screen").await;
    assert_eq!(r.route, Route::Refused);
    assert!(!mock.state().locked);
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), None, Answer::Yes).await;
    let r = say(&a, "lock the screen").await;
    assert_eq!(r.route, Route::Fast);
    assert!(mock.state().locked);
}

#[tokio::test]
async fn failure_triggers_one_bounded_replan() {
    let model = MockOpenAi::start().await;
    model.push(MockReply::ToolCalls(vec![(
        "app_quit".into(),
        json!({"app": "Zoom"}),
    )]));
    model.push(MockReply::ToolCalls(vec![(
        "app_open".into(),
        json!({"app": "Zoom"}),
    )]));
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), Some(model.base_url()), Answer::No).await;
    let r = say(&a, "restart zoom for the meeting").await;
    assert!(r.replanned, "{}", r.render());
    assert_eq!(model.requests().len(), 2);
    let second = model.requests()[1]["messages"].as_array().unwrap().clone();
    assert!(second.iter().any(|m| m["role"] == "tool"));
    assert_eq!(mock.state().running[0], "Zoom");
}

#[tokio::test]
async fn replan_is_bounded_to_one_extra_request() {
    let model = MockOpenAi::start().await;
    model.set_fallback(|_| MockReply::ToolCalls(vec![("app_quit".into(), json!({"app": "Zoom"}))]));
    let a = agent_with(MockExecutor::new(), Some(model.base_url()), Answer::No).await;
    let r = say(&a, "kill zoom for the meeting please").await;
    assert!(r.replanned);
    assert_eq!(model.requests().len(), 2);
    assert!(!r.succeeded());
}

#[tokio::test]
async fn physical_input_cancels_a_running_call() {
    let mut cfg = MockConfig::default();
    cfg.delays
        .insert("audio_set_volume".into(), Duration::from_secs(5));
    let mock = MockExecutor::with_config(cfg);
    let a = Arc::new(agent_with(mock.clone(), None, Answer::No).await);
    let hub = a.cancel_hub();
    let a2 = a.clone();
    let h = tokio::spawn(async move { say(&a2, "set the volume to 20").await });
    tokio::time::sleep(Duration::from_millis(150)).await;
    let t = std::time::Instant::now();
    assert!(hub.trigger());
    let r = h.await.unwrap();
    assert_eq!(r.route, Route::Cancelled, "{}", r.render());
    assert!(t.elapsed() < Duration::from_secs(1));
    assert_eq!(mock.state().volume, 50);
}

#[tokio::test]
async fn crash_during_idempotent_call_restarts_and_succeeds() {
    let mock = MockExecutor::with_config(MockConfig {
        crash_on_call: Some(1),
        ..Default::default()
    });
    let a = agent_with(mock.clone(), None, Answer::No).await;
    let r = say(&a, "set the volume to 70").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(mock.state().volume, 70);
    assert_eq!(a.mcp().start_count(), 2);
}

#[tokio::test]
async fn crash_during_non_idempotent_call_is_reported_not_repeated() {
    let mock = MockExecutor::with_config(MockConfig {
        crash_on_call: Some(1),
        ..Default::default()
    });
    let a = agent_with(mock.clone(), None, Answer::No).await;
    let r = say(&a, "decrease the volume by 20").await;
    assert_eq!(r.route, Route::Error);
    assert_eq!(
        mock.state().volume,
        50,
        "a non-idempotent call must not be re-sent"
    );
    // The next request works after the restart.
    let r = say(&a, "decrease the volume by 20").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(mock.state().volume, 30);
}

#[tokio::test]
async fn next_tab_goes_to_the_executor_which_picks_the_visible_browser() {
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), None, Answer::No).await;
    // Frontmost is Finder in the default mock state: the move still runs fast, and the executor
    // picks the browser on screen (a terminal in front of Comet is the demo case).
    let r = say(&a, "next tab").await;
    assert_eq!(r.route, Route::Fast, "{}", r.render());
    assert_eq!(mock.calls().last().unwrap().name, "browser_tab_switch");
    say(&a, "open Safari").await;
    let r = say(&a, "next tab").await;
    assert_eq!(r.route, Route::Fast, "{}", r.render());
    assert_eq!(mock.calls().last().unwrap().name, "browser_tab_switch");
    assert_eq!(
        mock.calls().last().unwrap().arguments,
        json!({"relative": "next"})
    );
    assert_eq!(mock.state().current_tab, 2);
    say(&a, "previous tab").await;
    say(&a, "previous tab").await;
    say(&a, "previous tab").await;
    assert_eq!(
        mock.state().current_tab,
        2,
        "previous wraps to the last tab"
    );
}

#[tokio::test]
async fn state_questions_use_the_getters_and_change_nothing() {
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), None, Answer::No).await;
    let before = mock.state();
    let r = say(&a, "is dark mode on").await;
    assert_eq!(r.route, Route::Fast, "{}", r.render());
    assert_eq!(mock.calls().last().unwrap().name, "display_get_dark_mode");
    assert_eq!(r.message, "Dark mode is off");
    let r = say(&a, "what is the brightness").await;
    assert_eq!(r.message, "Brightness is 60");
    say(&a, "turn on wifi").await;
    let r = say(&a, "is wifi on").await;
    assert_eq!(r.message, "wifi is on");
    assert_eq!(
        mock.calls().last().unwrap().arguments,
        json!({"feature": "wifi"})
    );
    let mut after = mock.state();
    after.toggles = before.toggles.clone();
    assert_eq!(before, after, "getters must not change state");
}

#[tokio::test]
async fn dry_run_results_are_flagged_and_change_nothing() {
    let mock = MockExecutor::with_config(MockConfig {
        dry_run: true,
        ..Default::default()
    });
    let a = agent_with(mock.clone(), None, Answer::No).await;
    let r = say(&a, "turn the volume down 20%").await;
    assert!(r.succeeded(), "{}", r.render());
    assert!(r.calls[0].dry_run);
    assert!(r.render().contains("(dry run)"));
    assert_eq!(mock.state().volume, 50);
    let r = say(&a, "what is the volume").await;
    assert!(r.calls[0].dry_run, "reads in dry-run mode are flagged too");
}

#[tokio::test]
async fn settings_open_without_a_pane_defaults_to_general() {
    let mock = MockExecutor::new();
    let model = MockOpenAi::start().await;
    model.push(MockReply::ToolCalls(vec![(
        "settings_open".into(),
        json!({}),
    )]));
    let a = agent_with(mock.clone(), Some(model.base_url()), Answer::No).await;
    let r = say(&a, "i want to tweak some stuff on this computer").await;
    assert_eq!(r.route, Route::Planner, "{}", r.render());
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(mock.state().settings_pane.as_deref(), Some("general"));
}

#[tokio::test]
async fn planner_outage_is_a_clean_error_and_fast_path_still_works() {
    let a = agent_with(
        MockExecutor::new(),
        Some("http://127.0.0.1:9/v1".into()),
        Answer::No,
    )
    .await;
    let r = say(&a, "find the invoice from last month").await;
    assert_eq!(r.route, Route::Error);
    assert!(r.message.contains("cannot reach my model"), "{}", r.message);
    assert!(say(&a, "mute").await.succeeded());
}

#[tokio::test]
async fn hidden_tools_are_never_offered_or_matched() {
    let mock = MockExecutor::with_config(MockConfig {
        hide_tools: vec!["audio_mute".into()],
        ..Default::default()
    });
    let model = MockOpenAi::start().await;
    model.push(MockReply::Text("I cannot mute here.".into()));
    let a = agent_with(mock, Some(model.base_url()), Answer::No).await;
    assert!(!a.conformance_report().is_empty());
    let r = say(&a, "mute").await;
    assert_eq!(r.route, Route::Reply);
    let tools = model.requests()[0]["tools"].as_array().unwrap().clone();
    assert_eq!(tools.len(), 55);
}

#[tokio::test]
async fn real_executor_process_over_stdio() {
    // The hidden `mock-exec` subcommand serves the mock over stdio, so this
    // exercises process spawning, pipes and shutdown without touching the OS.
    let exe = env!("CARGO_BIN_EXE_nightfoll-agent");
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    let a = Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Process {
                path: exe.into(),
                args: vec!["mock-exec".into()],
            },
            confirmer: Arc::new(FixedConfirmer(Answer::No)),
            installed_override: None,
            previous_installed: None,
        },
    )
    .await
    .unwrap();
    let r = say(&a, "turn the volume down 20%").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(r.calls[0].summary, "Volume now 30");
    a.shutdown().await;
}

fn run_cli(args: &[&str], log_dir: &std::path::Path) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_nightfoll-agent"))
        .args(args)
        .env("NIGHTFOLL_LOG_DIR", log_dir)
        .env_remove("NIGHTFOLL_CONFIG")
        .output()
        .unwrap()
}

#[tokio::test]
async fn cli_check_hosts_only_reports_both_hosts_and_exit_codes() {
    let (planner, grounder) = (MockOpenAi::start().await, MockOpenAi::start().await);
    let dir = std::env::temp_dir().join(format!("nf-check-{}", std::process::id()));
    let (p, g) = (planner.base_url(), grounder.base_url());
    let out = tokio::task::spawn_blocking({
        let dir = dir.clone();
        move || {
            run_cli(
                &[
                    "--planner-url",
                    &p,
                    "--grounder-url",
                    &g,
                    "check",
                    "--hosts-only",
                ],
                &dir,
            )
        }
    })
    .await
    .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "{text}");
    assert!(
        text.contains("planner host") && text.contains("grounder host"),
        "{text}"
    );
    assert!(text.contains("result: ok"));

    // Dead grounder: warning by default, failure with --require-grounder.
    let p = planner.base_url();
    let (lenient, strict) = tokio::task::spawn_blocking({
        let dir = dir.clone();
        move || {
            let base = [
                "--planner-url",
                p.as_str(),
                "--grounder-url",
                "http://127.0.0.1:1",
            ];
            let mut a = base.to_vec();
            a.extend(["check", "--hosts-only"]);
            let mut b = base.to_vec();
            b.extend(["check", "--hosts-only", "--require-grounder"]);
            (run_cli(&a, &dir), run_cli(&b, &dir))
        }
    })
    .await
    .unwrap();
    assert!(lenient.status.success());
    assert_eq!(strict.status.code(), Some(1));
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn channel_source_drives_the_agent_like_a_voice_crate_would() {
    use nf_core_types::ChannelSource;
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), None, Answer::No).await;
    let (tx, mut src) = ChannelSource::channel(2);
    tokio::spawn(async move {
        tx.send(Transcript {
            text: "set the volume to 20".into(),
            confidence: Some(0.95),
            stt_latency_ms: Some(80),
            words: Vec::new(),
        })
        .await
        .unwrap();
        // Dropping the sender ends the run, as a stopped voice session would.
    });
    let mut reports = Vec::new();
    a.run_source(&mut src, |r| reports.push(r.clone()))
        .await
        .unwrap();
    assert_eq!(reports.len(), 1);
    assert!(reports[0].succeeded(), "{}", reports[0].render());
    assert_eq!(mock.state().volume, 20);
    assert!(reports[0].stages.iter().any(|s| s.stage == "stt"));
}

fn planner_says(model: &MockOpenAi, tool: &str, args: serde_json::Value) {
    model.push(MockReply::ToolCalls(vec![(tool.into(), args)]));
}

#[tokio::test]
async fn pointer_tools_of_spec_0_3_0_run_through_the_planner() {
    let mock = MockExecutor::new();
    let model = MockOpenAi::start().await;
    planner_says(
        &model,
        "ui_drag",
        json!({"from_x": 100, "from_y": 200, "to_x": 400, "to_y": 220, "path": [{"x": 200, "y": 300}],
               "button": "left", "modifiers": ["alt"], "duration_ms": 600, "hold_ms": 250}),
    );
    let a = agent_with(mock.clone(), Some(model.base_url()), Answer::No).await;
    let r = say(&a, "drag the slider handle to the right with option held").await;
    assert_eq!(r.route, Route::Planner, "{}", r.render());
    assert!(r.succeeded(), "{}", r.render());
    let st = mock.state();
    assert_eq!(st.pointer, Some((400, 220)));
    assert_eq!(st.gestures, ["drag left 100,200 -> 400,220 via=1 mods=alt"]);
    assert!(r.render().contains("ui_drag"));

    planner_says(
        &model,
        "ui_click",
        json!({"x": 50, "y": 60, "modifiers": ["cmd"]}),
    );
    say(&a, "cmd click on that link").await;
    planner_says(&model, "ui_move", json!({"ref": "e7", "hold_ms": 1200}));
    say(&a, "hover over the menu for a second").await;
    planner_says(&model, "ui_scroll", json!({"dy": 5, "x": 300, "y": 200}));
    say(&a, "scroll down on the right pane").await;
    planner_says(&model, "ui_key", json!({"chord": "space", "hold_ms": 2000}));
    say(&a, "hold space for two seconds").await;
    let g = mock.state().gestures;
    assert_eq!(g.len(), 5, "{g:?}");
    assert!(g[1].contains("mods=cmd"));
    assert!(g[4].contains("hold=2000"));
}

#[tokio::test]
async fn invalid_pointer_arguments_never_reach_the_executor() {
    let mock = MockExecutor::new();
    let model = MockOpenAi::start().await;
    // the planner keeps sending a hold above the 10 s limit; the validator rejects every attempt
    model.set_fallback(|_| {
        MockReply::ToolCalls(vec![(
            "ui_click".into(),
            json!({"x": 1, "y": 1, "hold_ms": 30000}),
        )])
    });
    let a = agent_with(mock.clone(), Some(model.base_url()), Answer::No).await;
    let r = say(&a, "press and hold the button for half a minute").await;
    assert!(!r.succeeded(), "{}", r.render());
    assert!(mock.state().gestures.is_empty());
    assert!(
        mock.calls().iter().all(|c| c.name != "ui_click"),
        "{:?}",
        mock.calls()
    );
}

#[tokio::test]
async fn opening_a_program_asks_first_and_a_document_does_not() {
    let model = MockOpenAi::start().await;
    planner_says(
        &model,
        "file_open",
        json!({"path": "~/Downloads/setup.exe"}),
    );
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), Some(model.base_url()), Answer::No).await;
    let r = say(&a, "run the installer in my downloads").await;
    assert_eq!(r.route, Route::Refused, "{}", r.render());
    assert!(
        mock.calls().iter().all(|c| c.name != "file_open"),
        "{:?}",
        mock.calls()
    );
    assert!(r.refusals[0].contains("setup.exe"), "{:?}", r.refusals);

    let model = MockOpenAi::start().await;
    planner_says(
        &model,
        "file_open",
        json!({"path": "~/Downloads/setup.exe"}),
    );
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), Some(model.base_url()), Answer::Yes).await;
    let r = say(&a, "run the installer in my downloads").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(
        mock.calls()
            .iter()
            .filter(|c| c.name == "file_open")
            .count(),
        1
    );

    let model = MockOpenAi::start().await;
    planner_says(
        &model,
        "file_open",
        json!({"path": "~/Documents/report.pdf"}),
    );
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), Some(model.base_url()), Answer::No).await;
    let r = say(&a, "open the report in my documents").await;
    assert!(r.succeeded(), "{}", r.render());
}

#[tokio::test]
async fn dry_run_pointer_calls_are_flagged_and_do_nothing() {
    let mock = MockExecutor::with_config(MockConfig {
        dry_run: true,
        ..Default::default()
    });
    let model = MockOpenAi::start().await;
    planner_says(
        &model,
        "ui_drag",
        json!({"from_x": 1, "from_y": 2, "to_x": 30, "to_y": 40}),
    );
    let a = agent_with(mock.clone(), Some(model.base_url()), Answer::No).await;
    let r = say(&a, "drag the file to the folder").await;
    assert!(r.succeeded(), "{}", r.render());
    assert!(r.calls[0].dry_run);
    assert!(r.render().contains("ui_drag"));
    assert!(r.render().contains("(dry run)"));
    assert!(mock.state().gestures.is_empty());
}

/// Calls the mock executor ran, without the read-only getters the context uses.
fn acting_calls(mock: &MockExecutor) -> Vec<nf_core_types::ToolCall> {
    mock.calls()
        .into_iter()
        .filter(|c| {
            !matches!(
                c.name.as_str(),
                "app_list_running" | "window_list" | "browser_tab_list" | "ui_tree"
            )
        })
        .collect()
}

#[tokio::test]
async fn current_app_reference_resolves_from_the_front_app() {
    let model = MockOpenAi::start().await;
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), Some(model.base_url()), Answer::No).await;
    let r = say(&a, "hide the current app").await;
    assert_eq!(r.route, Route::Fast, "{}", r.render());
    let acted = acting_calls(&mock);
    assert_eq!(acted[0].name, "app_hide");
    assert_eq!(acted[0].arguments["app"], "Finder");
    assert!(
        r.resolutions[0].starts_with("ref_front"),
        "{:?}",
        r.resolutions
    );
    assert!(model.requests().is_empty());
}

#[tokio::test]
async fn unresolved_name_goes_to_the_planner_and_launches_nothing() {
    let model = MockOpenAi::start().await;
    model.push(MockReply::Text("What would you like me to open?".into()));
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), Some(model.base_url()), Answer::No).await;
    let r = say(&a, "open the door").await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert!(acting_calls(&mock).is_empty());
    assert_eq!(model.requests().len(), 1);
}

#[tokio::test]
async fn last_target_reaches_the_fast_path_and_the_planner_prompt() {
    let model = MockOpenAi::start().await;
    model.push(MockReply::Text("Which one?".into()));
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), Some(model.base_url()), Answer::No).await;
    assert_eq!(say(&a, "open Notes").await.route, Route::Fast);
    // "hide it" now means Notes, without a model call.
    let r = say(&a, "hide it").await;
    assert_eq!(r.route, Route::Fast, "{}", r.render());
    assert_eq!(acting_calls(&mock)[1].name, "app_hide");
    assert_eq!(acting_calls(&mock)[1].arguments["app"], "Notes");
    // A request that needs the model carries the context line.
    let _ = say(&a, "make it better").await;
    let body = model.requests()[0].to_string();
    assert!(body.contains("last target app Notes"), "{body}");
    assert!(body.contains("front app"), "{body}");
}

#[tokio::test]
async fn web_search_fallback_is_marked_for_the_ui() {
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), None, Answer::No).await;
    let r = say(&a, "visit the zorblax gardening website").await;
    assert_eq!(r.route, Route::Fast, "{}", r.render());
    assert_eq!(r.web_search.as_deref(), Some("zorblax gardening"));
    assert!(
        r.message
            .starts_with("Searching the web for zorblax gardening"),
        "{}",
        r.message
    );
    let acted = acting_calls(&mock);
    assert_eq!(acted[0].name, "browser_open_url");
    assert!(acted[0].arguments["url"]
        .as_str()
        .unwrap()
        .starts_with("https://duckduckgo.com/?q=%5C"));
}

#[tokio::test]
async fn context_read_stays_far_below_two_milliseconds() {
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), None, Answer::No).await;
    a.refresh_context().await;
    assert_eq!(
        a.context_snapshot().frontmost_app.as_deref(),
        Some("Finder")
    );
    let mut us: Vec<f64> = (0..2000)
        .map(|_| {
            let t = std::time::Instant::now();
            let s = a.context_snapshot();
            std::hint::black_box(&s);
            t.elapsed().as_secs_f64() * 1e6
        })
        .collect();
    us.sort_by(|x, y| x.partial_cmp(y).unwrap());
    let (p50, p95) = (us[us.len() / 2], us[us.len() * 95 / 100]);
    eprintln!("context snapshot read: p50 {p50:.1} us, p95 {p95:.1} us");
    assert!(p95 < 2000.0, "p95 {p95} us");
}

/// Mock executor whose `screen_capture` returns a blank `w` x `h` PNG placed at (100, 50) with half a
/// screen point per pixel.
fn screen_mock(w: u32, h: u32) -> MockExecutor {
    MockExecutor::with_config(screen_cfg(w, h))
}

fn screen_cfg(w: u32, h: u32) -> MockConfig {
    use base64::Engine;
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(w, h)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    MockConfig {
        screen: Some(MockScreen {
            image_b64: base64::engine::general_purpose::STANDARD.encode(png.into_inner()),
            mime: "image/png".into(),
            width: w,
            height: h,
            origin_x: 100.0,
            origin_y: 50.0,
            screen_per_pixel: 0.5,
        }),
        report_region: true,
        ..MockConfig::default()
    }
}

async fn vision_agent(mock: MockExecutor, grounder: &MockOpenAi, mode: ZoomMode) -> Agent {
    vision_agent_with(mock, grounder, mode, |c| c.pointer.verify = false).await
}

async fn vision_agent_with(
    mock: MockExecutor,
    grounder: &MockOpenAi,
    mode: ZoomMode,
    tune: impl FnOnce(&mut Config),
) -> Agent {
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.executor.call_timeout_ms = 3000;
    cfg.grounder.host.base_url = grounder.base_url();
    cfg.grounder.host.timeout_ms = 3000;
    cfg.grounder.zoom.mode = mode;
    tune(&mut cfg);
    Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock),
            confirmer: Arc::new(FixedConfirmer(Answer::No)),
            installed_override: Some(Vec::new()),
            previous_installed: None,
        },
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn vision_click_without_zoom_is_one_grounder_call() {
    let grounder = MockOpenAi::start().await;
    grounder.push(MockReply::Text(r#"{"x":500,"y":250}"#.into()));
    let mock = screen_mock(1000, 800);
    let a = vision_agent(mock.clone(), &grounder, ZoomMode::Off).await;
    let (r, g) = a.click_target("the Save button").await;
    assert!(r.succeeded(), "{}", r.render());
    let g = g.unwrap();
    assert_eq!((g.passes, g.zoom_used), (1, false));
    assert_eq!(grounder.requests().len(), 1);
    // Pixel (500, 200) at origin (100, 50), 0.5 screen points per pixel.
    assert_eq!(mock.state().gestures, ["click 350,150 mods= hold=0"]);
    // The safety floor reads the running apps and windows before the click.
    let names: Vec<_> = mock
        .calls()
        .iter()
        .map(|c| c.name.clone())
        .filter(|n| n != "app_list_running" && n != "window_list")
        .collect();
    // The accessibility tree is read to confirm the grounded point against an element.
    assert_eq!(names, ["screen_capture", "ui_tree", "ui_click"]);
}

#[tokio::test]
async fn vision_click_with_zoom_uses_the_second_pass() {
    let grounder = MockOpenAi::start().await;
    grounder.push(MockReply::Text(r#"{"x":500,"y":500}"#.into()));
    grounder.push(MockReply::Text(r#"{"x":600,"y":300}"#.into()));
    let mock = screen_mock(1000, 800);
    let a = vision_agent(mock.clone(), &grounder, ZoomMode::Always).await;
    let (r, g) = a.click_target("Pause").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(g.unwrap().passes, 2);
    assert_eq!(grounder.requests().len(), 2);
    // Zoom window 250..750 x 200..600 gives pixel (550, 320), so screen (375, 210).
    assert_eq!(mock.state().gestures, ["click 375,210 mods= hold=0"]);
}

#[tokio::test]
async fn vision_click_reports_failures_without_clicking() {
    // No screen configured: the capture is refused and nothing is clicked.
    let grounder = MockOpenAi::start().await;
    let mock = MockExecutor::new();
    let a = vision_agent(mock.clone(), &grounder, ZoomMode::Off).await;
    let (r, g) = a.click_target("anything").await;
    assert!(g.is_none() && !r.succeeded());
    assert!(r.message.contains("capture"), "{}", r.message);
    assert!(mock.state().gestures.is_empty());
    // A grounder reply with no point: error, no click.
    let grounder = MockOpenAi::start().await;
    grounder.push(MockReply::Text("cannot find it".into()));
    let mock = screen_mock(640, 480);
    let a = vision_agent(mock.clone(), &grounder, ZoomMode::Off).await;
    let (r, g) = a.click_target("anything").await;
    assert!(g.is_none() && !r.succeeded());
    assert!(mock.state().gestures.is_empty());
}

#[tokio::test]
async fn an_expired_ref_rereads_the_screen_and_plans_again() {
    // Demo v3: a ref from an old read failed as unknown; the retry must see a fresh tree.
    let model = MockOpenAi::start().await;
    model.push(MockReply::ToolCalls(vec![(
        "ui_click".into(),
        json!({"ref": "e9"}),
    )]));
    model.push(MockReply::ToolCalls(vec![(
        "ui_click".into(),
        json!({"ref": "e1"}),
    )]));
    let mock = MockExecutor::new();
    mock.with_state(|s| {
        s.ui_tree = Some("e1 Button \"Reload\" @0,0,20,20".into());
        s.stale_refs = true;
    });
    let a = agent_with(mock.clone(), Some(model.base_url()), Answer::No).await;
    let r = say(&a, "please press the reload button on the page").await;
    assert!(r.replanned, "{}", r.render());
    let names: Vec<String> = mock.calls().into_iter().map(|c| c.name).collect();
    assert!(
        names.windows(2).any(|w| w == ["ui_click", "ui_tree"]),
        "{names:?}"
    );
    assert_eq!(
        // What came to the front is read last, and that is no action.
        names
            .iter()
            .rfind(|n| *n != "app_list_running")
            .map(String::as_str),
        Some("ui_click"),
        "{names:?}"
    );
    assert_eq!(r.message, "Clicked", "{}", r.render());
}

#[tokio::test]
async fn narration_alone_is_read_and_narration_before_a_request_is_dropped() {
    // Narration alone is not thrown away: it goes to the planner like any other utterance.
    let model = MockOpenAi::start().await;
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), Some(model.base_url()), Answer::No).await;
    for said in [
        "I'll just pause this.",
        "I need to take a pause because I every Messages which I send, it gets registered.",
    ] {
        let asked = model.requests().len();
        let r = say(&a, said).await;
        assert!(
            !r.rules.iter().any(|x| x == "empty_input"),
            "{said}: {}",
            r.render()
        );
        assert_eq!(model.requests().len(), asked + 1, "{said}: {}", r.render());
    }
    // the request after narration still runs, on its own words
    let r = say(&a, "I'll just pause this. Uh turn the volume down 20%.").await;
    assert_eq!(r.route, Route::Fast, "{}", r.render());
    assert_eq!(mock.state().volume, 30);
}

#[tokio::test]
async fn a_double_click_follow_up_reuses_the_last_click_target() {
    // Demo 22:11: "it requires a double click" became `ui_click {"count":2}` and failed.
    let model = MockOpenAi::start().await;
    model.push(MockReply::ToolCalls(vec![(
        "ui_click".into(),
        json!({"x": 300, "y": 400}),
    )]));
    model.push(MockReply::ToolCalls(vec![(
        "ui_click".into(),
        json!({"count": 2}),
    )]));
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), Some(model.base_url()), Answer::No).await;
    let r = say(&a, "please click the chess pawn on the board").await;
    assert!(r.succeeded(), "{}", r.render());
    let r = say(&a, "it requires a double click").await;
    assert!(r.succeeded(), "{}", r.render());
    let clicks: Vec<_> = mock
        .calls()
        .into_iter()
        .filter(|c| c.name == "ui_click")
        .collect();
    assert_eq!(clicks.len(), 2);
    assert_eq!(clicks[1].arguments["x"], 300);
    assert_eq!(clicks[1].arguments["count"], 2);
}

#[tokio::test]
async fn an_element_under_the_grounded_point_confirms_it_without_a_second_pass() {
    let grounder = MockOpenAi::start().await;
    grounder.push(MockReply::Text(r#"{"x":500,"y":250}"#.into()));
    let mock = screen_mock(1000, 800);
    mock.with_state(|s| s.ui_tree = Some("e1 Button \"Save\" @300,100,120,100".into()));
    let a = vision_agent_with(mock.clone(), &grounder, ZoomMode::Off, |_| {}).await;
    let (r, g) = a.click_target("click on the Save button").await;
    assert!(r.succeeded(), "{}", r.render());
    assert!(g.is_some());
    // One grounder call: the Save element at the point settles it, and the click goes to its centre.
    assert_eq!(grounder.requests().len(), 1);
    assert_eq!(mock.state().gestures, ["click 360,150 mods= hold=0"]);
    assert_eq!(r.pointer[0].check.as_deref(), Some("ax"));
}

#[tokio::test]
async fn a_point_without_an_element_needs_the_second_pass_to_agree() {
    let grounder = MockOpenAi::start().await;
    grounder.push(MockReply::Text(r#"{"x":500,"y":250}"#.into()));
    grounder.push(MockReply::Text(r#"{"x":900,"y":900}"#.into()));
    let mock = screen_mock(1000, 800);
    mock.with_state(|s| s.ui_tree = Some("e1 Button \"Reload\" @120,60,20,20".into()));
    let a = vision_agent_with(mock.clone(), &grounder, ZoomMode::Off, |_| {}).await;
    let (r, g) = a.click_target("click on command centre").await;
    // Demo 2026-12-20: this was clicked at once; now two passes that disagree are a question.
    assert!(g.is_none(), "{}", r.render());
    assert!(r.message.contains("command centre"), "{}", r.message);
    assert!(mock.state().gestures.is_empty());
}

#[tokio::test]
async fn a_window_on_another_display_is_a_question_not_a_click() {
    let grounder = MockOpenAi::start().await;
    grounder.push(MockReply::Text(r#"{"x":500,"y":250}"#.into()));
    let mock = screen_mock(1000, 800);
    mock.with_state(|s| s.ui_tree = Some("e1 Button \"Save\" @3000,100,120,100".into()));
    let a = vision_agent_with(mock.clone(), &grounder, ZoomMode::Off, |_| {}).await;
    let (r, g) = a.click_target("click on the Save button").await;
    assert!(g.is_none(), "{}", r.render());
    assert!(r.message.contains("another display"), "{}", r.message);
    assert_eq!(grounder.requests().len(), 0);
    assert!(mock.state().gestures.is_empty());
}

#[tokio::test]
async fn a_window_on_another_display_is_captured_as_a_window_and_clicked() {
    let grounder = MockOpenAi::start().await;
    grounder.push(MockReply::Text(r#"{"x":500,"y":250}"#.into()));
    let mut cfg = screen_cfg(1000, 800);
    // The window sits on a display to the right of the main one, origin (3000, 100).
    let win = MockScreen {
        origin_x: 3000.0,
        origin_y: 100.0,
        screen_per_pixel: 1.0,
        ..cfg.screen.clone().unwrap()
    };
    cfg.window_screen = Some(win);
    let mock = MockExecutor::with_config(cfg);
    mock.with_state(|s| s.ui_tree = Some("e1 Button \"Save\" @3440,300,120,100".into()));
    let a = vision_agent_with(mock.clone(), &grounder, ZoomMode::Off, |_| {}).await;
    let (r, g) = a.click_target("click on the Save button").await;
    assert!(g.is_some(), "{}", r.render());
    // Grounder point (500,250) in a 1000x800 window image at origin (3000,100), 1 point per pixel.
    let clicks = mock.state().gestures.clone();
    assert_eq!(clicks.len(), 1, "{clicks:?}");
    assert!(clicks[0].contains("3500,350"), "{clicks:?}");
}

/// An address nothing listens on, until a test starts a server there.
fn free_address() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    l.local_addr().expect("address").to_string()
}

#[tokio::test]
async fn an_unreachable_model_is_said_plainly_and_a_remark_stays_silent() {
    let url = format!("http://{}/v1", free_address());
    let a = agent_with(MockExecutor::new(), Some(url), Answer::Yes).await;
    let asked = say(&a, "Could you please tidy my windows?").await;
    assert_eq!(asked.route, Route::Error);
    let heard = asked.reply.unwrap_or_default();
    assert!(heard.contains("cannot reach my model"), "{heard}");
    assert!(asked.calls.is_empty());
    let remark = say(&a, "That was really slow today.").await;
    let heard = remark.reply.unwrap_or_default();
    assert!(!heard.contains("model"), "{heard}");
}

#[tokio::test]
async fn a_request_is_tried_again_when_the_model_comes_back() {
    let address = free_address();
    let url = format!("http://{address}/v1");
    let a = agent_with(MockExecutor::new(), Some(url), Answer::Yes).await;
    let back = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let model = MockOpenAi::start_at(&address).await;
        model.push(MockReply::Text("Which windows do you mean?".into()));
        model
    });
    let r = say(&a, "Could you please tidy my windows?").await;
    let _model = back.await.expect("server task");
    assert_ne!(r.route, Route::Error, "{}", r.render());
    assert_eq!(r.reply.as_deref(), Some("Which windows do you mean?"));
}

// The calls are counted, not only the end state: a tab too many is a loss even when the tabs
// left happen to look right.
#[tokio::test]
async fn a_counted_close_sends_no_more_closes_than_were_asked_for() {
    for (said, closes) in [
        ("close the last two Weather tabs", 2),
        ("could you close both Weather tabs", 2),
        ("close the Recipes tab", 1),
    ] {
        let mock = MockExecutor::from_state(nf_testkit::MockState {
            running: vec!["Safari".into()],
            tabs: ["Weather", "Recipes", "Weather", "Weather", "Home"]
                .map(String::from)
                .to_vec(),
            tab_urls: (0..5).map(|i| format!("https://example.com/{i}")).collect(),
            ..nf_testkit::MockState::default()
        });
        let model = MockOpenAi::start().await;
        // A model that keeps planning the same close.
        let name = if said.contains("Recipes") {
            "Recipes"
        } else {
            "Weather"
        };
        model.set_fallback(move |_| {
            MockReply::ToolCalls(vec![
                (
                    "browser_tab_close".into(),
                    json!({"browser": "Safari", "match": name}),
                ),
                (
                    "browser_tab_close".into(),
                    json!({"browser": "Safari", "match": name}),
                ),
            ])
        });
        let a = agent_with(mock.clone(), Some(model.base_url()), Answer::Yes).await;
        let r = say(&a, said).await;
        let sent = mock
            .calls()
            .iter()
            .filter(|c| c.name == "browser_tab_close")
            .count();
        assert_eq!(sent, closes, "{said}: {}", r.render());
    }
}
