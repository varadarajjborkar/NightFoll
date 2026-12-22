//! Screen perception through the agent against the mock executor (scripted change events and
//! `ui_tree` output) and the mock model hosts. Nothing here touches the real machine.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{
    test_platform, MockConfig, MockExecutor, MockOpenAi, MockPerception, MockReply, MockScreen,
    MockState, MockWindow,
};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport, Route};
use serde_json::{json, Value};
use std::sync::Arc;

const PICKER: &str = "e1 Window \"Who's using Chrome?\" @0,0,800,600\n e2 Button \"Close\" @0,0,20,20\n e14 Button \"Varad\" @100,200,150,150\n e15 Button \"Guest\" @300,200,150,150\n e16 Button \"Add\" @500,200,150,150";

const WHATSAPP: &str = "e1 Button \"New chat\" @10,10,30,30\n e2 SearchField \"Search\" @50,10,200,30\n e3 Row \"Mum | tell me when you land | 10:42\" @0,100,300,60\n e4 Row \"Me | Photos | 09:10\" @0,160,300,60\n e5 Row \"Priya Sharma | ok | Yesterday\" @0,220,300,60\n e6 Row \"Work group | lunch? | Yesterday\" @0,280,300,60\n e7 TextArea \"Type a message\" @310,500,400,40";

fn state(front: &str, tree: Option<&str>, stream: bool) -> MockState {
    MockState {
        running: vec![front.into(), "Finder".into()],
        windows: vec![MockWindow {
            app: front.into(),
            title: "Main".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec![
            "Chrome".into(),
            "Safari".into(),
            "WhatsApp".into(),
            "Finder".into(),
        ]),
        ui_tree: tree.map(str::to_string),
        perception: stream.then(|| MockPerception {
            settle_after: 1,
            ..MockPerception::default()
        }),
        ..MockState::default()
    }
}

async fn agent(
    mock: MockExecutor,
    planner: Option<&MockOpenAi>,
    grounder: Option<&MockOpenAi>,
    tweak: impl FnOnce(&mut Config),
) -> Agent {
    let mut cfg = Config::default();
    cfg.pointer.guard_planner_points = false;
    cfg.pointer.verify = false;
    cfg.telemetry.enabled = false;
    cfg.planner.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 3000;
    cfg.safety.floor.click_pacing_ms = 0;
    cfg.perception.poll_ms = 5;
    cfg.perception.start_wait_ms = 80;
    cfg.perception.launch_wait_ms = 250;
    cfg.perception.settle_cap_ms = 500;
    if let Some(p) = planner {
        cfg.planner.host.base_url = p.base_url();
    }
    if let Some(g) = grounder {
        cfg.grounder.host.base_url = g.base_url();
        cfg.grounder.host.timeout_ms = 3000;
    }
    tweak(&mut cfg);
    let inst = mock.state().installed;
    Agent::new(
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
    .unwrap()
}

/// A click on an element of the screen in front, with no planner: prompt v6 answers a name that is
/// on the screen at the precedence gate (route `Fast`, rule `salience:...`) where prompt 3 used the
/// screen route (`Screen`). Same executor call, same ref.
fn screen_click(r: &nightfoll_agent::RequestReport) -> bool {
    r.route == Route::Screen
        || (r.route == Route::Fast && r.rules.iter().any(|x| x.starts_with("salience:")))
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
                "app_list_running" | "window_list" | "perception_poll"
            )
        })
        .collect()
}

/// The user message of planner request `i`.
fn user_msg(model: &MockOpenAi, i: usize) -> String {
    model.requests()[i]["messages"][1]["content"]
        .as_str()
        .unwrap()
        .to_string()
}

/// App open makes Chrome show its profile picker.
fn picker_hook(mock: &MockExecutor) {
    mock.set_hook(Arc::new(|name, _n, s: &mut MockState| {
        if name == "app_open" {
            s.ui_tree = Some(PICKER.into());
            if let Some(p) = s.perception.as_mut() {
                p.push("app_activated", "Google Chrome", "Who's using Chrome?", 0.6);
                p.push("window_opened", "Google Chrome", "Who's using Chrome?", 0.9);
            }
        }
    }));
}

#[tokio::test]
async fn the_profile_picker_after_open_chrome_is_seen_and_the_planner_asks_which() {
    let planner = MockOpenAi::start().await;
    planner.push(MockReply::Text(
        "Chrome shows a profile picker: Varad, Guest. Which one?".into(),
    ));
    let mock = MockExecutor::from_state(state("Safari", None, true));
    picker_hook(&mock);
    let a = agent(mock.clone(), Some(&planner), None, |_| {}).await;
    let r = say(&a, "open chrome").await;
    // The fast path ran first and untouched (one read of the page in front for a control of that
    // name comes before it).
    let acted: Vec<String> = names(&mock)
        .into_iter()
        .filter(|n| n != "ui_tree")
        .collect();
    assert_eq!(acted[0], "app_open", "{:?}", names(&mock));
    assert_eq!(r.calls[0].tool, "app_open");
    // Then the planner saw the picker and asked.
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert!(r.message.contains("Which one"), "{}", r.message);
    assert_eq!(planner.requests().len(), 1);
    let m = user_msg(&planner, 0);
    assert!(m.contains("[screen]"), "{m}\n{}", r.render());
    assert!(m.contains("new: window \"Who's using Chrome?\""), "{m}");
    assert!(
        m.contains("e14 Button \"Varad\"") && m.contains("e15 Button \"Guest\""),
        "{m}"
    );
    assert!(m.contains("waiting: a window needs a choice"), "{m}");
    let p = r.perception.as_ref().unwrap();
    assert!(p.events >= 2 && p.settled == 1, "{p:?}");

    // The follow-up names a profile: one accessibility click, no planner call.
    let r2 = say(&a, "pick the varad profile").await;
    assert!(screen_click(&r2), "{}", r2.render());
    assert_eq!(
        planner.requests().len(),
        1,
        "no planner call for a ref click"
    );
    let click = mock
        .calls()
        .into_iter()
        .rev()
        .find(|c| c.name == "ui_click")
        .unwrap();
    assert_eq!(click.arguments, json!({"ref": "e14"}));
    assert_eq!(
        r2.perception.as_ref().unwrap().target.as_deref(),
        Some("ref")
    );
    // And a bare reply works while the picker is still open.
    let r3 = say(&a, "the second one").await;
    assert!(screen_click(&r3), "{}", r3.render());
    let click = mock
        .calls()
        .into_iter()
        .rev()
        .find(|c| c.name == "ui_click")
        .unwrap();
    assert_eq!(click.arguments, json!({"ref": "e15"}));
}

#[tokio::test]
async fn whatsapp_chat_rows_open_by_name_and_by_any() {
    let mock = MockExecutor::from_state(state("WhatsApp", Some(WHATSAPP), true));
    let a = agent(mock.clone(), None, None, |_| {}).await;
    let r = say(&a, "open the chat named me").await;
    assert!(screen_click(&r), "{}", r.render());
    let click = mock
        .calls()
        .into_iter()
        .rev()
        .find(|c| c.name == "ui_click")
        .unwrap();
    assert_eq!(
        click.arguments,
        json!({"ref": "e4"}),
        "the row led by Me, not the one that mentions me"
    );
    let r = say(&a, "open any chat").await;
    assert!(screen_click(&r), "{}", r.render());
    let click = mock
        .calls()
        .into_iter()
        .rev()
        .find(|c| c.name == "ui_click")
        .unwrap();
    assert_eq!(click.arguments, json!({"ref": "e3"}));
    let r = say(&a, "open some random chat").await;
    assert!(screen_click(&r), "{}", r.render());
    // No planner host was needed and no invented app was focused.
    assert!(!names(&mock).contains(&"app_focus".to_string()));
}

#[tokio::test]
async fn it_works_without_a_change_stream_too() {
    // Executor without perception_poll (the Windows executor today): refs still work.
    let mock = MockExecutor::from_state(state("WhatsApp", Some(WHATSAPP), false));
    let a = agent(mock.clone(), None, None, |_| {}).await;
    let r = say(&a, "open the chat named priya").await;
    assert_eq!(r.route, Route::Screen, "{}", r.render());
    assert!(!mock.calls().iter().any(|c| c.name == "perception_poll"));
    let click = mock
        .calls()
        .into_iter()
        .rev()
        .find(|c| c.name == "ui_click")
        .unwrap();
    assert_eq!(click.arguments, json!({"ref": "e5"}));
}

#[tokio::test]
async fn an_ambiguous_name_asks_which_without_the_planner_and_never_clicks() {
    let planner = MockOpenAi::start().await;
    let tree = "e1 Row \"Priya | a | 1\" @0,0,100,20\n e2 Row \"Priya | b | 2\" @0,30,100,20\n e3 Row \"Sam | c | 3\" @0,60,100,20";
    let mock = MockExecutor::from_state(state("WhatsApp", Some(tree), true));
    let a = agent(mock.clone(), Some(&planner), None, |c| {
        c.fastpath.enabled = false
    })
    .await;
    let r = say(&a, "open the priya chat").await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    let q = r.reply.clone().unwrap_or_default();
    assert!(
        q.contains("Priya") && q.contains('1') && q.contains('2'),
        "{q}"
    );
    assert!(planner.requests().is_empty());
    assert!(!names(&mock).contains(&"ui_click".to_string()));
}

#[tokio::test]
async fn a_notification_banner_is_reported_as_new() {
    let planner = MockOpenAi::start().await;
    planner.push(MockReply::Text("A message from Mum.".into()));
    let mock = MockExecutor::from_state(state(
        "Safari",
        Some("e1 Button \"Reload\" @0,0,20,20"),
        true,
    ));
    let a = agent(mock.clone(), Some(&planner), None, |c| {
        c.fastpath.enabled = false
    })
    .await;
    // The banner arrives after start-up, while the user is doing something else.
    mock.with_state(|s| {
        s.perception.as_mut().unwrap().push(
            "banner",
            "NotificationCenter",
            "Mum: dinner at 8?",
            0.7,
        );
    });
    let r = say(&a, "what is on the screen").await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    let m = user_msg(&planner, 0);
    assert!(
        m.contains("new: notification \"Mum: dinner at 8?\" (NotificationCenter)"),
        "{m}"
    );
    // A banner never blocks: no "waiting" line.
    assert!(!m.contains("waiting:"), "{m}");
}

#[tokio::test]
async fn a_video_region_is_ignored_and_the_loop_stops_after_one_round() {
    let planner = MockOpenAi::start().await;
    planner.push(MockReply::ToolCalls(vec![(
        "ui_click".into(),
        json!({"ref": "e3"}),
    )]));
    let mock =
        MockExecutor::from_state(state("Safari", Some("e3 Button \"Play\" @0,0,20,20"), true));
    mock.set_hook(Arc::new(|name, _n, s: &mut MockState| {
        if name == "ui_click" {
            // Frames of a playing video: many low-significance visual changes.
            let p = s.perception.as_mut().unwrap();
            for _ in 0..5 {
                p.push("visual_change", "Safari", "", 0.05);
            }
        }
    }));
    // This test is about the planner loop after a click on a playing video. Prompt v6 answers
    // "hit play" with a Play button on the screen by the click at its precedence gate (no planner
    // round at all), so the planner prompt is pinned to 3 here to keep the loop under test.
    let a = agent(mock.clone(), Some(&planner), None, |c| {
        c.fastpath.enabled = false;
        c.planner.prompt_version = 3;
    })
    .await;
    let r = say(&a, "hit play on the thing").await;
    assert_eq!(r.route, Route::Planner, "{}", r.render());
    assert_eq!(planner.requests().len(), 1, "no second round for noise");
    let p = r.perception.as_ref().unwrap();
    assert_eq!((p.rounds, p.events, p.unsettled), (1, 0, 1), "{p:?}");
}

#[tokio::test]
async fn a_getter_result_goes_back_to_the_planner_for_another_round() {
    let planner = MockOpenAi::start().await;
    planner.push(MockReply::ToolCalls(vec![("ui_tree".into(), json!({}))]));
    planner.push(MockReply::ToolCalls(vec![(
        "ui_click".into(),
        json!({"ref": "e14"}),
    )]));
    let mock = MockExecutor::from_state(state("Google Chrome", Some(PICKER), true));
    let a = agent(mock.clone(), Some(&planner), None, |c| {
        c.fastpath.enabled = false
    })
    .await;
    let r = say(&a, "get me into chrome as varad").await;
    assert_eq!(planner.requests().len(), 2, "{}", r.render());
    let second = &planner.requests()[1]["messages"];
    let roles: Vec<&str> = second
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    assert_eq!(roles, ["system", "user", "assistant", "tool"]);
    // The raw tree is not repeated: the block carries the ranked list.
    let tool = second[3]["content"].as_str().unwrap();
    assert!(
        tool.contains("[screen] block") && !tool.contains("e14 Button"),
        "{tool}"
    );
    assert!(user_msg(&planner, 1).contains("e14 Button \"Varad\""));
    assert_eq!(r.perception.as_ref().unwrap().rounds, 2);
    let click = mock
        .calls()
        .into_iter()
        .rev()
        .find(|c| c.name == "ui_click")
        .unwrap();
    assert_eq!(click.arguments, json!({"ref": "e14"}));
    // The report says what happened without saying what was on the screen.
    let json = serde_json::to_string(&r).unwrap();
    assert!(
        !json.contains("Who's using") && !json.contains("Guest"),
        "{json}"
    );
}

#[tokio::test]
async fn the_loop_is_bounded() {
    let planner = MockOpenAi::start().await;
    // The planner never stops asking for reads (a repeated bare ui_tree is cut earlier, see
    // tree_cache_e2e).
    planner.set_fallback(|_| {
        MockReply::ToolCalls(vec![
            ("ui_tree".into(), json!({})),
            ("window_list".into(), json!({})),
        ])
    });
    let mock = MockExecutor::from_state(state("Safari", Some(PICKER), true));
    let a = agent(mock.clone(), Some(&planner), None, |c| {
        c.fastpath.enabled = false;
        c.perception.max_rounds = 3;
    })
    .await;
    let r = say(&a, "keep looking at the picker").await;
    assert_eq!(planner.requests().len(), 3, "{}", r.render());
    assert_eq!(r.perception.as_ref().unwrap().rounds, 3);
}

#[tokio::test]
async fn a_stream_that_never_settles_is_cut_at_the_cap() {
    let planner = MockOpenAi::start().await;
    planner.push(MockReply::ToolCalls(vec![(
        "ui_click".into(),
        json!({"ref": "e1"}),
    )]));
    let mock = MockExecutor::from_state(state("Safari", Some("e1 Button \"Go\" @0,0,20,20"), true));
    mock.with_state(|s| {
        let p = s.perception.as_mut().unwrap();
        p.never_settles = true;
        p.push("window_opened", "Safari", "Downloads", 0.8);
    });
    let a = agent(mock.clone(), Some(&planner), None, |c| {
        c.fastpath.enabled = false
    })
    .await;
    let t = std::time::Instant::now();
    let r = say(&a, "go ahead and press it").await;
    assert!(t.elapsed().as_millis() < 3000);
    let p = r.perception.as_ref().unwrap();
    assert_eq!(p.unsettled, 1, "{p:?}");
}

#[tokio::test]
async fn the_fast_path_is_untouched() {
    let mock = MockExecutor::from_state(state("Safari", Some(PICKER), true));
    let a = agent(mock.clone(), None, None, |_| {}).await;
    let r = say(&a, "turn the volume down 20%").await;
    assert_eq!(r.route, Route::Fast);
    assert_eq!(names(&mock), ["audio_change_volume"]);
    assert!(r.perception.is_none());
    // Only the start-up poll that starts the stream: no read of the screen for a volume change.
    let polls = mock
        .calls()
        .iter()
        .filter(|c| c.name == "perception_poll")
        .count();
    assert_eq!(polls, 1);
    assert!(!mock.calls().iter().any(|c| c.name == "ui_tree"));
}

#[tokio::test]
async fn perception_off_changes_nothing() {
    let planner = MockOpenAi::start().await;
    planner.push(MockReply::Text("ok".into()));
    let mock = MockExecutor::from_state(state("WhatsApp", Some(WHATSAPP), true));
    let a = agent(mock.clone(), Some(&planner), None, |c| {
        c.perception.enabled = false;
        c.fastpath.enabled = false;
    })
    .await;
    let r = say(&a, "open the chat named me").await;
    assert_eq!(r.route, Route::Reply);
    assert!(!user_msg(&planner, 0).contains("[screen]"));
    assert!(!mock
        .calls()
        .iter()
        .any(|c| c.name == "perception_poll" || c.name == "ui_tree"));
}

#[tokio::test]
async fn the_safety_floor_still_guards_a_screen_click() {
    // The front app is a protected surface: the direct click is refused like a planner click.
    let tree = "e1 Button \"Unlock\" @0,0,60,20";
    let mock = MockExecutor::from_state(state("Keychain Access", Some(tree), true));
    let a = agent(mock.clone(), None, None, |_| {}).await;
    let r = say(&a, "click unlock").await;
    assert_eq!(r.route, Route::Refused, "{}", r.render());
    assert!(
        r.floor.iter().any(|e| e.code == "floor.protected_surface"),
        "{}",
        r.message
    );
    assert!(!names(&mock).contains(&"ui_click".to_string()));
}

#[tokio::test]
async fn nothing_matches_so_the_grounder_clicks_a_point() {
    use base64::Engine;
    let grounder = MockOpenAi::start().await;
    grounder.push(MockReply::Text(r#"{"x":500,"y":250}"#.into()));
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(1000, 800)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let mock = MockExecutor::with_config(MockConfig {
        screen: Some(MockScreen {
            image_b64: base64::engine::general_purpose::STANDARD.encode(png.into_inner()),
            mime: "image/png".into(),
            width: 1000,
            height: 800,
            origin_x: 100.0,
            origin_y: 50.0,
            screen_per_pixel: 0.5,
        }),
        ..MockConfig::default()
    });
    mock.with_state(|s| *s = state("Safari", Some("e1 Button \"Reload\" @0,0,20,20"), true));
    let a = agent(mock.clone(), None, Some(&grounder), |_| {}).await;
    let r = say(&a, "click the blue rocket icon").await;
    assert_eq!(r.route, Route::Screen, "{}", r.render());
    assert_eq!(grounder.requests().len(), 1);
    assert_eq!(mock.state().gestures, ["click 350,150 mods= hold=0"]);
    assert_eq!(
        r.perception.as_ref().unwrap().target.as_deref(),
        Some("vision")
    );
}

#[tokio::test]
async fn no_grounder_and_no_match_falls_back_to_the_planner() {
    let planner = MockOpenAi::start().await;
    planner.push(MockReply::Text("I cannot see a rocket.".into()));
    let mock = MockExecutor::from_state(state(
        "Safari",
        Some("e1 Button \"Reload\" @0,0,20,20"),
        true,
    ));
    let a = agent(mock.clone(), Some(&planner), None, |c| {
        c.fastpath.enabled = false
    })
    .await;
    let r = say(&a, "click the blue rocket icon").await;
    // The mock has no screen, so the capture fails and the planner answers.
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert!(!names(&mock).contains(&"ui_click".to_string()));
}

#[tokio::test]
async fn the_screen_block_stays_inside_its_budget() {
    let planner = MockOpenAi::start().await;
    planner.push(MockReply::Text("many rows".into()));
    let mut t = String::new();
    for i in 0..400 {
        t.push_str(&format!(
            " e{} Row \"Contact number {i} | a long message preview that keeps going on and on | 10:{:02}\" @0,{},300,60\n",
            i + 1, i % 60, i * 60
        ));
    }
    let mock = MockExecutor::from_state(state("WhatsApp", Some(&t), true));
    let a = agent(mock.clone(), Some(&planner), None, |c| {
        c.fastpath.enabled = false
    })
    .await;
    let r = say(&a, "which chat is the zebra one on the screen").await;
    let p = r.perception.as_ref().unwrap();
    assert!(p.block_tokens <= 1500 && p.hidden > 100, "{p:?}");
    let m = user_msg(&planner, 0);
    let block = &m[m.find("[screen]").unwrap()..m.find("[request]").unwrap()];
    assert!(block.chars().count() as f64 / 3.4 <= 1500.0 + 1.0);
}

#[tokio::test]
async fn an_unrelated_planner_request_gets_no_screen_block() {
    let planner = MockOpenAi::start().await;
    planner.push(MockReply::Text("It is sunny.".into()));
    let mock = MockExecutor::from_state(state("Safari", Some(PICKER), true));
    let a = agent(mock.clone(), Some(&planner), None, |c| {
        c.fastpath.enabled = false
    })
    .await;
    let r = say(&a, "tell me a joke about weather").await;
    assert_eq!(r.route, Route::Reply);
    assert!(!user_msg(&planner, 0).contains("[screen]"));
    assert!(!mock.calls().iter().any(|c| c.name == "ui_tree"));
}

#[tokio::test]
async fn a_restarted_executor_stream_is_resynced() {
    let mock = MockExecutor::from_state(state("Google Chrome", Some(PICKER), true));
    let a = agent(mock.clone(), None, None, |_| {}).await;
    mock.with_state(|s| {
        let p = s.perception.as_mut().unwrap();
        for i in 0..5 {
            p.push("window_opened", "X", &format!("w{i}"), 0.9);
        }
    });
    a.refresh_context().await;
    // The executor restarts: its sequence numbers start over.
    mock.with_state(|s| {
        let p = s.perception.as_mut().unwrap();
        p.events.clear();
        p.push("window_opened", "Google Chrome", "Who's using Chrome?", 0.9);
    });
    let r = say(&a, "pick the varad profile").await;
    assert!(screen_click(&r), "{}", r.render());
}

#[allow(dead_code)]
fn unused(_: Value) {}
