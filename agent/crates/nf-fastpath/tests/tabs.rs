//! Tab commands in every browser: the browser the user names rides along, "the first tab"
//! needs none, and a tab is not a window.

use nf_config::FastPathConfig;
use nf_core_types::ContextSnapshot;
use nf_fastpath::{AppIndex, Decision, FastPath};
use serde_json::{json, Value};

fn run(text: &str, front: Option<&str>) -> Option<(String, Value)> {
    let fp = FastPath::new(&FastPathConfig::default()).with_apps(AppIndex::new([
        "Safari",
        "Comet",
        "Notes",
        "Google Chrome",
    ]));
    let ctx = ContextSnapshot {
        frontmost_app: front.map(Into::into),
        ..Default::default()
    };
    match fp.decide(text, &ctx) {
        Decision::Match(m) if m.calls.len() == 1 => {
            let c = m.calls.into_iter().next().expect("one call");
            Some((c.name, c.arguments))
        }
        _ => None,
    }
}

#[test]
fn a_named_browser_rides_along() {
    for (text, tool, args) in [
        (
            "switch on to the first tab on Comet Browser",
            "browser_tab_switch",
            json!({"browser": "Comet", "index": 1}),
        ),
        (
            "switch to the first tab in Comet",
            "browser_tab_switch",
            json!({"browser": "Comet", "index": 1}),
        ),
        (
            "go to the third tab in Chrome",
            "browser_tab_switch",
            json!({"browser": "Google Chrome", "index": 3}),
        ),
        (
            "go to the last tab on the Brave browser",
            "browser_tab_switch",
            json!({"browser": "Brave Browser", "index": -1}),
        ),
        (
            "close this tab in Safari",
            "browser_tab_close",
            json!({"browser": "Safari"}),
        ),
        (
            "close the last tab in Comet",
            "browser_tab_close",
            json!({"browser": "Comet", "index": -1}),
        ),
        (
            "open a new tab in Firefox",
            "browser_tab_new",
            json!({"browser": "Firefox"}),
        ),
        (
            "next tab in Chrome",
            "browser_tab_switch",
            json!({"browser": "Google Chrome", "relative": "next"}),
        ),
    ] {
        assert_eq!(run(text, None), Some((tool.to_string(), args)), "{text}");
    }
}

#[test]
fn no_browser_named_leaves_it_to_the_executor() {
    for (text, tool, args) in [
        (
            "switch to the first tab",
            "browser_tab_switch",
            json!({"index": 1}),
        ),
        (
            "go to the second tab",
            "browser_tab_switch",
            json!({"index": 2}),
        ),
        ("close this tab", "browser_tab_close", json!({})),
        (
            "close the last tab",
            "browser_tab_close",
            json!({"index": -1}),
        ),
    ] {
        assert_eq!(run(text, None), Some((tool.to_string(), args)), "{text}");
    }
    assert_eq!(
        run("next tab", Some("Comet")),
        Some(("browser_tab_switch".into(), json!({"relative": "next"})))
    );
}

#[test]
fn words_after_the_tab_that_are_not_a_browser_are_not_dropped() {
    assert_eq!(run("close this tab in the other window", None), None);
}

#[test]
fn minimising_a_tab_minimises_the_window() {
    for t in ["minimize this tab", "minimise the current tab"] {
        assert_eq!(
            run(t, None),
            Some(("window_minimize".into(), json!({}))),
            "{t}"
        );
    }
}

#[test]
fn going_to_an_app_is_a_focus_not_a_click() {
    let fp = FastPath::new(&FastPathConfig::default()).with_apps(AppIndex::new([
        "Safari",
        "Google Chrome",
        "Comet",
        "Notes",
    ]));
    for (said, want) in [
        ("go to Chrome", Some("Chrome")),
        ("switch to comet first", Some("Comet")),
        ("Okay, switch back to Safari.", Some("Safari")),
        ("go to the Comment browser", Some("Comet")),
        ("switch to the first tab", None),
        ("go to the next tab", None),
        ("switch to tab 3", None),
        ("go to it", None),
        ("switch to Zorbo", None),
    ] {
        assert_eq!(
            fp.bare_app_switch(said).map(|n| n.to_lowercase()),
            want.map(str::to_lowercase),
            "{said}"
        );
    }
}

#[test]
fn open_chrome_first_opens_chrome() {
    for t in [
        "Okay, open Chrome first.",
        "I asked you to open Chrome first.",
        "open Comment Browser",
    ] {
        let c = run(t, Some("Terminal")).unwrap_or_else(|| panic!("{t} deferred"));
        assert_eq!(c.0, "app_open", "{t}");
    }
    assert_eq!(
        run("open Comment Browser", None).unwrap().1,
        json!({"app": "Comet"})
    );
}
