//! Phrases from the demo of 2026-12-20: closing a menu bar panel and typing the words after
//! "type in" without a trailing app name.

use nf_config::FastPathConfig;
use nf_core_types::ContextSnapshot;
use nf_fastpath::{AppIndex, Decision, FastPath};
use serde_json::{json, Value};

fn run(text: &str) -> Option<(String, Value)> {
    let fp = FastPath::new(&FastPathConfig::default())
        .with_apps(AppIndex::new(["Safari", "WhatsApp", "Notes"]));
    match fp.decide(text, &ContextSnapshot::default()) {
        Decision::Match(m) if m.calls.len() == 1 => {
            let c = m.calls.into_iter().next().expect("one call");
            Some((c.name, c.arguments))
        }
        _ => None,
    }
}

#[test]
fn closing_the_control_centre_presses_escape() {
    for text in [
        "close the control center",
        "Uh close the uh command center.",
        "close the command centre",
        "dismiss the control center panel",
    ] {
        assert_eq!(
            run(text),
            Some(("ui_key".into(), json!({"chord": "esc"}))),
            "{text}"
        );
    }
}

#[test]
fn typing_stops_before_a_trailing_aside() {
    assert_eq!(
        run("Okay, uh could you type in, hey how are you? Uh WhatsApp?"),
        Some(("ui_type".into(), json!({"text": "hey how are you"})))
    );
    assert_eq!(
        run("type in hey uh how are you"),
        Some(("ui_type".into(), json!({"text": "hey how are you"})))
    );
}

#[test]
fn a_correction_that_says_what_was_wanted_opens_it() {
    let (tool, args) =
        run("Uh I just wanted uh Reddit, not subreddit Reddit. Mm-hmm.").expect("deferred");
    assert_eq!(tool, "browser_open_url");
    assert!(
        args["url"].as_str().unwrap_or("").contains("reddit.com"),
        "{args}"
    );
    // An app that is installed is opened; anything else is the planner's.
    let (tool, args) = run("I meant Safari, not Chrome").expect("deferred");
    assert_eq!(
        (tool.as_str(), &args["app"]),
        ("app_open", &json!("Safari"))
    );
    assert_eq!(run("I wanted the volume, not the brightness"), None);
}
