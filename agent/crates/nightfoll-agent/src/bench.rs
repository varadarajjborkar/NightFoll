use nf_config::FastPathConfig;
use nf_core_types::{Platform, ToolCall, ToolCatalog, ToolOutcome};
use nf_fastpath::{Decision, FastContext, FastPath};
use nf_planner::{ToolSet, ToolSetOptions};
use nf_telemetry::percentile;
use serde_json::json;
use std::fmt;
use std::time::Instant;

/// Phrases covering matches, deferrals and compounds.
const CORPUS: &[&str] = &[
    "turn the volume down 20%",
    "decrease the volume by twenty five",
    "set the volume to fifty percent",
    "make volume less",
    "mute",
    "open Safari",
    "open the settings of bluetooth",
    "close that tab",
    "turn on dark mode",
    "turn off wifi",
    "open a new tab",
    "go to the third tab",
    "remove Slack from the dock",
    "open the camera",
    "pause",
    "open Notes and turn the volume up by 10",
    "write an email to John about the meeting tomorrow",
    "what is the weather like in Bengaluru",
    "turn it up",
    "find my tax documents from last year and open the newest one",
];

/// Measured overhead of the core's own stages.
#[derive(Debug, Clone)]
pub struct BenchReport {
    /// Compiling every fast-path rule, in milliseconds.
    pub fastpath_build_ms: f64,
    /// Rule count.
    pub fastpath_rules: usize,
    /// Fast-path decision time over the corpus, microseconds.
    pub fastpath_p50_us: f64,
    /// 95th percentile.
    pub fastpath_p95_us: f64,
    /// 99th percentile.
    pub fastpath_p99_us: f64,
    /// Worst case.
    pub fastpath_max_us: f64,
    /// Fraction of the corpus that matched.
    pub fastpath_match_rate: f64,
    /// Building the tool set (56 compiled schemas), milliseconds.
    pub toolset_build_ms: f64,
    /// Validating one call against its schema, microseconds.
    pub validate_p50_us: f64,
    /// 95th percentile (of per-batch means).
    pub validate_p95_us: f64,
    /// 99th percentile.
    pub validate_p99_us: f64,
    /// Serialised tool list size in characters.
    pub tools_chars: usize,
    /// Iterations used.
    pub iterations: usize,
}

impl fmt::Display for BenchReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "fast path: {} rules, build {:.1} ms",
            self.fastpath_rules, self.fastpath_build_ms
        )?;
        writeln!(
            f,
            "fast path decision: p50 {:.1} us, p95 {:.1} us, p99 {:.1} us, max {:.1} us ({:.0}% of the corpus matched)",
            self.fastpath_p50_us, self.fastpath_p95_us, self.fastpath_p99_us, self.fastpath_max_us, self.fastpath_match_rate * 100.0
        )?;
        writeln!(
            f,
            "tool set: build {:.1} ms, {} chars of tool schema",
            self.toolset_build_ms, self.tools_chars
        )?;
        write!(
            f,
            "schema validation per call: p50 {:.1} us, p95 {:.1} us, p99 {:.1} us ({} iterations)",
            self.validate_p50_us, self.validate_p95_us, self.validate_p99_us, self.iterations
        )
    }
}

/// Overhead of the machine context and memory.
#[derive(Debug, Clone, Default)]
pub struct ContextBench {
    /// Parse getter outcomes, resolve references and render, p50 microseconds.
    pub build_p50_us: f64,
    /// Same, 95th percentile.
    pub build_p95_us: f64,
    /// Inventory diff over 300 app names, p95 microseconds.
    pub inventory_p95_us: f64,
    /// Memory record plus compaction (50 requests in memory), p95 microseconds.
    pub memory_p95_us: f64,
    /// Tokens of the worst-case block (every section forced).
    pub worst_tokens: usize,
    /// Tokens of the typical block (the "close the other window" request).
    pub typical_tokens: usize,
    /// Full block against the mock executor (3 reads over the pipe), p50 ms.
    pub mock_block_p50_ms: f64,
    /// Same, p95.
    pub mock_block_p95_ms: f64,
    /// Executor reads per block.
    pub mock_reads: u32,
}

impl fmt::Display for ContextBench {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "context build (parse, references, render): p50 {:.1} us, p95 {:.1} us; typical block {} tokens, worst case {} tokens",
            self.build_p50_us, self.build_p95_us, self.typical_tokens, self.worst_tokens
        )?;
        writeln!(
            f,
            "inventory diff (300 apps): p95 {:.1} us; memory record + compact: p95 {:.1} us",
            self.inventory_p95_us, self.memory_p95_us
        )?;
        write!(
            f,
            "context block against the mock executor ({} reads): p50 {:.2} ms, p95 {:.2} ms",
            self.mock_reads, self.mock_block_p50_ms, self.mock_block_p95_ms
        )
    }
}

fn synthetic_outcomes() -> (ToolOutcome, ToolOutcome, ToolOutcome) {
    let mut apps = ToolOutcome::success("apps");
    let names: Vec<_> = (0..14)
        .map(|i| json!({"name": format!("App {i}"), "frontmost": i == 0}))
        .collect();
    apps.data.insert("apps".into(), json!(names));
    let mut wins = ToolOutcome::success("windows");
    let ws: Vec<_> = (0..30)
        .map(|i| json!({"app": format!("App {}", i % 14), "title": format!("Window title number {i}"), "display": 1 + i % 2, "focused": i == 0}))
        .collect();
    wins.data.insert("windows".into(), json!(ws));
    let mut tabs = ToolOutcome::success("tabs");
    let ts: Vec<_> = (0..12)
        .map(|i| json!({"index": i + 1, "title": format!("Page title {i}"), "url": format!("https://site{i}.example.com/a"), "active": i == 4}))
        .collect();
    tabs.data.insert("tabs".into(), json!(ts));
    (apps, wins, tabs)
}

/// Measure the CPU cost of the context pieces (no executor).
pub fn run_context_cpu(iterations: usize) -> ContextBench {
    let (apps, wins, tabs) = synthetic_outcomes();
    let mem0 = nf_context::Memory::new(nf_context::MemoryConfig::default());
    let opts = nf_context::RenderOpts::default();
    let mut build = Vec::new();
    let mut typical = 0;
    for i in 0..iterations.max(1) {
        let t = Instant::now();
        let mut m = nf_context::Machine {
            apps: nf_context::apps_from_running(&apps),
            ..Default::default()
        };
        m.apply_windows(&wins);
        m.apply_tabs("Safari", &tabs);
        let req = "close the other window";
        let hints = nf_context::resolve_refs(
            req,
            &nf_context::RefCtx {
                machine: &m,
                memory: &mem0,
                now: 1_000,
            },
        );
        let r = nf_context::render(&m, &mem0, &hints, req, 1_000, &opts);
        build.push(t.elapsed().as_secs_f64() * 1e6);
        if i == 0 {
            typical = r.est_tokens;
        }
    }
    let mut m = nf_context::Machine {
        apps: nf_context::apps_from_running(&apps),
        ..Default::default()
    };
    m.apply_windows(&wins);
    m.apply_tabs("Safari", &tabs);
    let worst = nf_context::render(
        &m,
        &mem0,
        &[],
        "x",
        1_000,
        &nf_context::RenderOpts {
            force_all: true,
            ..opts.clone()
        },
    );
    let names: Vec<String> = (0..300).map(|i| format!("Application {i}")).collect();
    let (prev, _) = nf_context::refresh_inventory(None, names.clone(), 1, None);
    let mut next = names;
    next.remove(7);
    next.push("Brand New".into());
    let mut inv = Vec::new();
    for _ in 0..iterations.max(1) {
        let t = Instant::now();
        let _ = std::hint::black_box(nf_context::refresh_inventory(
            Some(&prev),
            next.clone(),
            2,
            None,
        ));
        inv.push(t.elapsed().as_secs_f64() * 1e6);
    }
    let mut memv = Vec::new();
    let mut mem = nf_context::Memory::new(nf_context::MemoryConfig::default());
    for i in 0..50u64 {
        let c = ToolCall::new("app_open", json!({"app": format!("App {}", i % 9)}));
        mem.record(
            i,
            "open an app",
            &[nf_context::ActionRec { call: &c, ok: true }],
            "Opened",
        );
    }
    for i in 0..iterations.max(1) as u64 {
        let c = ToolCall::new("app_open", json!({"app": format!("App {}", i % 9)}));
        let t = Instant::now();
        mem.record(
            100 + i,
            "open an app",
            &[nf_context::ActionRec { call: &c, ok: true }],
            "Opened",
        );
        mem.compact(100 + i);
        memv.push(t.elapsed().as_secs_f64() * 1e6);
    }
    ContextBench {
        build_p50_us: percentile(&build, 50.0).unwrap_or(0.0),
        build_p95_us: percentile(&build, 95.0).unwrap_or(0.0),
        inventory_p95_us: percentile(&inv, 95.0).unwrap_or(0.0),
        memory_p95_us: percentile(&memv, 95.0).unwrap_or(0.0),
        worst_tokens: worst.est_tokens,
        typical_tokens: typical,
        ..Default::default()
    }
}

/// Add the cost of building the block against the mock executor.
#[cfg(feature = "mock")]
pub async fn run_context_bench(iterations: usize) -> anyhow::Result<ContextBench> {
    use crate::{Agent, AgentOptions, ExecutorChoice};
    let mut b = run_context_cpu(iterations);
    let mut cfg = nf_config::Config::default();
    cfg.telemetry.enabled = false;
    cfg.context.machine = true;
    let wins: Vec<_> = (0..12)
        .map(|i| nf_testkit::MockWindow {
            app: ["Safari", "Notes", "Slack"][i % 3].into(),
            title: format!("Window {i}"),
            display: 1 + (i as u32 % 2),
            ..Default::default()
        })
        .collect();
    let st = nf_testkit::MockState {
        windows: wins,
        running: vec!["Safari".into(), "Notes".into(), "Slack".into()],
        installed: Some(vec!["Safari".into(), "Notes".into(), "Slack".into()]),
        ..Default::default()
    };
    let agent = Agent::new(
        cfg,
        AgentOptions {
            platform: Platform::current(),
            executor: ExecutorChoice::Mock(nf_testkit::MockExecutor::from_state(st)),
            confirmer: std::sync::Arc::new(nf_safety::FixedConfirmer(nf_safety::Answer::No)),
            installed_override: Some(vec!["Safari".into()]),
            previous_installed: None,
        },
    )
    .await?;
    let mut ms = Vec::new();
    for _ in 0..iterations.clamp(20, 300) {
        let t = Instant::now();
        let info = agent.context_probe("close the other window").await;
        ms.push(t.elapsed().as_secs_f64() * 1e3);
        b.mock_reads = info.reads;
    }
    agent.shutdown().await;
    b.mock_block_p50_ms = percentile(&ms, 50.0).unwrap_or(0.0);
    b.mock_block_p95_ms = percentile(&ms, 95.0).unwrap_or(0.0);
    Ok(b)
}

/// Measure fast-path and validation overhead. `iterations` passes over the
/// corpus are timed per phrase.
pub fn run_bench(iterations: usize) -> BenchReport {
    let t = Instant::now();
    let fp = FastPath::new(&FastPathConfig::default());
    let fastpath_build_ms = t.elapsed().as_secs_f64() * 1000.0;
    let ctx = FastContext::default();
    // Warm up allocator and regex caches.
    for p in CORPUS {
        let _ = fp.decide(p, &ctx);
    }
    let mut samples = Vec::with_capacity(iterations * CORPUS.len());
    let mut matched = 0usize;
    for _ in 0..iterations {
        for p in CORPUS {
            let t = Instant::now();
            let d = fp.decide(p, &ctx);
            samples.push(t.elapsed().as_secs_f64() * 1e6);
            if matches!(d, Decision::Match(_)) {
                matched += 1;
            }
        }
    }
    let t = Instant::now();
    let tools = ToolSet::new(
        &ToolCatalog::embedded(),
        // nightfoll ships no Linux tool set; benchmark the macOS one there.
        &ToolSetOptions::for_platform(match Platform::current() {
            Platform::Linux => Platform::MacOs,
            p => p,
        }),
    )
    .expect("spec schemas compile");
    let toolset_build_ms = t.elapsed().as_secs_f64() * 1000.0;
    let calls = [
        ToolCall::new("audio_change_volume", json!({"delta": -20})),
        ToolCall::new("audio_set_volume", json!({"percent": 40})),
        ToolCall::new("app_open", json!({"app": "Safari"})),
        ToolCall::new("settings_open", json!({"pane": "bluetooth"})),
        ToolCall::new(
            "system_toggle",
            json!({"feature": "wifi", "enabled": false}),
        ),
        ToolCall::new(
            "ui_click",
            json!({"x": 100.5, "y": 200.0, "button": "left"}),
        ),
        ToolCall::new("audio_set_volume", json!({"percent": 400})),
    ];
    // One validation takes well under the clock tick (about 40 ns on Apple
    // silicon), so time batches of 64 calls and report the per-call mean of
    // each batch.
    const BATCH: usize = 64;
    let batches = (iterations * calls.len()).div_ceil(BATCH).max(1);
    let mut vs = Vec::with_capacity(batches);
    for b in 0..batches {
        let t = Instant::now();
        for i in 0..BATCH {
            let c = &calls[(b * BATCH + i) % calls.len()];
            let _ = std::hint::black_box(tools.validate(std::hint::black_box(c)));
        }
        vs.push(t.elapsed().as_secs_f64() * 1e6 / BATCH as f64);
    }
    BenchReport {
        fastpath_build_ms,
        fastpath_rules: fp.rule_count(),
        fastpath_p50_us: percentile(&samples, 50.0).unwrap_or(0.0),
        fastpath_p95_us: percentile(&samples, 95.0).unwrap_or(0.0),
        fastpath_p99_us: percentile(&samples, 99.0).unwrap_or(0.0),
        fastpath_max_us: samples.iter().cloned().fold(0.0, f64::max),
        fastpath_match_rate: matched as f64 / (iterations * CORPUS.len()) as f64,
        toolset_build_ms,
        validate_p50_us: percentile(&vs, 50.0).unwrap_or(0.0),
        validate_p95_us: percentile(&vs, 95.0).unwrap_or(0.0),
        validate_p99_us: percentile(&vs, 99.0).unwrap_or(0.0),
        tools_chars: tools.serialized_chars(),
        iterations,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_cpu_bench_stays_inside_the_budget() {
        let b = run_context_cpu(3);
        assert!(b.worst_tokens <= 600, "{}", b.worst_tokens);
        assert!(b.typical_tokens > 0 && b.typical_tokens < 400);
        assert!(b.to_string().contains("context build"));
    }

    #[test]
    fn bench_runs_and_matches_some_phrases() {
        let r = run_bench(2);
        assert!(r.fastpath_match_rate > 0.4 && r.fastpath_match_rate < 0.9);
        assert!(r.tools_chars > 1000);
        assert!(r.to_string().contains("fast path decision"));
    }
}
