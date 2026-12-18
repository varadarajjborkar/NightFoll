//! End to end: fast path, planner, safety and executor wired together against
//! the mock executor and the mock OpenAI server. Nothing here touches the real
//! machine.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockConfig, MockExecutor, MockOpenAi, MockReply};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, Route};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

async fn agent_with(mock: MockExecutor, url: Option<String>, answer: Answer) -> Agent {
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.planner.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 3000;
    if let Some(u) = url {
        cfg.planner.host.base_url = u;
    }
    Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock),
            confirmer: Arc::new(FixedConfirmer(answer)),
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
    assert_eq!(names, ["fastpath", "safety", "executor"]);
    assert!(r.first_action_ms.is_some());
}

#[tokio::test]
async fn compound_fast_path_runs_in_order() {
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), None, Answer::No).await;
    let r = say(&a, "open Notes and turn the volume up by 10").await;
    assert_eq!(r.route, Route::Fast);
    let calls = mock.calls();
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
async fn next_tab_uses_the_frontmost_browser_or_defers() {
    let model = MockOpenAi::start().await;
    model.push(MockReply::Text("Which browser?".into()));
    let mock = MockExecutor::new();
    let a = agent_with(mock.clone(), Some(model.base_url()), Answer::No).await;
    // Frontmost is Finder in the default mock state: deferred to the planner.
    let r = say(&a, "next tab").await;
    assert_eq!(r.route, Route::Reply);
    // Bring a browser to the front, then the fast path emits a relative move.
    say(&a, "open Safari").await;
    let r = say(&a, "next tab").await;
    assert_eq!(r.route, Route::Fast, "{}", r.render());
    assert_eq!(mock.calls().last().unwrap().name, "browser_tab_switch");
    assert_eq!(
        mock.calls().last().unwrap().arguments,
        json!({"relative": "next"})
    );
    assert_eq!(mock.state().current_tab, 1);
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
    assert!(r.message.contains("planner"));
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
    assert_eq!(tools.len(), 49);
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
