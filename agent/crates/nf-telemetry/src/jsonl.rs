use crate::rotate::RotatingFile;
use serde_json::{json, Map, Value};
use std::fmt::Debug;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id};
use tracing::{Event, Subscriber};
use tracing_subscriber::layer::{Context, SubscriberExt};
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};

/// Shared writer behind the layer.
type SharedWriter = Arc<Mutex<Box<dyn Write + Send>>>;

#[derive(Default)]
struct FieldMap(Map<String, Value>);

impl Visit for FieldMap {
    fn record_str(&mut self, f: &Field, v: &str) {
        self.0.insert(f.name().into(), json!(v));
    }
    fn record_i64(&mut self, f: &Field, v: i64) {
        self.0.insert(f.name().into(), json!(v));
    }
    fn record_u64(&mut self, f: &Field, v: u64) {
        self.0.insert(f.name().into(), json!(v));
    }
    fn record_f64(&mut self, f: &Field, v: f64) {
        self.0.insert(f.name().into(), json!(v));
    }
    fn record_bool(&mut self, f: &Field, v: bool) {
        self.0.insert(f.name().into(), json!(v));
    }
    fn record_debug(&mut self, f: &Field, v: &dyn Debug) {
        self.0.insert(f.name().into(), json!(format!("{v:?}")));
    }
}

/// Per-span data kept in the registry extensions.
struct SpanData {
    fields: Map<String, Value>,
    start: Instant,
}

/// `tracing` layer that writes one JSON object per line.
///
/// Events produce `{"ts","kind":"event","level","target","msg",...fields,
/// "trace_id","stage"}`; the ids come from the enclosing stage span. Span
/// close produces `{"kind":"span","name","dur_us",...fields}`.
pub struct JsonlLayer {
    out: SharedWriter,
}

impl JsonlLayer {
    /// Create a layer writing to any `Write`.
    pub fn new(w: Box<dyn Write + Send>) -> Self {
        Self {
            out: Arc::new(Mutex::new(w)),
        }
    }

    fn emit(&self, v: &Value) {
        let mut line = v.to_string();
        line.push('\n');
        if let Ok(mut w) = self.out.lock() {
            let _ = w.write_all(line.as_bytes());
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl<S> Layer<S> for JsonlLayer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        let mut fm = FieldMap::default();
        attrs.record(&mut fm);
        if let Some(span) = ctx.span(id) {
            span.extensions_mut().insert(SpanData {
                fields: fm.0,
                start: Instant::now(),
            });
        }
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let mut fm = FieldMap::default();
        event.record(&mut fm);
        let mut obj = Map::new();
        obj.insert("ts".into(), json!(now_ms()));
        obj.insert("kind".into(), json!("event"));
        obj.insert("level".into(), json!(event.metadata().level().as_str()));
        obj.insert("target".into(), json!(event.metadata().target()));
        if let Some(scope) = ctx.event_scope(event) {
            for span in scope.from_root() {
                if let Some(d) = span.extensions().get::<SpanData>() {
                    for (k, v) in &d.fields {
                        obj.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        for (k, v) in fm.0 {
            let key = if k == "message" { "msg".to_string() } else { k };
            obj.insert(key, v);
        }
        self.emit(&Value::Object(obj));
    }

    fn on_close(&self, id: Id, ctx: Context<'_, S>) {
        let Some(span) = ctx.span(&id) else { return };
        let ext = span.extensions();
        let Some(d) = ext.get::<SpanData>() else {
            return;
        };
        let mut obj = d.fields.clone();
        obj.insert("ts".into(), json!(now_ms()));
        obj.insert("kind".into(), json!("span"));
        obj.insert("name".into(), json!(span.name()));
        obj.insert("dur_us".into(), json!(d.start.elapsed().as_micros() as u64));
        self.emit(&Value::Object(obj));
    }
}

/// Keeps the subscriber and log file alive; flushes on drop.
pub struct TelemetryGuard {
    out: Option<SharedWriter>,
}

impl Drop for TelemetryGuard {
    fn drop(&mut self) {
        if let Some(w) = &self.out {
            if let Ok(mut w) = w.lock() {
                let _ = w.flush();
            }
        }
    }
}

/// Install the global subscriber with a rotating JSONL file in `dir`.
///
/// `level` uses `tracing` filter syntax. `stderr` additionally prints
/// human-readable lines. Returns an error when the log directory cannot be
/// created or a global subscriber is already installed.
pub fn init(
    dir: &Path,
    max_file_bytes: u64,
    max_files: usize,
    level: &str,
    stderr: bool,
) -> Result<TelemetryGuard, String> {
    let file = RotatingFile::open(dir, "nightfoll-agent", max_file_bytes, max_files)
        .map_err(|e| format!("cannot open log dir {}: {e}", dir.display()))?;
    init_with_writer(Box::new(file), level, stderr)
}

/// Like [`init`] but writing to any sink (used in tests).
pub fn init_with_writer(
    w: Box<dyn Write + Send>,
    level: &str,
    stderr: bool,
) -> Result<TelemetryGuard, String> {
    let layer = JsonlLayer::new(w);
    let out = layer.out.clone();
    let filter = EnvFilter::try_new(level).map_err(|e| format!("bad log level {level:?}: {e}"))?;
    let fmt = stderr.then(|| {
        tracing_subscriber::fmt::layer()
            .with_writer(std::io::stderr)
            .with_target(false)
            .compact()
    });
    tracing_subscriber::registry()
        .with(filter)
        .with(layer)
        .with(fmt)
        .try_init()
        .map_err(|e| format!("subscriber already set: {e}"))?;
    Ok(TelemetryGuard { out: Some(out) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Trace;

    #[derive(Clone)]
    struct Buf(Arc<Mutex<Vec<u8>>>);
    impl Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn events_and_spans_carry_trace_id() {
        let buf = Buf(Arc::new(Mutex::new(Vec::new())));
        let layer = JsonlLayer::new(Box::new(buf.clone()));
        let sub = tracing_subscriber::registry().with(layer);
        let trace = Trace::new();
        tracing::subscriber::with_default(sub, || {
            let g = trace.stage("planner");
            let _e = g.span().entered();
            tracing::info!(model = "m", "sent request");
            drop(_e);
            g.finish();
        });
        let text = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert_eq!(lines[0]["kind"], "event");
        assert_eq!(lines[0]["msg"], "sent request");
        assert_eq!(lines[0]["stage"], "planner");
        assert_eq!(lines[0]["trace_id"], trace.id().0.as_str());
        assert_eq!(lines[1]["kind"], "span");
        assert!(lines[1]["dur_us"].is_u64());
    }
}
