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
    // point, so three of four can no longer agree), then a question that names the spot
    assert_eq!(g.requests().len(), 3);
    assert!(
        r.message.to_lowercase().contains("do you mean"),
        "{}",
        r.message
    );
    assert!(r.message.contains("the spot I found"), "{}", r.message);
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
        r.message.to_lowercase().contains("do you mean"),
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
