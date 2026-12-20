//! A long synthetic session against the mock executor and the mock model host: 150 turns of a
//! mixed workload (planner calls, planner replies, fast-path commands, screen clicks, a like).
//! It records, per turn, the time of each stage, the size of the planner prompt and the number of
//! executor calls, and checks that none of them grows with the length of the session. Set
//! `NF_REPLAY_OUT=/path/file.jsonl` to keep the per-turn rows (the project notes
//! has the numbers). Nothing here touches the real machine.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply, MockState, MockWindow};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice};
use serde_json::{json, Value};
use std::io::Write;
use std::sync::Arc;

const CHATS: &str = "e1 Button \"New chat\" @10,10,30,30\n e2 SearchField \"Search\" @50,10,200,30\n e3 Row \"Mum | tell me when you land | 10:42\" @0,100,300,60\n e4 Row \"Priya Sharma | ok | Yesterday\" @0,160,300,60\n e5 Row \"Aryan Bains | see you | Monday\" @0,220,300,60\n e6 Row \"Work group | lunch? | Yesterday\" @0,280,300,60\n e7 TextArea \"Type a message\" @310,500,400,40\n e8 Button \"Like\" @900,300,40,40";

fn win(app: &str, title: &str, focused: bool) -> MockWindow {
    MockWindow {
        app: app.into(),
        title: title.into(),
        focused,
        ..MockWindow::default()
    }
}

fn state() -> MockState {
    MockState {
        running: vec!["Google Chrome".into(), "WhatsApp".into(), "Notes".into()],
        windows: vec![
            win("Google Chrome", "YouTube", true),
            win("WhatsApp", "WhatsApp", false),
            win("Notes", "Todo", false),
        ],
        tabs: vec!["YouTube".into(), "Inbox".into(), "Docs".into()],
        tab_urls: vec![
            "https://www.youtube.com/shorts/abc".into(),
            "https://mail.example.com".into(),
            "https://docs.example.com".into(),
        ],
        installed: Some(vec![
            "Google Chrome".into(),
            "WhatsApp".into(),
            "Notes".into(),
            "Safari".into(),
        ]),
        ui_tree: Some(CHATS.into()),
        ..MockState::default()
    }
}

fn rss_mb() -> f64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok();
    out.and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse::<f64>().ok())
        .map_or(0.0, |kb| kb / 1024.0)
}

fn prompt_chars(req: &Value) -> usize {
    req["messages"]
        .as_array()
        .map(|m| {
            m.iter()
                .map(|x| x["content"].as_str().map_or(0, |s| s.chars().count()))
                .sum()
        })
        .unwrap_or(0)
}

fn mean(v: &[f64]) -> f64 {
    if v.is_empty() {
        0.0
    } else {
        v.iter().sum::<f64>() / v.len() as f64
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_session_does_not_grow() {
    let model = MockOpenAi::start().await;
    let sizes: Arc<std::sync::Mutex<Vec<usize>>> = Arc::default();
    let sizes2 = sizes.clone();
    model.set_fallback(move |req| {
        sizes2.lock().unwrap().push(prompt_chars(req));
        let text = req["messages"]
            .as_array()
            .and_then(|m| m.last())
            .and_then(|m| m["content"].as_str())
            .unwrap_or("")
            .to_lowercase();
        if text.contains("time is it") {
            MockReply::Text("It is noon.".into())
        } else {
            MockReply::ToolCalls(vec![("audio_change_volume".into(), json!({"delta": 1}))])
        }
    });
    let mock = MockExecutor::from_state(state());
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.planner.host.base_url = model.base_url();
    cfg.planner.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 3000;
    cfg.safety.floor.click_pacing_ms = 0;
    cfg.context.machine = true;
    cfg.perception.poll_ms = 5;
    cfg.perception.start_wait_ms = 20;
    cfg.perception.settle_ms = 20;
    cfg.perception.settle_cap_ms = 100;
    let inst = mock.state().installed;
    let agent = Agent::new(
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
    agent.set_host_apps(vec!["Terminal".into()]);

    let phrases = [
        "could you please tidy up the thing number {}",
        "what time is it",
        "increase the volume by ten percent",
        "click on Aryan Bains",
        "open Notes",
        "could you like this video",
    ];
    let only: Option<usize> = std::env::var("NF_REPLAY_ONLY")
        .ok()
        .and_then(|v| v.parse().ok());
    let turns = 150;
    let mut rows: Vec<Value> = Vec::new();
    let mut prompt = Vec::new();
    let mut calls_per_turn = Vec::new();
    let mut total = Vec::new();
    let rss0 = rss_mb();
    let mut seen_requests = 0;
    for i in 0..turns {
        let text = phrases[only.unwrap_or(i % phrases.len())].replace("{}", &i.to_string());
        let calls0 = mock.calls().len();
        let rep = agent.handle(Transcript::from_text(&text)).await;
        let (pc, planner_requests) = {
            let g = sizes.lock().unwrap();
            let pc = g[seen_requests..].iter().copied().max().unwrap_or(0);
            let n = g.len() - seen_requests;
            seen_requests = g.len();
            (pc, n)
        };
        let all_calls = mock.calls();
        let names: Vec<String> = all_calls[calls0..].iter().map(|c| c.name.clone()).collect();
        let ncalls = names.len();
        let mut stages = serde_json::Map::new();
        for s in &rep.stages {
            let e = stages.entry(s.stage.clone()).or_insert(json!(0.0));
            *e = json!(e.as_f64().unwrap_or(0.0) + s.millis());
        }
        rows.push(json!({
            "turn": i, "request": text, "route": format!("{:?}", rep.route),
            "total_ms": rep.total_ms, "stages": stages,
            "prompt_chars": pc, "planner_requests": planner_requests,
            "executor_calls": ncalls, "tools": names, "rss_mb": rss_mb(),
        }));
        if pc > 0 {
            prompt.push(pc as f64);
        }
        calls_per_turn.push(ncalls as f64);
        total.push(rep.total_ms);
    }
    if let Ok(path) = std::env::var("NF_REPLAY_OUT") {
        let mut f = std::fs::File::create(path).unwrap();
        for r in &rows {
            writeln!(f, "{r}").unwrap();
        }
    }
    let n = prompt.len();
    let k = 20.min(n);
    let (p_first, p_last) = (mean(&prompt[..k]), mean(&prompt[n - k..]));
    let (c_first, c_last) = (
        mean(&calls_per_turn[..30]),
        mean(&calls_per_turn[turns - 30..]),
    );
    let (t_first, t_last) = (mean(&total[..30]), mean(&total[turns - 30..]));
    let rss_growth = rss_mb() - rss0;
    println!(
        "prompt chars first20 {p_first:.0} last20 {p_last:.0}; executor calls/turn first30 {c_first:.2} last30 {c_last:.2}; total ms first30 {t_first:.1} last30 {t_last:.1}; rss growth {rss_growth:.1} MB"
    );
    assert!(p_last <= p_first * 1.15 + 300.0, "prompt grows");
    assert!(c_last <= c_first * 1.2 + 0.5, "executor calls grow");
    assert!(t_last <= t_first * 2.0 + 50.0, "turn time grows");
    assert!(rss_growth < 80.0, "memory grows: {rss_growth} MB");
}
