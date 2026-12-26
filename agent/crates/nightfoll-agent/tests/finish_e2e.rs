//! A request goes on until the screen shows it: the step after the first plan, the stops, and the
//! presses that must not happen. Mock machine and scripted model.

use nf_config::Config;
use nf_core_types::{ErrorCode, ToolOutcome, Transcript};
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply, MockState, MockWindow};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, LetterMode, Letters, RequestReport};
use serde_json::{json, Value};
use std::sync::Arc;

const FORM: &str = "e1 RadioButton \"Countdown\" @100,40,120,28\n e2 TextField \"How long\" @100,200,90,40\n e3 Button \"Start\" @100,300,100,36\n e4 Button \"Delete all\" @300,300,100,36";

async fn run(said: &str, looks: Vec<Value>) -> (RequestReport, Vec<(String, Value)>) {
    run_on(FORM, said, looks).await
}

async fn run_on(
    tree: &str,
    said: &str,
    looks: Vec<Value>,
) -> (RequestReport, Vec<(String, Value)>) {
    let state = MockState {
        running: vec!["Kitchen Clock".into()],
        windows: vec![MockWindow {
            app: "Kitchen Clock".into(),
            title: "Clock".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["Kitchen Clock".into()]),
        ui_tree: Some(tree.into()),
        ..MockState::default()
    };
    let mock = MockExecutor::from_state(state);
    let llm = MockOpenAi::start().await;
    llm.push(MockReply::ToolCalls(vec![(
        "ui_click".into(),
        json!({"ref": "e1"}),
    )]));
    for l in looks {
        llm.push(MockReply::Text(l.to_string()));
    }
    let mut cfg = Config::default();
    cfg.planner.host.base_url = llm.base_url();
    cfg.planner.host.timeout_ms = 3000;
    cfg.telemetry.enabled = false;
    cfg.executor.call_timeout_ms = 3000;
    cfg.perception.settle_ms = 10;
    cfg.perception.start_wait_ms = 10;
    cfg.perception.settle_cap_ms = 50;
    let mut a = Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock.clone()),
            confirmer: Arc::new(FixedConfirmer(Answer::No)),
            installed_override: mock.state().installed,
            previous_installed: None,
        },
    )
    .await
    .unwrap();
    a.set_finish_requests(true);
    let r = a.handle(Transcript::from_text(said)).await;
    let acts = mock
        .calls()
        .into_iter()
        .filter(|c| ["ui_click", "ui_key", "ui_type", "menubar_click"].contains(&c.name.as_str()))
        .map(|c| (c.name, c.arguments))
        .collect();
    (r, acts)
}

fn look(left: &str, next: &str, on: usize, text: &str) -> Value {
    json!({"have": "the timers tab", "left": left, "next": next, "on": on, "text": text})
}

#[tokio::test]
async fn the_steps_after_the_first_run_until_nothing_is_left() {
    let (r, acts) = run(
        "Set a kitchen timer for 4 minutes",
        vec![
            look("the minutes", "type", 2, "4"),
            look("start it", "click", 3, ""),
            look("", "none", 0, ""),
        ],
    )
    .await;
    let names: Vec<_> = acts
        .iter()
        .map(|(n, a)| format!("{n} {}", a["ref"].as_str().unwrap_or("")))
        .collect();
    assert_eq!(
        names,
        ["ui_click e1", "ui_type e2", "ui_click e3"],
        "{}",
        r.render()
    );
}

#[tokio::test]
async fn nothing_more_runs_when_the_screen_shows_it_done() {
    let (r, acts) = run(
        "Set a kitchen timer for 4 minutes",
        vec![look("", "click", 3, "")],
    )
    .await;
    assert_eq!(
        (acts.len(), acts[0].1["ref"].as_str()),
        (1, Some("e1")),
        "{}",
        r.render()
    );
}

#[tokio::test]
async fn a_delete_nobody_asked_for_and_a_second_press_of_the_same_thing_do_not_run() {
    for on in [4, 1] {
        let (r, acts) = run(
            "Set a kitchen timer for 4 minutes",
            vec![look("something", "click", on, "")],
        )
        .await;
        assert_eq!(
            (acts.len(), acts[0].1["ref"].as_str()),
            (1, Some("e1")),
            "{}",
            r.render()
        );
    }
}

/// The first request after a start, or after the user went to another window: nothing of the
/// screen was read before, and the button is there all the same.
#[tokio::test]
async fn a_button_of_the_page_comes_before_the_menu_bar_also_when_nothing_was_read_yet() {
    if test_platform() != nf_core_types::Platform::MacOs {
        return;
    }
    let tree = "e1 Window \"Hub\" @0,38,1440,860\n e2 Link \"Issues\" @430,120,60,28\n e3 Link \"Notifications\" @1200,120,40,28\n e4 Link \"Explore\" @500,120,70,28";
    let (r, acts) = run_on(tree, "show me my notifications", vec![]).await;
    assert_eq!(
        acts.first().map(|a| a.0.as_str()),
        Some("ui_click"),
        "{r:?}"
    );
    assert_eq!(acts[0].1["ref"], "e3", "{acts:?}");

    let (r, acts) = run_on(FORM, "show me my notifications", vec![]).await;
    assert_eq!(
        acts.first().map(|a| a.0.as_str()),
        Some("menubar_click"),
        "{r:?}"
    );
}

#[tokio::test]
async fn an_app_is_opened_and_not_its_icon_in_a_file_window() {
    let state = MockState {
        running: vec!["Finder".into()],
        windows: vec![MockWindow {
            app: "Finder".into(),
            title: "Applications".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["Finder".into(), "Calendar".into()]),
        ui_tree: Some(
            "e1 Window \"Applications\" @260,120,920,436\n e2 Group \"Calendar\" @419,287,190,23\n \
             e3 Image \"Calendar\" @419,289,18,18"
                .into(),
        ),
        ..MockState::default()
    };
    let mock = MockExecutor::from_state(state);
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    let mut a = Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock.clone()),
            confirmer: Arc::new(FixedConfirmer(Answer::No)),
            installed_override: mock.state().installed,
            previous_installed: None,
        },
    )
    .await
    .unwrap();
    a.set_finish_requests(true);
    let r = a.handle(Transcript::from_text("open Calendar")).await;
    let ran: Vec<String> = r.calls.iter().map(|c| c.tool.clone()).collect();
    assert_eq!(ran, ["app_open"], "{}", r.render());
}

/// What else typing into the box does to the page.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Nothing,
    /// The start button goes away.
    Gone,
    /// A message comes up.
    Message,
    /// The switch named next is turned on by itself.
    Ticked,
}

/// A clock whose box takes the text and whose page changes when it is started.
async fn run_ahead(
    ahead: usize,
    looks: Vec<Value>,
    side: Side,
) -> (RequestReport, Vec<String>, usize) {
    let said = "Set a kitchen timer for 4 minutes";
    run_with(said, ahead, LetterMode::Off, looks, side).await
}

async fn run_with(
    said: &str,
    ahead: usize,
    enough: LetterMode,
    looks: Vec<Value>,
    side: Side,
) -> (RequestReport, Vec<String>, usize) {
    let mock = MockExecutor::from_state(MockState {
        running: vec!["Kitchen Clock".into()],
        windows: vec![MockWindow {
            app: "Kitchen Clock".into(),
            title: "Clock".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["Kitchen Clock".into()]),
        ui_tree: Some(format!(
            "{FORM}\n e5 CheckBox \"Again tomorrow\" =\"0\" @100,500,160,24"
        )),
        ..MockState::default()
    });
    mock.set_args_hook(Arc::new(move |name: &str, a: &Value, s: &mut MockState| {
        let tree = s.ui_tree.clone().unwrap_or_default();
        s.ui_tree = Some(match (name, a["ref"].as_str()) {
            ("ui_click", Some("e1")) => tree.replace("\"Countdown\"", "\"Countdown\" =\"1\""),
            ("ui_type", _) => {
                let tree = tree.replace("\"How long\"", "\"How long\" =\"4\"");
                match side {
                    Side::Nothing => tree,
                    Side::Gone => tree.replace("\"Start\"", "\"Begin\""),
                    Side::Message => {
                        format!("{tree}\n e8 StaticText \"Too short\" @100,440,90,40")
                    }
                    Side::Ticked => {
                        tree.replace("\"Again tomorrow\" =\"0\"", "\"Again tomorrow\" =\"1\"")
                    }
                }
            }
            ("ui_click", Some("e3")) => format!("{tree}\n e7 StaticText \"3:59\" @100,400,90,40"),
            _ => tree,
        });
    }));
    let llm = MockOpenAi::start().await;
    llm.push(MockReply::ToolCalls(vec![(
        "ui_click".into(),
        json!({"ref": "e1"}),
    )]));
    for l in looks {
        llm.push(MockReply::Text(l.to_string()));
    }
    let mut cfg = Config::default();
    cfg.planner.host.base_url = llm.base_url();
    cfg.planner.host.timeout_ms = 3000;
    cfg.telemetry.enabled = false;
    cfg.executor.call_timeout_ms = 3000;
    cfg.perception.settle_ms = 10;
    cfg.perception.start_wait_ms = 10;
    cfg.perception.settle_cap_ms = 50;
    let mut a = Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock.clone()),
            confirmer: Arc::new(FixedConfirmer(Answer::No)),
            installed_override: mock.state().installed,
            previous_installed: None,
        },
    )
    .await
    .unwrap();
    a.set_finish_requests(true);
    a.set_steps_ahead(ahead);
    a.set_letters(Letters {
        enough,
        ..Letters::default()
    });
    // With the rules on, the sentence over a form is on too, as in the build.
    a.set_parts(enough != LetterMode::Off);
    let r = a.handle(Transcript::from_text(said)).await;
    let acts = mock
        .calls()
        .into_iter()
        .filter(|c| ["ui_click", "ui_type"].contains(&c.name.as_str()))
        .map(|c| format!("{} {}", c.name, c.arguments["ref"].as_str().unwrap_or("")))
        .collect();
    let looks = llm
        .requests()
        .iter()
        .filter(|r| {
            r["messages"][0]["content"]
                .as_str()
                .unwrap_or("")
                .contains("one step at a time")
        })
        .count();
    (r, acts, looks)
}

fn look_then(left: &str, next: &str, on: usize, text: &str, then: Value) -> Value {
    let mut v = look(left, next, on, text);
    v["then"] = then;
    v
}

#[tokio::test]
async fn a_step_named_beforehand_runs_without_another_look_and_one_look_ends_it() {
    let start = json!([{"next": "click", "on": 3, "text": ""}]);
    let looks = vec![
        look_then("the minutes, then start", "type", 2, "4", start),
        look_then("", "none", 0, "", json!([])),
    ];
    let (r, acts, n) = run_ahead(2, looks, Side::Nothing).await;
    assert_eq!(
        acts,
        ["ui_click e1", "ui_type e2", "ui_click e3"],
        "{}",
        r.render()
    );
    assert_eq!(n, 2, "{:?}", r.looks);
    assert!(r.rules.iter().any(|x| x == "finish.ahead"));
}

#[tokio::test]
async fn a_step_whose_control_is_gone_is_looked_at_again() {
    let start = json!([{"next": "click", "on": 3, "text": ""}]);
    let looks = vec![
        look_then("the minutes, then start", "type", 2, "4", start),
        look_then("", "none", 0, "", json!([])),
    ];
    let (r, acts, n) = run_ahead(2, looks, Side::Gone).await;
    assert_eq!(acts, ["ui_click e1", "ui_type e2"], "{}", r.render());
    assert_eq!(n, 2);
    assert!(!r.rules.iter().any(|x| x == "finish.ahead"));
}

/// The start button is where it was, but the page has something to say: it is read first. And a
/// switch that went on by itself is not turned off again.
#[tokio::test]
async fn what_else_changed_is_looked_at_before_a_step_named_beforehand() {
    for (side, on) in [(Side::Message, 3), (Side::Ticked, 5)] {
        let then = json!([{"next": "click", "on": on, "text": ""}]);
        let looks = vec![
            look_then("the minutes, then the rest", "type", 2, "4", then),
            look_then("", "none", 0, "", json!([])),
        ];
        let (r, acts, n) = run_ahead(2, looks, side).await;
        assert_eq!(acts, ["ui_click e1", "ui_type e2"], "{}", r.render());
        assert_eq!(n, 2);
    }
}

#[tokio::test]
async fn a_delete_named_beforehand_does_not_run_and_off_nothing_is_taken_from_it() {
    let delete = json!([{"next": "click", "on": 4, "text": ""}]);
    let looks = || {
        vec![
            look_then("the minutes", "type", 2, "4", delete.clone()),
            look_then("", "none", 0, "", json!([])),
        ]
    };
    for ahead in [2, 0] {
        let (r, acts, _) = run_ahead(ahead, looks(), Side::Nothing).await;
        assert_eq!(acts, ["ui_click e1", "ui_type e2"], "{}", r.render());
    }
}

#[tokio::test]
async fn the_look_after_the_one_missing_step_is_left_out_only_when_nothing_else_was_said() {
    let looks = || vec![look("start it", "click", 3, ""), look("", "none", 0, "")];
    let on = LetterMode::On;
    let one = run_with("Set the kitchen timer going", 0, on, looks(), Side::Nothing).await;
    assert_eq!(one.1, ["ui_click e1", "ui_click e3"], "{}", one.0.render());
    assert_eq!(one.2, 1, "{:?}", one.0.looks);
    // The look named the button and forgot the rest of what they said.
    let said = "Set the kitchen timer going, label it eggs, and make it loud";
    let more = run_with(said, 0, on, looks(), Side::Nothing).await;
    assert_eq!(more.2, 2, "{:?}", more.0.looks);
}

#[tokio::test]
async fn after_steps_named_beforehand_the_screen_is_always_looked_at() {
    let start = json!([{"next": "click", "on": 3, "text": ""}]);
    let looks = vec![
        look_then("type 4 into How long", "type", 2, "4", start),
        look_then("", "none", 0, "", json!([])),
    ];
    let said = "Set a kitchen timer for 4 minutes";
    let (r, acts, n) = run_with(said, 2, LetterMode::On, looks, Side::Nothing).await;
    assert_eq!(acts, ["ui_click e1", "ui_type e2", "ui_click e3"]);
    assert_eq!(n, 2, "{:?}", r.looks);
}

/// "Click zoom in" where the button is covered and the View menu has the same command.
async fn covered_button(
    by_the_menu: bool,
    menu: &'static [&'static str],
) -> (RequestReport, Vec<String>) {
    let mock = MockExecutor::from_state(MockState {
        running: vec!["Kitchen Clock".into()],
        windows: vec![MockWindow {
            app: "Kitchen Clock".into(),
            title: "Clock".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["Kitchen Clock".into()]),
        ui_tree: Some(
            "e1 Button \"Zoom In\" @10,40,9,9\n e2 Button \"Start\" @100,300,100,36".into(),
        ),
        ..MockState::default()
    });
    mock.set_delegate(Arc::new(move |name: &str, a: &Value| {
        let mut o = ToolOutcome::success("done");
        match name {
            "ui_click" => {
                return Some(ToolOutcome::failure(
                    ErrorCode::Failed,
                    "element e1 is covered by a window of Notes; look at the screen again",
                ))
            }
            "menu_list" => {
                let items = if a.get("path").is_some() {
                    menu
                } else {
                    &["View"][..]
                };
                o.data.insert("items".into(), json!(items));
            }
            "menu_select" => {}
            _ => return None,
        }
        Some(o)
    }));
    let llm = MockOpenAi::start().await;
    llm.set_fallback(|_| MockReply::ToolCalls(vec![("ui_click".into(), json!({"ref": "e1"}))]));
    let mut cfg = Config::default();
    cfg.planner.host.base_url = llm.base_url();
    cfg.planner.host.timeout_ms = 3000;
    cfg.telemetry.enabled = false;
    cfg.executor.call_timeout_ms = 3000;
    cfg.perception.settle_ms = 10;
    cfg.perception.start_wait_ms = 10;
    cfg.perception.settle_cap_ms = 50;
    let mut a = Agent::new(
        cfg,
        AgentOptions {
            platform: nf_core_types::Platform::MacOs,
            executor: ExecutorChoice::Mock(mock.clone()),
            confirmer: Arc::new(FixedConfirmer(Answer::No)),
            installed_override: mock.state().installed,
            previous_installed: None,
        },
    )
    .await
    .unwrap();
    a.set_finish_requests(true);
    a.set_by_the_menu(by_the_menu);
    let r = a.handle(Transcript::from_text("click on zoom in")).await;
    let acts = mock
        .calls()
        .into_iter()
        .filter(|c| ["ui_click", "menu_select"].contains(&c.name.as_str()))
        .map(|c| c.name)
        .collect();
    (r, acts)
}

#[tokio::test]
async fn a_covered_button_is_taken_from_the_menu_that_has_the_same_command() {
    let (r, acts) = covered_button(true, &["Zoom In", "Zoom Out"]).await;
    assert_eq!(acts, ["ui_click", "menu_select"], "{}", r.render());
    assert!(r.rules.iter().any(|x| x == "by_the_menu"));
    // No such command, or switched off: as before.
    for (on, menu) in [
        (true, &["Bigger"][..]),
        (false, &["Zoom In", "Zoom Out"][..]),
    ] {
        let (r, acts) = covered_button(on, menu).await;
        assert!(!acts.contains(&"menu_select".to_string()), "{}", r.render());
    }
}

/// A wall of videos of which two titles are in view; each scroll brings up the next row.
fn wall(top: usize) -> String {
    let mut t =
        String::from("e1 Window \"Clips\" @0,0,1400,800\n e2 WebArea \"Clips\" @0,100,1400,700");
    for (k, i) in (top..top + 2).enumerate() {
        let (x, n) = (100 + 600 * k, 10 * (k + 1));
        // The first one has the word in its title that the others are asked for by.
        let title = match i {
            1 => "Our video studio, a tour".to_string(),
            i => format!("Clip number {i} of the wall"),
        };
        t += &format!(
            "\n  e{n} Heading \"{title}\" @{x},400,500,24\n   e{} Link \"{title}\" @{x},400,500,24",
            n + 1
        );
    }
    t
}

/// What "said" presses on a page of videos of which each scroll shows the next of `screens`, and how often the model was asked.
async fn pressed(said: &str, screens: Vec<String>) -> (Option<String>, usize, String) {
    let state = MockState {
        running: vec!["Google Chrome".into()],
        windows: vec![MockWindow {
            app: "Google Chrome".into(),
            title: "Clips".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["Google Chrome".into()]),
        ui_tree: Some(screens[0].clone()),
        ..MockState::default()
    };
    let mock = MockExecutor::from_state(state);
    let at = std::sync::Mutex::new(0);
    mock.set_hook(Arc::new(move |name, _, state| {
        if name == "ui_scroll" {
            let mut t = at.lock().unwrap();
            *t = (*t + 1).min(screens.len() - 1);
            state.ui_tree = Some(screens[*t].clone());
        }
    }));
    let llm = MockOpenAi::start().await;
    for _ in 0..4 {
        llm.push(MockReply::Text(look("", "none", 0, "").to_string()));
    }
    let mut cfg = Config::default();
    cfg.planner.host.base_url = llm.base_url();
    cfg.telemetry.enabled = false;
    cfg.perception.settle_ms = 10;
    cfg.perception.start_wait_ms = 10;
    cfg.perception.settle_cap_ms = 50;
    let mut a = Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock.clone()),
            confirmer: Arc::new(FixedConfirmer(Answer::No)),
            installed_override: mock.state().installed,
            previous_installed: None,
        },
    )
    .await
    .unwrap();
    a.set_finish_requests(true);
    let r = a.handle(Transcript::from_text(said)).await;
    let on = r
        .calls
        .iter()
        .find(|c| c.tool == "ui_click")
        .and_then(|c| c.on.clone());
    (
        on,
        llm.requests().len(),
        format!("{:?} {}", r.rules, r.message),
    )
}

#[tokio::test]
async fn a_video_past_the_edge_is_counted_on() {
    for (said, want) in [
        (
            "click on the second video",
            Some("Clip number 2 of the wall"),
        ),
        (
            "I wanted to click at the third video.",
            Some("Clip number 3 of the wall"),
        ),
        ("open the sixth video", Some("Clip number 6 of the wall")),
        ("open the first video", Some("Our video studio, a tour")),
        // The wall ends with the eighth.
        ("open the twelfth video", None),
    ] {
        let (on, asked, why) = pressed(said, [1, 3, 5, 7].map(wall).to_vec()).await;
        assert_eq!(on.as_deref(), want, "{said}: {why}");
        // One press was all of it: no model is asked, before it or after.
        assert!(want.is_none() || asked == 0, "{said}: {asked} {why}");
    }
}

/// One result at the top, a shelf of small ones below it, then the next large one. Only the first title is in
/// view, and it is out of view when the shelf comes up. It is the first all the same.
#[tokio::test]
async fn the_one_above_a_shelf_counts_too() {
    let page = |titles: &[(&str, i32, i32)]| {
        let mut t = String::from(
            "e1 Window \"storm - Google Search\" @0,0,1400,800\n e2 WebArea \"storm - Google Search\" @0,100,1400,700",
        );
        for (k, (title, x, y)) in titles.iter().enumerate() {
            let n = 10 * (k + 1);
            t += &format!(
                "\n  e{n} Heading \"{title}\" @{x},{y},220,24\n   e{} Link \"{title}\" @{x},{y},220,24",
                n + 1
            );
        }
        t
    };
    let screens = vec![
        page(&[("Living on a lighthouse", 700, 230)]),
        page(&[
            ("Giant waves", 100, 380),
            ("Most dangerous", 340, 380),
            ("At the top", 580, 380),
            ("Stormy seas", 820, 380),
            ("Top five waves", 700, 560),
        ]),
    ];
    for (said, want) in [
        ("open the first link", "Living on a lighthouse"),
        ("open the second link", "Giant waves"),
        ("Uh, open the third link.", "Most dangerous"),
        ("open the sixth link", "Top five waves"),
    ] {
        let (on, _, why) = pressed(said, screens.clone()).await;
        assert_eq!(on.as_deref(), Some(want), "{said}: {why}");
    }
    // One title to a screen: the second is reached before there are two in view.
    let one = ["Alone at sea", "The long night", "Morning"].map(|t| page(&[(t, 700, 300)]));
    let (on, _, why) = pressed("open the second link", one.to_vec()).await;
    assert_eq!(on.as_deref(), Some("The long night"), "{why}");
}

/// The page was busy and did not take the first scrolls: it is tried twice more, then it is said.
#[tokio::test]
async fn a_scroll_that_did_not_take_is_tried_again() {
    for (fails, tries, right) in [(0, 1, true), (2, 3, true), (9, 3, false)] {
        let mock = MockExecutor::from_state(MockState {
            running: vec!["Google Chrome".into()],
            windows: vec![MockWindow {
                app: "Google Chrome".into(),
                title: "Clips".into(),
                focused: true,
                ..MockWindow::default()
            }],
            installed: Some(vec!["Google Chrome".into()]),
            ui_tree: Some(wall(1)),
            ..MockState::default()
        });
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let n = count.clone();
        mock.set_delegate(Arc::new(move |name: &str, _: &Value| {
            (name == "ui_scroll").then(|| {
                let k = n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let mut o = ToolOutcome::success("scrolled");
                o.data.insert("scroll_moved".into(), json!(k >= fails));
                o
            })
        }));
        let llm = MockOpenAi::start().await;
        let mut cfg = Config::default();
        cfg.planner.host.base_url = llm.base_url();
        cfg.telemetry.enabled = false;
        let mut a = Agent::new(
            cfg,
            AgentOptions {
                platform: test_platform(),
                executor: ExecutorChoice::Mock(mock.clone()),
                confirmer: Arc::new(FixedConfirmer(Answer::No)),
                installed_override: mock.state().installed,
                previous_installed: None,
            },
        )
        .await
        .unwrap();
        a.set_finish_requests(true);
        let r = a.handle(Transcript::from_text("scroll down")).await;
        let made = count.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(made, tries, "{fails}: {:?} {}", r.rules, r.message);
        assert_eq!(r.calls[0].ok, Some(right), "{fails}: {}", r.message);
    }
}
