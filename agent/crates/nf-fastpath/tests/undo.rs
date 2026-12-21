//! "Undo that last tab" reopens the tab; "undo" after a tab was closed continues that history;
//! in an editor, undo stays the undo key. Never both in one request (2026-12-21 demo: cmd+z after
//! the reopen undid the typing in the page).

use nf_config::FastPathConfig;
use nf_core_types::{ContextSnapshot, LastCall, ToolCall};
use nf_fastpath::{AppIndex, Decision, FastPath};
use serde_json::{json, Value};

fn run(text: &str, ctx: &ContextSnapshot) -> Option<Vec<(String, Value)>> {
    let fp =
        FastPath::new(&FastPathConfig::default()).with_apps(AppIndex::new(["Safari", "Notes"]));
    match fp.decide(text, ctx) {
        Decision::Match(m) => Some(m.calls.into_iter().map(|c| (c.name, c.arguments)).collect()),
        Decision::Defer(_) => None,
    }
}

fn app(name: &str, last: Option<(&str, Value)>) -> ContextSnapshot {
    ContextSnapshot {
        frontmost_app: Some(name.into()),
        last_call: last.map(|(n, a)| LastCall {
            call: ToolCall::new(n, a),
            age_s: 8,
        }),
        ..Default::default()
    }
}

fn chords(c: &[(String, Value)]) -> Vec<String> {
    c.iter()
        .map(|(n, a)| {
            assert_eq!(n, "ui_key");
            a["chord"].as_str().unwrap().to_string()
        })
        .collect()
}

fn m() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    }
}

#[test]
fn undoing_a_tab_reopens_it_once() {
    let want = vec![format!("{}+shift+t", m())];
    for said in [
        "undo that last tab",
        "undo the last tab",
        "undo closing the tab",
        "reopen the tab I closed",
        "bring back the closed tab",
        "restore my last closed window",
        "get that page back",
    ] {
        for front in ["Safari", "Comet", "Firefox"] {
            let c = run(said, &app(front, None)).unwrap_or_else(|| panic!("{said}: deferred"));
            assert_eq!(chords(&c), want, "{said} in {front}");
        }
    }
}

#[test]
fn undoing_two_tabs_reopens_two() {
    let c = run("undo both tabs", &app("Safari", None)).unwrap();
    assert_eq!(chords(&c).len(), 2);
    let c = run("reopen the last three tabs", &app("Comet", None)).unwrap();
    assert_eq!(chords(&c).len(), 3);
}

#[test]
fn a_bare_undo_after_a_tab_close_reopens_the_tab() {
    let close = Some(("browser_tab_close", json!({"match": "GitHub"})));
    let reopen = Some(("ui_key", json!({"chord": format!("{}+shift+t", m())})));
    for (said, last) in [
        ("undo", close.clone()),
        ("undo again", reopen.clone()),
        ("undo one more time", reopen.clone()),
        ("undo that", close),
    ] {
        let c = run(said, &app("Comet", last)).unwrap();
        assert_eq!(chords(&c), vec![format!("{}+shift+t", m())], "{said}");
    }
}

#[test]
fn undo_elsewhere_is_the_undo_key() {
    let z = vec![format!("{}+z", m())];
    // no tab was closed, an editor in front, or a tab close that is old news in another app
    let c = run(
        "undo",
        &app("Comet", Some(("ui_type", json!({"text": "hi"})))),
    )
    .unwrap();
    assert_eq!(chords(&c), z);
    let c = run(
        "undo",
        &app("Notes", Some(("browser_tab_close", json!({})))),
    )
    .unwrap();
    assert_eq!(chords(&c), z);
    let c = run("undo", &app("Notes", None)).unwrap();
    assert_eq!(chords(&c), z);
}
