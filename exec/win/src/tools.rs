//! Tool dispatch: name to handler, per-tool time budgets, thread setup and
//! argument helpers shared by every handler.

use crate::result::{ToolError, ToolResult};
use serde_json::{Map, Value};
use std::time::Duration;

pub type Args = Map<String, Value>;

/// Per-tool wall-clock budget. A tool that exceeds it returns `timeout`.
pub fn timeout_for(name: &str) -> Duration {
    let secs = match name {
        "app_open" => 25,
        "app_quit" => 12,
        "file_search" => 12,
        "screen_capture" | "system_screenshot" => 15,
        "ui_tree" => 20,
        n if n.starts_with("browser_") => 15,
        n if n.starts_with("dock_") => 25,
        _ => 10,
    };
    Duration::from_secs(secs)
}

/// Called once in `main` before anything else (DPI awareness, COM).
pub fn process_init() {
    #[cfg(windows)]
    crate::win::process_init();
}

/// Called at the start of every worker thread.
pub fn thread_init() {
    #[cfg(windows)]
    crate::win::thread_init();
}

pub fn thread_exit() {
    #[cfg(windows)]
    crate::win::thread_exit();
}

#[cfg(windows)]
pub fn dispatch(name: &str, args: &Args) -> ToolResult {
    crate::win::dispatch(name, args)
}

#[cfg(not(windows))]
pub fn dispatch(name: &str, _args: &Args) -> ToolResult {
    Err(ToolError::unsupported(format!(
        "{name}: nf-exec-win only runs on Windows"
    )))
}

pub fn arg_str<'a>(a: &'a Args, k: &str) -> Option<&'a str> {
    a.get(k).and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty())
}

pub fn req_str<'a>(a: &'a Args, k: &str) -> Result<&'a str, ToolError> {
    arg_str(a, k).ok_or_else(|| ToolError::failed(format!("argument '{k}' must not be empty")))
}

pub fn arg_i64(a: &Args, k: &str) -> Option<i64> {
    a.get(k).and_then(|v| v.as_i64())
}

pub fn arg_f64(a: &Args, k: &str) -> Option<f64> {
    a.get(k).and_then(|v| v.as_f64())
}

pub fn arg_bool(a: &Args, k: &str) -> Option<bool> {
    a.get(k).and_then(|v| v.as_bool())
}

/// True when destructive power actions (lock, sleep) must only be simulated.
pub fn dry_run() -> bool {
    std::env::var("NF_EXEC_DRY_RUN").map(|v| v != "0" && !v.is_empty()).unwrap_or(false)
}
