//! Render the planner's system prompt and user message exactly as the agent sends them.
//!
//! Used by the planner v3 data builders (`ml/data/planner_v3/`) so the training rows carry the
//! production bytes: `system_prompt(version)`, plus a blank line and the `[os]` block when
//! `os_knowledge` is on (`Planner::system_text`), and `build_user_message` with the per-request
//! `os terms:` lookup merged into the context block (`Planner::initial_messages`). Pure logic: no
//! model, no executor, no network, no files.
//!
//! One JSON object per line on stdin, one per line on stdout:
//!
//! ```text
//! {"platform": "macos", "version": 3, "os_knowledge": true, "request": "hide the dok",
//!  "snapshot": {"frontmost_app": "Finder", "window_title": "Downloads"},
//!  "context_block": "open apps (* front, ~ minimised):\n- Finder* (1 window)\n",
//!  "recent": [{"call": {"name": "app_open", "arguments": {"app": "Notes"}}, "ok": true, "summary": "Opened Notes"}]}
//! ```
//!
//! Output: `system`, `user`, `lookup` (the extra `os terms:` text or null).

use nf_core_types::{ContextSnapshot, Platform, ToolCall};
use nf_osterms::OsTerms;
use nf_planner::{build_user_message, system_prompt, PlanContext, RecentAction};
use serde_json::{json, Value};
use std::io::BufRead;

/// Same limit as `OS_LOOKUP_CHARS` in `nf-planner`.
const OS_LOOKUP_CHARS: usize = 900;

fn one(line: &str) -> Value {
    let v: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return json!({"error": e.to_string()}),
    };
    let platform = match v.get("platform").and_then(Value::as_str) {
        Some("windows") => Platform::Windows,
        _ => Platform::MacOs,
    };
    let version = v.get("version").and_then(Value::as_u64).unwrap_or(3) as u32;
    let os_on = v
        .get("os_knowledge")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let request = v["request"].as_str().unwrap_or("").to_string();
    let base = system_prompt(version);
    let os = os_on.then(|| OsTerms::embedded(platform));
    let system = match os {
        Some(o) => format!("{base}\n\n{}", o.core_block()),
        None => base.to_string(),
    };
    let mut ctx = PlanContext::new(platform);
    if let Some(sn) = v.get("snapshot").filter(|x| !x.is_null()) {
        let opt = |k: &str| sn.get(k).and_then(Value::as_str).map(str::to_string);
        let snap = ContextSnapshot {
            frontmost_app: opt("frontmost_app"),
            window_title: opt("window_title"),
            browser_url: opt("browser_url"),
            tab_title: opt("tab_title"),
            ..Default::default()
        };
        ctx.frontmost_app = snap.frontmost_app.clone();
        ctx.snapshot_line = snap.compact_line();
    }
    for rc in v["recent"].as_array().into_iter().flatten() {
        let c = ToolCall::new(
            rc["call"]["name"].as_str().unwrap_or("").to_string(),
            rc["call"]["arguments"].clone(),
        );
        ctx.recent.push(RecentAction {
            call: c.brief(),
            ok: rc["ok"].as_bool().unwrap_or(true),
            summary: rc["summary"].as_str().unwrap_or("").to_string(),
        });
    }
    ctx.context_block = v
        .get("context_block")
        .and_then(Value::as_str)
        .filter(|b| !b.trim().is_empty())
        .map(str::to_string);
    let lookup = os.and_then(|o| o.lookup(&request, OS_LOOKUP_CHARS));
    if let Some(extra) = &lookup {
        ctx.context_block = Some(match ctx.context_block.take() {
            Some(b) if !b.trim().is_empty() => format!("{}\n{extra}", b.trim_end()),
            _ => extra.clone(),
        });
    }
    json!({
        "system": system,
        "user": build_user_message(&ctx, &request),
        "lookup": lookup,
    })
}

fn main() {
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        println!("{}", one(&line));
    }
}
