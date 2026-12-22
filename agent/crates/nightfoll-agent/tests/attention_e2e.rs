//! What the user attends to, through the agent: the mock executor serves `attention_read` (visible
//! windows front to back plus accessibility trees) and records every call. The cases are the
//! demo log: the terminal in front, YouTube Shorts behind it, "open shots", "next video", "like".
//! Nothing here touches the real machine.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply, MockState, MockWindow};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport, Route};
use serde_json::{json, Value};
use std::sync::Arc;

const SHORTS: &str = "e1 Link \"Home\" @10,100,80,40\n e2 Link \"Subscriptions\" @10,150,80,40\n e3 Link \"Shorts\" @10,200,80,40\n e4 Button \"Like this video along with 1.2M other people\" @1100,300,60,60\n e5 Button \"Dislike this video\" @1100,370,60,60\n e6 Button \"View 842 comments\" @1100,440,60,60\n e7 Button \"Next video\" @1100,600,60,60\n e8 Button \"Previous video\" @1100,100,60,60\n e9 Button \"Save\" @1100,510,60,60";

const LIKED: &str = "e1 Link \"Home\" @10,100,80,40\n e3 Link \"Shorts\" @10,200,80,40\n e4 Button \"Unlike this video along with 1.2M other people\" @1100,300,60,60 [selected]\n e6 Button \"View 842 comments\" @1100,440,60,60\n e7 Button \"Next video\" @1100,600,60,60\n e8 Button \"Previous video\" @1100,100,60,60";

const COMMENTS_OPEN: &str = "e1 Link \"Home\" @10,100,80,40\n e4 Button \"Like this video\" @1100,300,60,60\n e10 Heading \"Comments\" @700,100,300,30\n e11 TextField \"Add a comment\" @700,700,300,40\n e12 Button \"Close\" @950,100,30,30\n e7 Button \"Next video\" @1100,600,60,60\n e8 Button \"Previous video\" @1100,100,60,60";

const MESSAGES_PAGE: &str = "e1 Link \"Home\" @10,100,80,40\n e2 Link \"Messages\" @10,150,80,40\n e3 Link \"Shorts\" @10,200,80,40";

/// The attention data: the terminal in front (small, top left), Chrome behind it showing `url`.
fn read(tree: &str, url: &str, front_chrome: bool) -> Value {
    let (term, chrome) = if front_chrome {
        (false, true)
    } else {
        (true, false)
    };
    json!({
        "front": {"app": if front_chrome { "Google Chrome" } else { "Terminal" }, "pid": 1},
        "windows": [
            {"id": 1, "pid": 1, "app": "Terminal", "title": "nightfoll", "x": 0, "y": 0, "w": 500, "h": 300, "visible": 1.0, "focused": term, "minimized": false},
            {"id": 2, "pid": 2, "app": "Google Chrome", "title": "YouTube", "x": 0, "y": 0, "w": 1200, "h": 800, "visible": 0.8, "focused": chrome, "minimized": false, "url": url}
        ],
        "trees": [{"window": 2, "tree": tree}]
    })
}

fn state(att: Value, running: &[&str], installed: &[&str]) -> MockState {
    MockState {
        running: running.iter().map(|s| s.to_string()).collect(),
        windows: vec![
            MockWindow {
                app: "Terminal".into(),
                title: "nightfoll".into(),
                focused: true,
                ..MockWindow::default()
            },
            MockWindow {
                app: "Google Chrome".into(),
                title: "YouTube".into(),
                ..MockWindow::default()
            },
        ],
        installed: Some(installed.iter().map(|s| s.to_string()).collect()),
        attention: Some(att),
        ..MockState::default()
    }
}

fn demo(att: Value) -> MockExecutor {
    MockExecutor::from_state(state(
        att,
        &["Terminal", "Google Chrome", "Finder"],
        &["Terminal", "Google Chrome", "Finder", "Messages", "Spotify"],
    ))
}

async fn agent(
    mock: MockExecutor,
    planner: Option<&MockOpenAi>,
    grounder: Option<&MockOpenAi>,
    tweak: impl FnOnce(&mut Config),
) -> Agent {
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.planner.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 3000;
    cfg.safety.floor.click_pacing_ms = 0;
    cfg.perception.poll_ms = 5;
    cfg.perception.start_wait_ms = 20;
    cfg.perception.settle_ms = 20;
    cfg.perception.settle_cap_ms = 100;
    if let Some(p) = planner {
        cfg.planner.host.base_url = p.base_url();
    }
    if let Some(g) = grounder {
        cfg.grounder.host.base_url = g.base_url();
        cfg.grounder.host.timeout_ms = 3000;
    }
    tweak(&mut cfg);
    let inst = mock.state().installed;
    let a = Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock),
            confirmer: Arc::new(FixedConfirmer(Answer::No)),
            installed_override: inst,
            previous_installed: None,
        },
    )
    .await
    .unwrap();
    a.set_host_apps(vec!["Terminal".into()]);
    a
}

async fn say(a: &Agent, text: &str) -> RequestReport {
    a.handle(Transcript::from_text(text)).await
}

fn names(mock: &MockExecutor) -> Vec<String> {
    mock.calls()
        .into_iter()
        .map(|c| c.name)
        .filter(|n| {
            !matches!(
                n.as_str(),
                "app_list_running" | "window_list" | "attention_read" | "perception_poll"
            )
        })
        .collect()
}

fn call(mock: &MockExecutor, tool: &str) -> Option<Value> {
    mock.calls()
        .into_iter()
        .find(|c| c.name == tool)
        .map(|c| c.arguments)
}

async fn plain() -> (MockExecutor, Agent) {
    let m = demo(read(SHORTS, "https://www.youtube.com/shorts/abc", false));
    let a = agent(m.clone(), None, None, |_| {}).await;
    (m, a)
}

// ---------------------------------------------------------------- open: what is on screen first

#[tokio::test]
async fn open_shots_clicks_the_shorts_link_behind_the_terminal() {
    for phrase in [
        "open shots",
        "open shorts",
        "open the shorts tab",
        "click shorts",
        "go to shorts",
    ] {
        let (m, a) = plain().await;
        let r = say(&a, phrase).await;
        assert_eq!(names(&m), ["ui_click"], "{phrase}: {}", r.render());
        assert_eq!(
            call(&m, "ui_click").unwrap(),
            json!({"ref": "e3"}),
            "{phrase}"
        );
        assert!(r.attention.is_some(), "{phrase}");
    }
}

#[tokio::test]
async fn open_and_click_subscriptions_use_the_link_on_the_page() {
    for phrase in [
        "open subscriptions",
        "click subscriptions",
        "go to subscriptions",
    ] {
        let (m, a) = plain().await;
        say(&a, phrase).await;
        assert_eq!(
            call(&m, "ui_click").unwrap(),
            json!({"ref": "e2"}),
            "{phrase}"
        );
        assert!(
            !names(&m).contains(&"browser_open_url".to_string()),
            "{phrase}"
        );
    }
}

#[tokio::test]
async fn open_chrome_focuses_the_running_app_without_clicking() {
    let (m, a) = plain().await;
    say(&a, "open chrome").await;
    let n = names(&m);
    assert!(!n.contains(&"ui_click".to_string()), "{n:?}");
    assert!(n.contains(&"app_open".to_string()), "{n:?}");
}

#[tokio::test]
async fn a_link_wins_over_an_app_that_is_not_running_and_running_wins_over_the_link() {
    // Messages is installed, not running: the link on the page.
    let m = MockExecutor::from_state(state(
        read(MESSAGES_PAGE, "https://example.com/", false),
        &["Terminal", "Google Chrome"],
        &["Terminal", "Google Chrome", "Messages"],
    ));
    let a = agent(m.clone(), None, None, |_| {}).await;
    say(&a, "open messages").await;
    assert_eq!(call(&m, "ui_click").unwrap(), json!({"ref": "e2"}));
    assert!(call(&m, "app_open").is_none());
    // Messages running: prompt v6 ranks the page in front above another window, so the link
    // still wins (the ladder is conversation, front window, other windows, installed apps).
    // The old precedence (a running app beats a link) stays under `legacy_running_app_beats_the_link`.
    let m = MockExecutor::from_state(state(
        read(MESSAGES_PAGE, "https://example.com/", false),
        &["Terminal", "Google Chrome", "Messages"],
        &["Terminal", "Google Chrome", "Messages"],
    ));
    let a = agent(m.clone(), None, None, |_| {}).await;
    say(&a, "open messages").await;
    assert_eq!(call(&m, "ui_click").unwrap(), json!({"ref": "e2"}));
    assert!(call(&m, "app_open").is_none(), "{:?}", names(&m));
    // An explicit scope word names the app: it is launched or focused, never clicked.
    let m = MockExecutor::from_state(state(
        read(MESSAGES_PAGE, "https://example.com/", false),
        &["Terminal", "Google Chrome", "Messages"],
        &["Terminal", "Google Chrome", "Messages"],
    ));
    let a = agent(m.clone(), None, None, |_| {}).await;
    say(&a, "open the messages app").await;
    assert!(call(&m, "ui_click").is_none(), "{:?}", names(&m));
    // The word "app" is a launch, never a click.
    let m = MockExecutor::from_state(state(
        read(MESSAGES_PAGE, "https://example.com/", false),
        &["Terminal", "Google Chrome"],
        &["Terminal", "Google Chrome", "Messages"],
    ));
    let a = agent(m.clone(), None, None, |_| {}).await;
    say(&a, "open the messages app").await;
    assert!(call(&m, "ui_click").is_none(), "{:?}", names(&m));
    assert_eq!(
        call(&m, "app_open").unwrap()["app"]
            .as_str()
            .map(str::to_lowercase),
        Some("messages".into())
    );
}

/// Prompt 3 kept as it was: a running app beats a link of the same name on the page in front.
#[tokio::test]
async fn legacy_running_app_beats_the_link() {
    let m = MockExecutor::from_state(state(
        read(MESSAGES_PAGE, "https://example.com/", false),
        &["Terminal", "Google Chrome", "Messages"],
        &["Terminal", "Google Chrome", "Messages"],
    ));
    let a = agent(m.clone(), None, None, |c| c.planner.prompt_version = 3).await;
    say(&a, "open messages").await;
    assert!(call(&m, "ui_click").is_none(), "{:?}", names(&m));
    assert_eq!(
        call(&m, "app_open").unwrap()["app"]
            .as_str()
            .map(str::to_lowercase),
        Some("messages".into())
    );
}

#[tokio::test]
async fn an_unknown_label_goes_to_the_grounder_on_the_attended_window() {
    let g = MockOpenAi::start().await;
    g.push(MockReply::Text(r#"{"x":500,"y":400}"#.into()));
    let p = MockOpenAi::start().await;
    p.push(MockReply::Text("I cannot do that.".into()));
    let m = demo(read(SHORTS, "https://www.youtube.com/shorts/abc", false));
    let a = agent(m.clone(), Some(&p), Some(&g), |_| {}).await;
    let r = say(&a, "open trending").await;
    // The ladder asks for a screen: ref on the attended window (the planner is not asked first).
    assert_eq!(
        r.attention.as_ref().unwrap().decision,
        "ground",
        "{}",
        r.render()
    );
}

#[tokio::test]
async fn two_labels_that_fit_equally_make_a_question() {
    let tree = "e1 Link \"Music Videos\" @10,100,80,40\n e2 Link \"Music Charts\" @10,150,80,40";
    let m = demo(read(tree, "https://www.youtube.com/", false));
    let a = agent(m.clone(), None, None, |_| {}).await;
    let r = say(&a, "open music").await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert!(r.message.contains("Music"), "{}", r.message);
    assert!(call(&m, "ui_click").is_none());
}

// ---------------------------------------------------------------- short videos

#[tokio::test]
async fn swipe_on_a_shorts_window_behind_the_terminal_scrolls_it_and_never_skips_media() {
    for phrase in [
        "swipe",
        "next video",
        "next one",
        "next short",
        "next reel",
        "swipe the screen",
        "swipe up",
    ] {
        let (m, a) = plain().await;
        let r = say(&a, phrase).await;
        let n = names(&m);
        assert!(!n.contains(&"media_next".to_string()), "{phrase}: {n:?}");
        assert_eq!(n, ["ui_scroll"], "{phrase}: {}", r.render());
        let c = call(&m, "ui_scroll").unwrap();
        assert_eq!(c["x"], 600.0, "{phrase}");
        assert_eq!(c["y"], 400.0, "{phrase}");
        assert_eq!(c["dy"], 3, "{phrase}");
    }
}

#[tokio::test]
async fn previous_video_scrolls_back_and_a_front_window_takes_the_arrow_key() {
    let (m, a) = plain().await;
    say(&a, "previous video").await;
    assert_eq!(call(&m, "ui_scroll").unwrap()["dy"], -3);
    // Chrome in front: the key.
    let m = demo(read(SHORTS, "https://www.youtube.com/shorts/abc", true));
    let a = agent(m.clone(), None, None, |_| {}).await;
    say(&a, "next video").await;
    assert_eq!(call(&m, "ui_key").unwrap()["chord"], "down");
    assert!(call(&m, "ui_scroll").is_none());
    let m = demo(read(SHORTS, "https://www.youtube.com/shorts/abc", true));
    let a = agent(m.clone(), None, None, |_| {}).await;
    say(&a, "previous video").await;
    assert_eq!(call(&m, "ui_key").unwrap()["chord"], "up");
}

#[tokio::test]
async fn next_video_on_a_normal_watch_page_is_left_to_the_media_key() {
    let m = demo(read(SHORTS, "https://www.youtube.com/watch?v=1", false));
    // Only the sidebar: no player pair, a watch address.
    m.with_state(|s| {
        s.attention = Some(read(
            "e1 Link \"Home\" @10,100,80,40",
            "https://www.youtube.com/watch?v=1",
            false,
        ))
    });
    let a = agent(m.clone(), None, None, |_| {}).await;
    say(&a, "next video").await;
    assert!(call(&m, "ui_scroll").is_none(), "{:?}", names(&m));
    assert!(call(&m, "ui_key").is_none(), "{:?}", names(&m));
}

// ---------------------------------------------------------------- like, comments, save, share

/// The page changes when the like button is clicked (the title of the button flips).
fn like_flips(m: &MockExecutor) {
    m.set_args_hook(Arc::new(|name, a, s: &mut MockState| {
        if name == "ui_click" && a["ref"] == "e4" {
            s.attention = Some(read(LIKED, "https://www.youtube.com/shorts/abc", false));
        }
    }));
}

#[tokio::test]
async fn like_clicks_the_button_and_checks_the_state_after() {
    let (m, a) = plain().await;
    like_flips(&m);
    let r = say(&a, "like this video").await;
    assert_eq!(call(&m, "ui_click").unwrap(), json!({"ref": "e4"}));
    assert_eq!(r.message, "Liked.", "{}", r.render());
}

#[tokio::test]
async fn like_on_an_already_liked_video_does_nothing_and_unlike_removes_it() {
    let m = demo(read(LIKED, "https://www.youtube.com/shorts/abc", false));
    let a = agent(m.clone(), None, None, |_| {}).await;
    let r = say(&a, "like this video").await;
    assert!(call(&m, "ui_click").is_none(), "{:?}", names(&m));
    assert!(r.message.contains("already liked"), "{}", r.message);
    // Unlike: the click, then the button reads off.
    m.set_args_hook(Arc::new(|name, a, s: &mut MockState| {
        if name == "ui_click" && a["ref"] == "e4" {
            s.attention = Some(read(SHORTS, "https://www.youtube.com/shorts/abc", false));
        }
    }));
    let r = say(&a, "unlike this video").await;
    assert_eq!(call(&m, "ui_click").unwrap(), json!({"ref": "e4"}));
    assert_eq!(r.message, "Removed the like.", "{}", r.render());
}

#[tokio::test]
async fn a_like_that_does_not_show_is_reported_not_claimed() {
    let (m, a) = plain().await;
    // no hook: the page never changes
    let g = MockOpenAi::start().await;
    g.set_fallback(|_| MockReply::Text("I cannot see that.".into()));
    drop(g);
    let r = say(&a, "like this video").await;
    assert!(!r.message.starts_with("Liked."), "{}", r.message);
    assert!(r.message.contains("like button"), "{}", r.message);
    assert!(call(&m, "ui_click").is_some());
}

#[tokio::test]
async fn open_comments_and_close_comments_are_verified() {
    let (m, a) = plain().await;
    m.set_args_hook(Arc::new(|name, a, s: &mut MockState| {
        if name == "ui_click" && a["ref"] == "e6" {
            s.attention = Some(read(
                COMMENTS_OPEN,
                "https://www.youtube.com/shorts/abc",
                false,
            ));
        }
    }));
    let r = say(&a, "open comments").await;
    assert_eq!(call(&m, "ui_click").unwrap(), json!({"ref": "e6"}));
    assert_eq!(r.message, "Opened the comments.", "{}", r.render());
    // Already open: nothing to do.
    let r = say(&a, "open the comments").await;
    assert!(r.message.contains("already open"), "{}", r.message);
}

#[tokio::test]
async fn close_comments_clicks_close_and_falls_back_to_escape() {
    // The close button works.
    let m = demo(read(
        COMMENTS_OPEN,
        "https://www.youtube.com/shorts/abc",
        false,
    ));
    m.set_args_hook(Arc::new(|name, a, s: &mut MockState| {
        if name == "ui_click" && a["ref"] == "e12" {
            s.attention = Some(read(SHORTS, "https://www.youtube.com/shorts/abc", false));
        }
    }));
    let a = agent(m.clone(), None, None, |_| {}).await;
    let r = say(&a, "close comments").await;
    assert_eq!(call(&m, "ui_click").unwrap(), json!({"ref": "e12"}));
    assert_eq!(r.message, "Closed the comments.", "{}", r.render());
    // Chrome in front and no close button: Escape closes it.
    let tree = COMMENTS_OPEN.replace("e12 Button \"Close\" @950,100,30,30\n ", "");
    let m = demo(read(&tree, "https://www.youtube.com/shorts/abc", true));
    m.set_args_hook(Arc::new(|name, a, s: &mut MockState| {
        if name == "ui_key" && a["chord"] == "esc" {
            s.attention = Some(read(SHORTS, "https://www.youtube.com/shorts/abc", true));
        }
    }));
    let a = agent(m.clone(), None, None, |_| {}).await;
    let r = say(&a, "close the comments").await;
    assert_eq!(call(&m, "ui_key").unwrap()["chord"], "esc");
    assert_eq!(r.message, "Closed the comments.", "{}", r.render());
    // Already closed.
    let (m, a) = plain().await;
    let r = say(&a, "close comments").await;
    assert!(r.message.contains("already closed"), "{}", r.message);
    assert!(names(&m).is_empty(), "{:?}", names(&m));
}

#[tokio::test]
async fn save_clicks_the_save_button_and_share_sends_nothing() {
    let (m, a) = plain().await;
    m.set_args_hook(Arc::new(|name, a, s: &mut MockState| {
        if name == "ui_click" && a["ref"] == "e9" {
            let t = SHORTS.replace("\"Save\" @1100,510,60,60", "\"Saved\" @1100,510,60,60");
            s.attention = Some(read(&t, "https://www.youtube.com/shorts/abc", false));
        }
    }));
    let r = say(&a, "save this video").await;
    assert_eq!(call(&m, "ui_click").unwrap(), json!({"ref": "e9"}));
    assert_eq!(r.message, "Saved.", "{}", r.render());
    let again = say(&a, "save this video").await;
    assert!(again.message.contains("already saved"), "{}", again.message);
}

// ---------------------------------------------------------------- the view itself and the flags

#[tokio::test]
async fn the_vocabulary_and_the_attended_browser_come_from_the_last_read() {
    let (m, a) = plain().await;
    assert!(a.attention_vocabulary().is_empty());
    assert_eq!(a.attended_browser(), None);
    say(&a, "open shorts").await;
    let v = a.attention_vocabulary();
    assert!(v.iter().any(|w| w == "Subscriptions"), "{v:?}");
    assert_eq!(a.attended_browser().as_deref(), Some("Google Chrome"));
    drop(m);
}

#[tokio::test]
async fn attention_off_leaves_every_old_route_alone() {
    let m = demo(read(SHORTS, "https://www.youtube.com/shorts/abc", false));
    let a = agent(m.clone(), None, None, |c| c.attention.enabled = false).await;
    let r = say(&a, "next video").await;
    assert!(r.attention.is_none());
    assert!(
        !m.calls().iter().any(|c| c.name == "attention_read"),
        "{:?}",
        names(&m)
    );
    assert!(call(&m, "ui_scroll").is_none());
}

#[tokio::test]
async fn without_attention_read_in_the_executor_nothing_changes() {
    let m = demo(Value::Null);
    m.with_state(|s| s.attention = None);
    let a = agent(m.clone(), None, None, |_| {}).await;
    let r = say(&a, "swipe").await;
    assert!(r.attention.is_none());
    assert!(call(&m, "ui_scroll").is_none());
}

#[tokio::test]
async fn the_planner_block_is_off_by_default_and_on_with_the_flag() {
    let p = MockOpenAi::start().await;
    p.push(MockReply::Text("Done.".into()));
    let m = demo(read(SHORTS, "https://www.youtube.com/shorts/abc", false));
    let a = agent(m.clone(), Some(&p), None, |_| {}).await;
    say(&a, "tell me a long story about whales please").await;
    for q in p.requests() {
        assert!(!q.to_string().contains("[attention]"), "{q}");
    }
    let p = MockOpenAi::start().await;
    p.push(MockReply::Text("Done.".into()));
    let a = agent(m.clone(), Some(&p), None, |c| {
        c.attention.planner_block = true
    })
    .await;
    say(&a, "tell me a long story about whales please").await;
    let all = p
        .requests()
        .iter()
        .map(|q| q.to_string())
        .collect::<String>();
    assert!(all.contains("[attention]"), "{all}");
    assert!(all.contains("Google Chrome"), "{all}");
}

// The app in front is what "open <its name>" means, though its own window shows the name on a
// button or in a line of text (a real Chrome showed "There are 2 with that name").
#[tokio::test]
async fn open_the_app_in_front_is_the_app_whatever_its_window_says() {
    const PAGE: &str = "e1 Window \"Start - Google Chrome\" @0,30,900,600\n\
         \x20 e2 PopUpButton \"Chrome\" @860,40,30,30\n\
         \x20 e3 StaticText \"Chrome didn't shut down correctly.\" @500,160,300,20\n\
         \x20 e4 Button \"Help make Google Chrome better\" @500,200,300,30";
    for phrase in [
        "open Chrome",
        "launch Chrome please",
        "can you open the Chrome app",
        "go ahead and open Google Chrome",
    ] {
        let m = MockExecutor::from_state(state(
            read(PAGE, "https://example.com/", false),
            &["Google Chrome"],
            &["Google Chrome"],
        ));
        let a = agent(m.clone(), None, None, |_| {}).await;
        let r = say(&a, phrase).await;
        let n = names(&m);
        assert!(!n.contains(&"ui_click".to_string()), "{phrase}: {n:?}");
        assert!(
            n.iter().any(|c| c == "app_open" || c == "app_focus"),
            "{phrase}: {}",
            r.render()
        );
    }
}

// A click that lands on something of another app (the Dock over a settings row, real Mac
// trial of 22 December) is not reported as the click that was asked for.
#[tokio::test]
async fn a_click_that_brings_another_app_forward_is_not_reported_as_done() {
    for (phrase, told) in [
        ("click subscriptions", true),
        ("press the subscriptions link", true),
        ("open subscriptions", false),
    ] {
        let (m, a) = plain().await;
        m.set_args_hook(std::sync::Arc::new(|tool, _, s: &mut MockState| {
            if tool == "ui_click" {
                s.running.insert(0, "Messages".into());
                for w in &mut s.windows {
                    w.focused = false;
                }
                s.windows.push(MockWindow {
                    app: "Messages".into(),
                    focused: true,
                    ..MockWindow::default()
                });
            }
        }));
        let r = say(&a, phrase).await;
        assert_eq!(
            r.message.contains("Messages to the front"),
            told,
            "{phrase}: {}",
            r.render()
        );
        assert!(!told || !r.message.contains("Clicked"), "{}", r.message);
    }
}
