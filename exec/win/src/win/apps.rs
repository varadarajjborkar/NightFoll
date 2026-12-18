//! Application tools: open (alias table, then the installed-app index),
//! quit, focus, hide and list.

use super::sys;
use super::wm::{self, app_ref, filter_title, windows_for_app, AppRef, WinInfo};
use crate::aliases::{resolve_alias, AliasMatch, Launch};
use crate::fuzzy;
use crate::result::{Out, ToolError, ToolResult};
use crate::tools::{req_str, Args};
use serde_json::json;
use std::collections::HashSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::UI::Shell::*;

// ------------------------------------------------------- installed-app index

#[derive(Debug, Clone)]
pub struct InstalledApp {
    pub name: String,
    /// Parent-relative parsing name usable as `shell:AppsFolder\<id>`.
    pub id: String,
}

static INDEX: Mutex<Option<(Instant, Vec<InstalledApp>)>> = Mutex::new(None);
const INDEX_TTL: Duration = Duration::from_secs(600);

fn display_name(item: &IShellItem, sigdn: SIGDN) -> Option<String> {
    unsafe {
        let p = item.GetDisplayName(sigdn).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

pub fn enumerate_installed() -> Result<Vec<InstalledApp>, ToolError> {
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let en: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut out = Vec::new();
        loop {
            let mut items: [Option<IShellItem>; 1] = [None];
            let mut fetched = 0u32;
            if en.Next(&mut items, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            if let Some(item) = items[0].take() {
                let name = display_name(&item, SIGDN_NORMALDISPLAY);
                let id = display_name(&item, SIGDN_PARENTRELATIVEPARSING);
                if let (Some(name), Some(id)) = (name, id) {
                    if !name.trim().is_empty() {
                        out.push(InstalledApp { name, id });
                    }
                }
            }
        }
        Ok(out)
    }
}

pub fn installed_apps(force: bool) -> Result<Vec<InstalledApp>, ToolError> {
    {
        let g = INDEX.lock().unwrap();
        if let Some((t, v)) = g.as_ref() {
            if !force && t.elapsed() < INDEX_TTL {
                return Ok(v.clone());
            }
        }
    }
    let v = enumerate_installed()?;
    *INDEX.lock().unwrap() = Some((Instant::now(), v.clone()));
    Ok(v)
}

pub enum IndexMatch {
    One(InstalledApp, f64),
    Ambiguous(Vec<InstalledApp>),
    None(Vec<String>),
}

fn match_installed(apps: &[InstalledApp], spoken: &str) -> IndexMatch {
    let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
    match fuzzy::pick(spoken, &names) {
        fuzzy::Pick::One { index, score } => IndexMatch::One(apps[index].clone(), score),
        fuzzy::Pick::Ambiguous(v) => IndexMatch::Ambiguous(v.iter().map(|(i, _)| apps[*i].clone()).collect()),
        fuzzy::Pick::None => {
            let mut scored: Vec<(f64, &str)> = names.iter().map(|n| (fuzzy::score(spoken, n), *n)).collect();
            scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
            IndexMatch::None(scored.iter().take(5).filter(|s| s.0 > 0.5).map(|s| s.1.to_string()).collect())
        }
    }
}

// ------------------------------------------------------------------ process

#[derive(Debug, Clone)]
pub struct ProcInfo {
    pub pid: u32,
    pub stem: String,
}

pub fn processes() -> Vec<ProcInfo> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let name = crate::util::from_wide(&e.szExeFile);
                out.push(ProcInfo {
                    pid: e.th32ProcessID,
                    stem: sys::exe_stem(&name),
                });
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
    }
    out
}

const PROTECTED_STEMS: [&str; 14] = [
    "explorer", "csrss", "winlogon", "wininit", "services", "lsass", "smss", "dwm", "system",
    "svchost", "fontdrvhost", "sihost", "taskhostw", "applicationframehost",
];

fn matching_pids(app: &AppRef, procs: &[ProcInfo], wins: &[WinInfo]) -> Vec<ProcInfo> {
    let mut pids: HashSet<u32> = HashSet::new();
    let mut out = Vec::new();
    for w in wins {
        if wm::window_score(w, app) >= fuzzy::ACCEPT && pids.insert(w.pid) {
            out.push(ProcInfo { pid: w.pid, stem: w.stem.clone() });
        }
    }
    for p in procs {
        if pids.contains(&p.pid) {
            continue;
        }
        let by_alias = app.alias.map(|a| a.procs.contains(&p.stem.as_str())).unwrap_or(false);
        let by_name = fuzzy::score(&app.spoken, &p.stem) >= 0.92 || fuzzy::score(&app.canonical, &p.stem) >= 0.92;
        if (by_alias || by_name) && p.stem != "mmc" && pids.insert(p.pid) {
            out.push(p.clone());
        }
    }
    out
}

// --------------------------------------------------------------------- open

enum Plan {
    Alias(&'static crate::aliases::Alias),
    Installed(InstalledApp),
}

fn plan_for(spoken: &str) -> Result<Vec<Plan>, ToolError> {
    let mut plans = Vec::new();
    match resolve_alias(spoken) {
        AliasMatch::Exact(a) => plans.push(Plan::Alias(a)),
        AliasMatch::Fuzzy(a, s) if s >= 0.9 => plans.push(Plan::Alias(a)),
        _ => {}
    }
    Ok(plans)
}

fn launch_alias(a: &'static crate::aliases::Alias) -> Result<(), ToolError> {
    match a.launch {
        Launch::Exe(exe) => sys::shell_open(exe, None, None),
        Launch::Uri(u) => sys::shell_open(u, None, None),
        Launch::None => Err(ToolError::unsupported(format!("{} cannot be launched", a.canonical))),
    }
}

fn launch_installed(app: &InstalledApp) -> Result<(), ToolError> {
    sys::shell_open(&format!("shell:AppsFolder\\{}", app.id), None, None)
}

fn wait_for_window(app: &AppRef, before: &HashSet<isize>, budget: Duration) -> Option<WinInfo> {
    let start = Instant::now();
    while start.elapsed() < budget {
        let now = wm::list_windows();
        let mine = windows_for_app(&now, app);
        if let Some(w) = mine.iter().find(|w| !before.contains(&w.hwnd)) {
            return Some(w.clone());
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    None
}

pub fn app_open(a: &Args) -> ToolResult {
    let spoken = req_str(a, "app")?;
    let all = wm::list_windows();
    let mut plans = plan_for(spoken)?;

    // Already running with a window: bring it to the front, do not start a second copy.
    let probe = match plans.first() {
        Some(Plan::Alias(al)) => AppRef { spoken: spoken.to_string(), canonical: al.canonical.to_string(), alias: Some(al) },
        _ => app_ref(spoken)?,
    };
    let running = windows_for_app(&all, &probe);
    if !running.is_empty() && (probe.alias.is_some() || fuzzy::score(spoken, &running[0].app_name()) >= 0.9) {
        let w = &running[0];
        let ok = wm::focus_hwnd(w.hwnd());
        return Ok(Out::new(format!("{} was already open; brought it to the front.", w.app_name()))
            .with("app", w.app_name())
            .with("launched", false)
            .with("focused", ok)
            .with("window", wm::describe(w)));
    }

    let before: HashSet<isize> = all.iter().map(|w| w.hwnd).collect();
    let mut launched_name: Option<(String, &'static str)> = None;
    let mut last_err: Option<ToolError> = None;

    for p in &plans {
        if let Plan::Alias(al) = p {
            match launch_alias(al) {
                Ok(()) => {
                    launched_name = Some((al.canonical.to_string(), "alias"));
                    break;
                }
                Err(e) => last_err = Some(e),
            }
        }
    }
    if launched_name.is_none() {
        let mut apps = installed_apps(false)?;
        let mut m = match_installed(&apps, spoken);
        if matches!(m, IndexMatch::None(_)) {
            // the index may be stale (just installed): refresh once
            apps = installed_apps(true)?;
            m = match_installed(&apps, spoken);
        }
        match m {
            IndexMatch::One(app, _) => {
                launch_installed(&app)?;
                plans.push(Plan::Installed(app.clone()));
                launched_name = Some((app.name, "installed-app"));
            }
            IndexMatch::Ambiguous(c) => {
                return Err(ToolError::ambiguous(format!("'{spoken}' matches several installed apps"))
                    .with("candidates", json!(c.iter().map(|a| &a.name).collect::<Vec<_>>())));
            }
            IndexMatch::None(sugg) => {
                if let Some(e) = last_err {
                    if e.code != "not_found" {
                        return Err(e);
                    }
                }
                return Err(ToolError::not_found(format!("no installed app matches '{spoken}'"))
                    .with("suggestions", json!(sugg)));
            }
        }
    }
    let (name, how) = launched_name.unwrap();
    let target = match plans.iter().find_map(|p| match p {
        Plan::Alias(al) if al.canonical == name => Some(AppRef { spoken: spoken.to_string(), canonical: name.clone(), alias: Some(al) }),
        _ => None,
    }) {
        Some(t) => t,
        None => AppRef { spoken: name.clone(), canonical: name.clone(), alias: None },
    };
    let win = wait_for_window(&target, &before, Duration::from_secs(8));
    let focused = win.as_ref().map(|w| wm::focus_hwnd(w.hwnd())).unwrap_or(false);
    let mut out = Out::new(match &win {
        Some(_) => format!("Opened {name}."),
        None => format!("Started {name}; its window has not appeared yet."),
    })
    .with("app", name)
    .with("launched", true)
    .with("method", how)
    .with("window_detected", win.is_some())
    .with("focused", focused);
    if let Some(w) = &win {
        out = out.with("window", wm::describe(w));
    }
    Ok(out)
}

fn resolve_running(spoken: &str) -> Result<(AppRef, Vec<WinInfo>), ToolError> {
    let r = app_ref(spoken)?;
    let all = wm::list_windows();
    let ws = windows_for_app(&all, &r);
    Ok((r, ws))
}

pub fn app_focus(a: &Args) -> ToolResult {
    let spoken = req_str(a, "app")?;
    let (r, ws) = resolve_running(spoken)?;
    let Some(w) = ws.first() else {
        let procs = processes();
        let bg = matching_pids(&r, &procs, &[]);
        return Err(if bg.is_empty() {
            ToolError::not_found(format!("{spoken} is not running"))
        } else {
            ToolError::not_found(format!("{spoken} is running but has no open window"))
        });
    };
    let ok = wm::focus_hwnd(w.hwnd());
    if !ok {
        return Err(ToolError::failed(format!("Windows would not bring {} to the front", w.app_name())));
    }
    Ok(Out::new(format!("Focused {}.", w.app_name())).with("window", wm::describe(w)))
}

pub fn app_hide(a: &Args) -> ToolResult {
    let spoken = req_str(a, "app")?;
    let (_, ws) = resolve_running(spoken)?;
    if ws.is_empty() {
        return Err(ToolError::not_found(format!("{spoken} has no open window")));
    }
    let mut n = 0;
    for w in &ws {
        if !w.minimized {
            wm::sys_command(w.hwnd(), windows::Win32::UI::WindowsAndMessaging::SC_MINIMIZE);
            n += 1;
        }
    }
    Ok(Out::new(format!("Hid {} ({} windows minimized).", ws[0].app_name(), n))
        .with("windows_minimized", n)
        .with("app", ws[0].app_name()))
}

pub fn app_quit(a: &Args) -> ToolResult {
    let spoken = req_str(a, "app")?;
    let force = a.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
    let r = app_ref(spoken)?;
    let all = wm::list_windows();
    let procs = processes();
    let found = matching_pids(&r, &procs, &all);
    let protected = r.alias.map(|al| al.protected).unwrap_or(false)
        || found.iter().any(|p| PROTECTED_STEMS.contains(&p.stem.as_str()));
    let ws = windows_for_app(&all, &r);
    if found.is_empty() && ws.is_empty() {
        return Err(ToolError::not_found(format!("{spoken} is not running")));
    }
    let name = ws.first().map(|w| w.app_name()).unwrap_or_else(|| r.canonical.clone());
    // 1. ask every window to close
    for w in &ws {
        wm::post_close(w.hwnd());
    }
    if protected {
        std::thread::sleep(Duration::from_millis(400));
        return Ok(Out::new(format!("Closed the {} windows (the process itself stays alive).", name))
            .with("exited", false)
            .with("windows_closed", ws.len())
            .with("note", "system shell process is never terminated"));
    }
    // 2. wait for the processes to exit
    let deadline = Instant::now() + Duration::from_secs(if force { 1 } else { 5 });
    let pids: Vec<u32> = found.iter().map(|p| p.pid).collect();
    while Instant::now() < deadline {
        if pids.iter().all(|p| !sys::is_process_alive(*p)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let alive: Vec<u32> = pids.iter().copied().filter(|p| sys::is_process_alive(*p)).collect();
    if alive.is_empty() {
        return Ok(Out::new(format!("Quit {name}.")).with("exited", true).with("forced", false));
    }
    if force {
        let mut killed = 0;
        for pid in &alive {
            if sys::terminate_process(*pid).is_ok() {
                killed += 1;
            }
        }
        return Ok(Out::new(format!("Force quit {name}.")).with("exited", true).with("forced", true).with("processes_killed", killed));
    }
    let still_windows = windows_for_app(&wm::list_windows(), &r);
    if still_windows.is_empty() {
        Ok(Out::new(format!("Closed all {name} windows; it keeps running in the background. Use force to end it."))
            .with("exited", false)
            .with("background", true))
    } else {
        Ok(Out::new(format!("Asked {name} to quit; it is waiting for a response (for example a save prompt)."))
            .with("exited", false)
            .with("waiting_on_user", true))
    }
}

pub fn app_list_running(_a: &Args) -> ToolResult {
    let ws = wm::list_windows();
    let mut order: Vec<String> = Vec::new();
    let mut groups: std::collections::HashMap<String, (String, u32, usize, bool, Vec<String>)> = Default::default();
    for w in &ws {
        let key = format!("{}#{}", w.stem, w.pid);
        let e = groups.entry(key.clone()).or_insert_with(|| {
            order.push(key.clone());
            (w.app_name(), w.pid, 0, false, vec![])
        });
        e.2 += 1;
        e.3 |= w.foreground;
        if e.4.len() < 3 {
            e.4.push(w.title.clone());
        }
    }
    let apps: Vec<_> = order
        .iter()
        .map(|k| {
            let (name, pid, n, front, titles) = &groups[k];
            json!({"name": name, "process": k.split('#').next().unwrap_or(""), "pid": pid, "windows": n, "frontmost": front, "titles": titles})
        })
        .collect();
    let front = ws.iter().find(|w| w.foreground).map(|w| w.app_name());
    Ok(Out::new(format!("{} apps running.", apps.len()))
        .with("apps", apps)
        .with("frontmost", front))
}

#[allow(dead_code)]
fn _hwnd(_: HWND) {}
#[allow(dead_code)]
fn _unused(_: &[Plan]) {
    let _ = filter_title;
}
