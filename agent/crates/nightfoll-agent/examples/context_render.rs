//! Render the planner's context block for synthetic machine states.
//!
//! Used by the training-data generator (`ml/data/context_block/build.py`) so
//! the text in the training rows is exactly what the agent sends: the same
//! `nf_context::render`, `resolve_refs` and `build_user_message`, never a
//! re-implementation. Pure logic: no executor, no network, no files.
//!
//! One JSON object per line on stdin, one per line on stdout:
//!
//! ```text
//! {"request": "close the other window",
//!  "machine": {"apps": [{"name": "Safari", "frontmost": true, "hidden": false, "instances": 1,
//!                        "windows": [{"title": "Inbox", "display": 1, "focused": true, "minimized": false}]}],
//!              "tabs": {"browser": "Safari", "tabs": [{"index": 1, "title": "Inbox", "url": "https://x.com/a", "active": true}]},
//!              "displays": 2,
//!              "inventory": {"count": 40, "added": ["Notion"], "removed": ["Zoom"]}},
//!  "snapshot": {"frontmost_app": "Safari", "window_title": "Inbox", "tab_title": "Inbox", "browser_url": "https://x.com/a"},
//!  "history": [{"request": "...", "calls": [{"name": "app_open", "arguments": {"app": "Notes"}}], "ok": true,
//!               "outcome": "Opened Notes", "machine": {...machine before the turn...}}],
//!  "recent": [{"call": {"name": "...", "arguments": {}}, "ok": true, "summary": "..."}],
//!  "offer": {"app": "Zoom", "site": "zoom.us"},
//!  "hide_unlisted": true, "app_names": ["Safari", "Notes"], "platform": "macos"}
//! ```
//!
//! Output: `block`, `user_message`, `sections`, `tokens`, `skipped`, `named` (apps the
//! request names), `hide_apps`, and `hints` (`phrase`, `text`, `ambiguous`, `action`).

use nf_context::{
    names_unlisted_app, render, resolve_refs, ActionRec, AppEntry, InventorySummary, Machine,
    Memory, MemoryConfig, Offer, RefCtx, RenderOpts, TabEntry, TabsBucket, WinEntry,
};
use nf_core_types::{ContextSnapshot, Platform, ToolCall};
use nf_fastpath::AppIndex;
use nf_planner::{build_user_message, PlanContext, RecentAction};
use serde_json::{json, Value};
use std::io::BufRead;

const NOW: u64 = 100_000;

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn b(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
}

fn machine(v: &Value) -> Machine {
    let mut m = Machine::default();
    for a in v["apps"].as_array().into_iter().flatten() {
        m.apps.push(AppEntry {
            name: s(a, "name"),
            frontmost: b(a, "frontmost"),
            hidden: b(a, "hidden"),
            instances: a.get("instances").and_then(Value::as_u64).unwrap_or(1) as u32,
            windows: a["windows"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|w| WinEntry {
                    title: s(w, "title"),
                    display: w.get("display").and_then(Value::as_u64).map(|d| d as u32),
                    minimized: b(w, "minimized"),
                    focused: b(w, "focused"),
                })
                .collect(),
        });
    }
    if let Some(t) = v.get("tabs").filter(|t| !t.is_null()) {
        m.tabs = Some(TabsBucket {
            browser: s(t, "browser"),
            tabs: t["tabs"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|x| TabEntry {
                    index: x["index"].as_u64().unwrap_or(1) as u32,
                    title: s(x, "title"),
                    url: s(x, "url"),
                    active: b(x, "active"),
                })
                .collect(),
        });
    }
    m.displays = v.get("displays").and_then(Value::as_u64).map(|d| d as u32);
    if let Some(i) = v.get("inventory").filter(|i| !i.is_null()) {
        let list = |k: &str| -> Vec<String> {
            i[k].as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        };
        m.inventory = Some(InventorySummary {
            count: i["count"].as_u64().unwrap_or(0) as usize,
            added: list("added"),
            removed: list("removed"),
            first_scan: false,
        });
    }
    m
}

fn call(v: &Value) -> ToolCall {
    ToolCall::new(s(v, "name"), v["arguments"].clone())
}

fn one(line: &str) -> Value {
    let v: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return json!({"error": e.to_string()}),
    };
    let request = s(&v, "request");
    let m = machine(&v["machine"]);
    let mut mem = Memory::new(MemoryConfig::default());
    let hist: Vec<&Value> = v["history"].as_array().into_iter().flatten().collect();
    for (i, h) in hist.iter().enumerate() {
        let at = NOW - 60 * (hist.len() - i) as u64;
        if h.get("machine").is_some_and(|x| !x.is_null()) {
            mem.observe(&machine(&h["machine"]));
        }
        let calls: Vec<ToolCall> = h["calls"]
            .as_array()
            .into_iter()
            .flatten()
            .map(call)
            .collect();
        let acts: Vec<ActionRec<'_>> = calls
            .iter()
            .map(|c| ActionRec {
                call: c,
                ok: b(h, "ok"),
            })
            .collect();
        mem.record(at, &s(h, "request"), &acts, &s(h, "outcome"));
    }
    mem.observe(&m);
    if let Some(o) = v.get("offer").filter(|o| !o.is_null()) {
        let app = s(o, "app");
        let q = app.replace(' ', "+");
        mem.set_offer(Offer {
            site_url: match o.get("site").and_then(Value::as_str) {
                Some(d) => format!("https://{d}"),
                None => format!("https://duckduckgo.com/?q=%5C{q}"),
            },
            install_url: format!("https://duckduckgo.com/?q={q}+download"),
            app,
            at: NOW - 20,
        });
    }
    let names: Vec<String> = v["app_names"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(str::to_string))
        .collect();
    let named = AppIndex::new(&names).named_apps(&request);
    let hide = b(&v, "hide_unlisted") && names_unlisted_app(&request, &named, &m);
    let opts = RenderOpts {
        hide_apps: hide,
        ..RenderOpts::default()
    };
    let hints = resolve_refs(
        &request,
        &RefCtx {
            machine: &m,
            memory: &mem,
            now: NOW,
        },
    );
    let r = render(&m, &mem, &hints, &request, NOW, &opts);
    let platform = match v.get("platform").and_then(Value::as_str) {
        Some("windows") => Platform::Windows,
        _ => Platform::MacOs,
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
        ctx.recent.push(RecentAction {
            call: call(&rc["call"]).brief(),
            ok: b(rc, "ok"),
            summary: s(rc, "summary"),
        });
    }
    ctx.context_block = (!r.text.is_empty()).then(|| r.text.clone());
    json!({
        "block": r.text,
        "user_message": build_user_message(&ctx, &request),
        "sections": r.sections,
        "skipped": r.skipped,
        "dropped": r.dropped,
        "tokens": r.est_tokens,
        "named": named,
        "hide_apps": hide,
        "hints": hints.iter().map(|h| json!({
            "phrase": h.phrase,
            "text": h.text,
            "ambiguous": h.ambiguous,
            "action": h.action.as_ref().map(|a| json!({"name": a.name, "arguments": a.arguments})),
        })).collect::<Vec<_>>(),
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
