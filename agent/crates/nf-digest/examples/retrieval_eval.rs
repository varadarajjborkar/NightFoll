//! How much of the tool catalogue retrieval trims, and whether it keeps the tool a case needs.
//! `retrieval_eval evals/commands/suite.v1.jsonl [evals/live/demo_regression.jsonl]`

use nf_core_types::{Platform, ToolCatalog};
use nf_digest::{ScreenHints, ToolRetriever};
use nf_planner::{ToolSet, ToolSetOptions};
use serde_json::Value;

fn main() {
    let cat = ToolCatalog::embedded();
    let tools = ToolSet::new(&cat, &ToolSetOptions::for_platform(Platform::MacOs)).unwrap();
    let names = tools.names();
    let described: Vec<(&str, &str)> = names
        .iter()
        .map(|n| (*n, cat.get(n).map_or("", |t| t.description.as_str())))
        .collect();
    let r = ToolRetriever::with_descriptions(&described);
    let full: usize = tools
        .openai_tools()
        .iter()
        .map(|t| t.to_string().len())
        .sum();
    println!("catalogue: {} tools, {} chars", names.len(), full);
    for path in std::env::args().skip(1) {
        let (mut n, mut ok, mut abstain, mut miss) = (0, 0, 0, Vec::new());
        let (mut tools_sum, mut chars_sum) = (0usize, 0usize);
        for line in std::fs::read_to_string(&path).unwrap().lines() {
            let Ok(c) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let text = c["text"].as_str().unwrap_or("");
            let mut want: Vec<String> = c["calls"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x["tool"].as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            if let Some(e) = c["expect"].as_array() {
                // the live set: any of these tools is a pass
                let any: Vec<String> = e
                    .iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect();
                if c["expect"].is_array() && c.get("calls").is_none() {
                    want = vec![any.join("|")];
                }
            }
            if want.is_empty() {
                continue;
            }
            n += 1;
            let hints = ScreenHints {
                screen: std::env::var("SCREEN").is_ok(),
                ..ScreenHints::default()
            };
            let sel = r.select(text, hints);
            let set: Vec<String> = match &sel.tools {
                Some(s) => s.clone(),
                None => {
                    abstain += 1;
                    names.iter().map(|s| s.to_string()).collect()
                }
            };
            let good = want.iter().all(|w| {
                w.split('|')
                    .any(|a| set.iter().any(|x| x == a) || !names.contains(&a))
            });
            if good {
                ok += 1;
            } else {
                miss.push(format!(
                    "{text:?} wants {want:?} families {:?}",
                    sel.families
                ));
            }
            tools_sum += set.len();
            chars_sum += tools
                .openai_subset(&set)
                .iter()
                .map(|t| t.to_string().len())
                .sum::<usize>();
        }
        println!(
            "{path}: {ok}/{n} keep the needed tool; abstained {abstain}; mean offered {:.1} tools, {:.0} chars ({:.0}% of full)",
            tools_sum as f64 / n as f64,
            chars_sum as f64 / n as f64,
            100.0 * chars_sum as f64 / n as f64 / full as f64
        );
        for m in miss.iter().take(25) {
            println!("  MISS {m}");
        }
    }
}
