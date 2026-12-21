//! Keyboard, typing, folder and scroll-with-a-point commands: what they
//! answer and, as important, what they leave to the planner.

use nf_config::FastPathConfig;
use nf_core_types::{ContextSnapshot, Platform};
use nf_fastpath::{AppIndex, Decision, FastPath};
use serde_json::{json, Value};

fn fp(platform: Platform) -> FastPath {
    FastPath::new(&FastPathConfig::default())
        .with_apps(AppIndex::new([
            "Safari", "Notes", "Spotify", "Slack", "Music", "WhatsApp",
        ]))
        .with_platform(platform)
}

fn run(text: &str, platform: Platform) -> Option<Vec<(String, Value)>> {
    match fp(platform).decide(text, &ContextSnapshot::default()) {
        Decision::Match(m) => Some(m.calls.into_iter().map(|c| (c.name, c.arguments)).collect()),
        Decision::Defer(_) => None,
    }
}

fn mac(text: &str) -> Option<Vec<(String, Value)>> {
    run(text, Platform::MacOs)
}

fn args(text: &str) -> Value {
    let c = mac(text).unwrap_or_else(|| panic!("{text:?} deferred"));
    assert_eq!(c.len(), 1, "{text:?} gave {c:?}");
    c[0].1.clone()
}

#[test]
fn chords_are_pressed_only_when_every_word_is_a_key() {
    assert_eq!(
        args("press command shift t"),
        json!({"chord": "cmd+shift+t"})
    );
    assert_eq!(args("hit control c"), json!({"chord": "ctrl+c"}));
    assert_eq!(
        args("press option command escape"),
        json!({"chord": "cmd+alt+esc"})
    );
    assert_eq!(args("press command plus 5"), json!({"chord": "cmd+5"}));
    assert_eq!(args("press f five"), json!({"chord": "f5"}));
    assert_eq!(args("press the s key"), json!({"chord": "s"}));
    assert_eq!(args("press escape"), json!({"chord": "esc"}));
    for no in [
        "press play",
        "press the button",
        "press s",
        "press shift",
        "press command",
        "press command nothing",
        "press on the login button",
        "press this",
    ] {
        assert!(mac(no).is_none(), "{no:?} should go to the planner");
    }
}

#[test]
fn holding_a_key_needs_a_clear_duration() {
    assert_eq!(
        args("hold shift for half a second"),
        json!({"chord": "shift", "hold_ms": 500})
    );
    assert_eq!(
        args("hold down the up arrow for five seconds"),
        json!({"chord": "up", "hold_ms": 5000})
    );
    assert_eq!(
        args("hold enter for a second"),
        json!({"chord": "enter", "hold_ms": 1000})
    );
    assert!(
        mac("hold enter for twenty seconds").is_none(),
        "over the 10 s cap"
    );
    assert!(mac("hold on for a second").is_none());
    assert!(mac("hold shift").is_none());
}

#[test]
fn typing_takes_literal_text_only() {
    assert_eq!(
        args("type i will call you back"),
        json!({"text": "i will call you back"})
    );
    assert_eq!(
        args("Type out I'll call you back."),
        json!({"text": "I'll call you back"})
    );
    assert_eq!(
        args("hey type nightfoll is working"),
        json!({"text": "nightfoll is working"})
    );
    assert_eq!(
        args("enter the text hello world"),
        json!({"text": "hello world"})
    );
    for no in [
        "type hello into the search box",
        "type hello in notes",
        "type my password",
        "type a message to john",
        "type my email address",
        "type hello and press enter again",
        "type hello then enter",
        "type the otp 123456",
        "type hello please",
        "type thank you",
        "type",
        "type of file is this",
        "typed hello",
    ] {
        assert!(mac(no).is_none(), "{no:?} should go to the planner");
    }
    // A request that is two commands is not one piece of text.
    assert_ne!(
        mac("type hello and press enter"),
        Some(vec![(
            "ui_type".into(),
            json!({"text": "hello and press enter"})
        )])
    );
}

#[test]
fn known_folders_open_with_file_open() {
    assert_eq!(
        args("open the documents folder"),
        json!({"path": "~/Documents"})
    );
    assert_eq!(
        args("open the folder the documents folder"),
        json!({"path": "~/Documents"})
    );
    assert_eq!(
        args("Open my the downloads folder."),
        json!({"path": "~/Downloads"})
    );
    assert_eq!(args("show me my downloads"), json!({"path": "~/Downloads"}));
    assert_eq!(
        args("open the desktop folder"),
        json!({"path": "~/Desktop"})
    );
    assert_eq!(args("open movies folder"), json!({"path": "~/Movies"}));
    assert_eq!(args("open the videos folder"), json!({"path": "~/Movies"}));
    assert_eq!(
        run("open the movies folder", Platform::Windows).unwrap()[0].1,
        json!({"path": "~/Videos"})
    );
    // The Music app stays an app; unknown folders and the bare desktop go to the planner.
    assert_eq!(mac("open music").unwrap()[0].0, "app_open");
    for no in [
        "open the projects folder",
        "open the music",
        "show me the desktop",
        "open my desktop",
        "open the documents folder in finder",
        "open the secret folder",
    ] {
        assert!(
            mac(no).is_none() || mac(no).unwrap()[0].0 != "file_open",
            "{no:?}"
        );
    }
}

#[test]
fn scroll_with_a_point_or_a_bare_number() {
    assert_eq!(
        args("scroll down 6 lines at 1020, 570"),
        json!({"dy": 6, "x": 1020, "y": 570})
    );
    assert_eq!(
        args("scroll the pane at 860, 450 to the right"),
        json!({"dx": 5, "x": 860, "y": 450})
    );
    assert_eq!(
        args("move to 550, 670 and scroll up 3"),
        json!({"dy": -3, "x": 550, "y": 670})
    );
    assert_eq!(args("scroll down 3"), json!({"dy": 3}));
    assert_eq!(args("scroll to the bottom"), json!({"chord": "end"}));
    assert!(mac("scroll down 9000 pixels at 10, 10").is_none());
    assert!(
        mac("scroll down 500").is_none(),
        "a bare number over 49 is ambiguous"
    );
}

#[test]
fn names_split_by_speech_recognition_join_up_only_when_unique() {
    assert_eq!(args("open spot a fy"), json!({"app": "Spotify"}));
    assert_eq!(args("open whats up"), json!({"app": "WhatsApp"}));
    assert!(mac("open the front door").is_none());
    assert!(
        mac("open a new window").is_none() || mac("open a new window").unwrap()[0].0 != "app_open"
    );
}

#[test]
fn bookmarks_name_sites_but_never_beat_an_installed_app() {
    use nf_fastpath::Bookmarks;
    let b = Bookmarks::new([
        (
            "Jira".to_string(),
            "https://acme.atlassian.net/jira".to_string(),
        ),
        (
            "Notes".to_string(),
            "https://notes.example.com/".to_string(),
        ),
        ("Dup".to_string(), "https://a.example/".to_string()),
        ("Dup".to_string(), "https://b.example/".to_string()),
    ]);
    let fp = fp(Platform::MacOs).with_bookmarks(b);
    let run = |t: &str| match fp.decide(t, &ContextSnapshot::default()) {
        Decision::Match(m) => Some(
            m.calls
                .into_iter()
                .map(|c| (c.name, c.arguments))
                .collect::<Vec<_>>(),
        ),
        Decision::Defer(_) => None,
    };
    let r = run("open jira").unwrap();
    assert_eq!(r[0].0, "browser_open_url");
    assert_eq!(r[0].1["url"], "https://acme.atlassian.net/jira");
    // "Notes" is an installed app: the bookmark does not win.
    assert_eq!(run("open notes").unwrap()[0].0, "app_open");
    // Two addresses with one title: not unique, so not used.
    assert!(run("open dup").is_none() || run("open dup").unwrap()[0].0 != "browser_open_url");
}

#[test]
fn scroll_with_no_direction_is_one_page_down_and_next_item_is_one_step() {
    // Demo v3: "Could you scroll for me?" was a question; "next reel" was too.
    for t in [
        "Could you scroll for me?",
        "scroll",
        "please scroll the page",
        "scroll it",
        "scroll the page for me please",
    ] {
        assert_eq!(args(t), json!({"dy": 600}), "{t}");
    }
    for t in ["next reel", "scroll to the next short"] {
        assert_eq!(args(t), json!({"dy": 500}), "{t}");
    }
    // The rest of the demo v3 phrasings.
    for t in [
        "Okay, that was reels. Anyways, could you scroll the reels for me?",
        "Could you scroll a reel for me?",
        "could you scroll the Instagram page?",
        "Yo none of your actions were registered. Could you please scroll it?",
        "Could you please scroll the Instagram page",
    ] {
        assert_eq!(args(t), json!({"dy": 600}), "{t}");
    }
    assert_eq!(
        args("Could you scroll it down? I want to view the next one."),
        json!({"dy": 5})
    );
    // An earlier sentence that is a command is never dropped for the last one.
    assert!(mac("Open Notes. Scroll down.").is_none());
    assert_eq!(args("previous reel"), json!({"dy": -500}));
    assert_eq!(args("scroll it down"), json!({"dy": 5}));
    assert_eq!(args("scroll up"), json!({"dy": -5}));
    // Not a bare scroll: a target or a direction is another rule's.
    assert!(mac("scroll the list on the left of the screen to the top").is_none());
}

#[test]
fn a_window_goes_to_a_side_without_the_front_or_the_keys() {
    // Demo v3: "shift the terminal towards the right side" was ui_move with shift held.
    let c = mac("shift the Safari towards the right side").unwrap();
    assert_eq!(
        c,
        vec![(
            "window_arrange".to_string(),
            json!({"windows": [{"app": "Safari"}], "position": "right"})
        )]
    );
    let c = mac("move this window to the left").unwrap();
    assert_eq!(
        c,
        vec![("window_arrange".to_string(), json!({"position": "left"}))]
    );
    let c = mac("could you snap it to the right half of the screen").unwrap();
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].1, json!({"position": "right"}));
    assert!(run("move this window to the left", Platform::Windows).is_none());
    assert!(
        mac("move the mouse to the right").is_none()
            || mac("move the mouse to the right").unwrap()[0].0 != "window_arrange"
    );
}
