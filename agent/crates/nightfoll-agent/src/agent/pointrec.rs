//! Debug records of grounded clicks: one folder per decision under `~/nightfoll-data/pointing/`
//! (never in git) with the screenshot, the target text, the candidates and the point chosen. Off
//! by default (`[pointer] record`). The user's demos become a labelled pointing set: add `truth`
//! (a point or a box in screen units) or `should_ask` to `record.json`, then run
//! `evals/pointing/replay.py`.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// What one grounded click looked at and decided.
pub(super) struct Rec<'a> {
    pub trace: &'a str,
    pub request: &'a str,
    pub desc: &'a str,
    pub instruction: &'a str,
    pub tool: &'a str,
    pub role: &'a str,
    pub image: Option<Vec<u8>>,
    pub image_px: (u32, u32),
    pub region: Option<(f64, f64, f64, f64)>,
    pub first_px: Option<(f64, f64)>,
    pub first_screen: Option<(f64, f64)>,
    pub second_screen: Option<(f64, f64)>,
    pub distance: Option<f64>,
    pub agree_limit: f64,
    pub min_conf: f64,
    pub conf: Option<f64>,
    pub verify_on: bool,
    pub confirmed: Option<String>,
    pub chosen: Option<(f64, f64)>,
    pub decision: &'a str,
    pub reason: &'a str,
    /// The cascade step that resolved or (`ask`) gave up on the point, when the cascade ran.
    pub step: Option<&'static str>,
    pub ground_ms: f64,
    pub verify_ms: f64,
    pub candidates: Vec<Value>,
    /// The window's elements as read, so a saved screen can be replayed with its tree.
    pub elements: Vec<Value>,
}

/// The directory records go to: the configured one, else `~/nightfoll-data/pointing`.
pub(super) fn dir(configured: &str) -> Option<PathBuf> {
    if !configured.trim().is_empty() {
        return Some(PathBuf::from(configured));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join("nightfoll-data").join("pointing"))
}

/// Write the record; failures are logged and ignored (a record never blocks a click).
pub(super) fn save(root: &Path, r: &Rec<'_>, ts: u64) {
    let id: String = r
        .trace
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(12)
        .collect();
    let folder = root.join(format!("{ts}-{id}"));
    if let Err(e) = std::fs::create_dir_all(&folder) {
        tracing::warn!(target: "nf_pointer", "cannot create the record folder: {e}");
        return;
    }
    let has_image = r.image.is_some();
    if let Some(bytes) = &r.image {
        let _ = std::fs::write(folder.join("screen.jpg"), bytes);
    }
    let pt = |p: Option<(f64, f64)>| p.map(|(x, y)| json!([x.round(), y.round()]));
    let rec = json!({
        "version": 1,
        "ts": ts,
        "trace": r.trace,
        "request": r.request,
        "target": r.desc,
        "instruction": r.instruction,
        "tool": r.tool,
        "role": r.role,
        "image": if has_image { json!("screen.jpg") } else { Value::Null },
        "image_px": [r.image_px.0, r.image_px.1],
        "region": r.region.map(|(x, y, w, h)| json!([x, y, w, h])),
        "first_px": pt(r.first_px),
        "first": pt(r.first_screen),
        "second": pt(r.second_screen),
        "distance": r.distance,
        "agree_limit": r.agree_limit,
        "min_conf": r.min_conf,
        "conf": r.conf.map(|c| (c * 1000.0).round() / 1000.0),
        "verify": r.verify_on,
        "confirmed_ref": r.confirmed,
        "chosen": pt(r.chosen),
        "decision": r.decision,
        "reason": r.reason,
        "cascade": r.step,
        "ms": {"ground": r.ground_ms.round(), "verify": r.verify_ms.round()},
        "candidates": r.candidates,
        "elements": r.elements,
        "truth": Value::Null,
        "should_ask": Value::Null,
    });
    match serde_json::to_vec_pretty(&rec) {
        Ok(b) => {
            let _ = std::fs::write(folder.join("record.json"), b);
        }
        Err(e) => tracing::warn!(target: "nf_pointer", "cannot write the record: {e}"),
    }
}
