//! Run the history eval set and print the numbers, with ablations.
//!
//! `cargo run -p nf-history --example history_eval -- ../evals/context/history_cases.jsonl`

use nf_config::HistoryConfig;
use nf_history::eval;
use nf_history::Gate;
use std::path::PathBuf;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let verbose = args.iter().any(|a| a == "--ablations");
    args.retain(|a| !a.starts_with("--"));
    let path = args
        .first()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("../evals/context/history_cases.jsonl"));
    let cases = eval::load(&path).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2);
    });
    let cfg = HistoryConfig {
        enabled: true,
        ..HistoryConfig::default()
    };
    let full = eval::run(&cases, &cfg, Gate::default());
    print!("{}", full.summary("full gate"));
    if verbose {
        for (name, g) in [
            (
                "ablation: cue gate off (always look up)",
                Gate {
                    cue: false,
                    ..Gate::default()
                },
            ),
            (
                "ablation: structure guard off (lexical hits count)",
                Gate {
                    structure: false,
                    ..Gate::default()
                },
            ),
            (
                "ablation: margin off (never ask)",
                Gate {
                    margin: false,
                    ..Gate::default()
                },
            ),
        ] {
            let r = eval::run(&cases, &cfg, g);
            let (fn_, fd) = r.false_injections();
            let (rn, rd) = r.recall();
            let (an, ad) = r.asks();
            println!(
                "{name}: passed {}/{}, recall {rn}/{rd}, false injection {fn_}/{fd}, ask {an}/{ad}",
                r.passed(),
                r.results.len()
            );
        }
    }
}
