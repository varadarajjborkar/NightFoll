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
    let pw = ref_of(t, "SecureTextField", "Password");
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
        .any(|c| c == "am start -n com.instagram.android/.MainActivity"));
    ok(&s, "app_focus", json!({"app": "chrome"}));
    ok(&s, "app_quit", json!({"app": "instagram"}));
    assert!(p
        .commands()
        .iter()
        .any(|c| c == "am force-stop com.instagram.android"));
    assert_eq!(
        err_code(&call(&s, "app_open", json!({"app": "Zomato"}))),
        "not_found"
    );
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
fn the_display_is_read_once_for_a_run_of_swipes_and_taps() {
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
    assert_eq!(reads, 1, "{:?}", p.commands());
    // a tree read reuses it too: the dump carries its own rotation
    ok(&s, "ui_tree", json!({}));
    let reads = p
        .commands()
        .iter()
        .filter(|c| c.starts_with("wm size"))
        .count();
    assert_eq!(reads, 1);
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
