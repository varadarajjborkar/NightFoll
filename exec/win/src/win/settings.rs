//! settings_open, camera_open, system_lock, system_sleep.

use super::{sys, wm};
use crate::panes::{resolve_pane, PaneMatch};
use crate::result::{Out, ToolError, ToolResult};
use crate::tools::{dry_run, req_str, Args};
use serde_json::json;
use std::time::{Duration, Instant};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::LockWorkStation;

pub fn settings_open(a: &Args) -> ToolResult {
    let pane = a.get("pane").and_then(|v| v.as_str()).filter(|p| !p.trim().is_empty()).unwrap_or("general");
    let (id, uri, title) = match resolve_pane(pane) {
        PaneMatch::Found { id, uri, title } => (id, uri, title),
        PaneMatch::Ambiguous(c) => {
            return Err(ToolError::ambiguous(format!("'{pane}' could mean several settings panes"))
                .with("candidates", json!(c)))
        }
        PaneMatch::NotFound(s) => {
            return Err(ToolError::not_found(format!("no settings pane called '{pane}'"))
                .with("suggestions", json!(s)))
        }
    };
    let before: std::collections::HashSet<isize> = wm::list_windows().iter().map(|w| w.hwnd).collect();
    sys::shell_open(&uri, None, None)?;
    // wait for the Settings window, then bring it forward
    let start = Instant::now();
    let mut focused = false;
    let mut seen = false;
    while start.elapsed() < Duration::from_millis(4000) {
        let ws = wm::list_windows();
        if let Some(w) = ws
            .iter()
            .find(|w| w.stem == "systemsettings" || w.class == "ApplicationFrameWindow" && w.title == "Settings")
        {
            seen = true;
            if !before.contains(&w.hwnd) || start.elapsed() > Duration::from_millis(600) {
                focused = wm::focus_hwnd(w.hwnd());
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(Out::new(format!("Opened Settings: {title}."))
        .with("pane", id)
        .with("uri", uri)
        .with("window_detected", seen)
        .with("focused", focused))
}

pub fn camera_open(_a: &Args) -> ToolResult {
    let all = wm::list_windows();
    if let Some(w) = all.iter().find(|w| w.stem == "windowscamera") {
        let ok = wm::focus_hwnd(w.hwnd());
        return Ok(Out::new("The Camera app was already open; brought it to the front.")
            .with("launched", false)
            .with("focused", ok));
    }
    let before: std::collections::HashSet<isize> = all.iter().map(|w| w.hwnd).collect();
    sys::shell_open("microsoft.windows.camera:", None, None)?;
    let start = Instant::now();
    let mut detected = false;
    let mut focused = false;
    while start.elapsed() < Duration::from_millis(6000) {
        let ws = wm::list_windows();
        if let Some(w) = ws
            .iter()
            .find(|w| !before.contains(&w.hwnd) && (w.stem == "windowscamera" || w.title.to_ascii_lowercase().contains("camera")))
        {
            detected = true;
            focused = wm::focus_hwnd(w.hwnd());
            break;
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    Ok(Out::new("Opened the Camera app.")
        .with("launched", true)
        .with("window_detected", detected)
        .with("focused", focused))
}

pub fn system_lock(_a: &Args) -> ToolResult {
    if dry_run() {
        return Ok(Out::new("Dry run: the screen would be locked.").with("dry_run", true));
    }
    unsafe {
        LockWorkStation().map_err(ToolError::from)?;
    }
    Ok(Out::new("Locked the screen."))
}

pub fn system_sleep(_a: &Args) -> ToolResult {
    if dry_run() {
        return Ok(Out::new("Dry run: the computer would go to sleep.").with("dry_run", true));
    }
    // hibernate=false, force=false, wake events enabled
    let ok = unsafe { SetSuspendState(false, false, false) };
    if ok {
        Ok(Out::new("Going to sleep."))
    } else {
        Err(ToolError::failed("Windows refused to start sleep"))
    }
}

#[allow(dead_code)]
fn _unused(a: &Args) -> Result<&str, ToolError> {
    req_str(a, "x")
}
