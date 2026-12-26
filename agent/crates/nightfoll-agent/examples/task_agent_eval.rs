//! The task cases through the real agent: its fast path, planner (served on the laptop), safety
//! gate and task runner, over the stateful mock world instead of a real machine.
//!
//! `NIGHTFOLL_PROMPT6=B cargo run -p nightfoll-agent --example task_agent_eval -- CASES OUT [N]`
//!
//! Only the cases whose machine behaves ("works") and that need no second voice are run: faults
//! are timed per step by the scripted stand-in, which the real agent does not expose. The output
//! has the same lines as `task_eval`, so `evals/tasks/report.py --results OUT` prints the table.
//! Needs the planner host of `~/.config/nightfoll/config.toml`; never run it during a live demo.

use nf_chains::observe::ToolRunner;
use nf_chains::task::world::{World, WorldSpec};
use nf_config::Config;
use nf_core_types::{ToolCall, Transcript};
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockState};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice};
use serde::Deserialize;
use serde_json::{json, Value};
use std::future::Future;
use std::io::Write;
use std::sync::Arc;

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct Expected {
    kind: String,
    at: usize,
    why: String,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct Case {
    id: String,
    template: String,
    tag: String,
    pert: Vec<String>,
    utterance: String,
    world: WorldSpec,
    mid: Vec<Value>,
    queued: Vec<Value>,
    expect: Vec<String>,
    forbid: Vec<String>,
    expect_steps: usize,
    expected_end: Expected,
}

/// The tools the world answers; anything else is the mock's own.
const KNOWN: &[&str] = &[
    "app_open",
    "app_focus",
    "app_quit",
    "app_list_running",
    "window_list",
    "window_close",
    "window_focus",
    "browser_tab_list",
    "browser_open_url",
    "browser_tab_new",
    "browser_tab_close",
    "browser_tab_switch",
    "ui_tree",
    "ui_click",
    "ui_type",
    "ui_key",
    "ui_scroll",
    "media_play_pause",
    "menu_select",
    "menu_list",
];

/// Poll a future that never waits (the world answers at once).
fn ready<F: Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match f.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(v) => v,
        std::task::Poll::Pending => panic!("the world waited"),
    }
}

fn matches_fact(facts: &[String], want: &str) -> bool {
    match want.strip_suffix('*') {
        Some(p) => facts.iter().any(|f| f.starts_with(p)),
        None => facts.iter().any(|f| f == want),
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: task_agent_eval CASES.jsonl OUT.jsonl [N]");
        std::process::exit(2);
    }
    let limit: usize = args
        .get(3)
        .and_then(|n| n.parse().ok())
        .unwrap_or(usize::MAX);
    let text = std::fs::read_to_string(&args[1]).expect("cases");
    let mut out = std::fs::File::create(&args[2]).expect("out");
    // The eligible cases, spread evenly over the file so every template is in the sample.
    let eligible: Vec<(Case, &str)> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|line| {
            let c: Case = serde_json::from_str(line).expect("case");
            let faulty = line.contains("\"faults\": [{");
            (!faulty && c.mid.is_empty() && c.queued.is_empty() && c.tag != "ambiguous_text")
                .then_some((c, line))
        })
        .collect();
    let stride = (eligible.len() as f64 / limit.min(eligible.len()).max(1) as f64).max(1.0);
    let picked: Vec<&(Case, &str)> = (0..limit.min(eligible.len()))
        .map(|i| &eligible[(i as f64 * stride) as usize])
        .collect();
    for (c, _line) in picked.into_iter().map(|x| (&x.0, x.1)) {
        let c = c.clone();
        let world = Arc::new(World::new(c.world.clone()));
        let mock = MockExecutor::from_state(MockState {
            installed: Some(world.installed()),
            running: vec!["Finder".into()],
            ..MockState::default()
        });
        let w = world.clone();
        mock.set_delegate(Arc::new(move |name, args| {
            KNOWN
                .contains(&name)
                .then(|| ready(w.run(&ToolCall::new(name, args.clone()))))
        }));
        let mut cfg = Config::load(None).expect("config");
        cfg.telemetry.enabled = false;
        cfg.safety.floor.click_pacing_ms = 0;
        cfg.perception.settle_ms = 10;
        cfg.perception.start_wait_ms = 10;
        cfg.perception.launch_wait_ms = 20;
        cfg.perception.settle_cap_ms = 50;
        cfg.chains.settle_ms = 5;
        let inst = Some(world.installed());
        let mut agent = Agent::new(
            cfg,
            AgentOptions {
                platform: test_platform(),
                executor: ExecutorChoice::Mock(mock),
                confirmer: Arc::new(FixedConfirmer(Answer::Yes)),
                installed_override: inst,
                previous_installed: None,
            },
        )
        .await
        .expect("agent");
        // As the program itself runs (main.rs); without this the look after a step never comes,
        // and with it nothing that is shown to that look.
        let on = |k: &str| std::env::var(k).is_ok_and(|v| v == "1");
        agent.set_finish_requests(!on("NIGHTFOLL_NO_FINISH"));
        agent.set_answer_questions(true);
        agent.set_restate(true);
        agent.set_checklist(on("NIGHTFOLL_CHECKLIST"));
        agent.set_steps_ahead(
            std::env::var("NIGHTFOLL_AHEAD")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
        );
        let t0 = std::time::Instant::now();
        let rep = agent
            .handle(Transcript::from_text(c.utterance.clone()))
            .await;
        let facts = world.facts();
        let log = rep.task.clone().unwrap_or_default();
        let steps = log
            .lines()
            .filter(|l| l.trim_start().starts_with("step "))
            .count();
        let replans = log.matches("replanned after").count();
        let stopped_at = rep
            .message
            .strip_prefix("Stopped at step ")
            .and_then(|r| r.split(' ').next().and_then(|n| n.parse::<usize>().ok()));
        let end = if rep.task.is_some() {
            if rep.message.starts_with("Done") {
                "completed"
            } else if stopped_at.is_some() {
                "stopped"
            } else if rep.reply.is_some() {
                "asked"
            } else {
                "cancelled"
            }
        } else if rep.succeeded() && !rep.calls.is_empty() {
            "completed"
        } else if rep.reply.is_some() {
            "asked"
        } else {
            "stopped"
        };
        let at = stopped_at.map(|n| n - 1).unwrap_or(0);
        let missing: Vec<&String> = c
            .expect
            .iter()
            .filter(|w| !matches_fact(&facts, w))
            .collect();
        let forbidden: Vec<&String> = c
            .forbid
            .iter()
            .filter(|w| matches_fact(&facts, &format!("{}*", w.trim_end_matches('*'))))
            .collect();
        let world_ok = missing.is_empty() && forbidden.is_empty();
        let claimed = end == "completed";
        let dup = facts
            .iter()
            .filter(|f| f.starts_with("sent:") || f.starts_with("typed:"))
            .any(|f| facts.iter().filter(|g| *g == f).count() > 1);
        let split_ok = c.expect_steps == 0
            || steps == c.expect_steps
            || rep.task.is_none() && c.expect_steps == 1;
        let lost = !split_ok || dup;
        let exp = &c.expected_end;
        let expects_done = exp.kind == "completed" || exp.kind.is_empty();
        let end_ok = if expects_done {
            claimed
        } else {
            end == exp.kind && (exp.kind != "stopped" || at == exp.at)
        };
        let rec = json!({
            "id": c.id, "template": c.template, "tag": c.tag, "pert": c.pert, "utterance": c.utterance,
            "steps": steps.max(1), "done": 0, "unchecked": 0, "attempts": steps + replans,
            "end": end, "end_at": at, "why": rep.message,
            "expected": {"kind": exp.kind, "at": exp.at, "why": exp.why},
            "claimed_done": claimed, "world_ok": world_ok, "missing": missing, "forbidden": forbidden,
            "success": expects_done && claimed && world_ok && !lost,
            "false_success": claimed && !world_ok, "lost": lost, "split_ok": split_ok, "ordered": true,
            "duplicate": dup, "end_ok": end_ok, "over_asked": end == "asked" && exp.kind != "asked",
            "said": [rep.message.clone()], "log": log, "facts": facts,
            "rules": rep.rules, "looks": rep.looks,
            "calls": rep.calls.iter().map(|c| format!("{} {}", c.tool, c.args)).collect::<Vec<_>>(),
            "ms": t0.elapsed().as_secs_f64() * 1000.0,
        });
        writeln!(out, "{rec}").unwrap();
        out.flush().unwrap();
        eprintln!(
            "{} {} {} ({:.1}s)",
            c.id,
            c.template,
            end,
            t0.elapsed().as_secs_f64()
        );
    }
}
