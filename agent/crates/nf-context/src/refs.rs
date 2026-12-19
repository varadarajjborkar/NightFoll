//! Reference resolution: "the other window", "the second tab", "the tab I
//! had before", "the file I just opened".
//!
//! The resolver reads the request text and the buckets and answers with
//! hints the planner can copy from. When exactly one thing fits, the hint
//! also carries the tool call (`action`), which the agent may run without the
//! planner. When several things fit, the hint lists them and says to ask.

use crate::machine::{AppEntry, Machine, WinEntry};
use crate::memory::{EntityKind, Memory};
use nf_core_types::ToolCall;
use serde_json::json;

/// One resolved (or deliberately unresolved) reference.
#[derive(Debug, Clone, PartialEq)]
pub struct RefHint {
    /// What the user said, normalised ("the other tab").
    pub phrase: String,
    /// What it means now, written for the planner.
    pub text: String,
    /// The call that carries out the request when the reference is unique
    /// and the verb is one of close, focus or minimise.
    pub action: Option<ToolCall>,
    /// Several things fit: the right move is a short question.
    pub ambiguous: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verb {
    Close,
    Focus,
    Minimize,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Noun {
    Window,
    Tab,
    App,
    File,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sel {
    Other,
    Ordinal(i32),
    Before,
    JustUsed,
}

struct Intent {
    verb: Verb,
    noun: Noun,
    sel: Sel,
    phrase: String,
}

const ORDINALS: &[(&str, i32)] = &[
    ("first", 1),
    ("1st", 1),
    ("second", 2),
    ("2nd", 2),
    ("third", 3),
    ("3rd", 3),
    ("fourth", 4),
    ("4th", 4),
    ("fifth", 5),
    ("5th", 5),
    ("last", -1),
];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn parse(text: &str) -> Option<Intent> {
    let w = words(text);
    let has = |x: &str| w.iter().any(|t| t == x);
    let any = |xs: &[&str]| xs.iter().any(|x| has(x));
    let verb = if any(&["close", "quit", "exit", "kill", "shut"]) {
        Verb::Close
    } else if any(&["minimize", "minimise"]) {
        Verb::Minimize
    } else if any(&[
        "focus", "switch", "go", "show", "bring", "open", "select", "jump", "take", "back",
    ]) {
        Verb::Focus
    } else {
        Verb::Other
    };
    let noun = if any(&["tab", "tabs"]) {
        Noun::Tab
    } else if any(&["window", "windows"]) {
        Noun::Window
    } else if any(&[
        "file",
        "document",
        "pdf",
        "download",
        "folder",
        "spreadsheet",
        "doc",
    ]) {
        Noun::File
    } else if any(&["app", "application", "program"]) {
        Noun::App
    } else {
        Noun::Unknown
    };
    // History: "before", "earlier", "I had", "I was on".
    let history = any(&["before", "earlier", "previously"])
        || (has("i") && any(&["had", "was"]))
        || (has("back") && has("to") && noun != Noun::Unknown && !any(&["next", "previous"]));
    let just = noun == Noun::File
        && any(&["just", "last", "latest", "recent", "newest", "that", "same"])
        || (any(&["just"]) && any(&["opened", "downloaded", "used", "closed"]));
    let sel = if has("other") || has("another") {
        Sel::Other
    } else if let Some(o) = w
        .iter()
        .find_map(|t| ORDINALS.iter().find(|(k, _)| k == t).map(|(_, n)| *n))
        .filter(|_| matches!(noun, Noun::Window | Noun::Tab))
    {
        Sel::Ordinal(o)
    } else if history && noun != Noun::File {
        Sel::Before
    } else if just {
        Sel::JustUsed
    } else if history && noun == Noun::Unknown && any(&["app"]) {
        Sel::Before
    } else {
        return None;
    };
    // "previous tab" and "next tab" are relative moves (a spec convention),
    // not history: leave them to the planner.
    if matches!(sel, Sel::Ordinal(-1)) && has("previous") {
        return None;
    }
    let noun = if noun == Noun::Unknown && sel == Sel::Before && any(&["app", "using", "working"]) {
        Noun::App
    } else {
        noun
    };
    let phrase = match (sel, noun) {
        (Sel::Other, Noun::Tab) => "the other tab".to_string(),
        (Sel::Other, Noun::Window) => "the other window".to_string(),
        (Sel::Other, _) => "the other one".to_string(),
        (Sel::Ordinal(n), Noun::Tab) => format!("{} tab", ordinal_word(n)),
        (Sel::Ordinal(n), _) => format!("{} window", ordinal_word(n)),
        (Sel::Before, Noun::Tab) => "the tab from before".to_string(),
        (Sel::Before, Noun::Window) => "the window from before".to_string(),
        (Sel::Before, _) => "the app from before".to_string(),
        (Sel::JustUsed, _) => "the file just used".to_string(),
    };
    Some(Intent {
        verb,
        noun,
        sel,
        phrase,
    })
}

fn ordinal_word(n: i32) -> &'static str {
    match n {
        1 => "the first",
        2 => "the second",
        3 => "the third",
        4 => "the fourth",
        5 => "the fifth",
        _ => "the last",
    }
}

/// Everything the resolver may read.
pub struct RefCtx<'a> {
    /// Machine buckets.
    pub machine: &'a Machine,
    /// Session memory.
    pub memory: &'a Memory,
    /// Unix seconds.
    pub now: u64,
}

/// Resolve the references in `text`. Empty when the request has none of the
/// supported shapes.
pub fn resolve(text: &str, cx: &RefCtx<'_>) -> Vec<RefHint> {
    let parsed = parse(text);
    if parsed.as_ref().is_none_or(|p| p.noun == Noun::Unknown) {
        if let Some(h) = resolve_instance(text, cx) {
            return vec![h];
        }
    }
    let Some(intent) = parsed else {
        return Vec::new();
    };
    let w = words(text);
    let hint = match intent.noun {
        Noun::Tab => resolve_tab(&intent, cx),
        Noun::Window => resolve_window(&intent, cx, &w),
        Noun::File => resolve_file(&intent, cx),
        Noun::App => resolve_app(&intent, cx),
        Noun::Unknown => resolve_unknown(&intent, cx, &w),
    };
    hint.into_iter().collect()
}

/// "the other slack", "the second slack": an app that runs more than once.
/// No tool addresses one process of an app, so the right move is to ask.
fn resolve_instance(text: &str, cx: &RefCtx<'_>) -> Option<RefHint> {
    let w = words(text);
    let picks = w.iter().any(|t| {
        matches!(
            t.as_str(),
            "other" | "another" | "second" | "third" | "first" | "last"
        )
    });
    if !picks {
        return None;
    }
    let lower = w.join(" ");
    let a = cx
        .machine
        .apps
        .iter()
        .filter(|a| a.instances > 1 && lower.contains(&a.name.to_lowercase()))
        .max_by_key(|a| a.name.len())?;
    Some(RefHint {
        phrase: format!("one of the {} {}", a.instances, clipq(&a.name)),
        text: format!(
            "{} runs as {} separate instances and no tool can pick one of them; ask which window to close, or whether to quit {} entirely",
            clipq(&a.name),
            a.instances,
            clipq(&a.name)
        ),
        action: None,
        ambiguous: true,
    })
}

fn mk(i: &Intent, text: String, action: Option<ToolCall>, ambiguous: bool) -> RefHint {
    RefHint {
        phrase: i.phrase.clone(),
        text,
        action,
        ambiguous,
    }
}

fn tab_tool(verb: Verb, browser: &str, index: u32) -> Option<ToolCall> {
    match verb {
        Verb::Close => Some(ToolCall::new(
            "browser_tab_close",
            json!({"browser": browser, "index": index}),
        )),
        Verb::Focus => Some(ToolCall::new(
            "browser_tab_switch",
            json!({"browser": browser, "index": index}),
        )),
        _ => None,
    }
}

fn win_tool(verb: Verb, app: &str, title: &str) -> Option<ToolCall> {
    let name = match verb {
        Verb::Close => "window_close",
        Verb::Focus => "window_focus",
        Verb::Minimize => "window_minimize",
        Verb::Other => return None,
    };
    Some(ToolCall::new(name, json!({"app": app, "title": title})))
}

fn clipq(s: &str) -> String {
    let t: String = s.chars().take(40).collect();
    if s.chars().count() > 40 {
        format!("{t}...")
    } else {
        t
    }
}

fn resolve_tab(i: &Intent, cx: &RefCtx<'_>) -> Option<RefHint> {
    let b = cx.machine.tabs.as_ref()?;
    let n = b.tabs.len();
    if n == 0 {
        return None;
    }
    match i.sel {
        Sel::Other => {
            let others: Vec<_> = b.tabs.iter().filter(|t| !t.active).collect();
            match others.as_slice() {
                [] => Some(mk(i, "only one tab is open".into(), None, false)),
                [t] => Some(mk(
                    i,
                    format!(
                        "tab {} \"{}\" in {} (the other of 2)",
                        t.index,
                        clipq(&t.title),
                        b.browser
                    ),
                    tab_tool(i.verb, &b.browser, t.index),
                    false,
                )),
                many => Some(mk(
                    i,
                    format!(
                        "{} tabs besides the current one ({}); ask which",
                        many.len(),
                        many.iter()
                            .take(5)
                            .map(|t| format!("{} \"{}\"", t.index, clipq(&t.title)))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    None,
                    true,
                )),
            }
        }
        Sel::Ordinal(o) => {
            let idx = if o < 0 { n } else { o as usize };
            let t = b.tabs.get(idx.checked_sub(1)?)?;
            Some(mk(
                i,
                format!("tab {} \"{}\" in {}", t.index, clipq(&t.title), b.browser),
                tab_tool(i.verb, &b.browser, t.index),
                false,
            ))
        }
        Sel::Before => match cx.memory.previous_tab() {
            Some((title, host)) => match b
                .tabs
                .iter()
                .find(|t| t.title.starts_with(title.trim_end_matches("...")))
            {
                Some(t) if !t.active => Some(mk(
                    i,
                    format!(
                        "tab {} \"{}\" in {} (the one active before this)",
                        t.index,
                        clipq(&t.title),
                        b.browser
                    ),
                    tab_tool(i.verb, &b.browser, t.index),
                    false,
                )),
                Some(_) => Some(mk(
                    i,
                    "the previous tab is the current one".into(),
                    None,
                    false,
                )),
                None => Some(mk(
                    i,
                    format!(
                        "the tab before was \"{}\" ({host}), no longer open",
                        clipq(title)
                    ),
                    None,
                    true,
                )),
            },
            None => Some(mk(
                i,
                "no earlier tab is remembered; ask".into(),
                None,
                true,
            )),
        },
        Sel::JustUsed => None,
    }
}

/// The app a window request is about: a running app named in the words,
/// else the app of the last window or app touched, else the front app.
fn target_app<'a>(cx: &'a RefCtx<'_>, w: &[String]) -> Option<&'a AppEntry> {
    let text = w.join(" ");
    let named = cx
        .machine
        .apps
        .iter()
        .filter(|a| {
            let n = a.name.to_lowercase();
            text.contains(&n)
                || n.split_whitespace()
                    .last()
                    .is_some_and(|l| l.len() > 3 && w.iter().any(|x| x == l))
        })
        .max_by_key(|a| a.name.len());
    if named.is_some() {
        return named;
    }
    if let Some(e) = cx.memory.live_entities(cx.now).into_iter().next() {
        let app = match e.kind {
            EntityKind::Window => e.app.as_deref(),
            EntityKind::App => Some(e.name.as_str()),
            _ => None,
        };
        if let Some(a) = app.and_then(|n| cx.machine.app(n)) {
            if a.windows.len() >= 2 {
                return Some(a);
            }
        }
    }
    cx.machine.front()
}

fn resolve_window(i: &Intent, cx: &RefCtx<'_>, w: &[String]) -> Option<RefHint> {
    let a = target_app(cx, w)?;
    let ws = &a.windows;
    if ws.is_empty() {
        return Some(mk(
            i,
            format!("{} has no window listed; ask", a.name),
            None,
            true,
        ));
    }
    let unique_title =
        |t: &WinEntry| !t.title.is_empty() && ws.iter().filter(|x| x.title == t.title).count() == 1;
    match i.sel {
        Sel::Other => {
            let others: Vec<&WinEntry> = ws.iter().filter(|x| !x.focused).collect();
            let others = if ws.iter().any(|x| x.focused) {
                others
            } else {
                // No focus info (not the front app): the first is the front one.
                ws.iter().skip(1).collect()
            };
            match others.as_slice() {
                [] => Some(mk(
                    i,
                    format!("{} has one window only", a.name),
                    None,
                    false,
                )),
                [t] => {
                    let act = unique_title(t)
                        .then(|| win_tool(i.verb, &a.name, &t.title))
                        .flatten();
                    Some(mk(
                        i,
                        format!("{} window \"{}\" (the other of 2)", a.name, clipq(&t.title)),
                        act,
                        false,
                    ))
                }
                many => Some(mk(
                    i,
                    format!(
                        "{} windows of {} besides the front one ({}); ask which",
                        many.len(),
                        a.name,
                        many.iter()
                            .take(5)
                            .map(|t| format!("\"{}\"", clipq(&t.title)))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    None,
                    true,
                )),
            }
        }
        Sel::Ordinal(o) => {
            let idx = if o < 0 { ws.len() } else { o as usize };
            let t = ws.get(idx.checked_sub(1)?)?;
            let act = unique_title(t)
                .then(|| win_tool(i.verb, &a.name, &t.title))
                .flatten();
            Some(mk(
                i,
                format!(
                    "{} window {} \"{}\" (front to back)",
                    a.name,
                    idx,
                    clipq(&t.title)
                ),
                act,
                false,
            ))
        }
        Sel::Before => cx
            .memory
            .live_entities(cx.now)
            .into_iter()
            .find(|e| e.kind == EntityKind::Window)
            .map(|e| {
                mk(
                    i,
                    format!(
                        "window \"{}\" of {}",
                        clipq(&e.name),
                        e.app.as_deref().unwrap_or("?")
                    ),
                    None,
                    false,
                )
            }),
        Sel::JustUsed => None,
    }
}

fn resolve_app(i: &Intent, cx: &RefCtx<'_>) -> Option<RefHint> {
    match i.sel {
        Sel::Before => {
            let p = cx.memory.previous_front()?;
            let running = cx.machine.app(p).is_some();
            Some(mk(
                i,
                format!("{p}{}", if running { "" } else { " (not running now)" }),
                running
                    .then(|| ToolCall::new("app_focus", json!({"app": p})))
                    .filter(|_| i.verb == Verb::Focus),
                false,
            ))
        }
        Sel::Other => {
            let others: Vec<&AppEntry> = cx.machine.apps.iter().filter(|a| !a.frontmost).collect();
            (others.len() > 1).then(|| {
                mk(
                    i,
                    format!("{} other apps are running; ask which", others.len()),
                    None,
                    true,
                )
            })
        }
        _ => None,
    }
}

fn resolve_file(i: &Intent, cx: &RefCtx<'_>) -> Option<RefHint> {
    if i.sel != Sel::JustUsed {
        return None;
    }
    if let Some(e) = cx
        .memory
        .live_entities(cx.now)
        .into_iter()
        .find(|e| e.kind == EntityKind::File)
    {
        return Some(mk(
            i,
            format!("file \"{}\" (opened earlier)", clipq(&e.name)),
            None,
            false,
        ));
    }
    let f = cx.machine.files.first()?;
    Some(mk(
        i,
        format!("newest file \"{}\" in {}", clipq(&f.name), f.folder),
        None,
        false,
    ))
}

fn resolve_unknown(i: &Intent, cx: &RefCtx<'_>, w: &[String]) -> Option<RefHint> {
    // "the other one": pick the scope from what was touched last.
    let last = cx
        .memory
        .live_entities(cx.now)
        .into_iter()
        .find(|e| matches!(e.kind, EntityKind::Tab | EntityKind::Window));
    let mut j = Intent {
        verb: i.verb,
        noun: Noun::Unknown,
        sel: i.sel,
        phrase: i.phrase.clone(),
    };
    match last.map(|e| e.kind) {
        Some(EntityKind::Tab) => {
            j.noun = Noun::Tab;
            resolve_tab(&j, cx)
        }
        Some(EntityKind::Window) => {
            j.noun = Noun::Window;
            resolve_window(&j, cx, w)
        }
        _ => {
            if cx.machine.tabs.as_ref().is_some_and(|t| t.tabs.len() >= 2)
                && cx
                    .machine
                    .front()
                    .is_some_and(|a| crate::machine::is_browser_name(&a.name))
            {
                j.noun = Noun::Tab;
                resolve_tab(&j, cx)
            } else {
                j.noun = Noun::Window;
                resolve_window(&j, cx, w)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::{AppEntry, TabEntry, TabsBucket};
    use crate::memory::{ActionRec, MemoryConfig};

    fn win(t: &str, focused: bool) -> WinEntry {
        WinEntry {
            title: t.into(),
            focused,
            display: Some(1),
            minimized: false,
        }
    }

    fn machine() -> Machine {
        Machine {
            apps: vec![
                AppEntry {
                    name: "Safari".into(),
                    frontmost: true,
                    instances: 1,
                    windows: vec![win("Inbox", true), win("Docs", false)],
                    ..Default::default()
                },
                AppEntry {
                    name: "Notes".into(),
                    instances: 1,
                    windows: vec![win("A", false), win("B", false), win("C", false)],
                    ..Default::default()
                },
            ],
            tabs: Some(TabsBucket {
                browser: "Safari".into(),
                tabs: vec![
                    TabEntry {
                        index: 1,
                        title: "Inbox".into(),
                        url: "https://mail.x.com".into(),
                        active: false,
                    },
                    TabEntry {
                        index: 2,
                        title: "Docs".into(),
                        url: "https://docs.x.com".into(),
                        active: true,
                    },
                ],
            }),
            ..Default::default()
        }
    }

    fn one(text: &str, m: &Machine, mem: &Memory) -> Option<RefHint> {
        resolve(
            text,
            &RefCtx {
                machine: m,
                memory: mem,
                now: 100,
            },
        )
        .into_iter()
        .next()
    }

    #[test]
    fn a_multi_instance_app_is_ambiguous_and_never_acts() {
        let mut m = machine();
        m.apps.push(AppEntry {
            name: "Slack".into(),
            instances: 2,
            ..Default::default()
        });
        let mem = Memory::new(MemoryConfig::default());
        let h = one("quit the other slack", &m, &mem).unwrap();
        assert!(h.ambiguous && h.action.is_none());
        assert!(h.text.contains("2 separate instances"), "{}", h.text);
        assert!(one("close the second slack", &m, &mem).unwrap().ambiguous);
        // a single instance is not touched by this rule
        let one_inst = Machine::default();
        assert!(one("close the second slack", &one_inst, &mem).is_none());
    }

    #[test]
    fn other_tab_of_two_is_unique_and_carries_the_call() {
        let m = machine();
        let mem = Memory::new(MemoryConfig::default());
        let h = one("close the other tab", &m, &mem).unwrap();
        assert!(h.text.contains("tab 1 \"Inbox\""), "{}", h.text);
        let a = h.action.unwrap();
        assert_eq!(a.name, "browser_tab_close");
        assert_eq!(a.arguments["index"], 1);
        assert!(!h.ambiguous);
    }

    #[test]
    fn other_tab_of_three_is_ambiguous() {
        let mut m = machine();
        m.tabs.as_mut().unwrap().tabs.push(TabEntry {
            index: 3,
            title: "News".into(),
            ..Default::default()
        });
        let mem = Memory::new(MemoryConfig::default());
        let h = one("close the other tab", &m, &mem).unwrap();
        assert!(h.ambiguous && h.action.is_none());
    }

    #[test]
    fn other_window_uses_the_named_app_and_needs_unique_titles() {
        let m = machine();
        let mem = Memory::new(MemoryConfig::default());
        let h = one("close the other safari window", &m, &mem).unwrap();
        let a = h.action.unwrap();
        assert_eq!(
            (a.name.as_str(), a.arguments["title"].as_str()),
            ("window_close", Some("Docs"))
        );
        // three Notes windows: ask
        let h = one("close the other notes window", &m, &mem).unwrap();
        assert!(h.ambiguous);
        // duplicate titles: no action
        let mut m2 = machine();
        m2.apps[0].windows[1].title = "Inbox".into();
        let h = one("close the other window", &m2, &mem).unwrap();
        assert!(h.action.is_none());
    }

    #[test]
    fn ordinals_count_front_to_back() {
        let m = machine();
        let mem = Memory::new(MemoryConfig::default());
        let h = one("switch to the second tab", &m, &mem).unwrap();
        assert_eq!(h.action.unwrap().name, "browser_tab_switch");
        let h = one("focus the second window", &m, &mem).unwrap();
        assert!(h.text.contains("window 2 \"Docs\""));
        let h = one("minimize the last notes window", &m, &mem).unwrap();
        let a = h.action.unwrap();
        assert_eq!(
            (a.name.as_str(), a.arguments["title"].as_str()),
            ("window_minimize", Some("C"))
        );
        assert!(one("show the tenth tab", &m, &mem).is_none());
    }

    #[test]
    fn tab_before_comes_from_history_and_relative_moves_are_left_alone() {
        let mut m = machine();
        let mut mem = Memory::new(MemoryConfig::default());
        let mut before = m.clone();
        before.tabs.as_mut().unwrap().tabs[0].active = true;
        before.tabs.as_mut().unwrap().tabs[1].active = false;
        mem.observe(&before);
        mem.observe(&m);
        let h = one("go back to the tab i had before", &m, &mem).unwrap();
        assert_eq!(h.action.unwrap().arguments["index"], 1);
        assert!(one("go to the previous tab", &m, &mem).is_none());
        // the old tab was closed
        m.tabs.as_mut().unwrap().tabs.remove(0);
        let h = one("go back to the tab i had before", &m, &mem).unwrap();
        assert!(h.text.contains("no longer open") && h.action.is_none());
    }

    #[test]
    fn other_one_follows_what_was_touched_last() {
        let m = machine();
        let mut mem = Memory::new(MemoryConfig::default());
        let c = ToolCall::new("window_focus", json!({"app": "Safari", "title": "Inbox"}));
        mem.record(
            99,
            "focus inbox window",
            &[ActionRec { call: &c, ok: true }],
            "ok",
        );
        let h = one("now close the other one", &m, &mem).unwrap();
        assert!(h.text.contains("Safari window \"Docs\""), "{}", h.text);
        // with a tab touched last, the tab scope wins
        let c = ToolCall::new(
            "browser_tab_switch",
            json!({"browser": "Safari", "match": "Docs"}),
        );
        mem.record(100, "go to docs", &[ActionRec { call: &c, ok: true }], "ok");
        let h = one("close the other one", &m, &mem).unwrap();
        assert!(h.text.starts_with("tab 1"), "{}", h.text);
    }

    #[test]
    fn previous_app_and_just_opened_file() {
        let mut m = machine();
        let mut mem = Memory::new(MemoryConfig::default());
        mem.observe(&m);
        m.apps[0].frontmost = false;
        m.apps[1].frontmost = true;
        mem.observe(&m);
        let h = one("go back to the app i was using before", &m, &mem).unwrap();
        assert_eq!(h.action.unwrap().arguments["app"], "Safari");
        let c = ToolCall::new("file_open", json!({"path": "/x/y/report.pdf"}));
        mem.record(
            100,
            "open report",
            &[ActionRec { call: &c, ok: true }],
            "ok",
        );
        let h = one("close the file i just opened", &m, &mem).unwrap();
        assert!(h.text.contains("report.pdf"));
    }

    #[test]
    fn plain_requests_have_no_references() {
        let m = machine();
        let mem = Memory::new(MemoryConfig::default());
        for t in [
            "turn the volume down",
            "open notes",
            "close that tab",
            "close all tabs",
            "what time is it",
        ] {
            assert!(one(t, &m, &mem).is_none(), "{t}");
        }
    }
}
