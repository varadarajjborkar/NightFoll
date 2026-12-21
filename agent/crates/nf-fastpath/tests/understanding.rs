//! Understanding layer: abstention, the name and site resolver, references
//! resolved from the live context, compound requests and the ported instant
//! commands.

use nf_config::FastPathConfig;
use nf_core_types::{ContextSnapshot, LastCall, LastTarget, Platform, TargetKind, ToolCall};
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
fn speed_words_scale_the_last_scroll_in_one_unit() {
    // Demo 2026-12-21: "two x your speed" scrolled 2 lines (less than before) and "ten times your
    // speed" 10 lines; both now scale the last amount, and the unit never flips under it.
    let scrolled = |dy: i64| ContextSnapshot {
        last_call: Some(LastCall {
            call: ToolCall::new("ui_scroll", json!({ "dy": dy })),
            age_s: 5,
        }),
        ..Default::default()
    };
    for (t, want) in [
        ("Could you please scroll uh two X your speed?", 10),
        ("scroll 2x your speed", 10),
        ("scroll twice as fast", 10),
        ("double the speed", 10),
        ("go faster", 10),
        ("scroll faster", 10),
        ("scroll ten times your speed", 2000),
        ("10 times as fast", 2000),
        ("scroll slower", 2),
        ("half the speed", 2),
    ] {
        assert_eq!(one(t, &scrolled(5)).1, json!({ "dy": want }), "{t}");
    }
    assert_eq!(
        one("triple the speed", &scrolled(-400)).1,
        json!({"dy": -1200})
    );
    // A horizontal scroll scales its own axis.
    let sideways = ContextSnapshot {
        last_call: Some(LastCall {
            call: ToolCall::new("ui_scroll", json!({"dx": 4})),
            age_s: 5,
        }),
        ..Default::default()
    };
    assert_eq!(one("faster", &sideways).1, json!({"dx": 8}));
    // Not after something that was not a scroll: the planner decides ("play it faster").
    let typed = ContextSnapshot {
        last_call: Some(LastCall {
            call: ToolCall::new("ui_key", json!({"chord": "space"})),
            age_s: 5,
        }),
        ..Default::default()
    };
    assert!(run("faster", &typed).is_none());
    assert!(run("scroll faster", &ContextSnapshot::default()).is_none());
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

#[test]
fn trash_and_named_browsers_from_the_second_demo() {
    // Live demo 2026-12-20, second session.
    let none = ContextSnapshot::default();
    if cfg!(target_os = "macos") {
        for t in [
            "Yeah, could you open trash?",
            "open the bin",
            "could you open bin app",
            "open recycle bin",
        ] {
            let (name, args) = one(t, &none);
            assert_eq!(name, "file_open", "{t:?}");
            assert_eq!(args["path"], "~/.Trash", "{t:?}");
        }
    }
    // A site in a named browser keeps the browser.
    let (name, args) = one("open reddit on chrome", &none);
    assert_eq!(name, "browser_open_url");
    assert_eq!(args["browser"], "Google Chrome");
    assert_eq!(
        nf_fastpath::browsers_named("go for uh Chrome to find Reddit and close Safari browser"),
        vec!["Google Chrome".to_string(), "Safari".to_string()]
    );
}

#[test]
fn an_installed_app_wins_unless_the_web_or_a_browser_is_asked_for() {
    // The user's rule (2026-12-20): rank the installed app first, but "website" or a named
    // browser means the site.
    let none = ContextSnapshot::default();
    let (name, _) = one("open slack", &none);
    assert_eq!(name, "app_open");
    let (name, args) = one("open slack in chrome", &none);
    assert_eq!(name, "browser_open_url", "{args}");
    assert_eq!(args["browser"], "Google Chrome");
    assert!(
        args["url"].as_str().unwrap_or("").contains("slack"),
        "{args}"
    );
    let (name, _) = one("open slack website", &none);
    assert_eq!(name, "browser_open_url");
}

fn on(platform: Platform, text: &str) -> Option<Vec<(String, Value)>> {
    let fp = FastPath::new(&FastPathConfig::default())
        .with_platform(platform)
        .with_apps(AppIndex::new(["Safari", "Notes", "Slack"]));
    match fp.decide(text, &ContextSnapshot::default()) {
        Decision::Match(m) => Some(m.calls.into_iter().map(|c| (c.name, c.arguments)).collect()),
        Decision::Defer(_) => None,
    }
}

fn first(platform: Platform, text: &str) -> (String, Value) {
    let mut c = on(platform, text).unwrap_or_else(|| panic!("{platform:?} {text:?} deferred"));
    assert_eq!(c.len(), 1, "{text:?} gave {c:?}");
    c.remove(0)
}

#[test]
fn os_terms_in_the_fast_path_follow_the_platform() {
    // The shared OS term sets (spec/os_terms) drive a few fixed openers.
    let mac = Platform::MacOs;
    let win = Platform::Windows;
    for (t, chord) in [
        ("open spotlight", "cmd+space"),
        ("open spot light", "cmd+space"),
        ("open spotligt", "cmd+space"),
        ("show the emoji picker", "ctrl+cmd+space"),
    ] {
        let (n, a) = first(mac, t);
        assert_eq!(
            (n.as_str(), a["chord"].as_str()),
            ("ui_key", Some(chord)),
            "{t}"
        );
    }
    for (t, chord) in [
        ("open the start menu", "win"),
        ("open start", "win"),
        ("open quick settings", "win+a"),
        ("open the control centre", "win+a"),
        ("show task view", "win+tab"),
        ("open the run box", "win+r"),
        ("open clipboard history", "win+v"),
    ] {
        let (n, a) = first(win, t);
        assert_eq!(
            (n.as_str(), a["chord"].as_str()),
            ("ui_key", Some(chord)),
            "{t}"
        );
    }
    // "windows explorer" and "task manager" mean this machine's own apps
    for (p, t, app) in [
        (mac, "open file explorer", "Finder"),
        (mac, "open the windows explorer", "Finder"),
        (mac, "open task manager", "Activity Monitor"),
        (win, "open finder", "File Explorer"),
        (win, "open the file manager", "File Explorer"),
        (win, "open activity monitor", "Task Manager"),
    ] {
        let (n, a) = first(p, t);
        assert_eq!(
            (n.as_str(), a["app"].as_str()),
            ("app_open", Some(app)),
            "{t}"
        );
    }
    // the trash on both platforms, and a Dock folder
    assert_eq!(first(mac, "open the bin in the dock").1["path"], "~/.Trash");
    assert_eq!(first(win, "open the bin").1["path"], "recycle bin");
    assert_eq!(
        first(win, "show the dustbin on the desktop").1["path"],
        "recycle bin"
    );
    for t in [
        "show the dock folder downloads",
        "open the downloads stack in the dock",
        "show me the downloads folder in my dock",
    ] {
        assert_eq!(first(mac, t).1["path"], "~/Downloads", "{t}");
    }
    // not terms, not short, or another platform's key: the planner decides
    assert!(on(mac, "open spotty").is_none());
    assert!(on(mac, "open the start menu").is_none());
    assert_eq!(first(win, "open spotlight").1["chord"], "win+s");
    assert!(on(win, "open the ru").is_none());
}
