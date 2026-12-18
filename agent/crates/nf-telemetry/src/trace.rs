use nf_core_types::TraceId;
use serde::Serialize;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tracing::Span;

/// Wall time of one finished stage.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StageTiming {
    /// Stage name, for example `fastpath`, `planner`, `executor`.
    pub stage: String,
    /// Duration in microseconds.
    pub micros: u64,
}

impl StageTiming {
    /// Duration in milliseconds.
    pub fn millis(&self) -> f64 {
        self.micros as f64 / 1000.0
    }
}

#[derive(Debug)]
struct Inner {
    id: TraceId,
    started: Instant,
    stages: Mutex<Vec<StageTiming>>,
}

/// The timeline of one request. Clone freely; clones share state.
#[derive(Debug, Clone)]
pub struct Trace {
    inner: Arc<Inner>,
}

impl Trace {
    /// Start a new trace with a fresh id.
    pub fn new() -> Self {
        Self::with_id(TraceId::new())
    }

    /// Start a trace with a given id.
    pub fn with_id(id: TraceId) -> Self {
        Self {
            inner: Arc::new(Inner {
                id,
                started: Instant::now(),
                stages: Mutex::new(Vec::new()),
            }),
        }
    }

    /// The trace id.
    pub fn id(&self) -> &TraceId {
        &self.inner.id
    }

    /// Open a stage. The returned guard is a `tracing` span and records its
    /// duration into the trace when dropped or finished.
    pub fn stage(&self, name: &'static str) -> StageGuard {
        let span = tracing::info_span!("stage", trace_id = %self.inner.id, stage = name);
        StageGuard {
            trace: self.clone(),
            name,
            start: Instant::now(),
            span,
            done: false,
        }
    }

    /// Record a duration measured elsewhere (for example STT latency reported
    /// by the voice crate).
    pub fn record(&self, name: &str, d: Duration) {
        self.push(StageTiming {
            stage: name.to_string(),
            micros: d.as_micros() as u64,
        });
    }

    fn push(&self, t: StageTiming) {
        self.inner
            .stages
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(t);
    }

    /// Finished stages in completion order.
    pub fn stages(&self) -> Vec<StageTiming> {
        self.inner
            .stages
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Time since the trace began.
    pub fn elapsed(&self) -> Duration {
        self.inner.started.elapsed()
    }

    /// Total of the recorded stage durations.
    pub fn stage_total(&self) -> Duration {
        Duration::from_micros(self.stages().iter().map(|s| s.micros).sum())
    }

    /// Human-readable multi-line breakdown, for example
    /// `fastpath      0.04 ms`.
    pub fn breakdown(&self) -> String {
        let stages = self.stages();
        let width = stages
            .iter()
            .map(|s| s.stage.len())
            .max()
            .unwrap_or(5)
            .max(5);
        let mut out = String::new();
        for s in &stages {
            out.push_str(&format!("  {:<width$}  {:>9.2} ms\n", s.stage, s.millis()));
        }
        out.push_str(&format!(
            "  {:<width$}  {:>9.2} ms\n",
            "total",
            self.elapsed().as_secs_f64() * 1000.0
        ));
        out
    }
}

impl Default for Trace {
    fn default() -> Self {
        Self::new()
    }
}

/// An open stage. Dropping it records the duration.
#[derive(Debug)]
pub struct StageGuard {
    trace: Trace,
    name: &'static str,
    start: Instant,
    span: Span,
    done: bool,
}

impl StageGuard {
    /// The span, for `.instrument()` on futures.
    pub fn span(&self) -> Span {
        self.span.clone()
    }

    /// Close the stage now and return its duration.
    pub fn finish(mut self) -> Duration {
        self.close()
    }

    fn close(&mut self) -> Duration {
        let d = self.start.elapsed();
        if !self.done {
            self.done = true;
            self.trace.push(StageTiming {
                stage: self.name.to_string(),
                micros: d.as_micros() as u64,
            });
        }
        d
    }
}

impl Drop for StageGuard {
    fn drop(&mut self) {
        self.close();
    }
}

/// Nearest-rank percentile of `values` (`p` in `0.0..=100.0`). Returns `None`
/// for an empty slice.
pub fn percentile(values: &[f64], p: f64) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let rank = ((p / 100.0) * v.len() as f64).ceil().max(1.0) as usize;
    Some(v[rank.min(v.len()) - 1])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_are_recorded_in_order() {
        let t = Trace::new();
        let g = t.stage("a");
        std::thread::sleep(Duration::from_millis(2));
        let d = g.finish();
        assert!(d >= Duration::from_millis(2));
        drop(t.stage("b"));
        let s = t.stages();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].stage, "a");
        assert_eq!(s[1].stage, "b");
        assert!(t.breakdown().contains("total"));
    }

    #[test]
    fn finish_then_drop_records_once() {
        let t = Trace::new();
        t.stage("x").finish();
        assert_eq!(t.stages().len(), 1);
    }

    #[test]
    fn external_durations_can_be_recorded() {
        let t = Trace::new();
        t.record("stt", Duration::from_millis(80));
        assert_eq!(t.stages()[0].micros, 80_000);
    }

    #[test]
    fn percentiles() {
        let v = [5.0, 1.0, 3.0, 2.0, 4.0];
        assert_eq!(percentile(&v, 50.0), Some(3.0));
        assert_eq!(percentile(&v, 95.0), Some(5.0));
        assert_eq!(percentile(&v, 0.0), Some(1.0));
        assert_eq!(percentile(&[], 50.0), None);
    }
}
