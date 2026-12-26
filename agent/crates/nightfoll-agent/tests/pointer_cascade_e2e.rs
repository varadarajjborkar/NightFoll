//! The pointer self-resolution cascade end to end (`docs/design/pointer-precision.md` section 2b)
//! against the mock executor, a mock planner and a mock grounder: an unsure point is resolved
//! from what the machine holds before the user is asked, on every route that points, and a
//! question that remains names the candidates. Nothing here touches the real machine.

use base64::Engine;
use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{
    test_platform, MockConfig, MockExecutor, MockOpenAi, MockReply, MockScreen, MockState,
    MockWindow,
};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport, Route};
use serde_json::{json, Value};
use std::sync::Arc;

/// A 1000x800 capture placed at (100, 50), half a point per pixel: a grounder answer (gx, gy) in
/// 0..1000 lands on screen at (100 + gx / 2, 50 + gy * 0.4).
fn screen() -> MockScreen {
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(1000, 800)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    MockScreen {
        image_b64: base64::engine::general_purpose::STANDARD.encode(png.into_inner()),
        mime: "image/png".into(),
        width: 1000,
        height: 800,
        origin_x: 100.0,
        origin_y: 50.0,
        screen_per_pixel: 0.5,
    }
}

fn mock(tree: &str) -> MockExecutor {
    let m = MockExecutor::with_config(MockConfig {
        screen: Some(screen()),
        ..MockConfig::default()
    });
    m.with_state(|s| {
        *s = MockState {
            running: vec!["Safari".into(), "Finder".into()],
            windows: vec![MockWindow {
                app: "Safari".into(),
                title: "Main".into(),
                focused: true,
                ..MockWindow::default()
            }],
            installed: Some(vec!["Safari".into(), "Finder".into()]),
            ui_tree: Some(tree.into()),
            ..MockState::default()
        }
    });
    m
}

async fn agent(mock: MockExecutor, planner: &MockOpenAi, grounder: &MockOpenAi) -> Agent {
    agent_with(mock, planner, grounder, |_| {}).await
}

async fn agent_with(
    mock: MockExecutor,
    planner: &MockOpenAi,
    grounder: &MockOpenAi,
    change: impl FnOnce(&mut Config),
) -> Agent {
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.board.drag = false;
    cfg.planner.host.timeout_ms = 3000;
    cfg.planner.host.base_url = planner.base_url();
    cfg.grounder.host.timeout_ms = 3000;
    cfg.grounder.host.base_url = grounder.base_url();
    cfg.executor.call_timeout_ms = 3000;
    cfg.safety.floor.click_pacing_ms = 0;
    cfg.perception.poll_ms = 5;
    cfg.perception.start_wait_ms = 20;
    cfg.perception.settle_ms = 20;
    cfg.perception.settle_cap_ms = 100;
    cfg.fastpath.enabled = false;
    cfg.perception.direct_click = false;
    change(&mut cfg);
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

/// A grounder reply whose digit tokens each had probability `p`.
fn sure_of_digits(x: u32, y: u32, p: f64) -> MockReply {
    let lp = p.ln();
    let mut toks = vec![json!({"token": "{\"", "logprob": 0.0})];
    for d in format!("{x}{y}").chars() {
        toks.push(json!({"token": d.to_string(), "logprob": lp}));
    }
    MockReply::Json(json!({"choices": [{
        "message": {"role": "assistant", "content": format!(r#"{{"x":{x},"y":{y}}}"#)},
        "finish_reason": "stop",
        "logprobs": {"content": toks}}]}))
}

/// The grounder is unsure of its first answer (500, 250), which lands on screen at 350,150, and
/// every zoomed crop after it answers the middle of the crop: all of them agree on the first
/// point, so the vote resolves it.
fn unsure_then_agreeing(g: &MockOpenAi) {
    g.push(sure_of_digits(500, 250, 0.2));
    g.set_fallback(|_: &Value| MockReply::Text(r#"{"x":500,"y":500}"#.into()));
}

/// The first answer is unsure and every crop answers somewhere else: no vote.
fn unsure_then_scattered(g: &MockOpenAi) {
    g.push(sure_of_digits(500, 250, 0.2));
    let n = std::sync::atomic::AtomicU32::new(0);
    g.set_fallback(move |_: &Value| {
        let k = n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        MockReply::Text(format!(r#"{{"x":{},"y":{}}}"#, 100 + 130 * k, 80 + 90 * k))
    });
}

fn plan(p: &MockOpenAi, tool: &str, args: Value) {
    p.push(MockReply::ToolCalls(vec![(tool.into(), args)]));
}

fn clicks(m: &MockExecutor) -> Vec<String> {
    m.state().gestures
}

async fn say(a: &Agent, text: &str) -> RequestReport {
    a.handle(Transcript::from_text(text)).await
}

const PLAIN: &str = "e1 Button \"Reload\" @0,0,20,20";

/// Two Docs links, so the tree alone cannot choose, and a label inside the first that does not
/// fit, so no element confirms the point (350,150) at once. Only the vote's point decides.
const TWINS: &str = "e1 Link \"Docs\" @300,100,100,100\n e2 StaticText \"Pro\" @340,140,20,20\n e3 Link \"Docs\" @700,600,60,20";

#[tokio::test]
async fn an_unsure_point_on_the_planner_ref_route_goes_through_the_cascade() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    unsure_then_scattered(&g);
    plan(&p, "ui_click", json!({"ref": "screen:the Docs link"}));
    let m = mock(PLAIN);
    let a = agent(m.clone(), &p, &g).await;
    let r = say(&a, "click the Docs link").await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert!(clicks(&m).is_empty());
    // the first pass and two crops of the vote (the third could not change it: the crops gave no
    // point, so three of four can no longer agree), then a question a person can answer
    assert_eq!(g.requests().len(), 3);
    assert!(
        r.message.contains("could not tell which one"),
        "{}",
        r.message
    );
    assert!(!r.message.contains("spot"), "{}", r.message);
}

#[tokio::test]
async fn the_vote_resolves_an_unsure_point_on_the_screen_target_route() {
    let g = MockOpenAi::start().await;
    unsure_then_agreeing(&g);
    let p = MockOpenAi::start().await;
    let m = mock(TWINS);
    let a = agent(m.clone(), &p, &g).await;
    let (r, got) = a.click_target("click on the Docs link").await;
    assert!(r.succeeded(), "{}", r.render());
    assert!(got.is_some());
    assert_eq!(clicks(&m), ["click 350,150 mods= hold=0"]);
    assert_eq!(r.pointer[0].check.as_deref(), Some("cascade:vote"));
}

#[tokio::test]
async fn a_planner_guess_of_coordinates_reaches_the_cascade_too() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    unsure_then_scattered(&g);
    plan(&p, "ui_click", json!({"x": 12, "y": 34}));
    let m = mock(PLAIN);
    let a = agent(m.clone(), &p, &g).await;
    let r = say(&a, "click the Docs link").await;
    // never at the guess: the guess became a description and the cascade took it from there
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert!(clicks(&m).is_empty());
    assert_eq!(g.requests().len(), 3);
    assert!(
        r.message.contains("could not tell which one"),
        "{}",
        r.message
    );
}

#[tokio::test]
async fn the_tree_resolves_an_unsure_point_with_no_vote_and_clicks_the_element_centre() {
    let g = MockOpenAi::start().await;
    g.push(sure_of_digits(500, 250, 0.2));
    let p = MockOpenAi::start().await;
    // the Docs link lies next to the point (350,150), not under it
    let m = mock("e1 Link \"Docs\" @380,130,60,20\n e2 Button \"Reload\" @0,0,20,20");
    let a = agent(m.clone(), &p, &g).await;
    let (r, _) = a.click_target("click on the Docs link").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(clicks(&m), ["click 410,140 mods= hold=0"]);
    assert_eq!(r.pointer[0].check.as_deref(), Some("cascade:ax"));
    assert_eq!(g.requests().len(), 1, "no model call beyond the first pass");
}

#[tokio::test]
async fn nothing_resolved_asks_a_specific_choice_and_never_where() {
    let g = MockOpenAi::start().await;
    unsure_then_scattered(&g);
    let p = MockOpenAi::start().await;
    // two Docs links: the tree cannot choose, and the vote is split
    let m = mock("e1 Link \"Docs\" @380,130,60,20\n e2 Link \"Docs\" @700,600,60,20");
    let a = agent(m.clone(), &p, &g).await;
    let (r, got) = a.click_target("click on the Docs link").await;
    assert!(got.is_none(), "{}", r.render());
    assert!(clicks(&m).is_empty());
    assert!(
        r.message.to_lowercase().contains("do you mean"),
        "{}",
        r.message
    );
    assert!(r.message.contains("Docs"), "{}", r.message);
    assert!(r.message.contains(" or "), "{}", r.message);
    assert!(
        !r.message.to_lowercase().contains("where it is"),
        "{}",
        r.message
    );
}

#[tokio::test]
async fn a_risky_request_still_asks_after_the_cascade_resolved_it() {
    let g = MockOpenAi::start().await;
    g.push(sure_of_digits(500, 250, 0.2));
    let p = MockOpenAi::start().await;
    let m = mock("e1 Button \"Send\" @380,130,60,20");
    let a = agent(m.clone(), &p, &g).await;
    let (r, got) = a.click_target("click the Send button").await;
    assert!(got.is_none(), "{}", r.render());
    assert!(clicks(&m).is_empty());
    assert!(r.message.contains("Send"), "{}", r.message);
    assert!(r.message.contains("cannot be undone"), "{}", r.message);
}

#[tokio::test]
async fn with_the_cascade_off_an_unsure_point_asks_at_once() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    unsure_then_agreeing(&g);
    plan(&p, "ui_click", json!({"ref": "screen:the Docs link"}));
    let m = mock(PLAIN);
    let a = agent_off(m.clone(), &p, &g).await;
    let r = say(&a, "click the Docs link").await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert!(clicks(&m).is_empty());
    assert_eq!(g.requests().len(), 1);
}

async fn agent_off(mock: MockExecutor, planner: &MockOpenAi, grounder: &MockOpenAi) -> Agent {
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.board.drag = false;
    cfg.planner.host.base_url = planner.base_url();
    cfg.planner.host.timeout_ms = 3000;
    cfg.grounder.host.base_url = grounder.base_url();
    cfg.grounder.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 3000;
    cfg.safety.floor.click_pacing_ms = 0;
    cfg.perception.poll_ms = 5;
    cfg.perception.start_wait_ms = 20;
    cfg.perception.settle_ms = 20;
    cfg.perception.settle_cap_ms = 100;
    cfg.fastpath.enabled = false;
    cfg.perception.direct_click = false;
    cfg.pointer.cascade = false;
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

/// The part round 350,150 (half of each side of the capture) with four pixels for a point.
fn sharp_part() -> MockScreen {
    MockScreen {
        origin_x: 225.0,
        origin_y: 50.0,
        screen_per_pixel: 0.25,
        ..screen()
    }
}

/// An agent that takes the sharp look in place of the vote.
async fn sharp_agent(g: &MockOpenAi, p: &MockOpenAi) -> (Agent, MockExecutor) {
    let m = MockExecutor::with_config(MockConfig {
        screen: Some(screen()),
        report_region: true,
        sharp_screen: Some(sharp_part()),
        ..MockConfig::default()
    });
    // The other link is in view as well, or elimination would settle it.
    let tree = TWINS.replace("@700,600", "@500,380");
    m.with_state(|s| *s = mock(&tree).state());
    (
        agent_with(m.clone(), p, g, |c| c.pointer.sharp = true).await,
        m,
    )
}

#[tokio::test]
async fn a_sharp_look_that_agrees_and_is_sure_settles_the_point_at_its_own_scale() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    g.push(sure_of_digits(500, 250, 0.2));
    g.push(sure_of_digits(560, 500, 0.9));
    let (a, m) = sharp_agent(&g, &p).await;
    let (r, got) = a.click_target("click on the Docs link").await;
    assert!(r.succeeded(), "{}", r.render());
    assert!(got.is_some());
    // 560 of 1000 in a part 250 points wide that begins at 225
    assert_eq!(clicks(&m), ["click 365,150 mods= hold=0"]);
    assert_eq!(r.pointer[0].check.as_deref(), Some("cascade:sharp"));
    assert_eq!(g.requests().len(), 2, "one look, no vote");
    let part = m
        .calls()
        .into_iter()
        .find(|c| c.name == "screen_sharp")
        .unwrap()
        .arguments;
    assert_eq!(part, json!({"x": 225.0, "y": 50.0, "w": 250.0, "h": 200.0}));
    // The first look is the capture it always was.
    let first = m
        .calls()
        .into_iter()
        .find(|c| c.name == "screen_capture")
        .unwrap()
        .arguments;
    assert_eq!(first, json!({"target": "screen", "max_side": 2048}));
}

#[tokio::test]
async fn a_sharp_look_that_is_unsure_or_far_off_is_a_question() {
    for second in [
        sure_of_digits(500, 500, 0.4),
        sure_of_digits(900, 900, 0.95),
    ] {
        let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
        g.push(sure_of_digits(500, 250, 0.2));
        g.push(second);
        let (a, m) = sharp_agent(&g, &p).await;
        let (r, got) = a.click_target("click on the Docs link").await;
        assert!(got.is_none(), "{}", r.render());
        assert!(clicks(&m).is_empty());
        assert_eq!(g.requests().len(), 2);
    }
}

#[tokio::test]
async fn an_executor_without_the_sharp_look_leads_to_the_question() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    g.push(sure_of_digits(500, 250, 0.2));
    let m = mock(TWINS);
    let a = agent_with(m.clone(), &p, &g, |c| c.pointer.sharp = true).await;
    let (r, got) = a.click_target("click on the Docs link").await;
    assert!(got.is_none(), "{}", r.render());
    assert!(clicks(&m).is_empty());
}

/// "Stop" while the sharp look is under way: it ends at once, presses nothing and asks nothing.
#[tokio::test]
async fn a_stop_ends_the_sharp_look() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    g.push(sure_of_digits(500, 250, 0.2));
    g.push(sure_of_digits(560, 500, 0.9));
    let (a, m) = sharp_agent(&g, &p).await;
    let (a, slow) = (Arc::new(a), Arc::new(g));
    let hub = a.cancel_hub();
    let look = slow.clone();
    let stop = tokio::spawn(async move {
        // At most this long: a look that never comes is a failed test and no endless one.
        let seen = |n: usize| {
            let look = look.clone();
            async move {
                for _ in 0..2000 {
                    if look.requests().len() >= n {
                        return;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(2)).await;
                }
                panic!("look {n} never came");
            }
        };
        seen(1).await;
        // Only the second look is slow.
        look.set_delay(std::time::Duration::from_millis(2500));
        seen(2).await;
        let at = std::time::Instant::now();
        hub.trigger();
        at
    });
    let (r, _) = a.click_target("click on the Docs link").await;
    let since = stop.await.unwrap().elapsed();
    assert!(since.as_millis() < 1000, "went on for {since:?}");
    assert!(clicks(&m).is_empty(), "{}", r.render());
    assert!(r.reply.is_none(), "{}", r.render());
}

/// A window whose accessibility knows nothing of its buttons, and what is read off it.
async fn reading_agent(g: &MockOpenAi, p: &MockOpenAi, on: bool) -> (Agent, MockExecutor) {
    let m = MockExecutor::with_config(MockConfig {
        screen: Some(screen()),
        seen_text: Some(vec![
            (
                "We use cookies. Reject all or not.".into(),
                [150, 100, 300, 16],
            ),
            ("Main".into(), [300, 60, 40, 16]),
            ("Reject all".into(), [400, 300, 80, 20]),
            ("Accept".into(), [500, 300, 60, 20]),
            ("Accept".into(), [500, 340, 60, 20]),
        ]),
        ..MockConfig::default()
    });
    m.with_state(|s| *s = mock("e1 Window \"Main\" @100,50,500,400").state());
    (
        agent_with(m.clone(), p, g, |c| c.pointer.read = on).await,
        m,
    )
}

#[tokio::test]
async fn a_name_read_off_the_screen_is_pressed_only_with_the_switch_and_only_when_it_is_one() {
    for (on, what, want) in [
        (true, "the Reject all button", "click 440,310 mods= hold=0"),
        // Off, and two of the same: the pointing model says where (500 and 250 of 1000).
        (false, "the Reject all button", "click 350,150 mods= hold=0"),
        (true, "the Accept button", "click 350,150 mods= hold=0"),
        // The title of the window says it too, and is no button.
        (true, "the Main button", "click 350,150 mods= hold=0"),
    ] {
        let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
        g.set_delay(std::time::Duration::from_millis(150));
        g.push(sure_of_digits(500, 250, 0.95));
        plan(&p, "ui_click", json!({"ref": format!("screen:{what}")}));
        let (a, m) = reading_agent(&g, &p, on).await;
        let r = say(&a, &format!("click on {what}")).await;
        assert_eq!(clicks(&m), [want], "{on} {what}: {}", r.render());
        let read = r.rules.iter().any(|x| x == "read_off_the_screen");
        assert_eq!(read, want.contains("440"));
        assert_eq!(m.calls().iter().any(|c| c.name == "screen_text"), on);
    }
}

/// The click the screen route makes itself ("click Reject all", no `screen:` ref of the planner)
/// reads the picture too: before this, the reader was only asked for the planner's refs.
#[tokio::test]
async fn the_screen_route_reads_the_name_off_the_picture_with_the_switch() {
    for (on, what, want) in [
        (true, "the Reject all button", "click 440,310 mods= hold=0"),
        (false, "the Reject all button", "click 350,150 mods= hold=0"),
        (true, "the Accept button", "click 350,150 mods= hold=0"),
    ] {
        let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
        g.set_delay(std::time::Duration::from_millis(150));
        g.push(sure_of_digits(500, 250, 0.95));
        let (a, m) = reading_agent(&g, &p, on).await;
        let (r, _) = a.click_target(&format!("click on {what}")).await;
        assert_eq!(clicks(&m), [want], "{on} {what}: {}", r.render());
        assert_eq!(
            r.rules.iter().any(|x| x == "read_off_the_screen"),
            want.contains("440")
        );
    }
}

/// A name that accessibility does not know but the picture shows is pointed at with the switch,
/// and not refused as absent; without it, or when the picture lacks it too, it is said absent.
#[tokio::test]
async fn a_name_only_in_the_picture_is_not_called_absent_with_the_switch() {
    for (on, said, want) in [
        (true, "Reject all", Some("click 440,310 mods= hold=0")),
        (false, "Reject all", None),
        (true, "Delete everything", None),
    ] {
        let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
        g.set_delay(std::time::Duration::from_millis(150));
        g.push(sure_of_digits(500, 250, 0.95));
        plan(&p, "ui_click", json!({"ref": "e2"}));
        let m = MockExecutor::with_config(MockConfig {
            screen: Some(screen()),
            seen_text: Some(vec![
                ("Reject all".into(), [400, 300, 80, 20]),
                ("Accept".into(), [500, 300, 60, 20]),
            ]),
            ..MockConfig::default()
        });
        m.with_state(|s| {
            *s = mock(
                "e1 Window \"Main\" @100,50,500,400\n e2 Button \"Settings\" @120,80,60,20\n e3 Button \"Help\" @200,80,60,20\n e4 Link \"Home\" @280,80,60,20\n e5 Button \"Search\" @360,80,60,20\n e6 Button \"Profile\" @440,80,60,20",
            )
            .state()
        });
        let a = agent_with(m.clone(), &p, &g, |c| c.pointer.read = on).await;
        let r = say(&a, &format!("click {said}")).await;
        let got = clicks(&m);
        match want {
            Some(w) => assert_eq!(got, [w], "{on} {said}: {}", r.render()),
            None => {
                assert!(got.is_empty(), "{on} {said}: {}", r.render());
                assert!(
                    r.reply.as_deref().unwrap_or("").contains("do not see"),
                    "{}",
                    r.render()
                );
            }
        }
    }
}

/// With the switch a press is looked for in the window alone, at its own scale; a drag is not.
#[tokio::test]
async fn a_press_looks_at_the_window_alone_when_switched_on() {
    for on in [true, false] {
        let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
        g.push(sure_of_digits(500, 250, 0.95));
        let m = MockExecutor::with_config(MockConfig {
            screen: Some(screen()),
            sharp_screen: Some(MockScreen {
                origin_x: 100.0,
                origin_y: 50.0,
                screen_per_pixel: 0.25,
                ..screen()
            }),
            ..MockConfig::default()
        });
        let tree = "e1 Window \"Main\" @100,50,250,200\n e2 Button \"Else\" @110,60,20,20";
        m.with_state(|s| *s = mock(tree).state());
        let a = agent_with(m.clone(), &p, &g, |c| c.pointer.window = on).await;
        plan(&p, "ui_click", json!({"ref": "screen:the round thing"}));
        let r = say(&a, "press the round thing").await;
        // 500 and 250 of 1000: of a window of 250 by 200 points, or of the screen of 500 by 400.
        let want = if on { "click 225,100" } else { "click 350,150" };
        assert_eq!(
            clicks(&m),
            [format!("{want} mods= hold=0")],
            "{}",
            r.render()
        );
        let part = m.calls().into_iter().find(|c| c.name == "screen_sharp");
        assert_eq!(part.is_some(), on);
        if let Some(c) = part {
            assert_eq!(c.arguments, json!({"x": 100, "y": 50, "w": 250, "h": 200}));
        }
    }
}
