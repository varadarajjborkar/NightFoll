//! Runs generated tasks over the mock world with the scripted planner stand-in.
//!
//! `cargo run -p nf-chains --example task_eval -- evals/tasks/cases.jsonl out.jsonl`
//! One case per line in, one result per line out; `python3 evals/tasks/report.py out.jsonl`
//! prints the table. The cases come from `evals/tasks/make_cases.py`.

use nf_chains::task::contacts;
use nf_chains::task::during::{amend, hear, queued_line, Heard};
use nf_chains::task::run::End;
use nf_chains::task::scripted::Armed;
use nf_chains::task::split::split_steps;
use nf_chains::task::world::{Fault, World, WorldSpec};
use nf_chains::task::{run_task, Ledger, Status, TaskCfg};
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::Write;
use std::sync::Mutex;

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct FaultSpec {
    step: usize,
    fault: Fault,
    attempts: u32,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct Mid {
    at: usize,
    say: String,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct Queued {
    utterance: String,
    expect: Vec<String>,
    expect_steps: usize,
}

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
    utterance: String,
    world: WorldSpec,
    faults: Vec<FaultSpec>,
    mid: Vec<Mid>,
    queued: Vec<Queued>,
    expect: Vec<String>,
    forbid: Vec<String>,
    expect_steps: usize,
    expected_end: Expected,
}

const EVENT_PREFIXES: &[&str] = &[
    "saved:",
    "closed:",
    "sent:",
    "typed:",
    "picked:",
    "discarded:",
];

fn matches_fact(facts: &[String], want: &str) -> Option<usize> {
    match want.strip_suffix('*') {
        Some(p) => facts.iter().position(|f| f.starts_with(p)),
        None => facts.iter().position(|f| f == want),
    }
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
}

struct Ran {
    end: String,
    at: usize,
    why: String,
    say: String,
    log: String,
    steps: usize,
    done: usize,
    unchecked: usize,
    attempts: usize,
}

fn run_one(
    world: &World,
    utterance: &str,
    faults: &[FaultSpec],
    mid: &[Mid],
    queue: &Mutex<Vec<String>>,
    heard: &Mutex<Vec<String>>,
) -> Ran {
    let texts = split_steps(utterance, &[]).unwrap_or_else(|| vec![utterance.to_string()]);
    let mut ledger = Ledger::new(utterance, &texts);
    let fl: Vec<(usize, Fault, u32)> = faults
        .iter()
        .map(|f| (f.step, f.fault, f.attempts.max(1)))
        .collect();
    let doer = Armed::new(world, fl);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let roster = world.contacts();
    let mut hook = |l: &mut Ledger, i: usize| {
        for m in mid.iter().filter(|m| m.at == i) {
            match hear(&m.say) {
                Heard::Cancel => cancel.store(true, std::sync::atomic::Ordering::SeqCst),
                Heard::Amend(c) => {
                    amend(l, &c, &roster);
                }
                Heard::Queue(t) => {
                    heard.lock().unwrap().push(queued_line(&t, utterance));
                    queue.lock().unwrap().push(t);
                }
            }
        }
    };
    let rep = rt().block_on(run_task(
        world,
        &doer,
        &mut ledger,
        &TaskCfg::default(),
        &|| cancel.load(std::sync::atomic::Ordering::SeqCst),
        &mut hook,
    ));
    let (end, at, why) = match &rep.end {
        End::Completed => ("completed".to_string(), 0, String::new()),
        End::Stopped { at, why } => ("stopped".to_string(), *at, why.clone()),
        End::Asked { at, question } => ("asked".to_string(), *at, question.clone()),
        End::Cancelled { at } => ("cancelled".to_string(), *at, String::new()),
    };
    Ran {
        end,
        at,
        why,
        say: rep.say,
        log: rep.log,
        steps: ledger.steps.len(),
        done: ledger
            .steps
            .iter()
            .filter(|s| s.status == Status::Done)
            .count(),
        unchecked: ledger
            .steps
            .iter()
            .filter(|s| s.status == Status::Unchecked)
            .count(),
        attempts: ledger.steps.iter().map(|s| s.attempts as usize).sum(),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: task_eval CASES.jsonl OUT.jsonl");
        std::process::exit(2);
    }
    let text = std::fs::read_to_string(&args[1]).expect("cases file");
    let mut out = std::fs::File::create(&args[2]).expect("out file");
    let _ = contacts::pick; // the same matcher the stand-in uses
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let c: Case = serde_json::from_str(line).expect("case json");
        let world = World::new(c.world.clone());
        let t0 = std::time::Instant::now();
        let queue = Mutex::new(Vec::new());
        let heard = Mutex::new(Vec::new());
        let first = run_one(&world, &c.utterance, &c.faults, &c.mid, &queue, &heard);
        let mut ends = vec![first.end.clone()];
        let mut said = vec![first.say.clone()];
        let mut steps_total = first.steps;
        // A request heard while the task ran is queued, then runs after it, one at a time.
        let pending: Vec<String> = queue.lock().unwrap().clone();
        let mut queued_ok = true;
        if first.end == "completed" || first.end == "stopped" {
            for q in pending.iter() {
                let r = run_one(
                    &world,
                    q,
                    &[],
                    &[],
                    &Mutex::new(vec![]),
                    &Mutex::new(vec![]),
                );
                steps_total += r.steps;
                ends.push(r.end.clone());
                said.push(r.say.clone());
                if r.end != "completed" {
                    queued_ok = false;
                }
            }
        }
        let facts = world.facts();
        let mut want: Vec<String> = c.expect.clone();
        for q in &c.queued {
            want.extend(q.expect.clone());
        }
        let missing: Vec<&String> = want
            .iter()
            .filter(|w| matches_fact(&facts, w).is_none())
            .collect();
        let forbidden: Vec<&String> = c
            .forbid
            .iter()
            .filter(|w| matches_fact(&facts, &format!("{}*", w.trim_end_matches('*'))).is_some())
            .collect();
        let world_ok = missing.is_empty() && forbidden.is_empty() && queued_ok;
        // order of the events among themselves
        let idx: Vec<usize> = want
            .iter()
            .filter(|w| EVENT_PREFIXES.iter().any(|p| w.starts_with(p)))
            .filter_map(|w| matches_fact(&facts, w))
            .collect();
        let ordered = idx.windows(2).all(|p| p[0] <= p[1]);
        // the same event twice: a send or a typing repeated
        let dup = facts
            .iter()
            .filter(|f| f.starts_with("sent:") || f.starts_with("typed:"))
            .any(|f| facts.iter().filter(|g| *g == f).count() > 1);
        let want_steps = c.expect_steps + c.queued.iter().map(|q| q.expect_steps).sum::<usize>();
        let split_ok = want_steps == 0 || want_steps == steps_total;
        let lost = !split_ok || !ordered || dup;
        let claimed_done = ends.iter().all(|e| e == "completed");
        let exp = &c.expected_end;
        let end_ok = match exp.kind.as_str() {
            "completed" => claimed_done,
            k => {
                first.end == k
                    && (exp.at == usize::MAX || first.at == exp.at)
                    && (exp.why.is_empty()
                        || first.why.to_lowercase().contains(&exp.why.to_lowercase()))
            }
        };
        let expects_done = exp.kind == "completed" || exp.kind.is_empty();
        let success = expects_done && claimed_done && world_ok && !lost;
        let false_success = claimed_done && !world_ok;
        let over_asked = first.end == "asked" && exp.kind != "asked";
        let rec = json!({
            "id": c.id, "template": c.template, "tag": c.tag, "utterance": c.utterance,
            "steps": first.steps, "done": first.done, "unchecked": first.unchecked,
            "attempts": first.attempts,
            "end": first.end, "end_at": first.at, "why": first.why,
            "expected": {"kind": exp.kind, "at": exp.at, "why": exp.why},
            "claimed_done": claimed_done, "world_ok": world_ok,
            "missing": missing, "forbidden": forbidden,
            "success": success, "false_success": false_success, "lost": lost,
            "split_ok": split_ok, "ordered": ordered, "duplicate": dup,
            "end_ok": end_ok, "over_asked": over_asked,
            "queued_said": heard.lock().unwrap().clone(),
            "facts": if success { Value::Null } else { json!(facts) },
            "said": said, "log": if success { Value::Null } else { Value::String(first.log.clone()) },
            "ms": t0.elapsed().as_secs_f64() * 1000.0,
        });
        writeln!(out, "{rec}").unwrap();
    }
}
