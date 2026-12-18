//! Window enumeration, matching and window-management tools.

use super::input;
use super::sys;
use crate::aliases::{resolve_alias, Alias, AliasMatch};
use crate::fuzzy;
use crate::result::{Out, ToolError, ToolResult};
use crate::tools::{arg_str, req_str, Args};
use crate::util::{from_wide, to_wide};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Mutex;
use windows::core::PCWSTR;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug, Clone)]
pub struct WinInfo {
    pub hwnd: isize,
    /// pid of the process that actually owns the UI (resolves UWP frame hosts)
    pub pid: u32,
    pub exe: String,
    pub stem: String,
    pub desc: String,
    pub title: String,
    pub class: String,
    pub rect: (i32, i32, i32, i32),
    pub minimized: bool,
    pub maximized: bool,
    pub foreground: bool,
    pub display: usize,
}

impl WinInfo {
    pub fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut _)
    }
    /// Human name of the app: version-info description or the exe stem.
    pub fn app_name(&self) -> String {
        if !self.desc.is_empty() {
            self.desc.clone()
        } else {
            self.stem.clone()
        }
    }
}

static DESC_CACHE: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

pub fn file_description(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    {
        let guard = DESC_CACHE.lock().unwrap();
        if let Some(m) = guard.as_ref() {
            if let Some(d) = m.get(path) {
                return d.clone();
            }
        }
    }
    let d = read_file_description(path).unwrap_or_default();
    let mut guard = DESC_CACHE.lock().unwrap();
    guard.get_or_insert_with(HashMap::new).insert(path.to_string(), d.clone());
    d
}

fn read_file_description(path: &str) -> Option<String> {
    unsafe {
        let wp = to_wide(path);
        let size = GetFileVersionInfoSizeW(PCWSTR(wp.as_ptr()), None);
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        GetFileVersionInfoW(PCWSTR(wp.as_ptr()), None, size, buf.as_mut_ptr() as *mut _).ok()?;
        let mut ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let tr = to_wide("\\VarFileInfo\\Translation");
        let (lang, cp) = if VerQueryValueW(buf.as_ptr() as *const _, PCWSTR(tr.as_ptr()), &mut ptr, &mut len).as_bool()
            && len >= 4
        {
            let p = ptr as *const u16;
            (*p, *p.add(1))
        } else {
            (0x0409, 0x04B0)
        };
        for key in ["FileDescription", "ProductName"] {
            let q = to_wide(&format!("\\StringFileInfo\\{:04x}{:04x}\\{}", lang, cp, key));
            if VerQueryValueW(buf.as_ptr() as *const _, PCWSTR(q.as_ptr()), &mut ptr, &mut len).as_bool() && len > 1 {
                let s = std::slice::from_raw_parts(ptr as *const u16, len as usize);
                let v = from_wide(s);
                if !v.trim().is_empty() {
                    return Some(v.trim().to_string());
                }
            }
        }
        None
    }
}

fn window_text(hwnd: HWND) -> String {
    unsafe {
        let n = GetWindowTextLengthW(hwnd);
        if n <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; n as usize + 1];
        let got = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..got.max(0) as usize])
    }
}

fn class_name(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 256];
        let n = GetClassNameW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid
}

/// Monitors ordered with the primary display first, then left to right.
pub fn monitors() -> Vec<(isize, RECT, bool)> {
    unsafe extern "system" fn cb(h: HMONITOR, _dc: HDC, _r: *mut RECT, data: LPARAM) -> BOOL {
        let v = &mut *(data.0 as *mut Vec<(isize, RECT, bool)>);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(h, &mut mi).as_bool() {
            v.push((h.0 as isize, mi.rcMonitor, mi.dwFlags & 1 != 0));
        }
        BOOL(1)
    }
    let mut v: Vec<(isize, RECT, bool)> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v.sort_by_key(|(_, r, primary)| (!*primary, r.left, r.top));
    v
}

fn display_index(hwnd: HWND, mons: &[(isize, RECT, bool)]) -> usize {
    unsafe {
        let m = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        mons.iter().position(|(h, _, _)| *h == m.0 as isize).map(|i| i + 1).unwrap_or(1)
    }
}

fn real_pid(frame: HWND, frame_pid: u32) -> u32 {
    // UWP windows are hosted by ApplicationFrameHost; the app is a child.
    unsafe extern "system" fn cb(child: HWND, data: LPARAM) -> BOOL {
        let st = &mut *(data.0 as *mut (u32, u32));
        let p = pid_of(child);
        if p != st.0 {
            st.1 = p;
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut st = (frame_pid, 0u32);
    unsafe {
        let _ = EnumChildWindows(Some(frame), Some(cb), LPARAM(&mut st as *mut _ as isize));
    }
    if st.1 != 0 {
        st.1
    } else {
        frame_pid
    }
}

fn is_candidate(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let owner = GetWindow(hwnd, GW_OWNER).unwrap_or_default();
        let is_tool = ex & WS_EX_TOOLWINDOW.0 != 0;
        let is_app = ex & WS_EX_APPWINDOW.0 != 0;
        if is_tool && !is_app {
            return false;
        }
        if !owner.is_invalid() && !is_app {
            return false;
        }
        if ex & WS_EX_NOACTIVATE.0 != 0 && !is_app {
            return false;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        // 2 = cloaked by the shell because it lives on another virtual desktop
        if cloaked != 0 && cloaked != 2 {
            return false;
        }
        true
    }
}

const SHELL_CLASSES: [&str; 6] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "XamlExplorerHostIslandWindow",
    "Windows.UI.Core.CoreWindow",
];

pub fn list_windows() -> Vec<WinInfo> {
    unsafe extern "system" fn cb(hwnd: HWND, data: LPARAM) -> BOOL {
        let v = &mut *(data.0 as *mut Vec<HWND>);
        v.push(hwnd);
        BOOL(1)
    }
    let mut handles: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut handles as *mut _ as isize));
    }
    let mons = monitors();
    let fg = unsafe { GetForegroundWindow() };
    let me = std::process::id();
    let mut out = Vec::new();
    for hwnd in handles {
        if !is_candidate(hwnd) {
            continue;
        }
        let title = window_text(hwnd);
        if title.is_empty() {
            continue;
        }
        let class = class_name(hwnd);
        if SHELL_CLASSES.contains(&class.as_str()) {
            continue;
        }
        let frame_pid = pid_of(hwnd);
        if frame_pid == me {
            continue;
        }
        let mut pid = frame_pid;
        let mut exe = sys::process_image(frame_pid).unwrap_or_default();
        if sys::exe_stem(&exe) == "applicationframehost" {
            pid = real_pid(hwnd, frame_pid);
            if pid != frame_pid {
                if let Some(p) = sys::process_image(pid) {
                    exe = p;
                }
            }
        }
        let mut rc = RECT::default();
        unsafe {
            if DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut rc as *mut _ as *mut _,
                std::mem::size_of::<RECT>() as u32,
            )
            .is_err()
            {
                let _ = GetWindowRect(hwnd, &mut rc);
            }
        }
        let mut wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        unsafe {
            let _ = GetWindowPlacement(hwnd, &mut wp);
        }
        let stem = sys::exe_stem(&exe);
        let mut desc = file_description(&exe);
        if stem == "applicationframehost" {
            // suspended UWP app with no CoreWindow child yet: the title is the best name
            desc = title.clone();
        }
        out.push(WinInfo {
            hwnd: hwnd.0 as isize,
            pid,
            exe,
            stem,
            desc,
            title,
            class,
            rect: (rc.left, rc.top, rc.right, rc.bottom),
            minimized: wp.showCmd == SW_SHOWMINIMIZED.0 as u32,
            maximized: wp.showCmd == SW_SHOWMAXIMIZED.0 as u32,
            foreground: hwnd == fg,
            display: display_index(hwnd, &mons),
        });
    }
    out
}

pub fn foreground_window() -> Option<WinInfo> {
    list_windows().into_iter().find(|w| w.foreground).or_else(|| {
        // the foreground window may be filtered (for example the shell); use raw handle
        None
    })
}

// ------------------------------------------------------------------ matching

/// What the user's app name refers to.
#[derive(Debug, Clone)]
pub struct AppRef {
    pub spoken: String,
    pub canonical: String,
    pub alias: Option<&'static Alias>,
}

pub fn app_ref(spoken: &str) -> Result<AppRef, ToolError> {
    match resolve_alias(spoken) {
        AliasMatch::Exact(a) => Ok(AppRef {
            spoken: spoken.to_string(),
            canonical: a.canonical.to_string(),
            alias: Some(a),
        }),
        AliasMatch::Fuzzy(a, s) if s >= 0.9 => Ok(AppRef {
            spoken: spoken.to_string(),
            canonical: a.canonical.to_string(),
            alias: Some(a),
        }),
        _ => Ok(AppRef {
            spoken: spoken.to_string(),
            canonical: spoken.to_string(),
            alias: None,
        }),
    }
}

/// How well a window belongs to the named app, 0..=1.
pub fn window_score(w: &WinInfo, app: &AppRef) -> f64 {
    let mut best: f64 = 0.0;
    if let Some(a) = app.alias {
        if a.procs.contains(&w.stem.as_str()) {
            // mmc hosts several tools; only trust it when the title agrees
            if w.stem == "mmc" {
                best = best.max(fuzzy::score(&a.canonical, &w.title));
            } else {
                best = 1.0;
            }
        }
    }
    best = best.max(fuzzy::score(&app.spoken, &w.stem));
    best = best.max(fuzzy::score(&app.canonical, &w.stem));
    if !w.desc.is_empty() {
        best = best.max(fuzzy::score(&app.spoken, &w.desc));
        best = best.max(fuzzy::score(&app.canonical, &w.desc));
    }
    // window title is a weaker signal ("Document1 - Word")
    let t = fuzzy::normalize(&w.title);
    let q = fuzzy::normalize(&app.canonical);
    if !q.is_empty() && q.len() >= 3 && t.split(' ').any(|tok| tok == q) {
        best = best.max(0.86);
    }
    best
}

/// Windows (Z-order, topmost first) that belong to the app.
pub fn windows_for_app(all: &[WinInfo], app: &AppRef) -> Vec<WinInfo> {
    all.iter()
        .filter(|w| window_score(w, app) >= fuzzy::ACCEPT)
        .cloned()
        .collect()
}

/// Narrow by optional title text.
pub fn filter_title(ws: Vec<WinInfo>, title: Option<&str>) -> Vec<WinInfo> {
    match title {
        None => ws,
        Some(t) => {
            let tn = fuzzy::normalize(t);
            let mut scored: Vec<(f64, WinInfo)> = ws
                .into_iter()
                .map(|w| {
                    let wn = fuzzy::normalize(&w.title);
                    let s = if wn.contains(&tn) { 1.0 } else { fuzzy::score(t, &w.title) };
                    (s, w)
                })
                .filter(|(s, _)| *s >= 0.8)
                .collect();
            scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
            scored.into_iter().map(|(_, w)| w).collect()
        }
    }
}

pub fn describe(w: &WinInfo) -> serde_json::Value {
    json!({
        "id": format!("{}", w.hwnd),
        "app": w.app_name(),
        "process": w.stem,
        "title": w.title,
        "display": w.display,
        "state": if w.minimized { "minimized" } else if w.maximized { "maximized" } else { "normal" },
        "frontmost": w.foreground,
        "bounds": {"x": w.rect.0, "y": w.rect.1, "width": w.rect.2 - w.rect.0, "height": w.rect.3 - w.rect.1},
    })
}

// ------------------------------------------------------------------- actions

pub fn focus_hwnd(hwnd: HWND) -> bool {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        if GetForegroundWindow() == hwnd {
            return true;
        }
        // an input event from this process lets SetForegroundWindow succeed
        input::tap_unassigned_key();
        let fg = GetForegroundWindow();
        let fg_thread = if fg.is_invalid() { 0 } else { GetWindowThreadProcessId(fg, None) };
        let me = GetCurrentThreadId();
        let attached = fg_thread != 0
            && fg_thread != me
            && windows::Win32::System::Threading::AttachThreadInput(me, fg_thread, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = windows::Win32::System::Threading::AttachThreadInput(me, fg_thread, false);
        }
        for _ in 0..8 {
            if GetForegroundWindow() == hwnd {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        SwitchToThisWindow(hwnd, true);
        std::thread::sleep(std::time::Duration::from_millis(60));
        GetForegroundWindow() == hwnd
    }
}

pub fn sys_command(hwnd: HWND, cmd: u32) -> bool {
    unsafe {
        let mut res = 0usize;
        SendMessageTimeoutW(
            hwnd,
            WM_SYSCOMMAND,
            WPARAM(cmd as usize),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            2000,
            Some(&mut res),
        )
        .0 != 0
    }
}

pub fn post_close(hwnd: HWND) {
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

/// Resolve the target windows for window_* tools. With no app, the target is
/// the foreground window.
fn target_windows(a: &Args) -> Result<Vec<WinInfo>, ToolError> {
    let all = list_windows();
    let app = arg_str(a, "app");
    let title = arg_str(a, "title");
    let ws = match app {
        Some(name) => {
            let r = app_ref(name)?;
            filter_title(windows_for_app(&all, &r), title)
        }
        None => match title {
            Some(_) => filter_title(all.clone(), title),
            None => all.iter().filter(|w| w.foreground).cloned().collect(),
        },
    };
    if ws.is_empty() {
        return Err(ToolError::not_found(match (app, title) {
            (Some(a), Some(t)) => format!("no open window of {a} with title containing '{t}'"),
            (Some(a), None) => format!("no open window of {a}"),
            (None, Some(t)) => format!("no open window with title containing '{t}'"),
            (None, None) => "there is no front window".to_string(),
        }));
    }
    Ok(ws)
}

pub fn window_list(a: &Args) -> ToolResult {
    let all = list_windows();
    let ws = match arg_str(a, "app") {
        Some(name) => {
            let r = app_ref(name)?;
            windows_for_app(&all, &r)
        }
        None => all,
    };
    let items: Vec<_> = ws.iter().map(describe).collect();
    Ok(Out::new(format!("{} open windows.", items.len())).with("windows", items))
}

pub fn window_focus(a: &Args) -> ToolResult {
    let app = req_str(a, "app")?;
    let _ = app;
    let ws = target_windows(a)?;
    let w = &ws[0];
    let ok = focus_hwnd(w.hwnd());
    if !ok {
        return Err(ToolError::failed(format!(
            "Windows would not bring '{}' to the front",
            w.title
        )));
    }
    Ok(Out::new(format!("Focused {}.", w.app_name())).with("window", describe(w)))
}

pub fn window_close(a: &Args) -> ToolResult {
    let ws = target_windows(a)?;
    let w = &ws[0];
    if sys::exe_stem(&w.exe) == "explorer" && (w.class == "Progman" || w.class == "WorkerW") {
        return Err(ToolError::denied("refusing to close the desktop"));
    }
    post_close(w.hwnd());
    // wait briefly to learn whether it closed or is asking to save
    let mut closed = false;
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        unsafe {
            if !IsWindow(Some(w.hwnd())).as_bool() || !IsWindowVisible(w.hwnd()).as_bool() {
                closed = true;
                break;
            }
        }
    }
    let summary = if closed {
        format!("Closed the {} window.", w.app_name())
    } else {
        format!("Asked {} to close; it may be waiting on a prompt.", w.app_name())
    };
    Ok(Out::new(summary).with("closed", closed).with("window", describe(w)))
}

pub fn window_minimize(a: &Args) -> ToolResult {
    let ws = target_windows(a)?;
    let w = &ws[0];
    if !w.minimized {
        sys_command(w.hwnd(), SC_MINIMIZE);
    }
    Ok(Out::new(format!("Minimized the {} window.", w.app_name())).with("window", describe(w)))
}

pub fn window_maximize(a: &Args) -> ToolResult {
    let ws = target_windows(a)?;
    let w = &ws[0];
    if w.maximized {
        return Ok(Out::new(format!("The {} window is already maximized.", w.app_name())).with("window", describe(w)));
    }
    unsafe {
        if w.minimized {
            let _ = ShowWindow(w.hwnd(), SW_RESTORE);
        }
        if !sys_command(w.hwnd(), SC_MAXIMIZE) {
            let _ = ShowWindow(w.hwnd(), SW_MAXIMIZE);
        }
    }
    focus_hwnd(w.hwnd());
    Ok(Out::new(format!("Maximized the {} window.", w.app_name())).with("window", describe(w)))
}

fn pick_display(spec: &str, current: usize, count: usize) -> Result<usize, ToolError> {
    let s = spec.trim().to_ascii_lowercase();
    match s.as_str() {
        "next" => Ok(current % count + 1),
        "previous" | "prev" | "back" => Ok(if current == 1 { count } else { current - 1 }),
        "main" | "primary" | "first" => Ok(1),
        _ => {
            let n: usize = s
                .trim_start_matches("display")
                .trim()
                .parse()
                .map_err(|_| ToolError::failed("display must be next, previous, main, or a number starting at 1"))?;
            if n == 0 || n > count {
                Err(ToolError::not_found(format!("there are {count} displays; no display {n}")))
            } else {
                Ok(n)
            }
        }
    }
}

pub fn window_move_to_display(a: &Args) -> ToolResult {
    let spec = req_str(a, "display")?;
    let fgw = unsafe { GetForegroundWindow() };
    let w = list_windows()
        .into_iter()
        .find(|w| w.hwnd == fgw.0 as isize)
        .ok_or_else(|| ToolError::not_found("there is no front window"))?;
    let mons = monitors();
    if mons.len() < 2 {
        return Err(ToolError::unsupported("only one display is connected"));
    }
    let target_idx = pick_display(spec, w.display, mons.len())?;
    if target_idx == w.display {
        return Ok(Out::new(format!("The window is already on display {target_idx}.")).with("display", target_idx));
    }
    let src = mons[w.display - 1].1;
    let dst = mons[target_idx - 1].1;
    let (l, t, r, b) = w.rect;
    let (sw, sh) = ((src.right - src.left) as f64, (src.bottom - src.top) as f64);
    let (dw, dh) = ((dst.right - dst.left) as f64, (dst.bottom - dst.top) as f64);
    let rel_x = (l - src.left) as f64 / sw;
    let rel_y = (t - src.top) as f64 / sh;
    let width = ((r - l) as f64).min(dw);
    let height = ((b - t) as f64).min(dh);
    let nx = dst.left as f64 + (rel_x * dw).min(dw - width).max(0.0);
    let ny = dst.top as f64 + (rel_y * dh).min(dh - height).max(0.0);
    unsafe {
        let was_max = w.maximized;
        if was_max || w.minimized {
            let _ = ShowWindow(w.hwnd(), SW_RESTORE);
        }
        SetWindowPos(
            w.hwnd(),
            None,
            nx as i32,
            ny as i32,
            width as i32,
            height as i32,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .map_err(ToolError::from)?;
        if was_max {
            let _ = ShowWindow(w.hwnd(), SW_MAXIMIZE);
        }
    }
    Ok(Out::new(format!("Moved the window to display {target_idx}."))
        .with("display", target_idx)
        .with("previous_display", w.display))
}
