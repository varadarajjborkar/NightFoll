//! The requests of the Mac demo of 2026-12-21 against the mock executor: scroll to an end, a tab by
//! name or place inside a long sentence, "open X", a row of the Known Networks list, "close Wi-Fi".
//! Nothing here touches the real machine.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockState, MockWindow};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport, Route};
use std::sync::Arc;

fn win(app: &str, title: &str) -> MockWindow {
    MockWindow {
        app: app.into(),
        title: title.into(),
        focused: true,
        ..Default::default()
    }
}

async fn agent(m: MockExecutor) -> Agent {
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.planner.host.timeout_ms = 1000;
    cfg.executor.call_timeout_ms = 3000;
    cfg.context.machine = true;
    cfg.pointer.guard_planner_points = false;
    let inst = m.state().installed;
    Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(m),
            confirmer: Arc::new(FixedConfirmer(Answer::No)),
            installed_override: inst,
            previous_installed: None,
        },
    )
    .await
    .unwrap()
}

fn comet() -> MockExecutor {
    let m = MockExecutor::new();
    m.with_state(|s| {
        *s = MockState {
            running: vec!["Comet".into(), "System Settings".into(), "Xcode".into()],
            windows: vec![
                win("Comet", "ComicVerse - YouTube - Comet"),
                win("System Settings", "Wi-Fi"),
            ],
            tabs: vec![
                "ComicVerse - YouTube".into(),
                "I FINALLY MET THE AVENGERS - YouTube".into(),
                "Home / X".into(),
            ],
            tab_urls: vec![
                "https://www.youtube.com/@comicverse".into(),
                "https://www.youtube.com/watch?v=1".into(),
                "https://x.com/home".into(),
            ],
            installed: Some(vec![
                "Comet".into(),
                "System Settings".into(),
                "Xcode".into(),
            ]),
            ui_tree: Some(
                "e1 Window \"ComicVerse\" @0,0,1440,900\n e2 Group \"\" @0,80,1440,820\n  e3 WebArea \"ComicVerse\" @0,80,1440,820"
                    .into(),
            ),
            ..MockState::default()
        }
    });
    m
}

async fn say(a: &Agent, t: &str) -> RequestReport {
    a.handle(Transcript::from_text(t)).await
}

fn names(m: &MockExecutor) -> Vec<String> {
    m.calls()
        .into_iter()
        .map(|c| c.name)
        .filter(|n| {
            !matches!(
                n.as_str(),
                "app_list_running" | "browser_tab_list" | "window_list" | "screen_capture"
            )
        })
        .collect()
}

fn find(m: &MockExecutor, tool: &str) -> Option<serde_json::Value> {
    m.calls()
        .into_iter()
        .find(|c| c.name == tool)
        .map(|c| c.arguments)
}

#[tokio::test]
async fn scroll_all_the_way_down_in_a_browser_uses_the_end_key() {
    let m = comet();
    let a = agent(m.clone()).await;
    for t in [
        "Scroll down all the way down.",
        "It didn't go all the way down, it just went once.",
    ] {
        let r = say(&a, t).await;
        assert_eq!(r.route, Route::Fast, "{t}");
    }
    assert_eq!(find(&m, "ui_key").unwrap()["chord"], "cmd+down");
    assert!(
        !names(&m).contains(&"ui_scroll".to_string()),
        "{:?}",
        names(&m)
    );
    let m2 = comet();
    let a2 = agent(m2.clone()).await;
    say(&a2, "Yeah, scroll scroll up all to the top.").await;
    assert_eq!(find(&m2, "ui_key").unwrap()["chord"], "cmd+up");
}

#[tokio::test]
async fn scroll_to_an_end_outside_a_document_repeats_scrolling_with_a_bound() {
    let m = comet();
    m.with_state(|s| {
        s.running = vec!["Finder".into(), "Comet".into()];
        s.ui_tree = Some(
            "e1 Window \"Downloads\" @0,0,800,600\n e2 List \"\" @0,30,800,570\n  e3 Row \"a.zip\" @0,30,800,20"
                .into(),
        );
    });
    let a = agent(m.clone()).await;
    let r = say(&a, "take it all the way down").await;
    assert_eq!(r.route, Route::Fast);
    let scrolls: Vec<_> = m
        .calls()
        .into_iter()
        .filter(|c| c.name == "ui_scroll")
        .collect();
    assert!(
        !scrolls.is_empty() && scrolls.len() <= 15,
        "{}",
        scrolls.len()
    );
    assert_eq!(scrolls[0].arguments["dy"], 1500);
}

#[tokio::test]
async fn scroll_to_the_end_of_a_text_document_in_any_app_uses_the_end_key() {
    // Not a browser and not in any list of apps: the tree shows a text area.
    let m = comet();
    m.with_state(|s| {
        s.running = vec!["Drafty".into(), "Comet".into()];
        s.ui_tree = Some(
            "e1 Window \"Notes\" @0,0,800,600\n e2 ScrollArea \"\" @0,30,800,570\n  e3 TextArea \"\" @0,30,800,570 [focused]"
                .into(),
        );
    });
    let a = agent(m.clone()).await;
    let r = say(&a, "go to the very bottom of this").await;
    assert_eq!(r.route, Route::Fast, "{:?}", r.rules);
    assert_eq!(find(&m, "ui_key").unwrap()["chord"], "cmd+down");
}

const CHAT_APP: &str = r#"e1 Window "Chat" @0,0,1200,800
 e3 ScrollArea "" @0,50,380,750
  e4 List "Chats" @0,50,380,750
 e6 ScrollArea "" @380,50,820,650
  e7 List "Messages" @380,50,820,650"#;

#[tokio::test]
async fn scroll_the_named_pane_by_role_and_position_in_any_app() {
    for (running, win) in [("WhatsApp", "WhatsApp"), ("Slackish", "Workspace")] {
        let m = comet();
        m.with_state(|s| {
            s.running = vec![running.into(), "Comet".into()];
            s.ui_tree = Some(CHAT_APP.into());
            s.windows = vec![win_of(running, win)];
        });
        let a = agent(m.clone()).await;
        let r = say(&a, "Scroll up the contacts so that I can see. I'm not asking to scroll that, I'm asking you to scroll up the chats.").await;
        assert_eq!(r.route, Route::Fast, "{:?} {}", r.rules, r.message);
        let args = find(&m, "ui_scroll").unwrap();
        assert_eq!(
            (args["x"].as_i64(), args["y"].as_i64()),
            (Some(190), Some(425)),
            "{args}"
        );
        assert_eq!(args["dy"], -5);
        let m2 = comet();
        m2.with_state(|s| {
            s.running = vec![running.into(), "Comet".into()];
            s.ui_tree = Some(CHAT_APP.into());
        });
        let a2 = agent(m2.clone()).await;
        say(&a2, "scroll down the conversation").await;
        let args = find(&m2, "ui_scroll").unwrap();
        assert_eq!(
            (args["x"].as_i64(), args["y"].as_i64()),
            (Some(790), Some(375)),
            "{args}"
        );
        assert_eq!(args["dy"], 5);
    }
}

fn win_of(app: &str, title: &str) -> MockWindow {
    win(app, title)
}

#[tokio::test]
async fn maximize_the_video_presses_the_players_full_screen_button() {
    for (app, tree) in [
        (
            "Comet",
            "e1 Window \"Clip\" @0,0,1440,900\n e3 Group \"\" @0,80,1440,820\n  e4 Button \"Play (k)\" @20,800,40,40\n  e5 Button \"Full screen (f)\" @1380,800,40,40",
        ),
        (
            "Player",
            "e1 Window \"Film\" @0,0,1000,700\n e2 Button \"Enter Fullscreen\" @900,650,40,40",
        ),
    ] {
        let m = comet();
        m.with_state(|s| {
            s.running = vec![app.into()];
            s.ui_tree = Some(tree.into());
        });
        let a = agent(m.clone()).await;
        let r = say(&a, "Could you please maximize the video ongoing there?").await;
        assert_eq!(r.route, Route::Fast, "{app} {:?} {}", r.rules, r.message);
        assert!(find(&m, "ui_click").is_some(), "{app} {:?}", names(&m));
        assert!(find(&m, "window_maximize").is_none(), "{app}");
    }
}

#[tokio::test]
async fn maximize_the_video_without_a_control_tries_the_key_then_the_window() {
    let m = comet();
    m.with_state(|s| {
        s.ui_tree = Some("e1 Window \"x\" @0,0,1440,900\n e2 Group \"\" @0,0,10,10".into());
    });
    let a = agent(m.clone()).await;
    say(&a, "make the video full screen").await;
    assert_eq!(find(&m, "ui_key").unwrap()["chord"], "f");
    // With a text field holding the keyboard, no key is typed into it.
    let m2 = comet();
    m2.with_state(|s| {
        s.ui_tree =
            Some("e1 Window \"x\" @0,0,1440,900\n e2 TextField \"q\" @0,0,10,10 [focused]".into());
    });
    let a2 = agent(m2.clone()).await;
    say(&a2, "make the video full screen").await;
    assert!(find(&m2, "ui_key").is_none());
    assert!(find(&m2, "window_maximize").is_some());
}

#[tokio::test]
async fn the_last_tab_wins_inside_a_long_restatement() {
    let m = comet();
    let a = agent(m.clone()).await;
    let r = say(&a, "Uh I meant open uh x dot com on Comet browser, which is already open in a tab, could you open the last tab on comet browser?").await;
    assert_eq!(r.route, Route::Fast);
    let args = find(&m, "browser_tab_switch").unwrap();
    assert_eq!(args["index"], -1);
    assert_eq!(args["browser"], "comet");
    assert_eq!(m.state().current_tab, 2);
    let r = say(&a, "Okay, it didn't open any last tab on comment browser. I'm asking it to open the l last tab on comment browser, the last one, the rightmost.").await;
    assert_eq!(r.route, Route::Fast);
}

#[tokio::test]
async fn a_tab_by_title_is_matched_on_the_letters_not_the_spacing() {
    let m = comet();
    let a = agent(m.clone()).await;
    m.with_state(|s| s.current_tab = 2);
    let r = say(&a, "It's a l that's a bit of stretch, I guess. Okay, uh could you please open Comic Verse tab.").await;
    assert_eq!(r.route, Route::Fast);
    assert_eq!(find(&m, "browser_tab_switch").unwrap()["index"], 1);
    assert_eq!(m.state().current_tab, 0);
}

#[tokio::test]
async fn open_x_switches_to_the_x_tab_and_never_opens_xcode() {
    let m = comet();
    let a = agent(m.clone()).await;
    for t in [
        "open X",
        "Okay, open x dot com on Comet browser",
        "open X on Comet",
    ] {
        m.with_state(|s| s.current_tab = 0);
        let r = say(&a, t).await;
        assert_eq!(r.route, Route::Fast, "{t}");
        assert_eq!(m.state().current_tab, 2, "{t}");
    }
    assert!(
        !names(&m).contains(&"app_open".to_string()),
        "{:?}",
        names(&m)
    );
}

#[tokio::test]
async fn open_a_site_with_no_tab_and_no_spoken_address_is_left_to_the_normal_routes() {
    // No tab is called X and no address was said: nothing is invented (no x.com guess, no Xcode).
    let m = comet();
    m.with_state(|s| {
        s.tabs.truncate(2);
        s.tab_urls.truncate(2);
    });
    let a = agent(m.clone()).await;
    say(&a, "open X").await;
    assert!(find(&m, "browser_open_url")
        .map(|v| v["url"] != "https://x.com")
        .unwrap_or(true));
    assert!(find(&m, "app_open").is_none_or(|v| v["name"] != "Xcode"));
}

#[tokio::test]
async fn open_a_spoken_address_that_has_no_tab_opens_it_in_the_front_browser() {
    let m = comet();
    let a = agent(m.clone()).await;
    let r = say(&a, "open reddit.com on Comet").await;
    assert_eq!(r.route, Route::Fast);
    assert_eq!(
        find(&m, "browser_open_url").unwrap()["url"],
        "https://reddit.com"
    );
    // another site, another tab: a title word matches the tab, no address needed
    let m2 = comet();
    let a2 = agent(m2.clone()).await;
    say(&a2, "open avengers").await;
    assert_eq!(m2.state().current_tab, 1);
}

#[tokio::test]
async fn close_wifi_closes_the_settings_window_instead_of_toggling_wifi() {
    let m = comet();
    m.with_state(|s| s.running = vec!["System Settings".into(), "Comet".into()]);
    let a = agent(m.clone()).await;
    let r = say(&a, "Could you please close Wi Fi?").await;
    assert_eq!(
        r.route,
        Route::Fast,
        "{} {:?} {:?}",
        r.message,
        r.rules,
        names(&m)
    );
    assert_eq!(find(&m, "window_close").unwrap()["app"], "System Settings");
    assert!(find(&m, "system_toggle").is_none());
}

#[tokio::test]
async fn close_the_settings_tab_closes_settings_when_no_tab_is_called_that() {
    let m = comet();
    let a = agent(m.clone()).await;
    let r = say(&a, "Could you please close the settings tab?").await;
    assert_eq!(r.route, Route::Fast);
    assert_eq!(find(&m, "window_close").unwrap()["app"], "System Settings");
    assert!(find(&m, "browser_tab_close").is_none());
}

const WIFI: &str = r#"e1 Window "Wi-Fi" @100,50,900,700
 e2 List "Sidebar" @100,80,230,600
  e3 Row "Wi-Fi" @110,100,210,30
  e4 Row "Bluetooth" @110,130,210,30
 e6 ScrollArea "" @340,80,650,660
  e8 StaticText "Known Networks" @360,300,200,20
  e9 Row "HomeNet" @360,330,610,40
   e10 StaticText "HomeNet" @380,335,100,20
   e11 Image "checkmark" @940,335,20,20
  e12 Row "OfficeWiFi" @360,372,610,40
   e13 StaticText "OfficeWiFi" @380,377,100,20
"#;

#[tokio::test]
async fn the_other_known_network_is_read_from_the_screen_and_clicked() {
    for t in [
        "Could you select the other network on known networks?",
        "Uh could you please select the ne th the other network in known networks?",
    ] {
        let m = comet();
        m.with_state(|s| {
            s.running = vec!["System Settings".into(), "Comet".into()];
            s.ui_tree = Some(WIFI.into());
        });
        let a = agent(m.clone()).await;
        let r = say(&a, t).await;
        assert_eq!(r.route, Route::Fast, "{t}: {r:?}");
        assert_eq!(find(&m, "ui_click").unwrap()["ref"], "e12", "{t}");
        assert!(r.message.contains("OfficeWiFi"), "{}", r.message);
    }
}

#[tokio::test]
async fn reload_a_named_tab_reloads_that_tab_and_never_opens_a_new_one() {
    // Demo eval of 2026-12-21: "reload this X dot com tab" opened a new tab. The tab is found by
    // its name among the open tabs, switched to if it is not the current one, then reloaded.
    for (said, want_tab) in [
        ("reload this X dot com tab", 3),
        ("Could you please refresh the x.com page", 3),
        ("reload the ComicVerse tab", 1),
        ("refresh the YouTube tab in Comet", 0),
    ] {
        let m = comet();
        m.with_state(|s| s.current_tab = 2);
        let a = agent(m.clone()).await;
        let r = say(&a, said).await;
        let n = names(&m);
        assert!(
            !n.iter()
                .any(|t| t == "browser_open_url" || t == "browser_tab_new"),
            "{said}: {n:?}\n{}",
            r.render()
        );
        if want_tab == 0 {
            // "the YouTube tab" fits two tabs: a question, nothing reloaded.
            assert_eq!(r.route, Route::Reply, "{said}: {n:?}");
            assert!(!n.iter().any(|t| t == "browser_reload"), "{said}");
            continue;
        }
        assert_eq!(
            n.last().map(String::as_str),
            Some("browser_reload"),
            "{said}: {n:?}"
        );
        assert_eq!(
            find(&m, "browser_tab_switch").unwrap()["index"],
            want_tab,
            "{said}"
        );
    }
}

#[tokio::test]
async fn reload_of_a_tab_nobody_has_asks_and_reloads_nothing() {
    let m = comet();
    let a = agent(m.clone()).await;
    let r = say(&a, "reload the Zorblax tab").await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert!(!names(&m).iter().any(|t| t == "browser_reload"));
}
