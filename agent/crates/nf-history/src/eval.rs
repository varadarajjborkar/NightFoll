//! The evaluation of the gate on synthetic activity streams (`evals/context/history_cases.jsonl`).
//!
//! Each case replays a stream of observations (with ground-truth episode labels the engine never
//! sees) into a fresh in-memory diary, then asks one request and compares the decision with the
//! expected one: inject the labelled episode, ask between two, or inject nothing. Reported: recall
//! at 1 by gap, false injection on traps, ask accuracy, block sizes and latency.

use crate::retrieve::{Decision, Gate};
use crate::types::{Kind, Obs};
use crate::History;
use nf_config::HistoryConfig;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

/// Reference time of every case: Sunday 2026-12-20 15:00:00 UTC.
pub const NOW: i64 = 1_797_778_800;

/// One observation of a case.
#[derive(Debug, Clone, Deserialize)]
pub struct CaseEvent {
    /// Minutes before now (negative).
    pub t: f64,
    /// Kind name (default `focus`).
    #[serde(default)]
    pub kind: Option<String>,
    /// App.
    #[serde(default)]
    pub app: String,
    /// Window title.
    #[serde(default)]
    pub title: String,
    /// URL.
    #[serde(default)]
    pub url: Option<String>,
    /// File path.
    #[serde(default)]
    pub file: Option<String>,
    /// Request text.
    #[serde(default)]
    pub request: Option<String>,
    /// Ground-truth episode label (never shown to the engine).
    #[serde(default)]
    pub ep: Option<String>,
}

/// What a case expects.
#[derive(Debug, Clone, Deserialize)]
pub struct Expect {
    /// `inject`, `ask` or `nothing`.
    pub outcome: String,
    /// For `inject`: the label of the episode.
    #[serde(default)]
    pub ep: Option<String>,
    /// For `ask`: the labels of the two episodes.
    #[serde(default)]
    pub options: Vec<String>,
    /// Texts that must not appear in anything injected.
    #[serde(default)]
    pub forbid: Vec<String>,
}

/// One case.
#[derive(Debug, Clone, Deserialize)]
pub struct Case {
    /// Case id.
    pub id: String,
    /// What the case tests.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Gap bin of the answer (`30m`, `2h`, `5h`, `24h`), for the recall table.
    #[serde(default)]
    pub gap: Option<String>,
    /// The stream.
    pub events: Vec<CaseEvent>,
    /// The request asked at "now".
    pub request: String,
    /// What should happen.
    pub expect: Expect,
}

/// The result of one case.
#[derive(Debug, Clone)]
pub struct CaseResult {
    /// Case id.
    pub id: String,
    /// Expected outcome name.
    pub expected: String,
    /// What the engine decided.
    pub got: String,
    /// Label of the episode injected or asked about first.
    pub got_ep: Option<String>,
    /// Passed.
    pub pass: bool,
    /// Estimated tokens of trail plus card.
    pub tokens: usize,
    /// Tokens of the card alone.
    pub card_tokens: usize,
    /// Microseconds of the decision.
    pub micros: u64,
    /// Why, for a failing case.
    pub why: String,
}

/// All results with the summary numbers.
#[derive(Debug, Clone)]
pub struct Report {
    /// Per case.
    pub results: Vec<CaseResult>,
    /// Tags per case id, for slicing.
    pub tags: BTreeMap<String, Vec<String>>,
    /// Gap per case id.
    pub gaps: BTreeMap<String, String>,
}

/// Load a JSONL file of cases.
pub fn load(path: &Path) -> Result<Vec<Case>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(i, l)| serde_json::from_str(l).map_err(|e| format!("line {}: {e}", i + 1)))
        .collect()
}

fn obs_of(ev: &CaseEvent) -> Obs {
    let ts = NOW + (ev.t * 60.0) as i64;
    let kind = match ev.kind.as_deref() {
        Some(k) => Kind::parse(k),
        None if ev.request.is_some() => Kind::Request,
        None => Kind::Focus,
    };
    Obs {
        ts,
        kind,
        app: ev.app.clone(),
        title: ev.title.clone(),
        url: ev.url.clone(),
        file: ev.file.clone(),
        request: ev.request.clone(),
        outcome: None,
    }
}

/// Run one case.
pub fn run_case(case: &Case, cfg: &HistoryConfig, gate: Gate) -> CaseResult {
    let mut h = History::in_memory(cfg).expect("in-memory diary");
    let mut labels: BTreeMap<i64, BTreeMap<String, usize>> = BTreeMap::new();
    let mut events: Vec<&CaseEvent> = case.events.iter().collect();
    events.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    for ev in events {
        if let Ok(Some(id)) = h.observe(&obs_of(ev)) {
            if let Some(l) = &ev.ep {
                *labels.entry(id).or_default().entry(l.clone()).or_default() += 1;
            }
        }
    }
    let label_of = |id: i64| -> Option<String> {
        labels
            .get(&id)
            .and_then(|m| m.iter().max_by_key(|(_, n)| **n).map(|(l, _)| l.clone()))
    };
    let (decision, _) = h.decide(&case.request, NOW, gate).expect("decide");
    let inj = h.context(&case.request, NOW).expect("context");
    let (got, got_ep) = match &decision {
        Decision::Inject { episode, .. } => ("inject", label_of(*episode)),
        Decision::Ask { episodes, .. } => ("ask", episodes.first().and_then(|e| label_of(*e))),
        Decision::Nothing(_) => ("nothing", None),
    };
    let mut why = String::new();
    let pass = match case.expect.outcome.as_str() {
        "inject" => got == "inject" && got_ep == case.expect.ep,
        "ask" => {
            if let Decision::Ask { episodes, .. } = &decision {
                let mut g: Vec<String> = episodes.iter().filter_map(|e| label_of(*e)).collect();
                let mut w = case.expect.options.clone();
                g.sort();
                w.sort();
                g == w
            } else {
                false
            }
        }
        _ => got == "nothing",
    };
    let text = inj.text();
    let leaked = case
        .expect
        .forbid
        .iter()
        .find(|f| text.contains(f.as_str()));
    let pass = pass && leaked.is_none();
    if !pass {
        why = format!(
            "expected {:?}, got {got} {got_ep:?} ({decision:?}) leaked {leaked:?}",
            case.expect
        );
    }
    CaseResult {
        id: case.id.clone(),
        expected: case.expect.outcome.clone(),
        got: got.to_string(),
        got_ep,
        pass,
        tokens: inj.tokens,
        card_tokens: nf_context::est_tokens(&inj.card),
        micros: inj.micros,
        why,
    }
}

/// Run every case.
pub fn run(cases: &[Case], cfg: &HistoryConfig, gate: Gate) -> Report {
    let results = cases.iter().map(|c| run_case(c, cfg, gate)).collect();
    Report {
        results,
        tags: cases
            .iter()
            .map(|c| (c.id.clone(), c.tags.clone()))
            .collect(),
        gaps: cases
            .iter()
            .filter_map(|c| c.gap.clone().map(|g| (c.id.clone(), g)))
            .collect(),
    }
}

fn pct(n: usize, d: usize) -> String {
    if d == 0 {
        "n/a".into()
    } else {
        format!("{:.0}% ({n}/{d})", 100.0 * n as f64 / d as f64)
    }
}

impl Report {
    /// Cases passed.
    pub fn passed(&self) -> usize {
        self.results.iter().filter(|r| r.pass).count()
    }

    /// Recall at 1 over cases that expect an injection.
    pub fn recall(&self) -> (usize, usize) {
        let r: Vec<_> = self
            .results
            .iter()
            .filter(|r| r.expected == "inject")
            .collect();
        (r.iter().filter(|r| r.pass).count(), r.len())
    }

    /// Cases that expect nothing but got a card or a question: (false injections, cases).
    pub fn false_injections(&self) -> (usize, usize) {
        let r: Vec<_> = self
            .results
            .iter()
            .filter(|r| r.expected == "nothing")
            .collect();
        (r.iter().filter(|r| r.got != "nothing").count(), r.len())
    }

    /// Of the cases that expect a question, how many got exactly that: (right, cases).
    pub fn asks(&self) -> (usize, usize) {
        let r: Vec<_> = self
            .results
            .iter()
            .filter(|r| r.expected == "ask")
            .collect();
        (r.iter().filter(|r| r.pass).count(), r.len())
    }

    /// Largest card, in estimated tokens.
    pub fn max_card_tokens(&self) -> usize {
        self.results
            .iter()
            .map(|r| r.card_tokens)
            .max()
            .unwrap_or(0)
    }

    /// Largest trail plus card, in estimated tokens.
    pub fn max_tokens(&self) -> usize {
        self.results.iter().map(|r| r.tokens).max().unwrap_or(0)
    }

    /// Latency percentile in microseconds.
    pub fn micros(&self, p: f64) -> u64 {
        let mut v: Vec<u64> = self.results.iter().map(|r| r.micros).collect();
        v.sort_unstable();
        if v.is_empty() {
            return 0;
        }
        v[((v.len() - 1) as f64 * p).round() as usize]
    }

    /// Recall by gap bin.
    pub fn recall_by_gap(&self) -> BTreeMap<String, (usize, usize)> {
        let mut m: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for r in self.results.iter().filter(|r| r.expected == "inject") {
            if let Some(g) = self.gaps.get(&r.id) {
                let e = m.entry(g.clone()).or_default();
                e.1 += 1;
                e.0 += usize::from(r.pass);
            }
        }
        m
    }

    /// Pass rate per tag.
    pub fn by_tag(&self) -> BTreeMap<String, (usize, usize)> {
        let mut m: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for r in &self.results {
            for t in self.tags.get(&r.id).into_iter().flatten() {
                let e = m.entry(t.clone()).or_default();
                e.1 += 1;
                e.0 += usize::from(r.pass);
            }
        }
        m
    }

    /// A readable summary.
    pub fn summary(&self, name: &str) -> String {
        let (rn, rd) = self.recall();
        let (fn_, fd) = self.false_injections();
        let (an, ad) = self.asks();
        let mut s = format!(
            "{name}: passed {}/{} | recall@1 {} | false injection {} | ask correct {} | max card {} tok, max block {} tok | decide p50 {} us p95 {} us\n",
            self.passed(),
            self.results.len(),
            pct(rn, rd),
            pct(fn_, fd),
            pct(an, ad),
            self.max_card_tokens(),
            self.max_tokens(),
            self.micros(0.5),
            self.micros(0.95)
        );
        for (g, (n, d)) in self.recall_by_gap() {
            s.push_str(&format!("  recall@1 gap {g}: {}\n", pct(n, d)));
        }
        for (t, (n, d)) in self.by_tag() {
            s.push_str(&format!("  tag {t}: {}\n", pct(n, d)));
        }
        for r in self.results.iter().filter(|r| !r.pass) {
            s.push_str(&format!("  FAIL {}: {}\n", r.id, r.why));
        }
        s
    }
}
