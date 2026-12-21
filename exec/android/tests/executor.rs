//! End-to-end tests of the Android executor through its MCP server, against the fake phone and
//! the mock ADB layer. No device, no adb binary.

use nf_exec_android::adb::{Adb, MockAdb};
use nf_exec_android::mcp::Server;
use nf_exec_android::mock_phone::FakePhone;
use nf_exec_android::tools::Executor;
use serde_json::{json, Value};
use std::sync::Arc;

fn server_for(adb: Arc<dyn Adb>) -> Server {
    Server::new(Arc::new(Executor::new(adb)))
}

fn call_with(s: &Server, name: &str, args: Value, meta: Option<Value>) -> Value {
    let mut params = json!({"name": name, "arguments": args});
    if let Some(m) = meta {
        params["_meta"] = m;
    }
    let req = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params});
    let resp = s.handle_line(&req.to_string()).expect("response");
    let v: Value = serde_json::from_str(&resp).expect("json");
    v["result"]["structuredContent"].clone()
}

fn call(s: &Server, name: &str, args: Value) -> Value {
    call_with(s, name, args, None)
}

fn ok(s: &Server, name: &str, args: Value) -> Value {
    let r = call(s, name, args.clone());
    assert_eq!(r["ok"], true, "{name} {args} failed: {r}");
    r
}

fn err_code(r: &Value) -> &str {
    assert_eq!(r["ok"], false, "expected an error: {r}");
    r["error"]["code"].as_str().unwrap()
}

fn phone() -> (Arc<FakePhone>, Server) {
    let p = Arc::new(FakePhone::new());
    let s = server_for(p.clone());
    (p, s)
}

fn ref_of(tree: &str, role: &str, label: &str) -> String {
    nf_screen::parse_tree(tree)
        .into_iter()
        .find(|e| e.role == role && e.label == label)
        .unwrap_or_else(|| panic!("no {role} \"{label}\" in:\n{tree}"))
        .r#ref
}

#[test]
fn the_tree_is_in_the_grammar_the_agent_parses() {
    let (_, s) = phone();
    let r = ok(&s, "ui_tree", json!({}));
    let tree = r["tree"].as_str().unwrap();
    let els = nf_screen::parse_tree(tree);
    assert!(els.len() >= 10, "{tree}");
    // every line of the tree is an element line for the agent's parser
    assert_eq!(els.len(), tree.lines().count(), "{tree}");
    let like = els.iter().find(|e| e.label == "Like").unwrap();
    assert_eq!(like.role, "Button");
    assert_eq!(like.frame, Some((920, 1180, 120, 120)));
    assert!(like.is_actionable());
    assert!(!like.selected);
    let follow = els.iter().find(|e| e.label == "Follow").unwrap();
    assert!(follow.is_actionable());
    assert_eq!(r["package"], "com.demo.reels");
    assert_eq!(r["screen"]["width"], 1080);
    assert_eq!(r["ids"][&like.r#ref], "like_button");
    assert!(
        tree.contains("[checkable]"),
        "an unliked toggle says checkable"
    );
}

#[test]
fn tapping_like_by_ref_changes_the_tree_and_verifies() {
    let (p, s) = phone();
    let before = ok(&s, "ui_tree", json!({}));
    let like = ref_of(before["tree"].as_str().unwrap(), "Button", "Like");
    let r = ok(&s, "ui_click", json!({"ref": like}));
    assert_eq!(r["x"], 980);
    assert_eq!(r["y"], 1240);
    assert!(p.state().liked);
    let after = ok(&s, "ui_tree", json!({}));
    let tree = after["tree"].as_str().unwrap();
    assert!(
        tree.contains("Unlike") && tree.contains("[checked]"),
        "{tree}"
    );
}

#[test]
fn swiping_up_advances_the_feed_and_clears_the_like() {
    let (p, s) = phone();
    let like = ref_of(
        ok(&s, "ui_tree", json!({}))["tree"].as_str().unwrap(),
        "Button",
        "Like",
    );
    ok(&s, "ui_click", json!({"ref": like}));
    assert!(p.state().liked);
    let r = ok(&s, "ui_swipe", json!({"direction": "up"}));
    assert_eq!(r["from"], json!([540, 1800]));
    assert_eq!(r["to"], json!([540, 600]));
    assert_eq!(p.state().video, 1);
    assert!(!p.state().liked);
    let t = ok(&s, "ui_tree", json!({}));
    assert!(t["tree"].as_str().unwrap().contains("Video number 2"));
    assert!(
        p.commands()
            .iter()
            .any(|c| c == "input swipe 540 1800 540 600 250"),
        "{:?}",
        p.commands()
    );
}

#[test]
fn scroll_taps_and_holds_map_to_input_commands() {
    let (p, s) = phone();
    ok(&s, "ui_scroll", json!({"dy": 3}));
    ok(&s, "ui_click", json!({"x": 100, "y": 200, "hold_ms": 800}));
    ok(&s, "ui_click", json!({"x": 100, "y": 200, "count": 2}));
    let cmds = p.commands();
    // a small dy is a count of swipes: three of them, 800 pixels each
    let swipes = cmds
        .iter()
        .filter(|c| *c == "input swipe 540 1600 540 800 450")
        .count();
    assert_eq!(swipes, 3, "{cmds:?}");
    ok(&s, "ui_scroll", json!({"dy": -500}));
    assert!(
        p.commands()
            .iter()
            .any(|c| c == "input swipe 540 950 540 1450 450"),
        "{:?}",
        p.commands()
    );
    assert!(cmds.iter().any(|c| c == "input swipe 100 200 100 200 800"));
    assert!(cmds
        .iter()
        .any(|c| c == "input tap 100 200; sleep 0.05; input tap 100 200"));
}

#[test]
fn touch_has_no_right_click_modifiers_or_hover() {
    let (_, s) = phone();
    assert_eq!(
        err_code(&call(
            &s,
            "ui_click",
            json!({"x": 1, "y": 2, "button": "right"})
        )),
        "unsupported"
    );
    assert_eq!(
        err_code(&call(
            &s,
            "ui_click",
            json!({"x": 1, "y": 2, "modifiers": ["shift"]})
        )),
        "unsupported"
    );
    assert_eq!(
        err_code(&call(
            &s,
            "ui_click",
            json!({"x": 1, "y": 2, "hold_ms": 500, "count": 2})
        )),
        "failed"
    );
    // outside the 1080x2400 screen
    assert_eq!(
        err_code(&call(&s, "ui_click", json!({"x": 1080, "y": 10}))),
        "failed"
    );
    assert_eq!(err_code(&call(&s, "ui_click", json!({"x": 10}))), "failed");
    // refs need a tree first, and unknown refs are not found
    assert_eq!(
        err_code(&call(&s, "ui_click", json!({"ref": "e1"}))),
        "not_found"
    );
    ok(&s, "ui_tree", json!({}));
    assert_eq!(
        err_code(&call(&s, "ui_click", json!({"ref": "e999"}))),
        "not_found"
    );
}

#[test]
fn drag_is_a_swipe_and_a_path_is_a_motion_script() {
    let (p, s) = phone();
    ok(
        &s,
        "ui_drag",
        json!({"from_x": 100, "from_y": 900, "to_x": 600, "to_y": 900, "duration_ms": 500}),
    );
    ok(
        &s,
        "ui_drag",
        json!({"from_x": 100, "from_y": 100, "to_x": 300, "to_y": 300, "path": [{"x": 200, "y": 100}], "duration_ms": 200, "hold_ms": 100}),
    );
    let cmds = p.commands();
    assert!(cmds.iter().any(|c| c == "input swipe 100 900 600 900 500"));
    let script = cmds
        .iter()
        .find(|c| c.contains("motionevent DOWN"))
        .unwrap();
    assert!(script.starts_with("input motionevent DOWN 100 100; sleep 0.100; sleep 0.100; input motionevent MOVE 200 100;"), "{script}");
    assert!(script.ends_with("input motionevent UP 300 300"), "{script}");
    assert_eq!(
        err_code(&call(
            &s,
            "ui_drag",
            json!({"from_x": 1, "from_y": 1, "to_x": 5, "to_y": 5, "modifiers": ["ctrl"]})
        )),
        "unsupported"
    );
    assert_eq!(
        err_code(&call(&s, "ui_drag", json!({"from_x": 1, "from_y": 1}))),
        "failed"
    );
}

#[test]
fn typing_checks_the_focused_field_and_never_echoes_text() {
    // a normal field: typed
    let (p, s) = phone();
    let r = ok(&s, "ui_type", json!({"text": "cute cats"}));
    assert_eq!(r["characters"], 9);
    assert!(
        !r.to_string().contains("cute"),
        "the text must not be echoed: {r}"
    );
    assert!(p.commands().iter().any(|c| c == "input text 'cute%scats'"));
    // a password field: refused, nothing typed
    let p = Arc::new(FakePhone::on_login());
    let s = server_for(p.clone());
    let r = call(&s, "ui_type", json!({"text": "hunter2"}));
    assert_eq!(err_code(&r), "permission_denied");
    assert!(r["error"]["message"]
        .as_str()
        .unwrap()
        .starts_with("floor.secure_field"));
    assert!(!p.commands().iter().any(|c| c.starts_with("input text")));
    assert_eq!(
        err_code(&call(&s, "ui_key", json!({"chord": "a"}))),
        "permission_denied"
    );
    ok(&s, "ui_key", json!({"chord": "enter"}));
    // the request asked for it: out-of-band meta, never an argument
    ok_meta(&s, "ui_type", json!({"text": "hunter2"}));
    assert!(p.commands().iter().any(|c| c == "input text 'hunter2'"));
    assert_eq!(
        err_code(&call(
            &s,
            "ui_type",
            json!({"text": "x", "__allow_secure": true})
        )),
        "failed"
    );
}

fn ok_meta(s: &Server, name: &str, args: Value) {
    let r = call_with(s, name, args, Some(json!({"nightfoll/allow_secure": true})));
    assert_eq!(r["ok"], true, "{r}");
}

#[test]
fn typing_into_a_ref_taps_it_first_and_guards_secure_refs() {
    let p = Arc::new(FakePhone::on_login());
    let s = server_for(p.clone());
    let tree = ok(&s, "ui_tree", json!({}));
    let t = tree["tree"].as_str().unwrap();
    assert!(t.contains("SecureTextField \"Password\""), "{t}");
    let user = ref_of(t, "TextField", "Username");
    ok(&s, "ui_type", json!({"text": "asha", "ref": user}));
    let cmds = p.commands();
    let tap = cmds.iter().position(|c| c == "input tap 540 860").unwrap();
    let text = cmds.iter().position(|c| c == "input text 'asha'").unwrap();
    assert!(tap < text);
    // the tap and the typing may have changed the screen: the refs are read again
    let tree = ok(&s, "ui_tree", json!({}));
    let pw = ref_of(
        tree["tree"].as_str().unwrap(),
        "SecureTextField",
        "Password",
    );
    assert_eq!(
        err_code(&call(&s, "ui_type", json!({"text": "pw", "ref": pw}))),
        "permission_denied"
    );
}

#[test]
fn keys_and_navigation() {
    let (p, s) = phone();
    ok(&s, "ui_key", json!({"chord": "back"}));
    ok(&s, "ui_key", json!({"chord": "ctrl+a"}));
    ok(&s, "device_nav", json!({"target": "home"}));
    ok(&s, "device_nav", json!({"target": "recents"}));
    ok(&s, "device_nav", json!({"target": "notifications"}));
    ok(&s, "device_nav", json!({"target": "close_shade"}));
    ok(&s, "media_play_pause", json!({}));
    ok(&s, "audio_change_volume", json!({"delta": -20}));
    let cmds = p.commands();
    for want in [
        "input keyevent 4",
        "input keycombination 113 29",
        "input keyevent 3",
        "input keyevent 187",
        "cmd statusbar expand-notifications",
        "cmd statusbar collapse",
        "input keyevent 85",
        "input keyevent 25 25 25",
    ] {
        assert!(cmds.iter().any(|c| c == want), "missing {want}: {cmds:?}");
    }
    assert_eq!(
        err_code(&call(&s, "ui_key", json!({"chord": "power"}))),
        "unsupported"
    );
}

#[test]
fn apps_open_quit_list() {
    let (p, s) = phone();
    let r = ok(&s, "app_open", json!({"app": "Instagram"}));
    assert_eq!(r["package"], "com.instagram.android");
    assert!(p
        .commands()
        .iter()
        .any(|c| c == "am start -n 'com.instagram.android/.MainActivity' 2>&1"));
    ok(&s, "app_focus", json!({"app": "chrome"}));
    ok(&s, "app_quit", json!({"app": "instagram"}));
    assert!(p
        .commands()
        .iter()
        .any(|c| c == "am force-stop 'com.instagram.android'"));
    assert_eq!(
        err_code(&call(&s, "app_open", json!({"app": "Zomato"}))),
        "not_found"
    );
    p.set_focus("com.demo.reels", "com.demo.reels.MainActivity");
    let r = ok(&s, "app_list_running", json!({}));
    assert_eq!(r["apps"][0]["package"], "com.demo.reels");
    assert_eq!(r["apps"][0]["frontmost"], true);
    assert_eq!(r["apps"].as_array().unwrap().len(), 2);
    let r = ok(&s, "app_list_installed", json!({"query": "insta"}));
    assert_eq!(r["total"], 1);
    assert_eq!(r["apps"][0]["name"], "Instagram");
}

#[test]
fn device_info_describes_the_phone() {
    let (_, s) = phone();
    let r = ok(&s, "device_info", json!({}));
    assert_eq!(r["platform"], "android");
    assert_eq!(r["model"], "Pixel 8");
    assert_eq!(r["os_version"], "14");
    assert_eq!(r["sdk"], 34);
    assert_eq!(r["screen"]["width"], 1080);
    assert_eq!(r["screen"]["density_dpi"], 420);
    assert_eq!(r["screen"]["dp_width"], 411);
    assert_eq!(r["battery_percent"], 76);
    assert_eq!(r["awake"], true);
    assert_eq!(r["foreground_package"], "com.demo.reels");
    assert_eq!(r["locale"], "en-IN");
    assert_eq!(r["connection"], "usb");
}

#[test]
fn screen_capture_reports_the_conversion_to_screen_pixels() {
    let (_, s) = phone();
    let req = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"screen_capture","arguments":{"max_side":600}}});
    let v: Value = serde_json::from_str(&s.handle_line(&req.to_string()).unwrap()).unwrap();
    let r = &v["result"]["structuredContent"];
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(
        (r["width"].as_i64(), r["height"].as_i64()),
        (Some(270), Some(600))
    );
    assert_eq!(r["screen_per_pixel"].as_f64(), Some(4.0));
    assert_eq!(r["origin_x"], 0);
    assert_eq!(r["screen_width"], 1080);
    let content = v["result"]["content"].as_array().unwrap();
    assert!(content
        .iter()
        .any(|c| c["type"] == "image" && c["mimeType"] == "image/png"));
}

#[test]
fn adb_errors_reach_the_planner_as_spec_error_codes() {
    use nf_exec_android::adb::classify_adb_error;
    let adb = MockAdb::new().on_err("wm size", classify_adb_error("error: device unauthorized."));
    let s = server_for(Arc::new(adb));
    assert_eq!(
        err_code(&call(&s, "ui_swipe", json!({"direction": "up"}))),
        "permission_denied"
    );
    let adb = MockAdb::new().on("uiautomator dump", "ERROR: could not get idle state.\n");
    let s = server_for(Arc::new(adb));
    let r = call(&s, "ui_tree", json!({}));
    assert_eq!(err_code(&r), "failed");
    assert!(
        r["error"]["message"]
            .as_str()
            .unwrap()
            .contains("animating"),
        "{r}"
    );
}

#[test]
fn a_mock_adb_records_exactly_the_actions_taken() {
    let adb = Arc::new(MockAdb::new().on(
        "wm size",
        "Physical size: 1080x2400\nPhysical density: 420\n",
    ));
    let s = server_for(adb.clone());
    ok(&s, "ui_click", json!({"x": 10, "y": 20}));
    ok(&s, "device_nav", json!({"target": "back"}));
    assert_eq!(adb.actions(), ["input tap 10 20", "input keyevent 4"]);
}

#[test]
fn raw_screencap_is_used_first_and_the_png_path_is_the_fallback() {
    use nf_exec_android::image::solid_png;
    let (p, s) = phone();
    let r = ok(&s, "screen_capture", json!({"max_side": 540}));
    assert_eq!(
        (r["width"].as_i64(), r["height"].as_i64()),
        (Some(243), Some(540))
    );
    let cmds = p.commands();
    assert!(cmds.iter().any(|c| c == "screencap"), "{cmds:?}");
    assert!(
        !cmds.iter().any(|c| c == "screencap -p"),
        "no PNG needed: {cmds:?}"
    );
    // a build whose raw frame is not understood (here: a PNG where the raw frame should be)
    let png = solid_png(100, 200, [1, 2, 3]);
    let adb = Arc::new(MockAdb::new().on_bytes("screencap", png));
    let s = server_for(adb.clone());
    let r = ok(&s, "screen_capture", json!({}));
    assert_eq!(r["screen_width"], 100);
    assert!(
        adb.commands().iter().any(|c| c == "screencap -p"),
        "{:?}",
        adb.commands()
    );
}

#[test]
fn the_display_is_read_by_the_probe_only_one_round_trip_per_call() {
    let (p, s) = phone();
    for _ in 0..3 {
        ok(&s, "ui_swipe", json!({"direction": "up"}));
    }
    ok(&s, "ui_click", json!({"x": 500, "y": 900}));
    let reads = p
        .commands()
        .iter()
        .filter(|c| c.starts_with("wm size"))
        .count();
    // the freshness probe of each of the four calls reads the display; nothing reads it twice
    assert_eq!(reads, 4, "{:?}", p.commands());
    // a tree read probes once and reuses the dump's own rotation
    ok(&s, "ui_tree", json!({}));
    let reads = p
        .commands()
        .iter()
        .filter(|c| c.starts_with("wm size"))
        .count();
    assert_eq!(reads, 5);
}

#[test]
fn a_playing_short_has_no_like_button_in_the_tree_and_a_heart_in_the_picture() {
    let p = Arc::new(FakePhone::playing_short());
    let s = server_for(p.clone());
    let r = ok(&s, "ui_tree", json!({}));
    let tree = r["tree"].as_str().unwrap();
    assert!(!tree.to_lowercase().contains("like"), "{tree}");
    assert!(nf_screen::parse_tree(tree).len() <= 6);
    ok(&s, "ui_click", json!({"x": 980, "y": 1240}));
    assert!(p.state().liked);
}

#[test]
fn a_comments_sheet_is_in_the_tree_and_long_labels_come_whole_in_full() {
    let (p, s) = phone();
    ok(&s, "ui_click", json!({"x": 980, "y": 1460}));
    let r = ok(&s, "ui_tree", json!({}));
    assert!(p.state().comments_open);
    let tree = r["tree"].as_str().unwrap();
    for needle in [
        "\"Comments\"",
        "\"@rahul_k\"",
        "\"Add a comment...\"",
        "\"Sponsored\"",
    ] {
        assert!(tree.contains(needle), "{needle} in {tree}");
    }
    // the line is cut at 70 letters; `full` holds the whole text under the same ref
    let els = nf_screen::parse_tree(tree);
    let long = els
        .iter()
        .find(|e| e.label.starts_with("Which lake is this?"))
        .expect("the long comment");
    assert!(long.label.ends_with("..."), "{}", long.label);
    let whole = r["full"][&long.r#ref].as_str().unwrap();
    assert!(whole.ends_with("a very long list of snacks"), "{whole}");
    // a short label is not repeated there
    let short = els.iter().find(|e| e.label == "@rahul_k").unwrap();
    assert!(r["full"].get(&short.r#ref).is_none());
    // back closes the sheet; a swipe up inside it scrolls the sheet, not the feed
    ok(&s, "ui_swipe", json!({"direction": "up"}));
    assert_eq!((p.state().video, p.state().comments_page), (0, 1));
    ok(&s, "device_nav", json!({"target": "back"}));
    assert!(!p.state().comments_open);
}

#[test]
fn the_chat_screen_names_its_controls() {
    let p = Arc::new(FakePhone::on_chats());
    let s = server_for(p.clone());
    let r = ok(&s, "ui_tree", json!({}));
    let tree = r["tree"].as_str().unwrap();
    assert!(tree.contains("Button \"Settings\""), "{tree}");
    assert!(
        tree.contains("\"Rahul Sharma | hey bro, are you coming | 10:42\""),
        "{tree}"
    );
    // an unlabeled field is found by its resource id
    let ids = r["ids"].as_object().unwrap();
    assert!(ids.values().any(|v| v == "search_bar"), "{ids:?}");
    let rf = ref_of(tree, "Button", "Settings");
    ok(&s, "ui_click", json!({"ref": rf}));
    assert_eq!(p.state().hit.as_deref(), Some("Settings"));
}

// ---- state-bound actions (spec 0.5.0) -------------------------------------------------------

fn stale_reason(r: &Value) -> &str {
    assert_eq!(r["ok"], false, "expected a refusal: {r}");
    assert_eq!(r["outcome"]["status"], "stale_state", "{r}");
    assert_eq!(r["outcome"]["observe_again"], true);
    assert_eq!(r["outcome"]["dispatched"], false);
    r["outcome"]["reason"].as_str().unwrap()
}

#[test]
fn observations_carry_a_state_id_and_a_tap_reports_separate_facts() {
    let (p, s) = phone();
    let tree = ok(&s, "ui_tree", json!({}));
    let id = tree["state_id"].as_str().expect("ui_tree gives a state_id");
    let shot = ok(&s, "screen_capture", json!({}));
    assert_ne!(shot["state_id"].as_str().unwrap(), id);
    let like = ref_of(tree["tree"].as_str().unwrap(), "Button", "Like");
    let r = ok(&s, "ui_click", json!({"ref": like, "state_id": id}));
    let o = &r["outcome"];
    assert_eq!(o["status"], "dispatched");
    assert_eq!(o["admitted"], true);
    assert_eq!(o["grounded"], true);
    assert_eq!(o["dispatched"], true);
    assert_eq!(
        o["verified"], false,
        "native acceptance is not verification"
    );
    assert_eq!(o["state_id"], id);
    assert_eq!(
        o["epoch_after"].as_u64().unwrap(),
        o["epoch_before"].as_u64().unwrap() + 1
    );
    assert_eq!(p.input_commands().len(), 1);
}

#[test]
fn a_second_tap_on_the_same_observation_is_refused_and_nothing_is_sent() {
    // the incident: taps planned on one screen landed on another after the screen changed
    let (p, s) = phone();
    let tree = ok(&s, "ui_tree", json!({}));
    let id = tree["state_id"].as_str().unwrap().to_string();
    let like = ref_of(tree["tree"].as_str().unwrap(), "Button", "Like");
    ok(&s, "ui_click", json!({"ref": like, "state_id": id}));
    let sent = p.input_commands().len();
    let r = call(&s, "ui_click", json!({"x": 990, "y": 1172, "state_id": id}));
    assert_eq!(stale_reason(&r), "epoch");
    assert_eq!(err_code(&r), "failed", "the six spec codes stay");
    assert!(r["summary"].as_str().unwrap().contains("stale_state"));
    // a ref from the old tree is refused even when the caller names no state at all
    let r = call(&s, "ui_click", json!({"ref": like}));
    assert_eq!(stale_reason(&r), "epoch");
    assert_eq!(
        p.input_commands().len(),
        sent,
        "a refused call sends nothing"
    );
    // observing again makes the next tap legal
    let id2 = ok(&s, "screen_capture", json!({}))["state_id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(
        &s,
        "ui_click",
        json!({"x": 990, "y": 1172, "state_id": id2}),
    );
    let r = call(
        &s,
        "ui_click",
        json!({"x": 10, "y": 10, "state_id": "st-forged-1"}),
    );
    assert_eq!(stale_reason(&r), "unknown_state");
}

#[test]
fn a_tap_by_point_without_a_state_still_runs_unless_the_executor_requires_one() {
    let p = Arc::new(FakePhone::new());
    let ex = Arc::new(Executor::new(p.clone()));
    let s = Server::new(ex.clone());
    ok(&s, "ui_click", json!({"x": 500, "y": 900}));
    ex.set_require_state(true);
    let r = call(&s, "ui_click", json!({"x": 500, "y": 900}));
    assert_eq!(stale_reason(&r), "no_observation");
    // a swipe that names no place is unbound
    ok(&s, "ui_swipe", json!({"direction": "up"}));
    let r = call(
        &s,
        "ui_swipe",
        json!({"direction": "up", "x": 500, "y": 900}),
    );
    assert_eq!(stale_reason(&r), "no_observation");
}

#[test]
fn a_front_app_that_changed_since_the_observation_refuses_the_tap() {
    let (p, s) = phone();
    let id = ok(&s, "screen_capture", json!({}))["state_id"]
        .as_str()
        .unwrap()
        .to_string();
    p.set_focus("com.android.settings", "com.android.settings.Settings");
    let r = call(&s, "ui_click", json!({"x": 500, "y": 900, "state_id": id}));
    assert_eq!(stale_reason(&r), "app_changed");
    assert!(p.input_commands().is_empty());
    // the same app but another window
    p.set_focus("com.demo.reels", "com.demo.reels.CommentsActivity");
    let r = call(&s, "ui_click", json!({"x": 500, "y": 900, "state_id": id}));
    assert_eq!(stale_reason(&r), "window_changed");
    assert!(p.input_commands().is_empty());
}

#[test]
fn a_screen_that_is_off_or_locked_refuses_every_action_that_needs_a_screen() {
    let (p, s) = phone();
    let id = ok(&s, "screen_capture", json!({}))["state_id"]
        .as_str()
        .unwrap()
        .to_string();
    p.set_screen(false, false);
    for (name, args) in [
        ("ui_click", json!({"x": 500, "y": 900, "state_id": id})),
        ("ui_click", json!({"x": 500, "y": 900})),
        ("ui_swipe", json!({"direction": "up"})),
        ("ui_scroll", json!({"dy": 3})),
        ("ui_key", json!({"chord": "enter"})),
        ("ui_type", json!({"text": "hello"})),
        ("device_nav", json!({"target": "back"})),
        ("app_open", json!({"app": "chrome"})),
    ] {
        let r = call(&s, name, args);
        assert_eq!(stale_reason(&r), "screen_off", "{name}");
    }
    p.set_screen(true, true);
    let r = call(&s, "device_nav", json!({"target": "home"}));
    assert_eq!(stale_reason(&r), "keyguard");
    let r = call(&s, "ui_swipe", json!({"direction": "up"}));
    assert_eq!(stale_reason(&r), "keyguard");
    assert!(p.input_commands().is_empty(), "{:?}", p.input_commands());
    // volume and media keys land on no screen
    ok(&s, "audio_change_volume", json!({"delta": -7}));
    assert_eq!(p.input_commands().len(), 1);
    // after the user unlocks, the old observation is still usable (nothing was dispatched)
    p.set_screen(true, false);
    ok(&s, "ui_click", json!({"x": 500, "y": 900, "state_id": id}));
}

#[test]
fn unbound_fast_actions_advance_the_epoch_and_a_volume_key_does_not() {
    let (_, s) = phone();
    let id = ok(&s, "screen_capture", json!({}))["state_id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(&s, "audio_change_volume", json!({"delta": 7}));
    ok(&s, "ui_click", json!({"x": 500, "y": 900, "state_id": id}));
    let id2 = ok(&s, "screen_capture", json!({}))["state_id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(&s, "ui_swipe", json!({"direction": "up"}));
    let r = call(&s, "ui_click", json!({"x": 500, "y": 900, "state_id": id2}));
    assert_eq!(stale_reason(&r), "epoch", "a swipe moved the screen");
}

#[test]
fn a_call_that_timed_out_is_uncertain_and_advances_the_epoch() {
    let (_, s) = phone();
    let ex = Executor::new(Arc::new(FakePhone::new()));
    let o = ex.timeout_outcome("ui_click").expect("a mutating tool");
    assert_eq!(o["status"], "uncertain");
    assert_eq!(o["dispatched"], Value::Null, "unknown is not false");
    assert_eq!(o["verified"], false);
    assert!(ex.timeout_outcome("ui_tree").is_none());
    assert!(ex.timeout_outcome("media_next").is_none());
    drop(s);
}

// ---- app_open tells the truth (the demo of 2026-12-21: "Opened Youtube." with YouTube not open) --

const YT: &str = "com.google.android.youtube";
const YT_COMPONENT: &str = "com.google.android.youtube/.app.honeycomb.Shell$HomeActivity";

fn phone_with_youtube(p: FakePhone) -> (Arc<FakePhone>, Server) {
    let p = Arc::new(p.with_app(YT, YT_COMPONENT));
    let ex = Executor::new(p.clone());
    ex.set_verify_budget(std::time::Duration::from_millis(300));
    (p, Server::new(Arc::new(ex)))
}

fn focus_of(p: &FakePhone) -> String {
    let t = p.shell("dumpsys window | grep -m1 mCurrentFocus").unwrap();
    t.trim().to_string()
}

#[test]
fn the_fake_shell_expands_a_dollar_like_the_device_does() {
    // the bug: the component with its `$` reaches `am` as `...Shell`, which does not exist
    let p = FakePhone::new().with_app(YT, YT_COMPONENT);
    let bare = p
        .shell(&format!("am start -n {YT_COMPONENT} 2>&1"))
        .unwrap();
    assert!(bare.contains("Error type 3"), "{bare}");
    let stdout_only = p.shell(&format!("am start -n {YT_COMPONENT}")).unwrap();
    assert!(
        !stdout_only.contains("Error"),
        "stderr is not on stdout: {stdout_only}"
    );
    assert!(!focus_of(&p).contains(YT));
    let quoted = p
        .shell(&format!("am start -n '{YT_COMPONENT}' 2>&1"))
        .unwrap();
    assert!(!quoted.contains("Error"), "{quoted}");
    assert!(focus_of(&p).contains(YT));
}

#[test]
fn a_component_with_a_dollar_sign_is_quoted_and_the_app_really_comes_to_the_front() {
    let (p, s) = phone_with_youtube(FakePhone::new());
    let r = ok(&s, "app_open", json!({"app": "youtube"}));
    assert_eq!(r["package"], YT);
    assert_eq!(r["launched_via"], "component");
    assert!(focus_of(&p).contains(YT), "{}", focus_of(&p));
    let start = p
        .commands()
        .into_iter()
        .find(|c| c.starts_with("am start"))
        .unwrap();
    assert!(start.contains(&format!("'{YT_COMPONENT}'")), "{start}");
    assert!(
        !p.commands().iter().any(|c| c.starts_with("monkey")),
        "no fallback needed"
    );
}

#[test]
fn when_the_component_start_fails_monkey_opens_the_app() {
    let p = FakePhone::new().with_broken_am(YT, YT_COMPONENT);
    let p = Arc::new(p);
    let ex = Executor::new(p.clone());
    ex.set_verify_budget(std::time::Duration::from_millis(300));
    let s = Server::new(Arc::new(ex));
    let r = ok(&s, "app_open", json!({"app": "youtube"}));
    assert_eq!(r["launched_via"], "monkey");
    assert!(focus_of(&p).contains(YT));
}

#[test]
fn an_app_that_never_reaches_the_front_is_an_honest_failure() {
    let p = Arc::new(
        FakePhone::new()
            .with_stubborn_app(YT)
            .with_app(YT, YT_COMPONENT),
    );
    let ex = Executor::new(p.clone());
    ex.set_verify_budget(std::time::Duration::from_millis(200));
    let s = Server::new(Arc::new(ex));
    let r = call(&s, "app_open", json!({"app": "youtube"}));
    assert_eq!(err_code(&r), "failed");
    let msg = r["error"]["message"].as_str().unwrap();
    assert!(msg.contains("did not come to the front"), "{msg}");
    assert!(msg.contains("Youtube"), "{msg}");
    assert!(!msg.contains("Opened"), "{msg}");
    assert!(
        p.commands().iter().any(|c| c.starts_with("monkey")),
        "tried the fallback"
    );
}

#[test]
fn a_slow_launch_is_waited_for_not_reported_as_a_failure() {
    let (p, s) = phone_with_youtube(FakePhone::new().with_launch_delay(3));
    let r = ok(&s, "app_open", json!({"app": "youtube"}));
    assert_eq!(r["launched_via"], "component");
    assert!(focus_of(&p).contains(YT));
}

#[test]
fn opening_an_app_on_a_sleeping_or_locked_phone_says_so() {
    let (p, s) = phone_with_youtube(FakePhone::new());
    p.set_screen(false, false);
    let r = call(&s, "app_open", json!({"app": "youtube"}));
    assert_eq!(r["ok"], false);
    assert!(
        r["error"]["message"]
            .as_str()
            .unwrap()
            .contains("screen is off"),
        "{r}"
    );
    p.set_screen(true, true);
    let r = call(&s, "app_open", json!({"app": "youtube"}));
    assert!(
        r["error"]["message"].as_str().unwrap().contains("locked"),
        "{r}"
    );
    assert!(!p
        .commands()
        .iter()
        .any(|c| c.starts_with("am start") || c.starts_with("monkey")));
}
