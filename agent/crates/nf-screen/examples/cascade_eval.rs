//! Offline replay of the pointer cascade (`evals/pointing/cascade_eval.py`): reads one JSON case
//! per line on stdin and writes one decision per line on stdout. The code under test is the
//! agent's own (`nf_screen::cascade`), so the offline numbers are the product's.
//!
//! Case: `{"id", "desc", "region": [x, y, w, h], "points": [[x, y], ...], "ctx": [...],
//! "els": [[role, label, x, y, w, h, enabled, depth], ...], "rules": {"near", "exact_anywhere",
//! "text_anywhere"}}`. Output: `{"id", "step", "ref", "point", "confirmed", "choices", "question"}`
//! where `confirmed` says an element under the first point already fits the description.

use nf_screen::cascade::{ask, by_vote, resolve, Evidence, Rules};
use nf_screen::{check_grounded, Check, Element};
use serde_json::{json, Value};
use std::io::{BufRead, Write};

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::BufWriter::new(std::io::stdout());
    for line in stdin.lock().lines().map_while(Result::ok) {
        let Ok(c) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let els: Vec<Element> = c["els"]
            .as_array()
            .map(|a| {
                a.iter()
                    .enumerate()
                    .map(|(i, e)| Element {
                        r#ref: format!("e{}", i + 1),
                        role: e[0].as_str().unwrap_or("").to_string(),
                        label: e[1].as_str().unwrap_or("").to_string(),
                        value: String::new(),
                        frame: Some((
                            num(&e[2]) as i64,
                            num(&e[3]) as i64,
                            num(&e[4]) as i64,
                            num(&e[5]) as i64,
                        )),
                        enabled: e[6].as_bool().unwrap_or(true),
                        focused: false,
                        selected: false,
                        checked: false,
                        depth: num(&e[7]) as usize,
                        index: i,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let r = &c["region"];
        let region = r
            .as_array()
            .map(|r| (num(&r[0]), num(&r[1]), num(&r[2]), num(&r[3])));
        let points: Vec<(f64, f64)> = c["points"]
            .as_array()
            .map(|a| a.iter().map(|p| (num(&p[0]), num(&p[1]))).collect())
            .unwrap_or_default();
        let ctx: Vec<String> = c["ctx"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let mut rules = Rules::default();
        if let Some(n) = c["rules"]["near"].as_f64() {
            rules.near = n;
        }
        rules.exact_anywhere = c["rules"]["exact_anywhere"].as_bool().unwrap_or(false);
        rules.text_anywhere = c["rules"]["text_anywhere"].as_bool().unwrap_or(false);
        let desc = c["desc"].as_str().unwrap_or("");
        let ev = Evidence {
            desc,
            els: &els,
            region,
            points: &points,
            ctx: &ctx,
            rules,
        };
        let confirmed = points
            .first()
            .is_some_and(|p| matches!(check_grounded(desc, p.0, p.1, &els), Check::Confirmed(_)));
        let res = resolve(&ev);
        let voted = c["vote_point"]
            .as_array()
            .and_then(|p| by_vote(&ev, (num(&p[0]), num(&p[1]))));
        let a = ask(&ev);
        let o = json!({
            "id": c["id"],
            "step": res.as_ref().map(|h| h.step.name()),
            "ref": res.as_ref().map(|h| h.r#ref.clone()),
            "point": res.as_ref().map(|h| json!([h.point.0, h.point.1])),
            "confirmed": confirmed,
            "vote_ref": voted.as_ref().map(|h| h.r#ref.clone()),
            "vote_point": voted.as_ref().map(|h| json!([h.point.0, h.point.1])),
            "choices": a.choices.iter().map(|c| json!([c.point.0, c.point.1])).collect::<Vec<_>>(),
            "question": a.question,
        });
        let _ = writeln!(out, "{o}");
    }
}
