use nf_config::FastPathConfig;
use nf_core_types::{Platform, ToolCall, ToolCatalog};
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
    /// Building the tool set (47 compiled schemas), milliseconds.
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
    fn bench_runs_and_matches_some_phrases() {
        let r = run_bench(2);
        assert!(r.fastpath_match_rate > 0.4 && r.fastpath_match_rate < 0.9);
        assert!(r.tools_chars > 1000);
        assert!(r.to_string().contains("fast path decision"));
    }
}
