//! Offline fast-path runner for the evals: reads one JSON object per line on
//! stdin (`{"id", "text", "context"}`), writes one JSON decision per line.
//! Each decision carries the calls, the rule names, how names were resolved
//! and the decision time in microseconds, so `evals/understanding/score_fastpath.py`
//! can score accuracy, resolver tiers and latency. No executor, no model, no
//! desktop access.
//!
//! Options: `--bookmarks FILE` a Chrome or Edge `Bookmarks` JSON file to use as a
//! site source (default: none); `--apps FILE` installed app names, one per line (default: none,
//! only the built-in aliases); `--scan` use this machine's installed apps;
//! `--platform macos|windows`; `--probe FILE` instead of stdin, read one
//! word or phrase per line and report how many resolve as an app or a site
//! (the false-match probe).
//!
//! Context keys: `frontmost_app`, `window_title`, `browser_url`, `tab_title`,
//! `last_target` (`{kind, name, age_s}`), `last_call` (`{tool, args, age_s}`).

use nf_config::FastPathConfig;
use nf_core_types::{LastCall, LastTarget, Platform, TargetKind, ToolCall};
use nf_fastpath::{
    parse_bookmarks, scan_installed, AppIndex, Bookmarks, Decision, FastContext, FastPath,
};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::time::Instant;

fn s(v: &Value, k: &str) -> Option<String> {
    v[k].as_str().map(str::to_string)
}

fn context(v: &Value) -> FastContext {
    let kind = |k: &str| match k {
        "tab" => TargetKind::Tab,
        "window" => TargetKind::Window,
        "url" => TargetKind::Url,
        _ => TargetKind::App,
    };
    FastContext {
        frontmost_app: s(v, "frontmost_app"),
        window_title: s(v, "window_title"),
        browser_url: s(v, "browser_url"),
        tab_title: s(v, "tab_title"),
        selected_text: s(v, "selected_text"),
        last_target: v["last_target"].as_object().map(|_| LastTarget {
            kind: kind(v["last_target"]["kind"].as_str().unwrap_or("app")),
            name: v["last_target"]["name"].as_str().unwrap_or("").to_string(),
            age_s: v["last_target"]["age_s"].as_u64().unwrap_or(0) as u32,
        }),
        last_call: v["last_call"].as_object().map(|_| LastCall {
            call: ToolCall::new(
                v["last_call"]["tool"].as_str().unwrap_or(""),
                v["last_call"]["args"].clone(),
            ),
            age_s: v["last_call"]["age_s"].as_u64().unwrap_or(0) as u32,
        }),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opt = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1).cloned())
    };
    let mut installed: Vec<String> = Vec::new();
    if let Some(f) = opt("--apps") {
        installed = std::fs::read_to_string(f)
            .expect("apps file")
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect();
    }
    if args.iter().any(|a| a == "--scan") {
        let t = Instant::now();
        let found = scan_installed();
        eprintln!(
            "scanned {} installed apps in {:.1} ms",
            found.len(),
            t.elapsed().as_secs_f64() * 1e3
        );
        installed.extend(found);
    }
    let platform = opt("--platform")
        .and_then(|p| Platform::parse(&p))
        .unwrap_or(Platform::MacOs);
    let t = Instant::now();
    let fast = FastPath::new(&FastPathConfig::default())
        .with_apps(AppIndex::new(&installed))
        .with_bookmarks(
            opt("--bookmarks")
                .map(|f| {
                    Bookmarks::new(parse_bookmarks(
                        &std::fs::read_to_string(f).expect("bookmarks file"),
                    ))
                })
                .unwrap_or_default(),
        )
        .with_platform(platform);
    eprintln!(
        "fast path built in {:.1} ms with {} rules and {} installed names",
        t.elapsed().as_secs_f64() * 1e3,
        fast.rule_count(),
        installed.len()
    );
    let mut out = std::io::stdout().lock();
    if let Some(f) = opt("--probe") {
        let (mut app, mut site, mut n) = (0, 0, 0);
        let mut hits = Vec::new();
        for line in std::fs::read_to_string(f).expect("probe file").lines() {
            let w = line.trim();
            if w.is_empty() {
                continue;
            }
            n += 1;
            let a = fast.resolver().app(w);
            let st = fast.resolver().site(w, true);
            if let Some((h, _)) = &a {
                app += 1;
                hits.push(format!("{w} -> app {}", h.name));
            }
            if let Some((u, r)) = &st {
                site += 1;
                hits.push(format!("{w} -> {} {u}", r.tier));
            }
        }
        writeln!(
            out,
            "{}",
            json!({"probed": n, "app_hits": app, "site_hits": site, "hits": hits})
        )
        .expect("stdout");
        return;
    }
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let line = line.expect("stdin");
        if line.trim().is_empty() {
            continue;
        }
        let row: Value = serde_json::from_str(&line).expect("json row");
        let text = row["text"].as_str().unwrap_or("");
        let ctx = context(&row["context"]);
        let t = Instant::now();
        let d = fast.decide(text, &ctx);
        let us = t.elapsed().as_secs_f64() * 1e6;
        let rec = match d {
            Decision::Match(m) => json!({
                "id": row["id"], "decision": "match", "us": us,
                "calls": m.calls.iter().map(|c| json!({"tool": c.name, "args": c.arguments})).collect::<Vec<_>>(),
                "rules": m.rules,
                "resolutions": m.resolutions.iter().map(|r| json!({"tier": r.tier, "input": r.input, "output": r.output})).collect::<Vec<_>>(),
                "web_search": m.web_search,
            }),
            Decision::Defer(r) => json!({
                "id": row["id"], "decision": "defer", "us": us, "reason": format!("{r:?}"),
            }),
        };
        writeln!(out, "{rec}").expect("stdout");
    }
}
