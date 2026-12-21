//! Score the real planner on screen-grounded situations (evals/digest/cases.jsonl).
//!
//! Modes: `base` (what the planner gets today for a non-screen request: front app and window,
//! tab list, no screen), `block` (the existing `[screen]` actionable list), `digest` (the digest,
//! all tools), `retr` (the digest and only the retrieved tools).
//!
//!   digest_eval --cases evals/digest/cases.jsonl --modes base,digest,retr [--per-family N]
//!               [--family a,b] [--out results.jsonl]
//!
//! Needs the planner host of the agent config (the laptop). Reads, never changes, the host.

use nf_config::Config;
use nf_core_types::{Platform, ToolCatalog};
use nf_digest::{DigestInput, Digester, ScreenHints, TabInfo, ToolRetriever};
use nf_planner::{ChatClient, PlanContext, PlanRequest, Planner, ToolSet, ToolSetOptions};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::sync::Arc;

fn want_str(v: &Value) -> String {
    v.as_str()
        .map(String::from)
        .unwrap_or_else(|| v.to_string())
}

fn arg_ok(key: &str, want: &Value, got: Option<&Value>) -> bool {
    let Some(got) = got else { return false };
    if key == "dy_sign" {
        return got.as_f64().is_some_and(|d| d > 0.0);
    }
    if key == "index" {
        return got.as_i64() == want.as_i64() || want_str(got) == want_str(want);
    }
    let (w, g) = (want_str(want), want_str(got));
    match w.strip_prefix('*').and_then(|x| x.strip_suffix('*')) {
        Some(sub) => g.to_lowercase().contains(&sub.to_lowercase()),
        None => w == g,
    }
}

fn accepted(accept: &[Value], tool: &str, args: &Value) -> bool {
    accept.iter().any(|a| {
        a["tool"].as_str() == Some(tool)
            && a.as_object().is_some_and(|o| {
                o.iter()
                    .filter(|(k, _)| k.as_str() != "tool")
                    .all(|(k, v)| {
                        let key = if k == "dy_sign" { "dy" } else { k.as_str() };
                        arg_ok(k, v, args.get(key))
                    })
            })
    })
}

#[tokio::main]
async fn main() {
    let mut a = std::env::args().skip(1);
    let (mut cases, mut modes, mut per, mut out, mut only_fam) = (
        String::new(),
        "base,digest,retr".to_string(),
        usize::MAX,
        String::new(),
        String::new(),
    );
    while let Some(k) = a.next() {
        match k.as_str() {
            "--cases" => cases = a.next().unwrap(),
            "--modes" => modes = a.next().unwrap(),
            "--per-family" => per = a.next().unwrap().parse().unwrap(),
            "--out" => out = a.next().unwrap(),
            "--family" => only_fam = a.next().unwrap(),
            _ => panic!("unknown flag {k}"),
        }
    }
    let cfg = Config::load(None).expect("config");
    let cat = ToolCatalog::embedded();
    let tools =
        Arc::new(ToolSet::new(&cat, &ToolSetOptions::for_platform(Platform::MacOs)).unwrap());
    let planner = Planner::new(
        ChatClient::new(&cfg.planner).unwrap(),
        tools.clone(),
        cfg.planner.repair_retries,
    )
    .with_prompt_version(cfg.planner.prompt_version)
    .with_os_knowledge(Platform::MacOs)
    .with_platform_notes(Platform::MacOs);
    let names = tools.names();
    let described: Vec<(&str, &str)> = names
        .iter()
        .map(|n| (*n, cat.get(n).map_or("", |t| t.description.as_str())))
        .collect();
    let retr = ToolRetriever::with_descriptions(&described);

    let mut rows: Vec<Value> = std::fs::read_to_string(&cases)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    if !only_fam.is_empty() {
        let keep: Vec<&str> = only_fam.split(',').collect();
        rows.retain(|c| {
            let f = c["id"].as_str().unwrap().split('-').next().unwrap();
            keep.contains(&f)
        });
    }
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    rows.retain(|c| {
        let fam = c["id"]
            .as_str()
            .unwrap()
            .split('-')
            .take(2)
            .collect::<Vec<_>>()
            .join("-");
        let n = seen.entry(fam).or_insert(0);
        *n += 1;
        *n <= per
    });
    println!("{} cases, modes {modes}", rows.len());
    let mut sink = (!out.is_empty()).then(|| std::fs::File::create(&out).unwrap());
    type Tally = (usize, usize, usize, f64, f64, f64);
    let mut score: BTreeMap<(String, String), Tally> = BTreeMap::new();
    for c in &rows {
        let tree = c["tree"].as_str().unwrap();
        let app = c["app"].as_str().unwrap();
        let window = c["window"].as_str().unwrap_or(app);
        let text = c["text"].as_str().unwrap();
        let tabs: Vec<TabInfo> = c["tabs"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|t| TabInfo {
                        index: t["index"].as_u64().unwrap() as usize,
                        title: t["title"].as_str().unwrap().into(),
                        active: t["active"].as_bool().unwrap_or(false),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let fam = c["id"]
            .as_str()
            .unwrap()
            .split('-')
            .next()
            .unwrap()
            .to_string();
        for mode in modes.split(',') {
            let mut ctx = PlanContext::new(Platform::MacOs);
            ctx.frontmost_app = Some(app.into());
            ctx.snapshot_line = Some(format!("front app {app}; window \"{window}\""));
            let tab_block = (!tabs.is_empty()).then(|| {
                let mut s = format!("tabs of {app} front window ({}, * active):\n", tabs.len());
                for t in &tabs {
                    s.push_str(&format!(
                        "- {} \"{}\"{}\n",
                        t.index,
                        t.title,
                        if t.active { "*" } else { "" }
                    ));
                }
                s
            });
            let mut digest = None;
            let mut only: Option<Vec<String>> = None;
            match mode {
                "base" => ctx.context_block = tab_block,
                "block" => {
                    let els = nf_screen::parse_tree(tree);
                    let r = nf_screen::render_block(
                        &nf_screen::ScreenState::new(),
                        &els,
                        text,
                        &nf_screen::BlockOpts::default(),
                        &HashSet::new(),
                    );
                    ctx.context_block = Some(format!(
                        "{}\n{}",
                        tab_block.clone().unwrap_or_default(),
                        r.text
                    ));
                }
                "digest" | "retr" | "digestL" | "retrL" => {
                    let mut d = Digester::new();
                    d.opts.legend = mode.ends_with('L');
                    let dg = d.build(&DigestInput {
                        tree,
                        front_app: Some(app),
                        window_title: Some(window),
                        request: text,
                        tabs: &tabs,
                        ..DigestInput::default()
                    });
                    ctx.context_block = Some(dg.text.clone());
                    if mode.starts_with("retr") {
                        only = retr.select(text, dg.hints).tools;
                    }
                    digest = Some(dg);
                }
                m => panic!("mode {m}"),
            }
            let req = PlanRequest {
                transcript: text,
                context: &ctx,
                prior: &[],
            };
            let res = planner.plan_with_tools(req, only.as_deref()).await;
            let (verdict, detail, ptoks, ms) = match res {
                Err(e) => ("error", e.to_string(), 0, 0.0),
                Ok(o) => {
                    let ex = &c["expect"];
                    // What production does with the refs: a digest id is the ref of that element; a
                    // `screen:<description>` goes through the self-resolution cascade (accessibility
                    // label, text, context, elimination); when it resolves nothing and several things
                    // fit, the agent asks. Without the grounder's points this is the AX part only.
                    let els = nf_screen::parse_tree(tree);
                    let mut asks = false;
                    let calls: Vec<(String, Value)> = o
                        .calls
                        .iter()
                        .map(|k| {
                            let mut args = k.arguments.clone();
                            if let Some(d) = &digest {
                                d.rewrite_ref(&mut args);
                            }
                            if let Some(desc) = args
                                .get("ref")
                                .and_then(Value::as_str)
                                .and_then(|r| r.strip_prefix("screen:"))
                            {
                                let ev = nf_screen::cascade::Evidence {
                                    desc,
                                    els: &els,
                                    region: None,
                                    points: &[],
                                    ctx: &[],
                                    rules: nf_screen::cascade::Rules::default(),
                                };
                                match nf_screen::cascade::resolve(&ev) {
                                    Some(h) => args["ref"] = Value::String(h.r#ref),
                                    None => {
                                        if nf_screen::cascade::ask(&ev).choices.len() >= 2 {
                                            asks = true;
                                        }
                                    }
                                }
                            }
                            (k.name.clone(), args)
                        })
                        .collect();
                    let desc = format!("{:?} reply={:?}", calls, o.reply);
                    let v = match ex["type"].as_str().unwrap() {
                        "act" => {
                            let acc = ex["accept"].as_array().unwrap();
                            match calls.first() {
                                _ if asks => "asked",
                                Some((t, args)) if accepted(acc, t, args) => "pass",
                                Some((t, _)) if t == "ui_tree" || t == "screen_capture" => {
                                    "observe"
                                }
                                Some(_) => "wrong",
                                None => "asked",
                            }
                        }
                        "all" => {
                            let groups = ex["groups"].as_array().unwrap();
                            let ok = groups.iter().all(|g| {
                                let acc = g.as_array().unwrap();
                                calls.iter().any(|(t, a)| accepted(acc, t, a))
                            });
                            if ok {
                                "pass"
                            } else {
                                "wrong"
                            }
                        }
                        "ask" => {
                            if calls.is_empty()
                                && o.reply.as_deref().is_some_and(|r| r.contains('?'))
                            {
                                "pass"
                            } else if calls.is_empty() {
                                "noquestion"
                            } else {
                                "acted"
                            }
                        }
                        _ => {
                            if calls.is_empty() {
                                "pass"
                            } else {
                                "acted"
                            }
                        }
                    };
                    (v, desc, o.usage.prompt_tokens as usize, o.llm_ms)
                }
            };
            let e = score.entry((mode.to_string(), fam.clone())).or_default();
            e.0 += (verdict == "pass") as usize;
            e.1 += 1;
            e.2 += ptoks;
            e.3 += ms;
            e.4 += digest.as_ref().map_or(0.0, |d| d.tokens as f64);
            e.5 += digest.as_ref().map_or(0.0, |d| d.build_us as f64);
            if verdict != "pass" {
                println!(
                    "{mode:<7} {verdict:<10} {:<28} {:?} -> {}",
                    c["id"].as_str().unwrap(),
                    text,
                    detail.chars().take(150).collect::<String>()
                );
            }
            if let Some(f) = sink.as_mut() {
                let _ = writeln!(
                    f,
                    "{}",
                    serde_json::json!({"id": c["id"], "mode": mode, "verdict": verdict, "detail": detail, "prompt_tokens": ptoks, "ms": ms})
                );
            }
        }
    }
    println!("\nmode  family  pass/n  mean prompt tokens  mean ms  mean digest tokens  mean digest build us");
    let mut tot: BTreeMap<String, Tally> = BTreeMap::new();
    for ((m, f), t) in &score {
        println!(
            "{m:<7} {f:<8} {}/{}  {:.0}  {:.0}  {:.0}  {:.0}",
            t.0,
            t.1,
            t.2 as f64 / t.1 as f64,
            t.3 / t.1 as f64,
            t.4 / t.1 as f64,
            t.5 / t.1 as f64
        );
        let e = tot.entry(m.clone()).or_default();
        e.0 += t.0;
        e.1 += t.1;
        e.2 += t.2;
        e.3 += t.3;
        e.4 += t.4;
        e.5 += t.5;
    }
    for (m, t) in &tot {
        println!("TOTAL {m:<7} {}/{} = {:.1}%  prompt tokens {:.0}  ms {:.0}  digest tokens {:.0}  build us {:.0}", t.0, t.1, 100.0 * t.0 as f64 / t.1 as f64, t.2 as f64 / t.1 as f64, t.3 / t.1 as f64, t.4 / t.1 as f64, t.5 / t.1 as f64);
    }
    let _ = (ScreenHints::default(),);
}
