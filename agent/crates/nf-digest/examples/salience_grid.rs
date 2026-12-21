//! Grid search of the ranker weights on evals/prompt6/cases.jsonl (offline, no planner).
//!
//! For every case with a click as its first accepted step (or none at all), the ranker's verdict is
//! scored: acting on an accepted element is right, acting on any other element is a wrong action,
//! anything else is left to the later stages. Weights are chosen on the dev split by
//! `correct - 4 * wrong`, then the winner is scored once on the test split.
//!
//!   salience_grid evals/prompt6/cases.jsonl
use nf_digest::{
    named_element, ordinal_among, ordinal_pick, parse_utterance, rank_elements, salience_decide,
    Verdict, Weights,
};
use nf_screen::parse_tree;
use serde_json::Value;

struct Case {
    split: String,
    kind: String,
    text: String,
    tree: String,
    clicks: Vec<String>,
    ok_none: bool,
}

fn load(path: &str) -> Vec<Case> {
    let mut out = Vec::new();
    for line in std::fs::read_to_string(path).unwrap().lines() {
        let v: Value = serde_json::from_str(line).unwrap();
        let exp = &v["expect"];
        let accept = exp["accept"].as_array().cloned().unwrap_or_default();
        let clicks: Vec<String> = accept
            .iter()
            .filter_map(|alt| alt.get(0))
            .filter_map(|s| s.get("ref").and_then(Value::as_str).map(str::to_string))
            .collect();
        // Only cases the click route may own: a click is accepted, or nothing should be clicked.
        let non_click_alt = accept
            .iter()
            .any(|alt| alt.get(0).is_some_and(|s| s.get("click").is_none()));
        if clicks.is_empty() && exp["type"] == "act" {
            continue;
        }
        out.push(Case {
            split: v["split"].as_str().unwrap().into(),
            kind: v["kind"].as_str().unwrap().into(),
            text: v["text"].as_str().unwrap().into(),
            tree: v["state"]["ui_tree"].as_str().unwrap().into(),
            clicks,
            ok_none: exp["type"] != "act" || non_click_alt,
        });
    }
    out
}

fn score(cases: &[Case], split: &str, w: &Weights) -> (i64, i64, i64) {
    let (mut ok, mut wrong, mut passed) = (0, 0, 0);
    for c in cases.iter().filter(|c| c.split == split) {
        let u = parse_utterance(&c.text);
        if !u.click_like() || u.scoped() {
            passed += 1;
            continue;
        }
        let els = parse_tree(&c.tree);
        let list = rank_elements(&u, &els, &[], w);
        let pick = ordinal_among(&u, &list, &els, w)
            .or_else(|| {
                (u.ordinal.is_some()
                    && list.first().is_none_or(|t| f64::from(t.name) < w.ask_floor))
                .then(|| ordinal_pick(&u, &els))
                .flatten()
            })
            .or_else(|| named_element(&u, &els, &[]))
            .or_else(|| match salience_decide(&list, w) {
                Verdict::Act(c) => Some(c),
                _ => None,
            });
        match pick {
            Some(p) if c.clicks.contains(&p.r#ref) => ok += 1,
            Some(_) => wrong += 1,
            None => passed += 1,
        }
        let _ = (&c.kind, c.ok_none);
    }
    (ok, wrong, passed)
}

fn main() {
    let path = std::env::args().nth(1).expect("cases.jsonl");
    let cases = load(&path);
    let mut best: Option<(i64, String)> = None;
    for margin in [4.0, 8.0, 12.0] {
        for act_floor in [80.0, 84.0, 90.0] {
            for solo_floor in [70.0, 72.0, 78.0] {
                for solo_margin in [12.0, 20.0, 30.0] {
                    for first_span in [0.0, 4.0, 8.0] {
                        for role_fit in [0.0, 3.0, 6.0] {
                            let w = Weights {
                                margin,
                                act_floor,
                                solo_floor,
                                solo_margin,
                                first_span,
                                role_fit,
                                ..Weights::default()
                            };
                            let (ok, wrong, _) = score(&cases, "dev", &w);
                            let obj = ok - 4 * wrong;
                            let spec = format!("margin={margin},act_floor={act_floor},solo_floor={solo_floor},solo_margin={solo_margin},first_span={first_span},role_fit={role_fit}");
                            if best.as_ref().is_none_or(|b| obj > b.0) {
                                best = Some((obj, spec));
                            }
                        }
                    }
                }
            }
        }
    }
    let (obj, spec) = best.unwrap();
    let tuned = Weights::default().with_overrides(&spec);
    let d = Weights::default();
    println!(
        "default dev  {:?}  test {:?}",
        score(&cases, "dev", &d),
        score(&cases, "test", &d)
    );
    println!(
        "best    dev  {:?}  test {:?}  objective {obj}",
        score(&cases, "dev", &tuned),
        score(&cases, "test", &tuned)
    );
    println!("{spec}");
}
