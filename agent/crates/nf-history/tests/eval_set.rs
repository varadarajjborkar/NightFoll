//! The eval sets under `evals/context/`, with floors the engine must keep.

use nf_config::HistoryConfig;
use nf_history::{eval, Gate};
use std::path::PathBuf;

fn path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../evals/context")
        .join(name)
}

fn cfg() -> HistoryConfig {
    HistoryConfig {
        enabled: true,
        ..HistoryConfig::default()
    }
}

fn run(name: &str) -> eval::Report {
    let cases = eval::load(&path(name)).unwrap();
    assert!(!cases.is_empty());
    let r = eval::run(&cases, &cfg(), Gate::default());
    println!("{}", r.summary(name));
    r
}

#[test]
fn dev_set_has_no_false_injection_and_full_recall() {
    let r = run("history_cases.jsonl");
    let (fi, traps) = r.false_injections();
    assert!(traps >= 20, "the set must keep its traps");
    assert_eq!(fi, 0, "false injections: {}", r.summary("dev"));
    let (hit, n) = r.recall();
    assert!(
        hit * 100 >= n * 95,
        "recall {hit}/{n}: {}",
        r.summary("dev")
    );
    assert!(r.max_card_tokens() <= 300 && r.max_tokens() <= 900);
    assert!(r.micros(0.95) < 50_000);
}

#[test]
fn sealed_set_holds_up() {
    let r = run("history_sealed.jsonl");
    let (fi, _) = r.false_injections();
    assert_eq!(fi, 0, "{}", r.summary("sealed"));
    let (hit, n) = r.recall();
    assert!(
        hit * 100 >= n * 85,
        "recall {hit}/{n}: {}",
        r.summary("sealed")
    );
}

#[test]
fn each_part_of_the_gate_earns_its_place() {
    let cases = eval::load(&path("history_cases.jsonl")).unwrap();
    let full = eval::run(&cases, &cfg(), Gate::default());
    let no_cue = eval::run(
        &cases,
        &cfg(),
        Gate {
            cue: false,
            ..Gate::default()
        },
    );
    assert!(
        no_cue.false_injections().0 > full.false_injections().0 + 5,
        "without the cue gate the traps leak"
    );
    let no_margin = eval::run(
        &cases,
        &cfg(),
        Gate {
            margin: false,
            ..Gate::default()
        },
    );
    assert!(
        no_margin.asks().0 < full.asks().0,
        "without the margin nothing is asked"
    );
}

#[test]
fn long_gaps_are_answered_at_every_bin() {
    let r = run("history_cases.jsonl");
    for (gap, (hit, n)) in r.recall_by_gap() {
        assert_eq!(hit, n, "gap {gap}");
    }
}
