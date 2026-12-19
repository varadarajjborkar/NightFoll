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
        // holds and drags can wait up to 10 s each (spec 0.3.0)
        "ui_click" | "ui_move" | "ui_drag" | "ui_key" | "ui_scroll" => 30,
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

/// A tool call ran out of time: stop its gesture and release whatever it still holds down.
pub fn on_timeout() {
    #[cfg(windows)]
    crate::win::input::abort_and_release();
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

/// Tools that only read state. In dry-run mode they still run; every other
/// tool is answered with a description of what it would do.
pub fn is_read_only(name: &str) -> bool {
    name.contains("_get_")
        || name.ends_with("_list")
        || matches!(
            name,
            "app_list_running" | "file_search" | "ui_tree" | "screen_capture"
        )
}

/// True when destructive power actions (lock, sleep) must only be simulated.
pub fn dry_run() -> bool {
    std::env::var("NF_EXEC_DRY_RUN").map(|v| v != "0" && !v.is_empty()).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::is_read_only;

    #[test]
    fn read_only_tools_are_classified() {
        for n in [
            "audio_get_volume",
            "display_get_brightness",
            "display_get_dark_mode",
            "system_get_toggle",
            "dock_list",
            "window_list",
            "browser_tab_list",
            "app_list_running",
            "file_search",
            "ui_tree",
            "screen_capture",
        ] {
            assert!(is_read_only(n), "{n}");
        }
        for n in [
            "audio_set_volume",
            "display_set_dark_mode",
            "system_toggle",
            "system_lock",
            "browser_tab_switch",
            "ui_click",
            "ui_move",
            "ui_drag",
            "dock_remove",
            "system_screenshot",
        ] {
            assert!(!is_read_only(n), "{n}");
        }
    }
}
