//! `screen:<description>` refs through the agent against the mock executor, a mock planner that
//! emits them and a mock grounder that answers by role. Nothing here touches the real machine.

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

/// A 1000x800 capture placed at (100, 50) on the screen, half a point per pixel: a grounder
/// answer (gx, gy) in 0..1000 lands on screen at (100 + gx / 2, 50 + gy * 0.4).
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

fn state(tree: &str) -> MockState {
    MockState {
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
}

const PLAIN_TREE: &str = "e1 Button \"Reload\" @0,0,20,20";

fn mock(with_screen: bool, tree: &str) -> MockExecutor {
    let m = MockExecutor::with_config(MockConfig {
        screen: with_screen.then(screen),
        ..MockConfig::default()
    });
    m.with_state(|s| *s = state(tree));
    m
}

async fn agent(mock: MockExecutor, planner: &MockOpenAi, grounder: &MockOpenAi) -> Agent {
    agent_cfg(mock, planner, grounder, |c| {
        c.pointer.guard_planner_points = false;
        c.pointer.verify = false;
    })
    .await
}

/// The same agent with the pointer policy of the product (guard and second pass on) unless
/// `tune` changes it.
async fn agent_cfg(
    mock: MockExecutor,
    planner: &MockOpenAi,
    grounder: &MockOpenAi,
    tune: impl FnOnce(&mut Config),
) -> Agent {
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    // these tests are about the planner's pointer tools; "drag X to Y" has its own route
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
    tune(&mut cfg);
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

async fn say(a: &Agent, text: &str) -> RequestReport {
    a.handle(Transcript::from_text(text)).await
}

/// The instruction text of grounder request `i`.
fn asked(g: &MockOpenAi, i: usize) -> String {
    let body = &g.requests()[i];
    let parts = body["messages"][0]["content"].as_array().unwrap();
    parts
        .iter()
        .filter_map(|p| p["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A grounder that answers by the role named in the instruction: the drag start at (300, 500),
/// the drag end at (700, 500), a scroll area at (500, 250), a hover target at (900, 100), the
/// text start at (200, 100) and the text end at (800, 100); any other instruction gets no point.
fn role_grounder(g: &MockOpenAi) {
    g.set_fallback(|body: &Value| {
        let t = body["messages"][0]["content"]
            .as_array()
            .map(|p| {
                p.iter()
                    .filter_map(|x| x["text"].as_str())
                    .collect::<String>()
            })
            .unwrap_or_default();
        let at = |x: u32, y: u32| MockReply::Text(format!(r#"{{"x":{x},"y":{y}}}"#));
        if t.contains("Start point of the drag: the start of the first paragraph") {
            at(200, 100)
        } else if t.contains("End point of the drag: the end of the first paragraph") {
            at(800, 100)
        } else if t.contains("Start point of the drag:") {
            at(300, 500)
        } else if t.contains("End point of the drag:") {
            at(700, 500)
        } else if t.contains("Scroll area:") {
            at(500, 250)
        } else if t.contains("Hover target:") {
            at(900, 100)
        } else {
            MockReply::Text("I cannot see that.".into())
        }
    });
}

fn plan(p: &MockOpenAi, tool: &str, args: Value) {
    p.push(MockReply::ToolCalls(vec![(tool.into(), args)]));
}

fn captures(m: &MockExecutor) -> usize {
    m.calls()
        .iter()
        .filter(|c| c.name == "screen_capture")
        .count()
}

/// No call that reached the executor carries a `screen:` ref.
fn no_screen_ref_reached_the_executor(m: &MockExecutor) {
    for c in m.calls() {
        assert!(
            !c.arguments.to_string().to_lowercase().contains("screen:"),
            "{} {}",
            c.name,
            c.arguments
        );
    }
}

#[tokio::test]
async fn a_slider_is_dragged_between_two_grounded_points_on_one_capture() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    role_grounder(&g);
    let desc = "screen:the volume slider knob to 75";
    plan(&p, "ui_drag", json!({"from_ref": desc, "to_ref": desc}));
    let m = mock(true, PLAIN_TREE);
    let a = agent(m.clone(), &p, &g).await;
    let r = say(&a, "drag the volume slider knob to 75").await;
    assert_eq!(r.route, Route::Planner, "{}", r.render());
    // start (300,500) -> (250,250); end (700,500) -> (450,250)
    assert_eq!(
        m.state().gestures,
        ["drag left 250,250 -> 450,250 via=0 mods="]
    );
    assert_eq!(captures(&m), 1, "one capture serves both ends");
    assert_eq!(g.requests().len(), 2);
    assert!(asked(&g, 0).ends_with("Start point of the drag: the volume slider knob to 75"));
    assert!(asked(&g, 1).ends_with("End point of the drag: the volume slider knob to 75"));
    assert!(asked(&g, 0).contains("Localize an element on the GUI image"));
    no_screen_ref_reached_the_executor(&m);
    let sent = m.calls().into_iter().find(|c| c.name == "ui_drag").unwrap();
    assert_eq!(
        sent.arguments,
        json!({"from_x": 250.0, "from_y": 250.0, "to_x": 450.0, "to_y": 250.0})
    );
    // the log: ref, role, point and source of each end
    let got: Vec<_> = r
        .pointer
        .iter()
        .map(|x| (x.role.as_str(), x.point, x.source.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("drag_start", Some((250, 250)), "grounder"),
            ("drag_end", Some((450, 250)), "grounder")
        ]
    );
    assert_eq!(r.pointer[0].reference, desc);
    let line = serde_json::to_value(&r).unwrap();
    assert_eq!(line["pointer"][1]["ref"], desc);
    assert_eq!(line["pointer"][1]["source"], "grounder");
}

#[tokio::test]
async fn text_is_selected_by_a_drag_with_two_descriptions_and_keeps_its_modifiers() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    role_grounder(&g);
    plan(
        &p,
        "ui_drag",
        json!({
            "from_ref": "screen:the start of the first paragraph",
            "to_ref": "screen:the end of the first paragraph",
            "modifiers": ["shift"],
            "duration_ms": 600
        }),
    );
    let m = mock(true, PLAIN_TREE);
    let a = agent(m.clone(), &p, &g).await;
    let r = say(&a, "highlight the first paragraph with the mouse").await;
    assert_eq!(r.route, Route::Planner, "{}", r.render());
    // (200,100) -> (200,90); (800,100) -> (500,90)
    assert_eq!(
        m.state().gestures,
        ["drag left 200,90 -> 500,90 via=0 mods=shift"]
    );
    let sent = m.calls().into_iter().find(|c| c.name == "ui_drag").unwrap();
    assert_eq!(sent.arguments["duration_ms"], 600);
    assert_eq!(sent.arguments["modifiers"], json!(["shift"]));
    no_screen_ref_reached_the_executor(&m);
}

#[tokio::test]
async fn a_list_is_scrolled_at_the_grounded_area() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    role_grounder(&g);
    plan(
        &p,
        "ui_scroll",
        json!({"ref": "screen:the comments section", "dy": 5}),
    );
    let m = mock(true, PLAIN_TREE);
    let a = agent(m.clone(), &p, &g).await;
    let r = say(&a, "scroll down the comments section a bit").await;
    assert_eq!(r.route, Route::Planner, "{}", r.render());
    assert!(asked(&g, 0).ends_with("Scroll area: the comments section"));
    // (500,250) -> (350,150)
    assert_eq!(m.state().gestures, ["scroll at=Some((350, 150))"]);
    let sent = m
        .calls()
        .into_iter()
        .find(|c| c.name == "ui_scroll")
        .unwrap();
    assert_eq!(sent.arguments, json!({"x": 350.0, "y": 150.0, "dy": 5}));
    assert_eq!(r.pointer[0].role, "scroll_area");
}

#[tokio::test]
async fn a_menu_is_hovered_at_the_grounded_target_and_keeps_hold_ms() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    role_grounder(&g);
    plan(
        &p,
        "ui_move",
        json!({"ref": "screen:the profile icon", "hold_ms": 1500}),
    );
    let m = mock(true, PLAIN_TREE);
    let a = agent(m.clone(), &p, &g).await;
    let r = say(&a, "hover over the profile icon for a moment").await;
    assert_eq!(r.route, Route::Planner, "{}", r.render());
    assert!(asked(&g, 0).ends_with("Hover target: the profile icon"));
    // (900,100) -> (550,90)
    assert_eq!(m.state().gestures, ["move 550,90 mods="]);
    let sent = m.calls().into_iter().find(|c| c.name == "ui_move").unwrap();
    assert_eq!(
        sent.arguments,
        json!({"x": 550.0, "y": 90.0, "hold_ms": 1500})
    );
}

#[tokio::test]
async fn a_click_ref_is_grounded_with_the_plain_instruction_and_keeps_modifiers() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    g.push(MockReply::Text(r#"{"x":500,"y":250}"#.into()));
    plan(
        &p,
        "ui_click",
        json!({"ref": "screen:the pricing page link", "modifiers": ["cmd"]}),
    );
    let m = mock(true, PLAIN_TREE);
    let a = agent(m.clone(), &p, &g).await;
    let r = say(&a, "open the pricing page link in a new tab").await;
    assert_eq!(r.route, Route::Planner, "{}", r.render());
    assert!(asked(&g, 0).ends_with("Your target is:\nthe pricing page link"));
    assert_eq!(m.state().gestures, ["click 350,150 mods=cmd hold=0"]);
}

#[tokio::test]
async fn an_element_that_fits_is_used_instead_of_the_grounder() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    plan(
        &p,
        "ui_click",
        json!({"ref": "screen:the Docs link", "modifiers": ["cmd"]}),
    );
    let m = mock(
        true,
        "e1 Button \"Reload\" @0,0,20,20\n e3 Link \"Docs\" @100,200,60,20",
    );
    let a = agent(m.clone(), &p, &g).await;
    let r = say(&a, "open the docs link in a new tab").await;
    assert_eq!(r.route, Route::Planner, "{}", r.render());
    assert_eq!(g.requests().len(), 0, "no grounder call");
    assert_eq!(captures(&m), 0, "no capture");
    let sent = m
        .calls()
        .into_iter()
        .find(|c| c.name == "ui_click")
        .unwrap();
    assert_eq!(sent.arguments, json!({"ref": "e3", "modifiers": ["cmd"]}));
    assert_eq!(r.pointer.len(), 1);
    assert_eq!(r.pointer[0].source, "ax");
    assert_eq!(r.pointer[0].point, Some((130, 210)));
    assert_eq!(r.pointer[0].reference, "screen:the Docs link");
}

#[tokio::test]
async fn an_unresolved_ref_asks_a_question_and_calls_nothing() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    // the grounder answers with no point for any instruction
    g.set_fallback(|_| MockReply::Text("I cannot see that.".into()));
    let desc = "screen:the volume slider knob";
    plan(&p, "ui_drag", json!({"from_ref": desc, "to_ref": desc}));
    let m = mock(true, PLAIN_TREE);
    let a = agent(m.clone(), &p, &g).await;
    let r = say(&a, "drag the volume slider knob to the right").await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert!(
        r.message.contains("the volume slider knob"),
        "{}",
        r.message
    );
    assert!(r.message.ends_with('?'), "{}", r.message);
    assert_eq!(r.reply.as_deref(), Some(r.message.as_str()));
    assert!(m.calls().iter().all(|c| c.name != "ui_drag"));
    assert!(m.state().gestures.is_empty());
    no_screen_ref_reached_the_executor(&m);
    assert_eq!(r.pointer.len(), 1);
    assert_eq!(r.pointer[0].source, "unresolved");
    assert!(r.pointer[0].why.is_some());
    assert_eq!(p.requests().len(), 1, "no replan on a question");
}

#[tokio::test]
async fn no_capture_means_a_question_not_a_guess() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    role_grounder(&g);
    plan(
        &p,
        "ui_scroll",
        json!({"ref": "screen:the comments section", "dy": 5}),
    );
    let m = mock(false, PLAIN_TREE);
    let a = agent(m.clone(), &p, &g).await;
    let r = say(&a, "scroll down the comments section a bit").await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert_eq!(g.requests().len(), 0);
    assert!(m.calls().iter().all(|c| c.name != "ui_scroll"));
    assert_eq!(r.pointer[0].source, "unresolved");
}

#[tokio::test]
async fn one_unresolved_end_stops_the_whole_drag() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    g.push(MockReply::Text(r#"{"x":300,"y":500}"#.into()));
    g.push(MockReply::Text("nothing there".into()));
    plan(
        &p,
        "ui_drag",
        json!({"from_ref": "screen:the file", "to_ref": "screen:the trash"}),
    );
    let m = mock(true, PLAIN_TREE);
    let a = agent(m.clone(), &p, &g).await;
    let r = say(&a, "drag the file to the trash").await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert!(r.message.contains("the trash"), "{}", r.message);
    assert!(m.state().gestures.is_empty());
    let got: Vec<&str> = r.pointer.iter().map(|x| x.source.as_str()).collect();
    assert_eq!(got, ["grounder", "unresolved"]);
}

#[tokio::test]
async fn a_screen_ref_on_a_tool_that_cannot_use_it_asks_instead_of_running() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    plan(
        &p,
        "ui_type",
        json!({"ref": "screen:the search box", "text": "hello"}),
    );
    let m = mock(true, PLAIN_TREE);
    let a = agent(m.clone(), &p, &g).await;
    let r = say(&a, "fill the name field of this form with hello").await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert!(m.state().typed.is_empty());
    no_screen_ref_reached_the_executor(&m);
}

#[tokio::test]
async fn plain_coordinates_and_ui_tree_refs_take_the_old_path_without_a_capture() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    plan(&p, "ui_click", json!({"x": 40, "y": 60}));
    let m = mock(true, PLAIN_TREE);
    let a = agent(m.clone(), &p, &g).await;
    let r = say(&a, "click at 40 60").await;
    assert_eq!(r.route, Route::Planner, "{}", r.render());
    assert_eq!(m.state().gestures, ["click 40,60 mods= hold=0"]);
    assert_eq!(captures(&m), 0);
    assert_eq!(g.requests().len(), 0);
    assert!(r.pointer.is_empty());
}

#[tokio::test]
async fn a_name_written_where_a_ref_belongs_is_grounded_not_sent_to_the_executor() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    role_grounder(&g);
    plan(&p, "ui_move", json!({"ref": "the profile icon"}));
    let m = mock(true, PLAIN_TREE);
    let a = agent(m.clone(), &p, &g).await;
    let r = say(&a, "hover over the profile icon").await;
    assert_eq!(r.route, Route::Planner, "{}", r.render());
    assert!(asked(&g, 0).ends_with("Hover target: the profile icon"));
    assert_eq!(m.state().gestures, ["move 550,90 mods="]);
    assert_eq!(r.pointer[0].reference, "screen:the profile icon");
    let sent = m.calls().into_iter().find(|c| c.name == "ui_move").unwrap();
    assert!(sent.arguments.get("ref").is_none());
}

#[tokio::test]
async fn an_invented_ref_the_grounder_cannot_find_asks_and_an_empty_one_never_reaches_it() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    g.set_fallback(|_| MockReply::Text("I cannot see that.".into()));
    plan(&p, "ui_scroll", json!({"ref": "the sidebar", "dy": 3}));
    let m = mock(true, PLAIN_TREE);
    let a = agent(m.clone(), &p, &g).await;
    let r = say(&a, "scroll the sidebar down a bit").await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert!(r.message.ends_with('?'), "{}", r.message);
    assert!(m.calls().iter().all(|c| c.name != "ui_scroll"));
    assert_eq!(r.pointer[0].reference, "screen:the sidebar");

    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    role_grounder(&g);
    plan(&p, "ui_scroll", json!({"ref": "", "dy": 3}));
    let m = mock(true, PLAIN_TREE);
    let a = agent(m.clone(), &p, &g).await;
    let r = say(&a, "scroll down a bit").await;
    // Nothing is named: the window in front is scrolled and the grounder is never asked.
    assert_eq!(r.route, Route::Planner, "{}", r.render());
    assert_eq!(g.requests().len(), 0);
    let sent = m
        .calls()
        .into_iter()
        .find(|c| c.name == "ui_scroll")
        .unwrap();
    assert!(sent.arguments.get("ref").is_none() && sent.arguments.get("x").is_none());
}

#[tokio::test]
async fn a_scroll_with_the_ref_hash_one_scrolls_the_window_in_front() {
    // Demo v3: `ui_scroll {"dy":10,"ref":"#1"}` failed as an unknown ref.
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    role_grounder(&g);
    plan(&p, "ui_scroll", json!({"ref": "#1", "dy": 10}));
    let m = mock(true, PLAIN_TREE);
    let a = agent(m.clone(), &p, &g).await;
    let r = say(&a, "please scroll the Instagram page").await;
    assert_eq!(r.route, Route::Planner, "{}", r.render());
    assert_eq!(
        g.requests().len(),
        0,
        "no grounding for a whole-window scroll"
    );
    let sent = m
        .calls()
        .into_iter()
        .find(|c| c.name == "ui_scroll")
        .unwrap();
    assert_eq!(sent.arguments, json!({"dy": 10}));
}

/// A grounder that always answers the same pixel point on the 1000x800 capture.
fn point_grounder(g: &MockOpenAi, x: u32, y: u32) {
    g.set_fallback(move |_| MockReply::Text(format!(r#"{{"x":{x},"y":{y}}}"#)));
}

fn clicks(m: &MockExecutor) -> Vec<String> {
    m.state().gestures
}

#[tokio::test]
async fn a_planner_guess_of_coordinates_never_clicks_where_it_guessed() {
    // Demo 2026-12-20: "click on WhatsApp" became ui_click 433,854 written by the planner.
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    point_grounder(&g, 500, 250);
    plan(&p, "ui_click", json!({"x": 433, "y": 854}));
    let m = mock(true, PLAIN_TREE);
    let a = agent_cfg(m.clone(), &p, &g, |c| c.pointer.verify = false).await;
    let r = say(&a, "Uh could you please click on WhatsApp").await;
    assert_eq!(r.route, Route::Planner, "{}", r.render());
    // The grounder was asked about the thing named, found at (100 + 250, 50 + 100).
    assert!(asked(&g, 0).ends_with("Your target is:\nWhatsApp"));
    assert_eq!(clicks(&m), ["click 350,150 mods= hold=0"]);
    let pr = &r.pointer[0];
    assert_eq!(
        (pr.source.as_str(), pr.check.as_deref()),
        ("planner_guard", Some("describe"))
    );
    no_screen_ref_reached_the_executor(&m);
}

#[tokio::test]
async fn numbers_the_user_said_are_kept_and_nothing_is_grounded() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    point_grounder(&g, 500, 250);
    plan(&p, "ui_click", json!({"x": 433, "y": 854}));
    let m = mock(true, PLAIN_TREE);
    let a = agent_cfg(m.clone(), &p, &g, |_| {}).await;
    let r = say(&a, "click at 433 854").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(g.requests().len(), 0);
    assert_eq!(clicks(&m), ["click 433,854 mods= hold=0"]);
}

#[tokio::test]
async fn a_guess_with_no_named_target_is_a_question() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    point_grounder(&g, 500, 250);
    plan(&p, "ui_click", json!({"x": 433, "y": 854}));
    let m = mock(true, PLAIN_TREE);
    let a = agent_cfg(m.clone(), &p, &g, |_| {}).await;
    let r = say(&a, "click it").await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert!(r.message.contains("Which one"), "{}", r.message);
    assert!(clicks(&m).is_empty());
    assert_eq!(g.requests().len(), 0);
}

#[tokio::test]
async fn a_placeholder_description_is_replaced_by_the_target_of_the_request() {
    // Demo 2026-12-20: the planner wrote `screen:#1` and the grounder was sent that.
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    point_grounder(&g, 500, 250);
    plan(&p, "ui_click", json!({"ref": "screen:#1"}));
    let m = mock(true, PLAIN_TREE);
    let a = agent_cfg(m.clone(), &p, &g, |c| c.pointer.verify = false).await;
    let r = say(&a, "click on command centre").await;
    assert!(r.succeeded(), "{}", r.render());
    assert!(asked(&g, 0).ends_with("Your target is:\ncommand centre"));
    assert_eq!(clicks(&m), ["click 350,150 mods= hold=0"]);
}

#[tokio::test]
async fn two_passes_that_disagree_ask_instead_of_clicking() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    g.push(MockReply::Text(r#"{"x":500,"y":250}"#.into()));
    g.push(MockReply::Text(r#"{"x":900,"y":700}"#.into()));
    plan(&p, "ui_click", json!({"ref": "screen:the Docs link"}));
    let m = mock(true, PLAIN_TREE);
    let a = agent_cfg(m.clone(), &p, &g, |_| {}).await;
    let r = say(&a, "click the Docs link").await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert!(r.message.contains("Docs link"), "{}", r.message);
    assert!(clicks(&m).is_empty());
    // two passes, then the vote: crops around the first point (the second pass is the half-size
    // one) and around the second, none of which agree; it stops once a majority is out of reach
    let n = g.requests().len();
    assert!((2 + 3..2 + 2 + 3).contains(&n), "asked {n} times");
}

#[tokio::test]
async fn two_passes_that_agree_click_the_first_point() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    g.push(MockReply::Text(r#"{"x":500,"y":250}"#.into()));
    g.push(MockReply::Text(r#"{"x":500,"y":500}"#.into()));
    plan(&p, "ui_click", json!({"ref": "screen:the Docs link"}));
    let m = mock(true, PLAIN_TREE);
    let a = agent_cfg(m.clone(), &p, &g, |_| {}).await;
    let r = say(&a, "click the Docs link").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(clicks(&m), ["click 350,150 mods= hold=0"]);
    assert_eq!(r.pointer[0].check.as_deref(), Some("zoom"));
}

#[tokio::test]
async fn a_point_outside_the_capture_is_never_clicked() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    point_grounder(&g, 1400, 250);
    plan(&p, "ui_click", json!({"ref": "screen:the Docs link"}));
    let m = mock(true, PLAIN_TREE);
    // The parser clamps a reply to the frame, so the edge answer agrees with itself on every
    // crop; the check under test is the two-pass rule, with the cascade out of the way.
    let a = agent_cfg(m.clone(), &p, &g, |c| c.pointer.cascade = false).await;
    let r = say(&a, "click the Docs link").await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert!(clicks(&m).is_empty());
}

#[tokio::test]
async fn a_click_leaves_an_opt_in_record_for_the_replay_eval() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_string_lossy().to_string();
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    g.push(MockReply::Text(r#"{"x":500,"y":250}"#.into()));
    g.push(MockReply::Text(r#"{"x":500,"y":500}"#.into()));
    plan(&p, "ui_click", json!({"ref": "screen:the Docs link"}));
    let m = mock(true, PLAIN_TREE);
    let a = agent_cfg(m.clone(), &p, &g, |c| {
        c.pointer.record = true;
        c.pointer.record_dir = root.clone();
    })
    .await;
    let r = say(&a, "click the Docs link").await;
    assert!(r.succeeded(), "{}", r.render());
    let folders: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .collect();
    assert_eq!(folders.len(), 1);
    let rec: Value = serde_json::from_str(
        &std::fs::read_to_string(folders[0].path().join("record.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(rec["target"], "the Docs link");
    assert_eq!(rec["decision"], "click");
    assert!(folders[0].path().join("screen.jpg").exists());
}

#[tokio::test]
async fn nothing_is_recorded_unless_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_string_lossy().to_string();
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    point_grounder(&g, 500, 250);
    plan(&p, "ui_click", json!({"ref": "screen:the Docs link"}));
    let m = mock(true, PLAIN_TREE);
    let a = agent_cfg(m.clone(), &p, &g, |c| {
        c.pointer.verify = false;
        c.pointer.record_dir = root.clone();
    })
    .await;
    let r = say(&a, "click the Docs link").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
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

#[tokio::test]
async fn a_point_the_grounder_was_unsure_of_is_a_question_before_the_second_pass() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    g.push(sure_of_digits(500, 250, 0.2));
    plan(&p, "ui_click", json!({"ref": "screen:the Docs link"}));
    let m = mock(true, PLAIN_TREE);
    let a = agent_cfg(m.clone(), &p, &g, |_| {}).await;
    let r = say(&a, "click the Docs link").await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert!(r.message.contains("Docs link"), "{}", r.message);
    assert!(clicks(&m).is_empty());
    // The second pass is not spent on a point that is already refused; the cascade re-grounds
    // on crops instead, and a grounder with no answer on them is no vote: it stops after two,
    // since three of four can no longer agree.
    assert_eq!(g.requests().len(), 1 + 2);
    assert_eq!(g.requests()[0]["logprobs"], true);
}

#[tokio::test]
async fn a_confident_point_goes_on_to_the_second_pass_and_clicks() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    g.push(sure_of_digits(500, 250, 0.65));
    g.push(sure_of_digits(500, 500, 0.65));
    plan(&p, "ui_click", json!({"ref": "screen:the Docs link"}));
    let m = mock(true, PLAIN_TREE);
    let a = agent_cfg(m.clone(), &p, &g, |_| {}).await;
    let r = say(&a, "click the Docs link").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(clicks(&m), ["click 350,150 mods= hold=0"]);
    assert_eq!(g.requests().len(), 2);
    assert_eq!(r.pointer[0].check.as_deref(), Some("zoom"));
}

#[tokio::test]
async fn a_very_confident_point_is_clicked_without_the_second_pass() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    g.push(sure_of_digits(500, 250, 0.8));
    plan(&p, "ui_click", json!({"ref": "screen:the Docs link"}));
    let m = mock(true, PLAIN_TREE);
    let a = agent_cfg(m.clone(), &p, &g, |_| {}).await;
    let r = say(&a, "click the Docs link").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(clicks(&m), ["click 350,150 mods= hold=0"]);
    assert_eq!(g.requests().len(), 1, "one grounder call, not two");
    assert_eq!(r.pointer[0].check.as_deref(), Some("conf"));
}

#[tokio::test]
async fn the_second_pass_skip_can_be_turned_off() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    g.push(sure_of_digits(500, 250, 0.8));
    g.push(sure_of_digits(500, 500, 0.8));
    plan(&p, "ui_click", json!({"ref": "screen:the Docs link"}));
    let m = mock(true, PLAIN_TREE);
    let a = agent_cfg(m.clone(), &p, &g, |c| c.pointer.skip_verify_conf = 0.0).await;
    let r = say(&a, "click the Docs link").await;
    assert!(r.succeeded(), "{}", r.render());
    assert_eq!(g.requests().len(), 2);
    assert_eq!(r.pointer[0].check.as_deref(), Some("zoom"));
}

#[tokio::test]
async fn the_confidence_floor_can_be_turned_off() {
    let (p, g) = (MockOpenAi::start().await, MockOpenAi::start().await);
    g.push(sure_of_digits(500, 250, 0.2));
    g.push(sure_of_digits(500, 500, 0.2));
    plan(&p, "ui_click", json!({"ref": "screen:the Docs link"}));
    let m = mock(true, PLAIN_TREE);
    let a = agent_cfg(m.clone(), &p, &g, |c| c.pointer.min_conf = 0.0).await;
    let r = say(&a, "click the Docs link").await;
    assert!(r.succeeded(), "{}", r.render());
}
