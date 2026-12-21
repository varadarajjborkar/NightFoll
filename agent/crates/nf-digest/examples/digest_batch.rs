//! Render digests and tool subsets for data builders, so training prompts and serving prompts
//! come from the same code: JSON lines in, JSON lines out.
//!
//! In: `{"tree": "...", "app": "...", "window": "...", "request": "...", "tabs": [{"index":1,"title":"..","active":true}]}`
//! Out: `{"digest": "...", "tokens": n, "build_us": n, "tools": [...] | null, "ids": [{"id","ref","label"}]}`

use nf_core_types::{Platform, ToolCatalog};
use nf_digest::{DigestInput, Digester, TabInfo, ToolRetriever};
use nf_planner::{ToolSet, ToolSetOptions};
use serde_json::{json, Value};
use std::io::BufRead;

fn main() {
    let cat = ToolCatalog::embedded();
    let tools = ToolSet::new(&cat, &ToolSetOptions::for_platform(Platform::MacOs)).unwrap();
    let retr = ToolRetriever::with_descriptions(&tools.descriptions());
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let tabs: Vec<TabInfo> = v["tabs"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|t| TabInfo {
                        index: t["index"].as_u64().unwrap_or(0) as usize,
                        title: t["title"].as_str().unwrap_or("").into(),
                        active: t["active"].as_bool().unwrap_or(false),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let request = v["request"].as_str().unwrap_or("");
        let d = Digester::new().build(&DigestInput {
            tree: v["tree"].as_str().unwrap_or(""),
            front_app: v["app"].as_str(),
            window_title: v["window"].as_str(),
            request,
            tabs: &tabs,
            ..DigestInput::default()
        });
        let sel = retr.select(request, d.hints);
        println!(
            "{}",
            json!({
                "digest": d.text, "tokens": d.tokens, "build_us": d.build_us, "tools": sel.tools,
                "ids": d.entries.iter().map(|e| json!({"id": e.id, "ref": e.r#ref, "label": e.label})).collect::<Vec<_>>(),
            })
        );
    }
}
