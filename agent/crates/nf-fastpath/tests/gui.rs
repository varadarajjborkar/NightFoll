//! macOS GUI knowledge: Control Center, status items, menus, panes and the Dock, answered by the
//! fast path without the planner, and what is left to it.

use nf_config::FastPathConfig;
use nf_core_types::{ContextSnapshot, Platform};
use nf_fastpath::{AppIndex, Decision, FastPath};
use serde_json::{json, Value};

fn fp(platform: Platform) -> FastPath {
    FastPath::new(&FastPathConfig::default())
        .with_apps(AppIndex::new([
            "Safari", "Notes", "Spotify", "Slack", "Music", "Mail",
        ]))
        .with_platform(platform)
}

fn run(text: &str, platform: Platform) -> Option<Vec<(String, Value)>> {
    match fp(platform).decide(text, &ContextSnapshot::default()) {
        Decision::Match(m) => Some(m.calls.into_iter().map(|c| (c.name, c.arguments)).collect()),
        Decision::Defer(_) => None,
    }
}

fn one(text: &str) -> (String, Value) {
    let c = run(text, Platform::MacOs).unwrap_or_else(|| panic!("{text:?} deferred"));
    assert_eq!(c.len(), 1, "{text:?} gave {c:?}");
    c.into_iter().next().unwrap()
}

fn is(text: &str, tool: &str, args: Value) {
    assert_eq!(one(text), (tool.to_string(), args), "{text:?}");
}

#[test]
fn control_center_by_every_name_the_user_has_for_it() {
    for t in [
        "open control center",
        "open control centre",
        "open command center",
        "open the command center",
        "click on command center",
        "open command centre",
        "show me the control centre",
        "bring up control center",
    ] {
        is(t, "control_center", json!({"action": "open"}));
    }
    // closing is Escape, not a second click on the icon
    is(
        "close the control center",
        "ui_key",
        json!({"chord": "esc"}),
    );
}

#[test]
fn status_items_need_a_cue_word_so_settings_panes_stay_panes() {
    is(
        "click the battery icon",
        "menubar_click",
        json!({"item": "battery"}),
    );
    is(
        "open the clock in the menu bar",
        "menubar_click",
        json!({"item": "clock"}),
    );
    // no cue word: the settings pane or an app, not the status item
    let (tool, a) = one("open wifi");
    assert_eq!(tool, "settings_open", "{a}");
}

#[test]
fn tiles_are_toggled_in_control_center() {
    is(
        "turn off airdrop",
        "control_center",
        json!({"action": "toggle", "item": "airdrop", "enabled": false}),
    );
    is(
        "enable stage manager",
        "control_center",
        json!({"action": "toggle", "item": "stage_manager", "enabled": true}),
    );
}

#[test]
fn app_menus_by_path() {
    is(
        "open the file menu",
        "menu_select",
        json!({"path": ["File"]}),
    );
    is(
        "click edit then find",
        "menu_select",
        json!({"path": ["Edit", "find"]}),
    );
    is(
        "choose export as pdf from the file menu",
        "menu_select",
        json!({"path": ["File", "export as pdf"]}),
    );
    is(
        "click the apple icon",
        "menu_select",
        json!({"path": ["Apple"]}),
    );
}

#[test]
fn settings_panes_by_name_and_mishearing() {
    for (t, pane) in [
        ("open battery settings", "battery"),
        (
            "open privacy screen recording settings",
            "privacy_screen_recording",
        ),
        ("open blutooth settings", "bluetooth"),
    ] {
        let (tool, a) = one(t);
        assert_eq!(tool, "settings_open", "{t:?}");
        assert_eq!(a["pane"], pane, "{t:?}");
    }
}

#[test]
fn dock_items_open_the_app() {
    is(
        "click Safari in the dock",
        "app_open",
        json!({"app": "Safari"}),
    );
}

#[test]
fn nothing_here_fires_on_windows() {
    for t in [
        "open command center",
        "open the file menu",
        "turn off airdrop",
    ] {
        let r = run(t, Platform::Windows);
        assert!(
            r.is_none_or(|c| c.iter().all(|(n, _)| !n.starts_with("menu")
                && n != "control_center"
                && n != "menubar_click")),
            "{t:?}"
        );
    }
}

#[test]
fn every_knowledge_pane_is_a_swift_pane_key() {
    let swift = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../exec/mac/Sources/NFExecCore/Tools+Settings.swift"
    ))
    .unwrap();
    let know: Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../spec/os_terms/macos_gui.json"
        ))
        .unwrap(),
    )
    .unwrap();
    let start = swift.find("static let map").unwrap();
    let body = &swift[start..];
    for p in know["panes"].as_array().unwrap() {
        let id = p["id"].as_str().unwrap();
        assert!(
            body.contains(&format!("\"{id}\"")),
            "pane {id} is not in SettingsPanes.map"
        );
    }
}

#[test]
fn pane_link_table_matches_the_swift_map_exactly() {
    let swift = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../exec/mac/Sources/NFExecCore/Tools+Settings.swift"
    ))
    .unwrap();
    let know: Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../spec/os_terms/macos_gui.json"
        ))
        .unwrap(),
    )
    .unwrap();
    for l in know["pane_links"].as_array().unwrap() {
        let id = l["id"].as_str().unwrap();
        let mut target = l["ext"].as_str().unwrap().to_string();
        if let Some(a) = l["anchor"].as_str() {
            target = format!("{target}?{a}");
        }
        assert!(
            swift.contains(&format!("\"{id}\": \"{target}\"")),
            "pane_links {id} -> {target} differs from SettingsPanes.map"
        );
        assert_eq!(l["on_disk_27"], true, "{id}");
    }
    assert!(know["pane_links"].as_array().unwrap().len() >= 98);
}

#[test]
fn notification_center_opens_from_the_clock_and_closes_on_escape() {
    for t in [
        "open the notification center",
        "open notification centre",
        "show me the notification center",
        "bring up the notifications panel",
        "click on the notification center",
    ] {
        is(t, "menubar_click", json!({"item": "clock"}));
    }
    is(
        "close the notification center",
        "ui_key",
        json!({"chord": "esc"}),
    );
    // the settings pane keeps its own words
    let (tool, a) = one("open notification settings");
    assert_eq!(tool, "settings_open", "{a}");
}

#[test]
fn a_reason_after_a_window_move_does_not_hide_the_command() {
    let calls = run(
        "Um okay uh could you just shift the terminal towards the right side because I can't see the main window.",
        Platform::MacOs,
    )
    .expect("deferred");
    let names: Vec<&str> = calls.iter().map(|c| c.0.as_str()).collect();
    assert_eq!(names, ["window_arrange"], "{calls:?}");
    assert_eq!(calls[0].1["windows"][0]["app"], "terminal");
    assert_eq!(calls[0].1["position"], "right");
}

#[test]
fn a_menu_bar_thing_is_named_with_where_it_is() {
    for t in [
        "on the Apple logo",
        "click on the Apple logo at the top left",
        "could you please click on the Apple logo which is on the screen at the top right",
        "I mean could you please click on on the Apple logo at the top left",
        "press the apple icon in the top left corner",
    ] {
        is(t, "menu_select", json!({"path": ["Apple"]}));
    }
    for (t, item) in [
        ("could you please select Wi-Fi at the top right", "wifi"),
        ("click on the battery in the top right corner", "battery"),
        ("tap on bluetooth at the top", "bluetooth"),
    ] {
        is(t, "menubar_click", json!({"item": item}));
    }
}
