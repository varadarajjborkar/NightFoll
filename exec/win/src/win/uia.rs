//! UI Automation: ui_tree, ui_click, ui_type, ui_scroll, plus helpers other
//! modules (browser tabs, taskbar) use to search the UIA tree.

use super::input::{self, Button};
use crate::result::{Out, ToolError, ToolResult};
use crate::tools::{arg_f64, arg_i64, arg_str, req_str, Args};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use windows::core::BSTR;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

/// COM pointers that live in the multithreaded apartment may be used from
/// any thread of the process.
pub struct SendPtr<T>(pub T);
unsafe impl<T> Send for SendPtr<T> {}
unsafe impl<T> Sync for SendPtr<T> {}

static AUTOMATION: OnceLock<SendPtr<IUIAutomation>> = OnceLock::new();

pub fn automation() -> Result<&'static IUIAutomation, ToolError> {
    if let Some(a) = AUTOMATION.get() {
        return Ok(&a.0);
    }
    let a: IUIAutomation = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)? };
    let _ = AUTOMATION.set(SendPtr(a));
    Ok(&AUTOMATION.get().unwrap().0)
}

pub fn role_name(ct: i32) -> &'static str {
    match ct {
        50000 => "button",
        50001 => "calendar",
        50002 => "checkbox",
        50003 => "combobox",
        50004 => "edit",
        50005 => "link",
        50006 => "image",
        50007 => "listitem",
        50008 => "list",
        50009 => "menu",
        50010 => "menubar",
        50011 => "menuitem",
        50012 => "progressbar",
        50013 => "radio",
        50014 => "scrollbar",
        50015 => "slider",
        50016 => "spinner",
        50017 => "statusbar",
        50018 => "tabs",
        50019 => "tab",
        50020 => "text",
        50021 => "toolbar",
        50022 => "tooltip",
        50023 => "tree",
        50024 => "treeitem",
        50025 => "custom",
        50026 => "group",
        50027 => "thumb",
        50028 => "datagrid",
        50029 => "dataitem",
        50030 => "document",
        50031 => "splitbutton",
        50032 => "window",
        50033 => "pane",
        50034 => "header",
        50035 => "headeritem",
        50036 => "table",
        50037 => "titlebar",
        50038 => "separator",
        50040 => "appbar",
        _ => "element",
    }
}

fn interactive(ct: i32) -> bool {
    matches!(
        ct,
        50000 | 50002 | 50003 | 50004 | 50005 | 50007 | 50011 | 50013 | 50015 | 50016 | 50019 | 50024 | 50031 | 50029
    )
}

pub fn cache_request(deep_children: bool) -> Result<IUIAutomationCacheRequest, ToolError> {
    let uia = automation()?;
    unsafe {
        let c = uia.CreateCacheRequest()?;
        for p in [
            UIA_ControlTypePropertyId,
            UIA_NamePropertyId,
            UIA_AutomationIdPropertyId,
            UIA_ClassNamePropertyId,
            UIA_BoundingRectanglePropertyId,
            UIA_IsEnabledPropertyId,
            UIA_IsOffscreenPropertyId,
            UIA_HasKeyboardFocusPropertyId,
            UIA_ToggleToggleStatePropertyId,
            UIA_ValueValuePropertyId,
            UIA_ValueIsReadOnlyPropertyId,
            UIA_SelectionItemIsSelectedPropertyId,
            UIA_ExpandCollapseExpandCollapseStatePropertyId,
            UIA_IsInvokePatternAvailablePropertyId,
            UIA_IsTogglePatternAvailablePropertyId,
            UIA_IsSelectionItemPatternAvailablePropertyId,
        ] {
            c.AddProperty(p)?;
        }
        c.SetTreeScope(if deep_children { TreeScope(TreeScope_Element.0 | TreeScope_Children.0) } else { TreeScope_Element })?;
        Ok(c)
    }
}

pub struct Node {
    pub el: IUIAutomationElement,
    pub control_type: i32,
    pub name: String,
    pub automation_id: String,
    pub class: String,
    pub rect: RECT,
    pub enabled: bool,
    pub offscreen: bool,
    pub focused: bool,
    pub toggle: Option<i32>,
    pub value: Option<String>,
    pub read_only: bool,
    pub selected: bool,
    pub expand: Option<i32>,
}

pub fn read_node(el: IUIAutomationElement) -> Node {
    unsafe {
        let prop = |id: UIA_PROPERTY_ID| el.GetCachedPropertyValue(id).ok();
        let int = |v: Option<VARIANT>| v.and_then(|v| i32::try_from(&v).ok());
        let string = |v: Option<VARIANT>| v.and_then(|v| BSTR::try_from(&v).ok()).map(|b| b.to_string());
        let boolean = |v: Option<VARIANT>| v.and_then(|v| bool::try_from(&v).ok());
        let toggle = int(prop(UIA_ToggleToggleStatePropertyId));
        let value = string(prop(UIA_ValueValuePropertyId)).filter(|s| !s.is_empty());
        let expand = int(prop(UIA_ExpandCollapseExpandCollapseStatePropertyId));
        Node {
            control_type: el.CachedControlType().map(|c| c.0).unwrap_or(0),
            name: el.CachedName().map(|b| b.to_string()).unwrap_or_default(),
            automation_id: el.CachedAutomationId().map(|b| b.to_string()).unwrap_or_default(),
            class: el.CachedClassName().map(|b| b.to_string()).unwrap_or_default(),
            rect: el.CachedBoundingRectangle().unwrap_or_default(),
            enabled: el.CachedIsEnabled().map(|b| b.as_bool()).unwrap_or(true),
            offscreen: el.CachedIsOffscreen().map(|b| b.as_bool()).unwrap_or(false),
            focused: el.CachedHasKeyboardFocus().map(|b| b.as_bool()).unwrap_or(false),
            toggle,
            value,
            read_only: boolean(prop(UIA_ValueIsReadOnlyPropertyId)).unwrap_or(false),
            selected: boolean(prop(UIA_SelectionItemIsSelectedPropertyId)).unwrap_or(false),
            expand,
            el,
        }
    }
}

impl Node {
    pub fn center(&self) -> (i32, i32) {
        ((self.rect.left + self.rect.right) / 2, (self.rect.top + self.rect.bottom) / 2)
    }
    pub fn width(&self) -> i32 {
        self.rect.right - self.rect.left
    }
    pub fn height(&self) -> i32 {
        self.rect.bottom - self.rect.top
    }
}

/// Children of an element in the control view, with cached properties.
pub fn children(el: &IUIAutomationElement, cache: &IUIAutomationCacheRequest) -> Vec<Node> {
    let mut out = Vec::new();
    let Ok(uia) = automation() else { return out };
    unsafe {
        let Ok(walker) = uia.ControlViewWalker() else { return out };
        let mut cur = walker.GetFirstChildElementBuildCache(el, cache).ok();
        let mut guard = 0;
        while let Some(c) = cur {
            out.push(read_node(c.clone()));
            guard += 1;
            if guard > 2000 {
                break;
            }
            cur = walker.GetNextSiblingElementBuildCache(&c, cache).ok();
        }
    }
    out
}

pub fn window_element(hwnd: HWND) -> Result<IUIAutomationElement, ToolError> {
    let uia = automation()?;
    unsafe { Ok(uia.ElementFromHandle(hwnd)?) }
}

/// All descendants (pre-order) of `root` up to limits.
pub fn descendants(root: &IUIAutomationElement, max_depth: usize, max_nodes: usize) -> Vec<(usize, Node)> {
    let mut out: Vec<(usize, Node)> = Vec::new();
    let Ok(cache) = cache_request(false) else { return out };
    fn rec(el: &IUIAutomationElement, depth: usize, max_depth: usize, max_nodes: usize, cache: &IUIAutomationCacheRequest, out: &mut Vec<(usize, Node)>) {
        if depth > max_depth || out.len() >= max_nodes {
            return;
        }
        for n in children(el, cache) {
            if out.len() >= max_nodes {
                return;
            }
            let el2 = n.el.clone();
            out.push((depth, n));
            rec(&el2, depth + 1, max_depth, max_nodes, cache, out);
        }
    }
    rec(root, 1, max_depth, max_nodes, &cache, &mut out);
    out
}

// ------------------------------------------------------------- ref registry

struct Refs {
    map: HashMap<String, SendPtr<IUIAutomationElement>>,
    next: u32,
}

static REFS: Mutex<Option<Refs>> = Mutex::new(None);

fn with_refs<R>(f: impl FnOnce(&mut Refs) -> R) -> R {
    let mut g = REFS.lock().unwrap();
    let r = g.get_or_insert_with(|| Refs { map: HashMap::new(), next: 1 });
    f(r)
}

fn reset_refs() {
    with_refs(|r| {
        r.map.clear();
        r.next = 1;
    });
}

fn register(el: IUIAutomationElement) -> String {
    with_refs(|r| {
        let id = format!("e{}", r.next);
        r.next += 1;
        r.map.insert(id.clone(), SendPtr(el));
        id
    })
}

fn lookup(reference: &str) -> Result<IUIAutomationElement, ToolError> {
    with_refs(|r| r.map.get(reference).map(|p| p.0.clone()))
        .ok_or_else(|| ToolError::not_found(format!("unknown ref '{reference}'; call ui_tree first (refs are replaced on every ui_tree)")))
}

/// Fetch a live node for a ref, failing clearly when the element is gone.
pub(super) fn live_node(reference: &str) -> Result<Node, ToolError> {
    let el = lookup(reference)?;
    let cache = cache_request(false)?;
    let el = unsafe { el.BuildUpdatedCache(&cache) }
        .map_err(|_| ToolError::not_found(format!("ref '{reference}' is stale; call ui_tree again")))?;
    Ok(read_node(el))
}

// -------------------------------------------------------------------- tools

fn flags(n: &Node) -> String {
    let mut f: Vec<&str> = Vec::new();
    if !n.enabled {
        f.push("disabled");
    }
    if n.focused {
        f.push("focused");
    }
    match n.toggle {
        Some(1) => f.push("checked"),
        Some(2) => f.push("mixed"),
        _ => {}
    }
    if n.selected {
        f.push("selected");
    }
    match n.expand {
        Some(1) => f.push("expanded"),
        Some(0) => f.push("collapsed"),
        _ => {}
    }
    if n.read_only && n.value.is_some() {
        f.push("readonly");
    }
    if f.is_empty() {
        String::new()
    } else {
        format!(" ({})", f.join(", "))
    }
}

pub fn clip(s: &str, n: usize) -> String {
    let one: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if one.chars().count() <= n {
        one
    } else {
        let t: String = one.chars().take(n).collect();
        format!("{t}...")
    }
}

pub fn ui_tree(a: &Args) -> ToolResult {
    let max_depth = arg_i64(a, "max_depth").unwrap_or(12).clamp(1, 40) as usize;
    let max_nodes = arg_i64(a, "max_nodes").unwrap_or(400).clamp(1, 3000) as usize;
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        return Err(ToolError::not_found("there is no front window"));
    }
    let uia = automation()?;
    let cache = cache_request(false)?;
    let root = unsafe { uia.ElementFromHandleBuildCache(hwnd, &cache) }
        .map_err(|e| ToolError::failed(format!("UI Automation cannot read the front window: {}", e.message())))?;
    let root_node = read_node(root.clone());
    reset_refs();
    let mut lines: Vec<String> = Vec::new();
    let root_ref = register(root.clone());
    lines.push(format!(
        "window \"{}\" [{}] {},{} {}x{}{}",
        clip(&root_node.name, 80),
        root_ref,
        root_node.rect.left,
        root_node.rect.top,
        root_node.width(),
        root_node.height(),
        flags(&root_node)
    ));
    let mut emitted = 1usize;
    let mut truncated = false;

    struct Walk<'a> {
        cache: &'a IUIAutomationCacheRequest,
        lines: &'a mut Vec<String>,
        emitted: &'a mut usize,
        truncated: &'a mut bool,
        max_depth: usize,
        max_nodes: usize,
        visited: usize,
    }
    fn walk(w: &mut Walk, el: &IUIAutomationElement, depth: usize) {
        if depth > w.max_depth {
            *w.truncated = true;
            return;
        }
        for n in children(el, w.cache) {
            w.visited += 1;
            if *w.emitted >= w.max_nodes || w.visited > w.max_nodes * 6 {
                *w.truncated = true;
                return;
            }
            if n.offscreen {
                continue;
            }
            let has_name = !n.name.trim().is_empty() || n.value.is_some();
            let show = has_name || interactive(n.control_type);
            let child_depth = if show { depth + 1 } else { depth };
            if show {
                let id = register(n.el.clone());
                let mut line = format!("{}{}", "  ".repeat(depth), role_name(n.control_type));
                if !n.name.trim().is_empty() {
                    line.push_str(&format!(" \"{}\"", clip(&n.name, 80)));
                }
                if let Some(v) = &n.value {
                    if v != &n.name {
                        line.push_str(&format!(" ={}", clip(v, 60)));
                    }
                }
                line.push_str(&format!(" [{}]", id));
                if n.width() > 0 && n.height() > 0 {
                    line.push_str(&format!(" {},{} {}x{}", n.rect.left, n.rect.top, n.width(), n.height()));
                }
                line.push_str(&flags(&n));
                w.lines.push(line);
                *w.emitted += 1;
            }
            walk(w, &n.el, child_depth);
            if *w.truncated && *w.emitted >= w.max_nodes {
                return;
            }
        }
    }
    {
        let mut w = Walk {
            cache: &cache,
            lines: &mut lines,
            emitted: &mut emitted,
            truncated: &mut truncated,
            max_depth,
            max_nodes,
            visited: 0,
        };
        walk(&mut w, &root, 1);
    }
    let pid = {
        let mut p = 0u32;
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut p));
        }
        p
    };
    Ok(Out::new(format!("Read {} elements of \"{}\".", emitted, clip(&root_node.name, 60)))
        .with("tree", lines.join("\n"))
        .with("elements", emitted)
        .with("truncated", truncated)
        .with("window_title", root_node.name.clone())
        .with("pid", pid))
}

pub(super) fn point_in_screen(x: f64, y: f64) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN) as f64;
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN) as f64;
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN) as f64;
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN) as f64;
        x >= vx && y >= vy && x < vx + vw && y < vy + vh
    }
}

pub fn try_patterns(n: &Node) -> Option<&'static str> {
    unsafe {
        if let Ok(p) = n.el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
            if p.Invoke().is_ok() {
                return Some("invoke");
            }
        }
        if let Ok(p) = n.el.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
            if p.Select().is_ok() {
                return Some("select");
            }
        }
        if let Ok(p) = n.el.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
            if p.Toggle().is_ok() {
                return Some("toggle");
            }
        }
        if let Ok(p) = n.el.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) {
            if p.Expand().is_ok() {
                return Some("expand");
            }
        }
        if let Ok(p) = n.el.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId) {
            if p.DoDefaultAction().is_ok() {
                return Some("default_action");
            }
        }
    }
    None
}

/// Resolve `ref_key` (center of the element) or `x_key`,`y_key` (a screen point) to screen pixels.
/// `ref` wins when both are given. None when neither is given; a lone coordinate or a point outside
/// every display is an error.
pub(super) fn resolve_point(a: &Args, ref_key: &str, x_key: &str, y_key: &str, label: &str) -> Result<Option<(i32, i32)>, ToolError> {
    if let Some(r) = arg_str(a, ref_key) {
        let n = live_node(r)?;
        if n.width() <= 0 || n.height() <= 0 {
            return Err(ToolError::failed(format!("{label}: element '{}' has no on-screen area", n.name)));
        }
        return Ok(Some(n.center()));
    }
    match (arg_f64(a, x_key), arg_f64(a, y_key)) {
        (Some(x), Some(y)) => {
            if !point_in_screen(x, y) {
                return Err(ToolError::failed(format!("{label}: point {},{} is outside every display", x.round(), y.round())));
            }
            Ok(Some((x.round() as i32, y.round() as i32)))
        }
        (None, None) => Ok(None),
        _ => Err(ToolError::failed(format!("{label} needs both {x_key} and {y_key}"))),
    }
}

/// Controls around a click point, found by UI Automation hit-testing: the element under the point and
/// under eight neighbours one snap radius away, each with up to three ancestors (a label inside a
/// button reports the button). Read-only: no input, no focus change.
pub fn snap_candidates(p: (i32, i32), radius: f64) -> Vec<crate::snap::Candidate> {
    use crate::snap::Candidate;
    use windows::Win32::Foundation::POINT;
    let mut out: Vec<Candidate> = Vec::new();
    let Ok(uia) = automation() else { return out };
    unsafe {
        let walker = uia.ControlViewWalker().ok();
        for (px, py) in crate::snap::probe_points(p, radius) {
            let Ok(mut el) = uia.ElementFromPoint(POINT { x: px, y: py }) else { continue };
            for _ in 0..4 {
                if let (Ok(ct), Ok(r), Ok(en)) = (el.CurrentControlType(), el.CurrentBoundingRectangle(), el.CurrentIsEnabled()) {
                    let c = Candidate { control_type: ct.0, rect: (r.left, r.top, r.right, r.bottom), enabled: en.as_bool() };
                    if !out.contains(&c) {
                        out.push(c);
                    }
                }
                match walker.as_ref().and_then(|w| w.GetParentElement(&el).ok()) {
                    Some(parent) => el = parent,
                    None => break,
                }
            }
        }
    }
    out
}

/// Near-miss snap for a coordinate click (default 4 px, controls up to 160 x 64; `NIGHTFOLL_SNAP_PX=0`
/// turns it off). Returns the point to click and the decision.
pub fn snap_click_point(p: (i32, i32)) -> crate::snap::SnapResult {
    let cfg = crate::snap::SnapConfig::from_env(|k| std::env::var(k).ok());
    if cfg.radius <= 0.0 {
        return crate::snap::apply(p, &[], &cfg);
    }
    let r = crate::snap::apply(p, &snap_candidates(p, cfg.radius), &cfg);
    if r.point != p && !point_in_screen(f64::from(r.point.0), f64::from(r.point.1)) {
        return crate::snap::SnapResult { point: p, ..r };
    }
    r
}

pub fn ui_click(a: &Args) -> ToolResult {
    let button = match arg_str(a, "button").unwrap_or("left") {
        "right" => Button::Right,
        "middle" => Button::Middle,
        _ => Button::Left,
    };
    let count = arg_i64(a, "count").unwrap_or(1).clamp(1, 3) as u32;
    let mods = crate::gesture::args_modifiers(a).map_err(ToolError::failed)?;
    let hold = crate::gesture::args_ms(a, "hold_ms", 0).map_err(ToolError::failed)?;
    if hold > 0 && count > 1 {
        return Err(ToolError::failed("hold_ms needs count 1"));
    }
    // A plain click may use a UI Automation pattern; modifiers and holds need a real press.
    let plain = mods.is_empty() && hold == 0;
    if let Some(r) = arg_str(a, "ref") {
        let n = live_node(r)?;
        if !n.enabled {
            return Err(ToolError::failed(format!("element '{}' is disabled", n.name)));
        }
        if plain && button == Button::Left && count == 1 {
            if let Some(method) = try_patterns(&n) {
                return Ok(Out::new(format!("Clicked {} \"{}\".", role_name(n.control_type), clip(&n.name, 50)))
                    .with("method", method)
                    .with("ref", r));
            }
        }
        if n.width() <= 0 || n.height() <= 0 {
            return Err(ToolError::failed(format!("element '{}' has no on-screen area to click", n.name)));
        }
        let (x, y) = n.center();
        input::click_with(x, y, button, count, &mods, hold)?;
        return Ok(Out::new(format!("Clicked {} \"{}\".", role_name(n.control_type), clip(&n.name, 50)))
            .with("method", "mouse")
            .with("x", x)
            .with("y", y)
            .with("ref", r));
    }
    match (arg_f64(a, "x"), arg_f64(a, "y")) {
        (Some(x), Some(y)) => {
            if !point_in_screen(x, y) {
                return Err(ToolError::failed(format!("point {x},{y} is outside the screen")));
            }
            let from = (x.round() as i32, y.round() as i32);
            let snap = snap_click_point(from);
            let (cx, cy) = snap.point;
            input::click_with(cx, cy, button, count, &mods, hold)?;
            let mut out = Out::new(format!("Clicked at {cx},{cy}.")).with("method", "mouse").with("x", cx).with("y", cy);
            for (k, v) in snap.fields(from, snap.control_type.map(role_name)) {
                out = out.with(k, v);
            }
            Ok(out)
        }
        _ => Err(ToolError::failed("give either ref, or both x and y")),
    }
}

/// Safety floor, secure-field guard: refuse typing into a password field (UIA `IsPassword`)
/// unless the agent said the request asked to enter a password. An unreadable focus never blocks.
pub fn guard_typing(a: &Args, element: Option<&IUIAutomationElement>) -> Result<(), ToolError> {
    if crate::secure::allowed(a) {
        return Ok(());
    }
    let is_password = |el: &IUIAutomationElement| unsafe { el.CurrentIsPassword().map(|b| b.as_bool()) };
    let secure = match element {
        Some(el) => is_password(el).unwrap_or(false),
        None => match automation().and_then(|u| unsafe { u.GetFocusedElement() }.map_err(ToolError::from)) {
            Ok(el) => is_password(&el).unwrap_or(false),
            Err(_) => false,
        },
    };
    if secure {
        Err(crate::secure::refusal())
    } else {
        Ok(())
    }
}

pub fn ui_type(a: &Args) -> ToolResult {
    let text = a.get("text").and_then(|v| v.as_str()).unwrap_or("");
    if text.is_empty() {
        return Err(ToolError::failed("text must not be empty"));
    }
    let mut target = None;
    if let Some(r) = arg_str(a, "ref") {
        let n = live_node(r)?;
        guard_typing(a, Some(&n.el))?;
        let focused = unsafe { n.el.SetFocus().is_ok() };
        if !focused && n.width() > 0 {
            let (x, y) = n.center();
            input::click_at(x, y, Button::Left, 1)?;
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
        target = Some(format!("{} \"{}\"", role_name(n.control_type), clip(&n.name, 40)));
    }
    if target.is_none() {
        guard_typing(a, None)?;
    }
    let n = input::type_text(text)?;
    Ok(Out::new(match &target {
        Some(t) => format!("Typed {n} characters into {t}."),
        None => format!("Typed {n} characters."),
    })
    .with("characters", n))
}

pub fn ui_scroll(a: &Args) -> ToolResult {
    let dx = arg_i64(a, "dx").unwrap_or(0) as i32;
    let dy = arg_i64(a, "dy").unwrap_or(0) as i32;
    if dx == 0 && dy == 0 {
        return Err(ToolError::failed("give dx or dy (under 50 is lines, larger is pixels; positive scrolls down or right)"));
    }
    if a.contains_key("x") != a.contains_key("y") {
        return Err(ToolError::failed("ui_scroll needs both x and y to scroll at a point"));
    }
    if let Some(r) = arg_str(a, "ref") {
        let n = live_node(r)?;
        if n.width() > 0 && n.height() > 0 {
            let (x, y) = n.center();
            input::move_cursor(x, y)?;
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    } else if let Some((x, y)) = resolve_point(a, "ref", "x", "y", "ui_scroll")? {
        input::move_cursor(x, y)?;
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    input::scroll(crate::util::scroll_wheel_delta(dx), crate::util::scroll_wheel_delta(dy))?;
    let (x, y) = input::cursor_pos();
    Ok(Out::new(format!("Scrolled {}.", match (dx, dy) {
        (0, d) if d > 0 => "down",
        (0, _) => "up",
        (d, 0) if d > 0 => "right",
        (_, 0) => "left",
        _ => "diagonally",
    }))
    .with("x", x)
    .with("y", y))
}

#[allow(dead_code)]
fn _unused(a: &Args) -> Result<&str, ToolError> {
    req_str(a, "x")
}
