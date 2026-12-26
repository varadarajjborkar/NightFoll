//! A record of a run for `scripts/run_view.py`: what was said, what was decided, where it was
//! pressed and how the window looked afterwards. Only when `NIGHTFOLL_RUN_DIR` names a folder, and
//! only on this computer.

use super::*;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Longest side of a kept picture.
const SIDE: u32 = 1100;

/// The folder of this run, made when it is not there.
fn folder() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("NIGHTFOLL_RUN_DIR")?);
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

fn save(dir: &Path, name: &str, bytes: &[u8]) -> Option<()> {
    std::fs::write(dir.join(name), bytes).ok()
}

impl Agent {
    /// Add a finished request to the record. The picture is taken beside whatever runs next, so
    /// that a recorded demo is as quick as any other; wait for the handle to have it on disk.
    pub fn record_run(&self, rep: &RequestReport) -> Option<tokio::task::JoinHandle<()>> {
        let dir = folder()?;
        let mut line = serde_json::to_value(rep).ok()?;
        let mut pressed: Vec<Value> = Vec::new();
        let els = self.known_elements();
        for c in &rep.calls {
            let r = c.args.get("ref").and_then(Value::as_str);
            let at = els
                .iter()
                .find(|e| Some(e.r#ref.as_str()) == r)
                .and_then(|e| e.frame);
            pressed.push(json!(at.map(|(x, y, w, h)| [x, y, w, h])));
        }
        line["frames"] = json!(pressed);
        line["at"] = json!(unix_now());
        // Nothing was done on the screen: the picture before still holds.
        let changed = rep.calls.iter().any(|c| c.ok == Some(true));
        let (mcp, name) = (self.mcp.clone(), format!("{}.jpg", rep.trace_id));
        Some(tokio::spawn(async move {
            let shot = match changed {
                true => Self::capture_with(&mcp, &CancelToken::default(), "screen")
                    .await
                    .ok(),
                false => None,
            };
            if let Some(shot) = shot {
                if let Some(img) = nf_grounder::downscale_jpeg(&shot.bytes, SIDE) {
                    if save(&dir, &name, &img).is_some() {
                        line["picture"] = json!(name);
                        line["region"] = json!([
                            shot.origin_x,
                            shot.origin_y,
                            shot.px_w * shot.per_pixel,
                            shot.px_h * shot.per_pixel
                        ]);
                    }
                }
            }
            let file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("requests.jsonl"));
            if let Ok(mut f) = file {
                let _ = writeln!(f, "{line}");
            }
        }))
    }
}
