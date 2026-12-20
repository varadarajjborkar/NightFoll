//! Classifies labelled utterances with the command gate and prints one JSON line each.
//!
//! `cargo run -p nf-chains --example gate_eval -- evals/chains/gate_cases.jsonl`

use nf_chains::gate::{classify, Kind};
use serde_json::{json, Value};

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("usage: gate_eval <cases.jsonl>");
    let text = std::fs::read_to_string(path).expect("read cases");
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let v: Value = serde_json::from_str(line).expect("json");
        let said = v["text"].as_str().unwrap_or("");
        let g = classify(said);
        let pred = match g.kind {
            Kind::Command => "command",
            Kind::Question => "question",
            Kind::Remark => "remark",
        };
        println!(
            "{}",
            json!({"text": said, "label": v["label"], "pred": pred, "why": g.why})
        );
    }
}
