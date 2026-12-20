//! Runs the unit-action cases against the simulator and prints one JSON line per case.
//!
//! `cargo run -p nf-chains --example unit_eval -- evals/chains/unit_cases.jsonl`
//!
//! Each case names an action, a starting world and how the simulated machine behaves. The
//! simulator records whether the intended effect really happened, so the report can tell a true
//! success from a false one. `evals/chains/report.py` turns the lines into the table.

use nf_chains::sim::{Behavior, Sim, World};
use nf_chains::unit::{run_unit, FixedAsker, Outcome, RunCfg, UnitAction, UnitKind};
use nf_core_types::ToolCall;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
struct Case {
    id: String,
    kind: String,
    call: Value,
    #[serde(default)]
    world: World,
    behavior: Behavior,
    /// `send:<text>` or `like:<true|false>` for the two kinds built from more than a call.
    #[serde(default)]
    unit: Option<String>,
    #[serde(default)]
    request: String,
    /// What the user answers when asked to confirm.
    #[serde(default = "yes")]
    answer: bool,
}

fn yes() -> bool {
    true
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("usage: unit_eval <cases.jsonl>");
    let text = std::fs::read_to_string(&path).expect("read cases");
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let c: Case = serde_json::from_str(line).unwrap_or_else(|e| panic!("line {}: {e}", n + 1));
        let name = c.call["name"].as_str().unwrap_or("").to_string();
        let call = ToolCall::new(name, c.call["arguments"].clone());
        let unit = match c.unit.as_deref() {
            Some(u) if u.starts_with("send:") => UnitAction::send(call, &u[5..]),
            Some(u) if u.starts_with("like:") => UnitAction::like(call, &u[5..] == "true"),
            _ => UnitAction::from_call(call),
        };
        let sim = Sim::with_world(c.world, c.behavior);
        let cfg = RunCfg {
            settle_ms: 0,
            request: c.request,
        };
        let r = rt.block_on(run_unit(&sim, &FixedAsker(c.answer), &unit, &cfg));
        let (verdict, why) = match &r.outcome {
            Outcome::Done(_) => ("done", String::new()),
            Outcome::Blocked(w) => ("blocked", w.clone()),
            Outcome::Unknown(w) => ("unknown", w.clone()),
            Outcome::HandBack(w) => ("handback", w.clone()),
            Outcome::Declined => ("declined", String::new()),
        };
        debug_assert!(
            UnitKind::parse(&c.kind).is_some(),
            "unknown kind {}",
            c.kind
        );
        println!(
            "{}",
            json!({
                "id": c.id,
                "kind": c.kind,
                "verdict": verdict,
                "why": why,
                "effect": sim.effect(),
                "attempts": r.attempts,
                "recovered": r.recovered.is_some(),
                "asked_to_confirm": !c.answer,
            })
        );
    }
}
