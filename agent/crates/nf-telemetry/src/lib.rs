//! Telemetry for the NightFoll agent.
//!
//! Every request gets a [`Trace`] with a [`TraceId`]. Each pipeline stage
//! opens a [`StageGuard`] through [`Trace::stage`]; the guard is a `tracing`
//! span (so every event inside carries `trace_id` and `stage`) and records its
//! wall time into the trace, which can print a [`Trace::breakdown`] for the
//! user and feed latency percentiles.
//!
//! [`init`] installs a subscriber that writes one JSON object per line to a
//! size-capped, rotating file under `~/nightfoll-data/logs`.

mod jsonl;
mod rotate;
mod trace;

pub use jsonl::{init, init_with_writer, JsonlLayer, TelemetryGuard};
pub use rotate::RotatingFile;
pub use trace::{percentile, StageGuard, StageTiming, Trace};
