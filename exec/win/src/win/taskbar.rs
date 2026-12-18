//! dock_list, dock_remove, dock_add for the Windows 11 taskbar.
//!
//! Reading: UI Automation on `Shell_TrayWnd` lists one
//! `Taskbar.TaskListButtonAutomationPeer` per pinned or running app.
//! Changing: right-click the button to open its jump list (a CoreWindow named
//! "Jump List for <app>") and invoke the system item `TaskbarUnpin` or
//! `TaskbarPin`. The COM pin APIs are stubbed on current Windows 11 builds and
//! writing the Taskband blob needs an explorer restart, so the supported UI
//! route is the only one that is both reliable and invisible to the user's
//! saved layout. The pointer is put back where it was.

use super::apps;
use super::input::{self, Button};
use super::uia::{self, Node};
use super::wm;
use crate::dock::{parse_button, DockEntry};
use crate::fuzzy;
use crate::result::{Out, ToolError, ToolResult};
use crate::tools::{req_str, Args};
use crate::util::to_wide;
use serde_json::json;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

const BUTTON_CLASS: &str = "Taskbar.TaskListButtonAutomationPeer";

struct Button_ {
    entry: DockEntry,
    node: Node,
}

fn taskbar_buttons() -> Result<Vec<Button_>, ToolError> {
    let class = to_wide("Shell_TrayWnd");
    let hwnd = unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()) }
        .map_err(|_| ToolError::failed("the taskbar window was not found (is explorer.exe running?)"))?;
    let root = uia::window_element(hwnd)?;
    let mut out: Vec<Button_> = uia::descendants(&root, 8, 800)
        .into_iter()
        .map(|(_, n)| n)
        .filter(|n| n.class == BUTTON_CLASS)
        .map(|n| Button_ { entry: parse_button(&n.name, &n.automation_id), node: n })
        .collect();
    out.sort_by_key(|b| (b.node.rect.left, b.node.rect.top));
    Ok(out)
}

/// Open top-level windows of the app, from the window list (never from the
/// taskbar: a pinned app keeps its button after its window closes).
fn live_windows(name: &str, all: &[wm::WinInfo]) -> usize {
    match wm::app_ref(name) {
        Ok(r) => wm::windows_for_app(all, &r).len(),
        Err(_) => 0,
    }
}

fn entry_json(e: &DockEntry, all: &[wm::WinInfo]) -> serde_json::Value {
    let windows = live_windows(&e.name, all);
    json!({"name": e.name, "pinned": e.pinned, "running": windows > 0, "windows": windows, "app_id": e.app_id})
}

pub fn dock_list(_a: &Args) -> ToolResult {
    let b = taskbar_buttons()?;
    let all = wm::list_windows();
    let pinned: Vec<_> = b.iter().filter(|x| x.entry.pinned).map(|x| entry_json(&x.entry, &all)).collect();
    let others: Vec<_> = b.iter().filter(|x| !x.entry.pinned).map(|x| entry_json(&x.entry, &all)).collect();
    Ok(Out::new(format!(
        "{} pinned app{} on the taskbar.",
        pinned.len(),
        if pinned.len() == 1 { "" } else { "s" }
    ))
    .with("items", pinned)
    .with("running_unpinned", others))
}

enum Found<'a> {
    One(&'a Button_),
    None(Vec<String>),
    Ambiguous(Vec<String>),
}

fn find_button<'a>(buttons: &'a [Button_], spoken: &str) -> Found<'a> {
    let canonical = crate::aliases::canonical_for(spoken);
    let names: Vec<&str> = buttons.iter().map(|b| b.entry.name.as_str()).collect();
    for q in [Some(spoken), canonical.as_deref()].into_iter().flatten() {
        match fuzzy::pick(q, &names) {
            fuzzy::Pick::One { index, .. } => return Found::One(&buttons[index]),
            fuzzy::Pick::Ambiguous(v) => {
                return Found::Ambiguous(v.iter().map(|(i, _)| names[*i].to_string()).collect());
            }
            fuzzy::Pick::None => {}
        }
    }
    let mut scored: Vec<(f64, &str)> = names.iter().map(|n| (fuzzy::score(spoken, n), *n)).collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    Found::None(scored.iter().take(5).filter(|s| s.0 > 0.5).map(|s| s.1.to_string()).collect())
}

/// Open the jump list of a button and invoke the system item with this id.
fn jump_list_action(btn: &Node, automation_id: &str) -> Result<(), ToolError> {
    let saved = input::cursor_pos();
    let (x, y) = btn.center();
    let opened = input::click_at(x, y, Button::Right, 1);
    let result = opened.and_then(|_| {
        let deadline = Instant::now() + Duration::from_millis(2500);
        loop {
            if let Some(item) = find_jump_item(automation_id)? {
                if let Some(_m) = uia::try_patterns(&item) {
                    return Ok(());
                }
                let (ix, iy) = item.center();
                return input::click_at(ix, iy, Button::Left, 1);
            }
            if Instant::now() > deadline {
                return Err(ToolError::failed(format!(
                    "the taskbar jump list did not offer '{automation_id}' (the app may not allow it)"
                )));
            }
            std::thread::sleep(Duration::from_millis(60));
        }
    });
    if result.is_err() {
        let _ = input::press("escape");
    }
    let _ = input::move_cursor(saved.0, saved.1);
    result
}

fn find_jump_item(automation_id: &str) -> Result<Option<Node>, ToolError> {
    let uia_root = unsafe { uia::automation()?.GetRootElement()? };
    let cache = uia::cache_request(false)?;
    for top in uia::children(&uia_root, &cache) {
        if top.class == "Windows.UI.Core.CoreWindow" && top.name.starts_with("Jump List") {
            for (_, n) in uia::descendants(&top.el, 6, 120) {
                if n.automation_id == automation_id {
                    return Ok(Some(n));
                }
            }
        }
    }
    Ok(None)
}

/// Wait until `pred` holds for the re-read button list.
fn wait_for(spoken: &str, budget: Duration, pred: impl Fn(Option<&DockEntry>) -> bool) -> bool {
    let end = Instant::now() + budget;
    loop {
        if let Ok(b) = taskbar_buttons() {
            let e = match find_button(&b, spoken) {
                Found::One(x) => Some(&x.entry),
                _ => None,
            };
            if pred(e) {
                return true;
            }
        }
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(120));
    }
}

fn not_found(spoken: &str, sugg: Vec<String>) -> ToolError {
    ToolError::not_found(format!("'{spoken}' is not on the taskbar")).with("suggestions", json!(sugg))
}

pub fn dock_remove(a: &Args) -> ToolResult {
    let spoken = req_str(a, "app")?;
    let buttons = taskbar_buttons()?;
    match find_button(&buttons, spoken) {
        Found::None(s) => Err(not_found(spoken, s)),
        Found::Ambiguous(c) => Err(ToolError::ambiguous(format!("'{spoken}' matches several taskbar apps")).with("candidates", json!(c))),
        Found::One(b) => {
            if !b.entry.pinned {
                return Ok(Out::new(format!("{} is not pinned to the taskbar.", b.entry.name))
                    .with("app", b.entry.name.clone())
                    .with("changed", false));
            }
            let name = b.entry.name.clone();
            jump_list_action(&b.node, "TaskbarUnpin")?;
            // a running app keeps a button until it closes, but it is no longer pinned
            let ok = wait_for(&name, Duration::from_secs(4), |e| e.map(|x| !x.pinned).unwrap_or(true));
            if !ok {
                return Err(ToolError::failed(format!("asked Windows to unpin {name}, but it is still pinned")));
            }
            Ok(Out::new(format!("Unpinned {name} from the taskbar.")).with("app", name).with("changed", true))
        }
    }
}

pub fn dock_add(a: &Args) -> ToolResult {
    let spoken = req_str(a, "app")?;
    let buttons = taskbar_buttons()?;
    match find_button(&buttons, spoken) {
        Found::Ambiguous(c) => {
            return Err(ToolError::ambiguous(format!("'{spoken}' matches several taskbar apps")).with("candidates", json!(c)))
        }
        Found::One(b) => {
            if b.entry.pinned {
                return Ok(Out::new(format!("{} is already pinned to the taskbar.", b.entry.name))
                    .with("app", b.entry.name.clone())
                    .with("changed", false));
            }
            // running but not pinned: pin straight from its own jump list
            let name = b.entry.name.clone();
            jump_list_action(&b.node, "TaskbarPin")?;
            let ok = wait_for(&name, Duration::from_secs(4), |e| e.map(|x| x.pinned).unwrap_or(false));
            if !ok {
                return Err(ToolError::failed(format!("asked Windows to pin {name}, but it is not pinned")));
            }
            return Ok(Out::new(format!("Pinned {name} to the taskbar.")).with("app", name).with("changed", true).with("launched", false));
        }
        Found::None(_) => {}
    }
    // Not on the taskbar at all: Windows only offers "Pin to taskbar" for an
    // app that has a button, so start it, pin it, and close what we started.
    let mut args = Args::new();
    args.insert("app".into(), json!(spoken));
    let opened = apps::app_open(&args)?;
    let launched_name = opened.fields.get("app").and_then(|v| v.as_str()).unwrap_or(spoken).to_string();
    let mut button_name = None;
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        let b = taskbar_buttons()?;
        let probe = match find_button(&b, &launched_name) {
            Found::One(x) => Some(x),
            _ => match find_button(&b, spoken) {
                Found::One(x) => Some(x),
                _ => None,
            },
        };
        if let Some(x) = probe {
            button_name = Some((x.entry.name.clone(), x.entry.pinned));
            if !x.entry.pinned {
                let res = jump_list_action(&x.node, "TaskbarPin");
                if let Err(e) = res {
                    close_started(&launched_name, &opened);
                    return Err(e);
                }
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let Some((name, was_pinned)) = button_name else {
        close_started(&launched_name, &opened);
        return Err(ToolError::failed(format!("{launched_name} started but never showed a taskbar button")));
    };
    let ok = was_pinned || wait_for(&name, Duration::from_secs(4), |e| e.map(|x| x.pinned).unwrap_or(false));
    let was_launched = opened.fields.get("launched").and_then(|v| v.as_bool()).unwrap_or(false);
    if was_launched {
        close_started(&launched_name, &opened);
    }
    if !ok {
        return Err(ToolError::failed(format!("asked Windows to pin {name}, but it is not pinned")));
    }
    Ok(Out::new(format!("Pinned {name} to the taskbar.")).with("app", name).with("changed", true).with("launched", was_launched))
}

/// Close an app that dock_add started only to be able to pin it.
fn close_started(name: &str, opened: &Out) {
    if opened.fields.get("launched").and_then(|v| v.as_bool()) != Some(true) {
        return;
    }
    let mut args = Args::new();
    args.insert("app".into(), json!(name));
    let _ = apps::app_quit(&args);
}
