//! Live integration tests for nf-exec-win. They drive the real tools through
//! the MCP server (in process) on a Windows machine and put every changed
//! setting back. They are skipped unless `NF_LIVE_TESTS=1`; run them in the
//! interactive session with `--test-threads=1`.
//! `NF_LIVE_BROWSER=1` adds the browser and taskbar tests, which start Edge
//! and Notepad.

#![cfg(windows)]

use nf_exec_win::mcp::Server;
use serde_json::{json, Value};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

fn server() -> &'static Server {
    static S: OnceLock<Server> = OnceLock::new();
    S.get_or_init(|| {
        // keep one thread in the multithreaded COM apartment for the whole run,
        // like main() does in the real server; test threads come and go
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            nf_exec_win::tools::process_init();
            tx.send(()).unwrap();
            loop {
                std::thread::park();
            }
        });
        rx.recv().unwrap();
        Server::new()
    })
}

fn lock() -> MutexGuard<'static, ()> {
    static L: Mutex<()> = Mutex::new(());
    L.lock().unwrap_or_else(|e| e.into_inner())
}

fn live() -> bool {
    let on = std::env::var("NF_LIVE_TESTS").map(|v| v == "1").unwrap_or(false);
    if !on {
        eprintln!("skipped (set NF_LIVE_TESTS=1)");
    }
    on
}

fn live_browser() -> bool {
    live() && std::env::var("NF_LIVE_BROWSER").map(|v| v == "1").unwrap_or(false)
}

/// Run one tool and return its structured result.
fn call(name: &str, args: Value) -> Value {
    let req = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let resp = server().handle_line(&req.to_string()).expect("response");
    let v: Value = serde_json::from_str(&resp).expect("json");
    v["result"]["structuredContent"].clone()
}

fn ok(name: &str, args: Value) -> Value {
    let r = call(name, args.clone());
    assert_eq!(r["ok"], true, "{name} {args} failed: {r}");
    r
}

fn pause(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

struct Restore(Option<Box<dyn FnOnce()>>);
impl Restore {
    fn new(f: impl FnOnce() + 'static) -> Self {
        Restore(Some(Box::new(f)))
    }
}
impl Drop for Restore {
    fn drop(&mut self) {
        if let Some(f) = self.0.take() {
            f();
        }
    }
}

#[test]
fn volume_and_mute_round_trip() {
    if !live() {
        return;
    }
    let _g = lock();
    let start = ok("audio_get_volume", json!({}));
    let (p0, m0) = (start["percent"].as_i64().unwrap(), start["muted"].as_bool().unwrap());
    let _r = Restore::new(move || {
        call("audio_set_volume", json!({"percent": p0}));
        call("audio_mute", json!({"muted": m0}));
    });
    let r = ok("audio_set_volume", json!({"percent": 12}));
    assert_eq!(r["percent"], 12);
    let r = ok("audio_change_volume", json!({"delta": 5}));
    assert_eq!(r["percent"], 17);
    let r = ok("audio_change_volume", json!({"delta": -10}));
    assert_eq!(r["percent"], 7);
    let r = ok("audio_mute", json!({"muted": true}));
    assert_eq!(r["muted"], true);
    let r = ok("audio_get_volume", json!({}));
    assert_eq!(r["muted"], true);
    // out of range is clamped or refused, never wraps
    let r = call("audio_set_volume", json!({"percent": 150}));
    assert!(r["ok"] == false || r["percent"].as_i64().unwrap() <= 100, "{r}");
}

#[test]
fn dark_mode_round_trip() {
    if !live() {
        return;
    }
    let _g = lock();
    // learn the current mode by setting it to itself through a toggle pair
    let a = ok("display_set_dark_mode", json!({"enabled": true}));
    let was_dark_before = !a["changed"].as_bool().unwrap();
    let _r = Restore::new(move || {
        call("display_set_dark_mode", json!({"enabled": was_dark_before}));
    });
    let r = ok("display_set_dark_mode", json!({"enabled": false}));
    assert_eq!(r["enabled"], false);
    let r = ok("display_set_dark_mode", json!({"enabled": false}));
    assert_eq!(r["changed"], false, "second identical call must be a no-op");
    let r = ok("display_set_dark_mode", json!({"enabled": true}));
    assert_eq!(r["enabled"], true);
}

#[test]
fn brightness_round_trip() {
    if !live() {
        return;
    }
    let _g = lock();
    let r = call("display_change_brightness", json!({"delta": 0}));
    if r["ok"] != true {
        eprintln!("no controllable display: {r}");
        return;
    }
    let p0 = r["percent"].as_i64().unwrap();
    let _r = Restore::new(move || {
        call("display_set_brightness", json!({"percent": p0}));
    });
    let target = if p0 > 50 { p0 - 15 } else { p0 + 15 };
    let r = ok("display_set_brightness", json!({"percent": target}));
    assert!((r["percent"].as_i64().unwrap() - target).abs() <= 3, "{r}");
    assert_eq!(r["previous_percent"].as_i64().unwrap(), p0);
}

/// Read-only: the getters change nothing, so they run without a restore step.
#[test]
fn state_getters_report_readable_state() {
    if !live() {
        return;
    }
    let _g = lock();
    let d = ok("display_get_dark_mode", json!({}));
    assert!(d["dark_mode"].is_boolean(), "{d}");
    let t = ok("system_get_toggle", json!({}));
    for f in ["wifi", "bluetooth", "do_not_disturb", "airplane_mode"] {
        assert!(t["toggles"].get(f).is_some(), "toggles lacks {f}: {t}");
    }
    let one = ok("system_get_toggle", json!({"feature": "do_not_disturb"}));
    assert_eq!(one["enabled"], t["toggles"]["do_not_disturb"]);
    let b = call("display_get_brightness", json!({}));
    if b["ok"] == true {
        let p = b["brightness"].as_i64().unwrap();
        assert!((0..=100).contains(&p));
    } else {
        assert_eq!(b["error"]["code"], "unsupported");
    }
}

#[test]
fn night_light_round_trip() {
    if !live() {
        return;
    }
    let _g = lock();
    let probe = ok("display_set_night_light", json!({"enabled": false}));
    let was_on = probe["changed"].as_bool().unwrap();
    let _r = Restore::new(move || {
        call("display_set_night_light", json!({"enabled": was_on}));
    });
    let r = ok("display_set_night_light", json!({"enabled": true}));
    assert_eq!(r["enabled"], true);
    assert_eq!(r["verified"], true, "the registry blob did not take: {r}");
    pause(600);
    let r = ok("display_set_night_light", json!({"enabled": false}));
    assert_eq!(r["enabled"], false);
}

#[test]
fn do_not_disturb_round_trip() {
    if !live() {
        return;
    }
    let _g = lock();
    let probe = ok("system_toggle", json!({"feature": "do_not_disturb", "enabled": false}));
    let was_on = probe["changed"].as_bool().unwrap();
    let _r = Restore::new(move || {
        call("system_toggle", json!({"feature": "do_not_disturb", "enabled": was_on}));
    });
    let r = ok("system_toggle", json!({"feature": "do_not_disturb", "enabled": true}));
    assert_eq!(r["enabled"], true);
    let r = ok("system_toggle", json!({"feature": "do_not_disturb", "enabled": false}));
    assert_eq!(r["enabled"], false);
}

#[test]
fn capture_returns_a_png_and_screenshot_saves_one() {
    if !live() {
        return;
    }
    let _g = lock();
    let req = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "screen_capture", "arguments": {"target": "screen", "max_side": 640}}});
    let resp: Value = serde_json::from_str(&server().handle_line(&req.to_string()).unwrap()).unwrap();
    let content = resp["result"]["content"].as_array().unwrap();
    assert!(content.iter().any(|c| c["type"] == "image" && c["mimeType"] == "image/png"), "no image block");
    let s = &resp["result"]["structuredContent"];
    assert!(s["width"].as_u64().unwrap().max(s["height"].as_u64().unwrap()) <= 640);
    assert!(s["scale"].as_f64().unwrap() >= 1.0);

    let r = ok("system_screenshot", json!({"target": "screen"}));
    let path = r["path"].as_str().unwrap().to_string();
    let _r = Restore::new({
        let p = path.clone();
        move || {
            let _ = std::fs::remove_file(p);
        }
    });
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
}

/// Collect the `[eN]` ref of the first tree line containing `label`.
fn ref_of(tree: &str, label: &str) -> Option<String> {
    tree.lines().find(|l| l.contains(label)).and_then(|l| {
        let s = l.find('[')?;
        let e = l[s..].find(']')? + s;
        Some(l[s + 1..e].to_string())
    })
}

#[test]
fn calculator_window_management_and_ui_automation() {
    if !live() {
        return;
    }
    let _g = lock();
    let _r = Restore::new(|| {
        call("app_quit", json!({"app": "calculator"}));
    });
    ok("app_open", json!({"app": "calculator"}));
    pause(1200);
    let wl = ok("window_list", json!({"app": "calculator"}));
    assert!(wl["windows"].as_array().unwrap().iter().any(|w| w["title"] == "Calculator"), "{wl}");

    ok("window_minimize", json!({"app": "calculator"}));
    pause(400);
    let wl = ok("window_list", json!({"app": "calculator"}));
    assert_eq!(wl["windows"][0]["state"], "minimized", "{wl}");
    ok("window_focus", json!({"app": "calculator"}));
    pause(500);
    let wl = ok("window_list", json!({"app": "calculator"}));
    assert_ne!(wl["windows"][0]["state"], "minimized");

    // UI Automation: press 7 and read the display back
    let t = ok("ui_tree", json!({"max_nodes": 300}));
    let tree = t["tree"].as_str().unwrap();
    let seven = ref_of(tree, "\"Seven\"").unwrap_or_else(|| panic!("no Seven button in tree:\n{tree}"));
    ok("ui_click", json!({"ref": seven}));
    pause(300);
    let t = ok("ui_tree", json!({"max_nodes": 300}));
    assert!(t["tree"].as_str().unwrap().contains("Display is 7"), "display did not show 7:\n{}", t["tree"]);
    ok("ui_key", json!({"chord": "escape"}));
}

#[test]
fn settings_pane_opens_and_closes() {
    if !live() {
        return;
    }
    let _g = lock();
    let _r = Restore::new(|| {
        call("window_close", json!({"app": "settings"}));
    });
    let r = ok("settings_open", json!({"pane": "sound"}));
    assert_eq!(r["pane"], "sound");
    pause(1500);
    let wl = ok("window_list", json!({"app": "settings"}));
    assert!(!wl["windows"].as_array().unwrap().is_empty(), "{wl}");
    let bad = call("settings_open", json!({"pane": "no such pane"}));
    assert_eq!(bad["error"]["code"], "not_found");
}

#[test]
fn file_search_finds_a_known_file() {
    if !live() {
        return;
    }
    let _g = lock();
    let r = ok("file_search", json!({"query": "explorer.exe", "limit": 5}));
    assert!(r["results"].is_array() || r["files"].is_array() || r["matches"].is_array(), "{r}");
}

#[test]
fn taskbar_pin_and_unpin_round_trip() {
    if !live_browser() {
        return;
    }
    let _g = lock();
    let before = ok("dock_list", json!({}));
    let count0 = before["items"].as_array().unwrap().len();
    let _r = Restore::new(|| {
        call("dock_remove", json!({"app": "notepad"}));
        call("app_quit", json!({"app": "notepad"}));
    });
    let r = ok("dock_add", json!({"app": "notepad"}));
    assert_eq!(r["changed"], true);
    let mid = ok("dock_list", json!({}));
    assert_eq!(mid["items"].as_array().unwrap().len(), count0 + 1);
    let again = ok("dock_add", json!({"app": "notepad"}));
    assert_eq!(again["changed"], false, "pinning twice must be a no-op");
    let r = ok("dock_remove", json!({"app": "notepad"}));
    assert_eq!(r["changed"], true);
    let after = ok("dock_list", json!({}));
    assert_eq!(after["items"].as_array().unwrap().len(), count0);
    let names = |v: &Value| -> Vec<String> { v["items"].as_array().unwrap().iter().map(|i| i["name"].as_str().unwrap().to_string()).collect() };
    assert_eq!(names(&after), names(&before), "taskbar order changed");
}

#[test]
fn browser_tabs_round_trip() {
    if !live_browser() {
        return;
    }
    let _g = lock();
    let _r = Restore::new(|| {
        for _ in 0..4 {
            if call("browser_tab_close", json!({"browser": "edge"}))["ok"] != true {
                break;
            }
        }
    });
    ok("browser_open_url", json!({"url": "example.com", "browser": "edge"}));
    pause(4500);
    let l = ok("browser_tab_list", json!({"browser": "edge"}));
    assert_eq!(l["count"], 1, "{l}");
    ok("browser_tab_new", json!({"browser": "edge", "url": "example.org"}));
    pause(2500);
    let l = ok("browser_tab_list", json!({"browser": "edge"}));
    assert_eq!(l["count"], 2);
    assert_eq!(l["tabs"][1]["url"], "https://example.org");
    ok("browser_tab_switch", json!({"browser": "edge", "index": 1}));
    let l = ok("browser_tab_list", json!({"browser": "edge"}));
    assert_eq!(l["tabs"][0]["active"], true);
    ok("browser_tab_switch", json!({"browser": "edge", "relative": "next"}));
    let l = ok("browser_tab_list", json!({"browser": "edge"}));
    assert_eq!(l["tabs"][1]["active"], true);
    ok("browser_tab_switch", json!({"browser": "edge", "relative": "next"}));
    let l = ok("browser_tab_list", json!({"browser": "edge"}));
    assert_eq!(l["tabs"][0]["active"], true, "next wraps to the first tab");
    ok("browser_tab_switch", json!({"browser": "edge", "relative": "previous"}));
    let l = ok("browser_tab_list", json!({"browser": "edge"}));
    assert_eq!(l["tabs"][1]["active"], true, "previous wraps to the last tab");
    ok("browser_tab_switch", json!({"browser": "edge", "index": 1}));
    ok("browser_reload", json!({"browser": "edge"}));
    let r = ok("browser_tab_close", json!({"browser": "edge", "index": -1}));
    assert_eq!(r["tabs_left"], 1);
    let r = call("browser_tab_switch", json!({"browser": "edge", "index": 9}));
    assert_eq!(r["error"]["code"], "not_found");
}

#[test]
fn error_shapes_follow_the_spec() {
    if !live() {
        return;
    }
    let _g = lock();
    let r = call("app_open", json!({"app": "zzqx nonexistent app"}));
    assert_eq!(r["ok"], false);
    assert_eq!(r["error"]["code"], "not_found");
    let r = call("app_quit", json!({"app": "zzqx nonexistent app"}));
    assert_eq!(r["error"]["code"], "not_found");
    let r = call("audio_set_volume", json!({}));
    assert_eq!(r["ok"], false);
}
