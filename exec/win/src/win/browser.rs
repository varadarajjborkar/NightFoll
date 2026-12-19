//! browser_* tools. Chromium browsers (Chrome, Edge, Brave, Comet, Opera,
//! Vivaldi) and Firefox expose their tab strip and address bar through UI
//! Automation, so tabs can be listed, selected and closed without a debug
//! port or an extension. Only the active tab's URL is readable that way.

use super::input::{self, Button};
use super::sys;
use super::uia::{self, Node};
use super::wm::{self, WinInfo};
use crate::browser::{self as known, Browser};
use crate::result::{Out, ToolError, ToolResult};
use crate::tools::{arg_i64, arg_str, req_str, Args};
use serde_json::json;
use std::time::{Duration, Instant};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;

const TAB_ITEM: i32 = 50019;
const EDIT: i32 = 50004;

struct Tab {
    node: Node,
    title: String,
    selected: bool,
}

struct Session {
    win: WinInfo,
    browser: &'static Browser,
    tabs: Vec<Tab>,
    url: Option<String>,
}

fn pick_window(browser_arg: Option<&str>) -> Result<(WinInfo, &'static Browser), ToolError> {
    let wanted = match browser_arg {
        Some(b) => Some(known::lookup(b).ok_or_else(|| ToolError::not_found(format!("'{b}' is not a browser I know (Chrome, Edge, Brave, Firefox, Comet, Opera, Vivaldi)")))?),
        None => None,
    };
    let all = wm::list_windows();
    let mut cands: Vec<(WinInfo, &'static Browser)> = all
        .into_iter()
        .filter_map(|w| known::by_stem(&w.stem).map(|b| (w, b)))
        .filter(|(_, b)| wanted.map(|x| x.stem == b.stem).unwrap_or(true))
        .collect();
    if cands.is_empty() {
        return Err(ToolError::not_found(match wanted {
            Some(b) => format!("no {} window is open", b.canonical),
            None => "no browser window is open".to_string(),
        }));
    }
    // front window first, otherwise the topmost browser window
    cands.sort_by_key(|(w, _)| !w.foreground);
    Ok(cands.remove(0))
}

fn cond_type(ct: i32) -> Result<IUIAutomationCondition, ToolError> {
    let uia = uia::automation()?;
    unsafe { Ok(uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(ct))?) }
}

fn read_session(browser_arg: Option<&str>) -> Result<Session, ToolError> {
    let (win, browser) = pick_window(browser_arg)?;
    let root = uia::window_element(win.hwnd())?;
    let uia_ = uia::automation()?;
    let cache = uia::cache_request(false)?;
    let cond = unsafe { uia_.CreateOrCondition(&cond_type(TAB_ITEM)?, &cond_type(EDIT)?)? };
    // Chromium builds its accessibility tree on the first query: retry briefly
    let mut tabs: Vec<Tab> = Vec::new();
    let mut url;
    let end = Instant::now() + Duration::from_millis(2500);
    loop {
        tabs.clear();
        url = None;
        let found = unsafe { root.FindAllBuildCache(TreeScope_Descendants, &cond, &cache) };
        if let Ok(arr) = found {
            let n = unsafe { arr.Length().unwrap_or(0) };
            for i in 0..n {
                let Ok(el) = (unsafe { arr.GetElement(i) }) else { continue };
                let node = uia::read_node(el);
                if node.control_type == TAB_ITEM {
                    let title = known::clean_title(&node.name);
                    let selected = node.selected;
                    tabs.push(Tab { node, title, selected });
                } else if node.control_type == EDIT && url.is_none() && is_address_bar(&node) {
                    url = node.value.clone();
                }
            }
        }
        if !tabs.is_empty() || Instant::now() > end {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    if tabs.is_empty() {
        return Err(ToolError::failed(format!(
            "could not read the {} tab strip (is the window a normal browser window?)",
            browser.canonical
        )));
    }
    tabs.sort_by_key(|t| (t.node.rect.top, t.node.rect.left));
    Ok(Session { win, browser, tabs, url })
}

fn is_address_bar(n: &Node) -> bool {
    n.automation_id == "urlbar-input" || n.name.starts_with("Address") || n.name.contains("or enter address")
}

fn active_index(s: &Session) -> Option<usize> {
    s.tabs.iter().position(|t| t.selected)
}

fn tabs_json(s: &Session) -> Vec<serde_json::Value> {
    let active = active_index(s);
    s.tabs
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let mut v = json!({"index": i + 1, "title": t.title, "active": Some(i) == active});
            if Some(i) == active {
                if let Some(u) = &s.url {
                    v["url"] = json!(u);
                }
            }
            v
        })
        .collect()
}

pub fn tab_list(a: &Args) -> ToolResult {
    let s = read_session(arg_str(a, "browser"))?;
    let n = s.tabs.len();
    Ok(Out::new(format!("{} has {n} tab{}.", s.browser.canonical, if n == 1 { "" } else { "s" }))
        .with("browser", s.browser.canonical)
        .with("count", n)
        .with("tabs", tabs_json(&s)))
}

fn titles(s: &Session) -> Vec<String> {
    s.tabs.iter().map(|t| t.title.clone()).collect()
}

fn urls(s: &Session) -> Vec<Option<String>> {
    let act = active_index(s);
    (0..s.tabs.len()).map(|i| if Some(i) == act { s.url.clone() } else { None }).collect()
}

/// Which tabs the caller means: by index, by text, or None for "the current one".
fn target_tabs(s: &Session, a: &Args) -> Result<Option<Vec<usize>>, ToolError> {
    if let Some(dir) = arg_str(a, "relative") {
        let pos = known::relative_index(active_index(s), s.tabs.len(), dir)
            .ok_or_else(|| ToolError::not_found("the browser window has no tabs to move between"))?;
        return Ok(Some(vec![pos]));
    }
    if let Some(i) = arg_i64(a, "index") {
        let pos = known::resolve_index(i, s.tabs.len()).ok_or_else(|| {
            ToolError::not_found(format!("there is no tab {i}; the window has {} tabs", s.tabs.len()))
        })?;
        return Ok(Some(vec![pos]));
    }
    if let Some(m) = arg_str(a, "match") {
        let hits = known::match_tabs(&titles(s), &urls(s), m);
        if hits.is_empty() {
            return Err(ToolError::not_found(format!("no tab matches '{m}'")).with("tabs", json!(titles(s))));
        }
        return Ok(Some(hits));
    }
    Ok(None)
}

fn select_node(n: &Node) -> bool {
    unsafe {
        if let Ok(p) = n.el.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
            if p.Select().is_ok() {
                return true;
            }
        }
    }
    let (x, y) = n.center();
    input::click_at(x, y, Button::Left, 1).is_ok()
}

fn wait_active(browser: Option<&str>, want_title: &str) -> bool {
    let end = Instant::now() + Duration::from_millis(1500);
    loop {
        if let Ok(s) = read_session(browser) {
            if let Some(i) = active_index(&s) {
                if s.tabs[i].title == want_title {
                    return true;
                }
            }
        }
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub fn tab_switch(a: &Args) -> ToolResult {
    let b = arg_str(a, "browser");
    let given = ["index", "match", "relative"].iter().filter(|k| a.contains_key(**k)).count();
    if given > 1 {
        return Err(ToolError::failed("give only one of index, match and relative"));
    }
    let s = read_session(b)?;
    let hits = target_tabs(&s, a)?.ok_or_else(|| ToolError::failed("give index, match or relative (next or previous) to say which tab"))?;
    if hits.len() > 1 {
        let c: Vec<String> = hits.iter().map(|&i| format!("{}: {}", i + 1, s.tabs[i].title)).collect();
        return Err(ToolError::ambiguous("several tabs match; give an index").with("candidates", json!(c)));
    }
    let pos = hits[0];
    let tab = &s.tabs[pos];
    wm::focus_hwnd(s.win.hwnd());
    if !select_node(&tab.node) {
        return Err(ToolError::failed("could not select the tab"));
    }
    let ok = wait_active(b, &tab.title);
    Ok(Out::new(format!("Switched to tab {}: {}.", pos + 1, tab.title))
        .with("browser", s.browser.canonical)
        .with("index", pos + 1)
        .with("title", tab.title.clone())
        .with("verified", ok))
}

pub fn tab_close(a: &Args) -> ToolResult {
    let b = arg_str(a, "browser");
    let s = read_session(b)?;
    let hits = target_tabs(&s, a)?;
    wm::focus_hwnd(s.win.hwnd());
    let before = s.tabs.len();
    let closed: Vec<String> = match hits {
        None => {
            let t = active_index(&s).map(|i| s.tabs[i].title.clone()).unwrap_or_default();
            input::press("ctrl+w")?;
            vec![t]
        }
        Some(hits) if hits.len() > known::MAX_TABS_PER_CLOSE => {
            return Err(ToolError::ambiguous(format!(
                "that matches {} tabs; refusing to close more than {} at once",
                hits.len(),
                known::MAX_TABS_PER_CLOSE
            ))
            .with("tabs", json!(hits.iter().map(|i| s.tabs[*i].title.clone()).collect::<Vec<_>>())));
        }
        Some(mut hits) => {
            // close from the right so earlier positions stay valid; middle-click
            // closes a tab without switching to it
            hits.sort_unstable_by(|x, y| y.cmp(x));
            let saved = input::cursor_pos();
            let mut names = Vec::new();
            for &i in &hits {
                let (x, y) = s.tabs[i].node.center();
                input::click_at(x, y, Button::Middle, 1)?;
                names.push(s.tabs[i].title.clone());
                std::thread::sleep(Duration::from_millis(120));
            }
            let _ = input::move_cursor(saved.0, saved.1);
            names.reverse();
            names
        }
    };
    let want = before - closed.len();
    let end = Instant::now() + Duration::from_millis(2000);
    let mut remaining = before;
    while Instant::now() < end {
        match read_session(b) {
            Ok(r) => {
                remaining = r.tabs.len();
                if remaining <= want {
                    break;
                }
            }
            // the last tab closing takes the window with it
            Err(_) => {
                remaining = 0;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if remaining >= before {
        return Err(ToolError::failed("the tab is still open after the close request"));
    }
    let label = if closed.len() == 1 { format!("Closed tab: {}.", closed[0]) } else { format!("Closed {} tabs.", closed.len()) };
    Ok(Out::new(label).with("browser", s.browser.canonical).with("closed", closed).with("tabs_left", remaining))
}

pub fn tab_new(a: &Args) -> ToolResult {
    let b = arg_str(a, "browser");
    let url = match arg_str(a, "url") {
        Some(u) => Some(known::normalize_url(u).map_err(ToolError::failed)?),
        None => None,
    };
    let s = match read_session(b) {
        Ok(s) => s,
        Err(e) if e.code == "not_found" => {
            // nothing open: a new window is the new tab
            let mut args = Args::new();
            args.insert("url".into(), json!(url.clone().unwrap_or_else(|| "about:blank".into())));
            if let Some(b) = b {
                args.insert("browser".into(), json!(b));
            }
            return open_url(&args);
        }
        Err(e) => return Err(e),
    };
    wm::focus_hwnd(s.win.hwnd());
    let before = s.tabs.len();
    input::press("ctrl+t")?;
    if let Some(u) = &url {
        std::thread::sleep(Duration::from_millis(350));
        input::type_text(u)?;
        input::press("enter")?;
    }
    let end = Instant::now() + Duration::from_millis(2500);
    let mut now = before;
    while Instant::now() < end {
        if let Ok(r) = read_session(b) {
            now = r.tabs.len();
            if now > before {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if now <= before {
        return Err(ToolError::failed("the new tab did not appear"));
    }
    Ok(Out::new(match &url {
        Some(u) => format!("Opened a new tab at {u}."),
        None => "Opened a new tab.".to_string(),
    })
    .with("browser", s.browser.canonical)
    .with("tabs", now))
}

pub fn open_url(a: &Args) -> ToolResult {
    let raw = req_str(a, "url")?;
    let url = known::normalize_url(raw).map_err(ToolError::failed)?;
    match arg_str(a, "browser") {
        None => {
            sys::shell_open(&url, None, None)?;
            Ok(Out::new(format!("Opened {url} in the default browser.")).with("url", url).with("browser", "default"))
        }
        Some(name) => {
            let b = known::lookup(name).ok_or_else(|| ToolError::not_found(format!("'{name}' is not a browser I know")))?;
            let quoted = format!("\"{url}\"");
            sys::shell_open(b.exe, Some(&quoted), None).map_err(|e| {
                if e.code == "not_found" {
                    ToolError::not_found(format!("{} does not seem to be installed", b.canonical))
                } else {
                    e
                }
            })?;
            Ok(Out::new(format!("Opened {url} in {}.", b.canonical)).with("url", url).with("browser", b.canonical))
        }
    }
}

pub fn reload(a: &Args) -> ToolResult {
    let s = read_session(arg_str(a, "browser"))?;
    wm::focus_hwnd(s.win.hwnd());
    input::press("f5")?;
    Ok(Out::new(format!("Reloaded the current tab in {}.", s.browser.canonical)).with("browser", s.browser.canonical))
}
