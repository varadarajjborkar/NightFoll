//! Understanding layer: abstention, the name and site resolver, references
//! resolved from the live context, compound requests and the ported instant
//! commands.

use nf_config::FastPathConfig;
use nf_core_types::{ContextSnapshot, LastCall, LastTarget, TargetKind, ToolCall};
use nf_fastpath::{AppIndex, Decision, FastPath};
use serde_json::{json, Value};

fn fp() -> FastPath {
    FastPath::new(&FastPathConfig::default()).with_apps(AppIndex::new([
        "Safari", "Notes", "Spotify", "Slack", "Firefox", "Figma", "Zoom",
    ]))
}

fn run(text: &str, ctx: &ContextSnapshot) -> Option<Vec<(String, Value)>> {
    match fp().decide(text, ctx) {
        Decision::Match(m) => Some(m.calls.into_iter().map(|c| (c.name, c.arguments)).collect()),
        Decision::Defer(_) => None,
    }
}

fn one(text: &str, ctx: &ContextSnapshot) -> (String, Value) {
    let mut c = run(text, ctx).unwrap_or_else(|| panic!("{text:?} deferred"));
    assert_eq!(c.len(), 1, "{text:?} gave {c:?}");
    c.remove(0)
}

fn browser() -> ContextSnapshot {
    ContextSnapshot {
        frontmost_app: Some("Safari".into()),
        ..Default::default()
    }
}

#[test]
fn spoken_addresses_open_in_the_browser() {
    let none = ContextSnapshot::default();
    for (text, url) in [
        ("open youtube dot com", "https://youtube.com"),
        ("go to w w w dot python dot org", "https://python.org"),
        ("open g i t h u b dot com", "https://github.com"),
        ("take me to example dot co dot in", "https://example.co.in"),
        ("open flipkart", "https://flipkart.com"),
        ("go to hugging face", "https://huggingface.co"),
        ("open gmail in a new tab", "https://mail.google.com"),
    ] {
        let (name, args) = one(text, &none);
        assert!(
            name == "browser_open_url" || name == "browser_tab_new",
            "{text}"
        );
        assert_eq!(args["url"], url, "{text}");
    }
}

#[test]
fn names_that_are_not_apps_or_sites_hand_over() {
    let none = ContextSnapshot::default();
    for t in [
        "open the door",
        "open zorblax",
        "launch the rocket",
        "open main dot py",
        "open it",
        "hide the current app",
        "quit that",
        "open my notes",
        "quit zorblax and hide slack",
    ] {
        assert!(run(t, &none).is_none(), "{t:?} must hand over");
    }
}

#[test]
fn a_website_nothing_resolves_becomes_a_marked_search() {
    match fp().decide(
        "visit the zorblax gardening website",
        &ContextSnapshot::default(),
    ) {
        Decision::Match(m) => {
            assert_eq!(m.web_search.as_deref(), Some("zorblax gardening"));
            assert_eq!(
                m.calls[0].arguments["url"],
                "https://duckduckgo.com/?q=%5Czorblax+gardening"
            );
        }
        Decision::Defer(r) => panic!("deferred: {r:?}"),
    }
}

#[test]
fn references_resolve_from_the_context() {
    let notion = ContextSnapshot {
        frontmost_app: Some("Notion".into()),
        ..Default::default()
    };
    assert_eq!(
        one("hide the current app", &notion).1,
        json!({"app": "Notion"})
    );
    assert_eq!(one("quit this app", &notion).0, "app_quit");
    let last = |age| ContextSnapshot {
        last_target: Some(LastTarget {
            kind: TargetKind::App,
            name: "Spotify".into(),
            age_s: age,
        }),
        ..Default::default()
    };
    assert_eq!(one("hide it", &last(20)).1, json!({"app": "Spotify"}));
    assert!(
        run("hide it", &last(900)).is_none(),
        "an old target is not what it means"
    );
}

#[test]
fn compound_requests_run_as_one_unit_or_not_at_all() {
    let none = ContextSnapshot::default();
    let c = run("quit firefox and put the computer to sleep", &none).unwrap();
    assert_eq!(
        c.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(),
        ["app_quit", "system_sleep"]
    );
    let c = run("quit zoom and figma", &none).unwrap();
    assert_eq!(c[1].1, json!({"app": "figma"}));
    let c = run("hide slack, open notes and turn the volume down 20", &none).unwrap();
    assert_eq!(c.len(), 3);
    assert!(run("open notes and open zorblax", &none).is_none());
    assert_eq!(
        run("launch safari and open hugging face", &none)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn instant_commands_follow_the_context() {
    let none = ContextSnapshot::default();
    // Chords follow the platform the agent runs on (CI runs this on Linux).
    let mac = cfg!(target_os = "macos");
    let m = if mac { "cmd" } else { "ctrl" };
    assert_eq!(one("zoom in", &none).1, json!({"chord": format!("{m}+=")}));
    assert_eq!(one("undo", &none).1, json!({"chord": format!("{m}+z")}));
    assert_eq!(one("scroll up 12 lines", &none).1, json!({"dy": -12}));
    let back = if mac { "cmd+[" } else { "alt+left" };
    assert_eq!(one("go back", &browser()).1, json!({"chord": back}));
    assert!(run("go back", &none).is_none());
    let xcode = ContextSnapshot {
        frontmost_app: Some("Xcode".into()),
        ..Default::default()
    };
    assert!(run("find on this page", &xcode).is_none());
    let scrolled = |age| ContextSnapshot {
        last_call: Some(LastCall {
            call: ToolCall::new("ui_scroll", json!({"dy": 5})),
            age_s: age,
        }),
        ..Default::default()
    };
    assert_eq!(one("again", &scrolled(8)).1, json!({"dy": 5}));
    assert_eq!(one("a little more", &scrolled(8)).1, json!({"dy": 2}));
    assert!(run("again", &scrolled(400)).is_none());
}

#[test]
fn two_step_site_requests_hand_over() {
    // Live demo 2026-12-20: the site rule took a whole clause as a site name and searched for it.
    let none = ContextSnapshot::default();
    for t in [
        "could you open safari browser and search reddit website",
        "open safari browser and search reddit",
        "open chrome and then reddit website",
    ] {
        if let Some(calls) = run(t, &none) {
            assert!(
                !calls
                    .iter()
                    .any(|(_, a)| a["url"].as_str().unwrap_or("").contains("duckduckgo")),
                "{t:?} gave {calls:?}"
            );
        }
    }
    // Single sites still open directly.
    let (_, args) = one("open reddit website", &none);
    assert_eq!(args["url"], "https://reddit.com");
}
