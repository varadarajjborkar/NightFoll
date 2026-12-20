//! Exhaustive table tests for the fast path: what it must match exactly and
//! what it must hand to the planner.

use nf_config::FastPathConfig;
use nf_core_types::{Platform, ToolCatalog};
use nf_fastpath::{AppIndex, Decision, DeferReason, FastContext, FastPath};
use nf_planner::{ToolSet, ToolSetOptions};
use serde_json::{json, Value};

fn fp() -> &'static FastPath {
    static FP: std::sync::OnceLock<FastPath> = std::sync::OnceLock::new();
    FP.get_or_init(|| {
        FastPath::new(&FastPathConfig::default()).with_apps(AppIndex::new([
            "Two Dots",
            "1Password",
            "Spotify",
        ]))
    })
}

fn ctx_browser() -> FastContext {
    FastContext {
        frontmost_app: Some("Google Chrome".into()),
        ..Default::default()
    }
}

/// Calls produced for `text` as (name, args) pairs, or None when deferred.
fn calls(text: &str) -> Option<Vec<(String, Value)>> {
    calls_in(text, &FastContext::default())
}

fn calls_in(text: &str, ctx: &FastContext) -> Option<Vec<(String, Value)>> {
    match fp().decide(text, ctx) {
        Decision::Match(m) => Some(m.calls.into_iter().map(|c| (c.name, c.arguments)).collect()),
        Decision::Defer(_) => None,
    }
}

fn reason(text: &str, ctx: &FastContext) -> DeferReason {
    match fp().decide(text, ctx) {
        Decision::Defer(r) => r,
        Decision::Match(m) => panic!("{text:?} matched {:?}", m.calls),
    }
}

fn expect_one(table: &[(&str, &str, Value)]) {
    for (text, name, args) in table {
        let got =
            calls(text).unwrap_or_else(|| panic!("{text:?} deferred but should match {name}"));
        assert_eq!(got.len(), 1, "{text:?} gave {got:?}");
        assert_eq!(got[0].0, *name, "{text:?}");
        assert_eq!(got[0].1, *args, "{text:?}");
    }
}

fn expect_defer(texts: &[&str]) {
    for t in texts {
        if let Some(c) = calls(t) {
            panic!("{t:?} must defer to the planner but matched {c:?}");
        }
    }
}

#[test]
fn volume_relative_with_amount() {
    expect_one(&[
        (
            "turn the volume down 20%",
            "audio_change_volume",
            json!({"delta": -20}),
        ),
        (
            "turn the volume down by 20 percent",
            "audio_change_volume",
            json!({"delta": -20}),
        ),
        (
            "decrease the volume by 20",
            "audio_change_volume",
            json!({"delta": -20}),
        ),
        (
            "Decrease the volume by twenty",
            "audio_change_volume",
            json!({"delta": -20}),
        ),
        (
            "reduce volume by 15 percent",
            "audio_change_volume",
            json!({"delta": -15}),
        ),
        (
            "lower the volume by thirty",
            "audio_change_volume",
            json!({"delta": -30}),
        ),
        (
            "increase the volume by 10",
            "audio_change_volume",
            json!({"delta": 10}),
        ),
        (
            "increase volume by twenty five percent",
            "audio_change_volume",
            json!({"delta": 25}),
        ),
        (
            "raise the volume by 5",
            "audio_change_volume",
            json!({"delta": 5}),
        ),
        (
            "turn up the volume by 30",
            "audio_change_volume",
            json!({"delta": 30}),
        ),
        (
            "turn down the volume by 30",
            "audio_change_volume",
            json!({"delta": -30}),
        ),
        (
            "turn the volume up by ten",
            "audio_change_volume",
            json!({"delta": 10}),
        ),
        (
            "volume down 20",
            "audio_change_volume",
            json!({"delta": -20}),
        ),
        (
            "volume up by 5 percent",
            "audio_change_volume",
            json!({"delta": 5}),
        ),
        (
            "bring the volume down by forty",
            "audio_change_volume",
            json!({"delta": -40}),
        ),
        (
            "bump up the volume by 10",
            "audio_change_volume",
            json!({"delta": 10}),
        ),
        (
            "increase the sound by 10",
            "audio_change_volume",
            json!({"delta": 10}),
        ),
        (
            "reduce the audio by 25",
            "audio_change_volume",
            json!({"delta": -25}),
        ),
        (
            "decrease my laptop volume by 5",
            "audio_change_volume",
            json!({"delta": -5}),
        ),
        (
            "lower the volume by one hundred",
            "audio_change_volume",
            json!({"delta": -100}),
        ),
        (
            "Please decrease the volume by 20 percent please",
            "audio_change_volume",
            json!({"delta": -20}),
        ),
        (
            "hey nightfoll can you reduce the volume by fifteen",
            "audio_change_volume",
            json!({"delta": -15}),
        ),
        (
            "decrease the volume by twenty-five",
            "audio_change_volume",
            json!({"delta": -25}),
        ),
    ]);
}

#[test]
fn volume_relative_without_amount_uses_default_step() {
    expect_one(&[
        ("volume up", "audio_change_volume", json!({"delta": 10})),
        ("volume down", "audio_change_volume", json!({"delta": -10})),
        (
            "turn the volume up",
            "audio_change_volume",
            json!({"delta": 10}),
        ),
        (
            "turn the volume down",
            "audio_change_volume",
            json!({"delta": -10}),
        ),
        (
            "increase the volume",
            "audio_change_volume",
            json!({"delta": 10}),
        ),
        (
            "decrease the volume",
            "audio_change_volume",
            json!({"delta": -10}),
        ),
        (
            "lower the volume",
            "audio_change_volume",
            json!({"delta": -10}),
        ),
        (
            "reduce volume",
            "audio_change_volume",
            json!({"delta": -10}),
        ),
        (
            "turn up the volume",
            "audio_change_volume",
            json!({"delta": 10}),
        ),
        (
            "make volume less",
            "audio_change_volume",
            json!({"delta": -10}),
        ),
        (
            "make the volume more",
            "audio_change_volume",
            json!({"delta": 10}),
        ),
        (
            "make the volume lower",
            "audio_change_volume",
            json!({"delta": -10}),
        ),
        (
            "make it louder",
            "audio_change_volume",
            json!({"delta": 10}),
        ),
        ("louder", "audio_change_volume", json!({"delta": 10})),
        (
            "quieter please",
            "audio_change_volume",
            json!({"delta": -10}),
        ),
        ("softer", "audio_change_volume", json!({"delta": -10})),
        ("more volume", "audio_change_volume", json!({"delta": 10})),
        ("less volume", "audio_change_volume", json!({"delta": -10})),
        ("volume higher", "audio_change_volume", json!({"delta": 10})),
    ]);
}

#[test]
fn custom_default_step_is_used() {
    let cfg = FastPathConfig {
        enabled: true,
        default_step: 5,
        ..Default::default()
    };
    let f = FastPath::new(&cfg);
    let m = f.decide("volume up", &FastContext::default());
    assert_eq!(m.matched().unwrap().calls[0].arguments, json!({"delta": 5}));
}

#[test]
fn volume_absolute() {
    expect_one(&[
        (
            "set the volume to 50",
            "audio_set_volume",
            json!({"percent": 50}),
        ),
        (
            "set volume to fifty percent",
            "audio_set_volume",
            json!({"percent": 50}),
        ),
        (
            "set the volume to 30%",
            "audio_set_volume",
            json!({"percent": 30}),
        ),
        ("volume 30", "audio_set_volume", json!({"percent": 30})),
        ("volume to 70", "audio_set_volume", json!({"percent": 70})),
        (
            "volume at seventy",
            "audio_set_volume",
            json!({"percent": 70}),
        ),
        (
            "make the volume 40 percent",
            "audio_set_volume",
            json!({"percent": 40}),
        ),
        (
            "change the volume to 25",
            "audio_set_volume",
            json!({"percent": 25}),
        ),
        (
            "turn the volume to 60",
            "audio_set_volume",
            json!({"percent": 60}),
        ),
        (
            "decrease the volume to 20",
            "audio_set_volume",
            json!({"percent": 20}),
        ),
        (
            "increase the volume to eighty",
            "audio_set_volume",
            json!({"percent": 80}),
        ),
        (
            "turn the volume down to 15",
            "audio_set_volume",
            json!({"percent": 15}),
        ),
        (
            "set the sound to 35",
            "audio_set_volume",
            json!({"percent": 35}),
        ),
        (
            "set the volume to zero",
            "audio_set_volume",
            json!({"percent": 0}),
        ),
        (
            "set the volume to 100",
            "audio_set_volume",
            json!({"percent": 100}),
        ),
        (
            "set volume to one hundred percent",
            "audio_set_volume",
            json!({"percent": 100}),
        ),
        (
            "set the volume to max",
            "audio_set_volume",
            json!({"percent": 100}),
        ),
        ("max volume", "audio_set_volume", json!({"percent": 100})),
        ("full volume", "audio_set_volume", json!({"percent": 100})),
        (
            "set the volume to half",
            "audio_set_volume",
            json!({"percent": 50}),
        ),
        ("half volume", "audio_set_volume", json!({"percent": 50})),
        ("minimum volume", "audio_set_volume", json!({"percent": 0})),
        (
            "set my mac volume to 45",
            "audio_set_volume",
            json!({"percent": 45}),
        ),
    ]);
}

#[test]
fn mute_unmute_and_query() {
    expect_one(&[
        ("mute", "audio_mute", json!({"muted": true})),
        ("mute the volume", "audio_mute", json!({"muted": true})),
        ("mute the sound", "audio_mute", json!({"muted": true})),
        ("mute my mac", "audio_mute", json!({"muted": true})),
        ("Mute.", "audio_mute", json!({"muted": true})),
        ("unmute", "audio_mute", json!({"muted": false})),
        ("unmute the volume", "audio_mute", json!({"muted": false})),
        ("turn off the sound", "audio_mute", json!({"muted": true})),
        ("turn the sound off", "audio_mute", json!({"muted": true})),
        ("turn on the sound", "audio_mute", json!({"muted": false})),
        ("what is the volume", "audio_get_volume", json!({})),
        ("what's the current volume", "audio_get_volume", json!({})),
        ("check the volume level", "audio_get_volume", json!({})),
    ]);
}

#[test]
fn brightness() {
    expect_one(&[
        (
            "set the brightness to 50",
            "display_set_brightness",
            json!({"percent": 50}),
        ),
        (
            "brightness 80",
            "display_set_brightness",
            json!({"percent": 80}),
        ),
        (
            "set screen brightness to seventy five percent",
            "display_set_brightness",
            json!({"percent": 75}),
        ),
        (
            "increase the brightness by 20",
            "display_change_brightness",
            json!({"delta": 20}),
        ),
        (
            "decrease brightness by ten percent",
            "display_change_brightness",
            json!({"delta": -10}),
        ),
        (
            "turn the brightness down by 30",
            "display_change_brightness",
            json!({"delta": -30}),
        ),
        (
            "brightness up",
            "display_change_brightness",
            json!({"delta": 10}),
        ),
        (
            "brightness down",
            "display_change_brightness",
            json!({"delta": -10}),
        ),
        (
            "increase the brightness",
            "display_change_brightness",
            json!({"delta": 10}),
        ),
        (
            "lower the screen brightness",
            "display_change_brightness",
            json!({"delta": -10}),
        ),
        (
            "make it brighter",
            "display_change_brightness",
            json!({"delta": 10}),
        ),
        ("dimmer", "display_change_brightness", json!({"delta": -10})),
        (
            "dim the screen",
            "display_change_brightness",
            json!({"delta": -10}),
        ),
        (
            "brighten the display",
            "display_change_brightness",
            json!({"delta": 10}),
        ),
        (
            "make the screen brighter",
            "display_change_brightness",
            json!({"delta": 10}),
        ),
        (
            "max brightness",
            "display_set_brightness",
            json!({"percent": 100}),
        ),
        (
            "set brightness to half",
            "display_set_brightness",
            json!({"percent": 50}),
        ),
    ]);
}

#[test]
fn dark_mode_and_night_light() {
    expect_one(&[
        (
            "turn on dark mode",
            "display_set_dark_mode",
            json!({"enabled": true}),
        ),
        (
            "turn off dark mode",
            "display_set_dark_mode",
            json!({"enabled": false}),
        ),
        (
            "switch on the dark mode",
            "display_set_dark_mode",
            json!({"enabled": true}),
        ),
        (
            "dark mode on",
            "display_set_dark_mode",
            json!({"enabled": true}),
        ),
        (
            "dark mode off",
            "display_set_dark_mode",
            json!({"enabled": false}),
        ),
        (
            "enable dark mode",
            "display_set_dark_mode",
            json!({"enabled": true}),
        ),
        (
            "disable dark mode",
            "display_set_dark_mode",
            json!({"enabled": false}),
        ),
        (
            "switch to dark mode",
            "display_set_dark_mode",
            json!({"enabled": true}),
        ),
        (
            "switch to light mode",
            "display_set_dark_mode",
            json!({"enabled": false}),
        ),
        (
            "use light mode",
            "display_set_dark_mode",
            json!({"enabled": false}),
        ),
        (
            "turn dark mode on",
            "display_set_dark_mode",
            json!({"enabled": true}),
        ),
        (
            "set appearance to dark",
            "display_set_dark_mode",
            json!({"enabled": true}),
        ),
        (
            "change to the dark theme",
            "display_set_dark_mode",
            json!({"enabled": true}),
        ),
        (
            "turn on night shift",
            "display_set_night_light",
            json!({"enabled": true}),
        ),
        (
            "turn off night light",
            "display_set_night_light",
            json!({"enabled": false}),
        ),
        (
            "enable night light",
            "display_set_night_light",
            json!({"enabled": true}),
        ),
        (
            "night shift off",
            "display_set_night_light",
            json!({"enabled": false}),
        ),
    ]);
}

#[test]
fn system_toggles() {
    expect_one(&[
        (
            "turn on wifi",
            "system_toggle",
            json!({"feature": "wifi", "enabled": true}),
        ),
        (
            "turn off Wi-Fi",
            "system_toggle",
            json!({"feature": "wifi", "enabled": false}),
        ),
        (
            "turn wifi off",
            "system_toggle",
            json!({"feature": "wifi", "enabled": false}),
        ),
        (
            "turn off the bluetooth",
            "system_toggle",
            json!({"feature": "bluetooth", "enabled": false}),
        ),
        (
            "enable bluetooth",
            "system_toggle",
            json!({"feature": "bluetooth", "enabled": true}),
        ),
        (
            "disable bluetooth",
            "system_toggle",
            json!({"feature": "bluetooth", "enabled": false}),
        ),
        (
            "switch on bluetooth",
            "system_toggle",
            json!({"feature": "bluetooth", "enabled": true}),
        ),
        (
            "turn on do not disturb",
            "system_toggle",
            json!({"feature": "do_not_disturb", "enabled": true}),
        ),
        (
            "turn off don't disturb",
            "system_toggle",
            json!({"feature": "do_not_disturb", "enabled": false}),
        ),
        (
            "turn on airplane mode",
            "system_toggle",
            json!({"feature": "airplane_mode", "enabled": true}),
        ),
        (
            "turn off flight mode",
            "system_toggle",
            json!({"feature": "airplane_mode", "enabled": false}),
        ),
        (
            "turn on aeroplane mode",
            "system_toggle",
            json!({"feature": "airplane_mode", "enabled": true}),
        ),
        (
            "dnd on",
            "system_toggle",
            json!({"feature": "do_not_disturb", "enabled": true}),
        ),
        (
            "bluetooth off",
            "system_toggle",
            json!({"feature": "bluetooth", "enabled": false}),
        ),
    ]);
}

#[test]
fn settings_panes() {
    expect_one(&[
        (
            "open the settings of bluetooth",
            "settings_open",
            json!({"pane": "bluetooth"}),
        ),
        (
            "open settings of bluetooth",
            "settings_open",
            json!({"pane": "bluetooth"}),
        ),
        (
            "open bluetooth settings",
            "settings_open",
            json!({"pane": "bluetooth"}),
        ),
        (
            "open the bluetooth settings",
            "settings_open",
            json!({"pane": "bluetooth"}),
        ),
        (
            "show me the wifi settings",
            "settings_open",
            json!({"pane": "wifi"}),
        ),
        (
            "open wi-fi settings",
            "settings_open",
            json!({"pane": "wifi"}),
        ),
        (
            "show me settings for display",
            "settings_open",
            json!({"pane": "displays"}),
        ),
        (
            "open sound settings",
            "settings_open",
            json!({"pane": "sound"}),
        ),
        (
            "open display settings",
            "settings_open",
            json!({"pane": "displays"}),
        ),
        (
            "open the battery settings",
            "settings_open",
            json!({"pane": "battery"}),
        ),
        (
            "go to keyboard settings",
            "settings_open",
            json!({"pane": "keyboard"}),
        ),
        (
            "open camera privacy settings",
            "settings_open",
            json!({"pane": "privacy_camera"}),
        ),
        (
            "open microphone permissions settings",
            "settings_open",
            json!({"pane": "privacy_microphone"}),
        ),
        (
            "open privacy settings",
            "settings_open",
            json!({"pane": "privacy"}),
        ),
        (
            "open network settings",
            "settings_open",
            json!({"pane": "network"}),
        ),
        (
            "open notification settings",
            "settings_open",
            json!({"pane": "notifications"}),
        ),
        (
            "open software update settings",
            "settings_open",
            json!({"pane": "software_update"}),
        ),
        (
            "open date and time settings",
            "settings_open",
            json!({"pane": "date_time"}),
        ),
        ("open settings", "settings_open", json!({"pane": "general"})),
        (
            "open system settings",
            "settings_open",
            json!({"pane": "general"}),
        ),
        (
            "open the system preferences",
            "settings_open",
            json!({"pane": "general"}),
        ),
        (
            "open settings and go to bluetooth",
            "settings_open",
            json!({"pane": "bluetooth"}),
        ),
        (
            "open bluetooth",
            "settings_open",
            json!({"pane": "bluetooth"}),
        ),
        (
            "open the trackpad settings",
            "settings_open",
            json!({"pane": "trackpad"}),
        ),
    ]);
}

#[test]
fn tabs_and_browser() {
    expect_one(&[
        ("close that tab", "browser_tab_close", json!({})),
        ("close this tab", "browser_tab_close", json!({})),
        ("close the current tab", "browser_tab_close", json!({})),
        ("close tab", "browser_tab_close", json!({})),
        ("close the tab", "browser_tab_close", json!({})),
        ("close tab 3", "browser_tab_close", json!({"index": 3})),
        (
            "close the third tab",
            "browser_tab_close",
            json!({"index": 3}),
        ),
        ("change tab to 3", "browser_tab_switch", json!({"index": 3})),
        (
            "change the tab to two",
            "browser_tab_switch",
            json!({"index": 2}),
        ),
        ("switch to tab 2", "browser_tab_switch", json!({"index": 2})),
        ("go to tab five", "browser_tab_switch", json!({"index": 5})),
        (
            "go to the second tab",
            "browser_tab_switch",
            json!({"index": 2}),
        ),
        (
            "switch to the 4th tab",
            "browser_tab_switch",
            json!({"index": 4}),
        ),
        ("tab 1", "browser_tab_switch", json!({"index": 1})),
        (
            "go to the last tab",
            "browser_tab_switch",
            json!({"index": -1}),
        ),
        (
            "switch to the gmail tab",
            "browser_tab_switch",
            json!({"match": "gmail"}),
        ),
        (
            "go to the YouTube tab",
            "browser_tab_switch",
            json!({"match": "YouTube"}),
        ),
        ("open a new tab", "browser_tab_new", json!({})),
        ("new tab", "browser_tab_new", json!({})),
        ("open another tab", "browser_tab_new", json!({})),
        ("reload the page", "browser_reload", json!({})),
        ("refresh this tab", "browser_reload", json!({})),
        ("refresh", "browser_reload", json!({})),
    ]);
}

#[test]
fn state_getters_answer_questions_without_acting() {
    expect_one(&[
        (
            "what is the brightness",
            "display_get_brightness",
            json!({}),
        ),
        (
            "whats the screen brightness",
            "display_get_brightness",
            json!({}),
        ),
        (
            "check the brightness level",
            "display_get_brightness",
            json!({}),
        ),
        (
            "how bright is my screen",
            "display_get_brightness",
            json!({}),
        ),
        ("is dark mode on", "display_get_dark_mode", json!({})),
        (
            "is the dark mode enabled",
            "display_get_dark_mode",
            json!({}),
        ),
        ("is dark mode off", "display_get_dark_mode", json!({})),
        (
            "check if dark mode is on",
            "display_get_dark_mode",
            json!({}),
        ),
        ("am i in dark mode", "display_get_dark_mode", json!({})),
        (
            "is wifi on",
            "system_get_toggle",
            json!({"feature": "wifi"}),
        ),
        (
            "is the bluetooth off",
            "system_get_toggle",
            json!({"feature": "bluetooth"}),
        ),
        (
            "is do not disturb on",
            "system_get_toggle",
            json!({"feature": "do_not_disturb"}),
        ),
        (
            "is dnd turned on",
            "system_get_toggle",
            json!({"feature": "do_not_disturb"}),
        ),
        (
            "is airplane mode on",
            "system_get_toggle",
            json!({"feature": "airplane_mode"}),
        ),
        (
            "check if bluetooth is on",
            "system_get_toggle",
            json!({"feature": "bluetooth"}),
        ),
        (
            "what is the status of wifi",
            "system_get_toggle",
            json!({"feature": "wifi"}),
        ),
    ]);
    // the setters keep their own rules
    expect_one(&[
        (
            "turn on wifi",
            "system_toggle",
            json!({"feature": "wifi", "enabled": true}),
        ),
        (
            "wifi off",
            "system_toggle",
            json!({"feature": "wifi", "enabled": false}),
        ),
        (
            "turn on dark mode",
            "display_set_dark_mode",
            json!({"enabled": true}),
        ),
        (
            "brightness 40",
            "display_set_brightness",
            json!({"percent": 40}),
        ),
    ]);
    // not exact questions: left to the planner
    expect_defer(&[
        "is it dark",
        "is the wifi fast",
        "is wifi",
        "how is the brightness doing today",
    ]);
}

#[test]
fn next_and_previous_tab_do_not_need_a_browser_in_front() {
    assert_eq!(
        calls_in("next tab", &ctx_browser()).unwrap(),
        vec![(
            "browser_tab_switch".to_string(),
            json!({"relative": "next"})
        )]
    );
    assert_eq!(
        calls_in("go to the previous tab", &ctx_browser()).unwrap(),
        vec![(
            "browser_tab_switch".to_string(),
            json!({"relative": "previous"})
        )]
    );
    // No browser in front: the executor picks the browser the user is looking at.
    let terminal = FastContext {
        frontmost_app: Some("Terminal".into()),
        ..Default::default()
    };
    assert_eq!(
        calls_in("switch to the next tab", &terminal).unwrap(),
        vec![(
            "browser_tab_switch".to_string(),
            json!({"relative": "next"})
        )]
    );
    let safari = FastContext {
        frontmost_app: Some("Safari".into()),
        ..Default::default()
    };
    assert!(calls_in("next tab", &safari).is_some());
    let comet = FastContext {
        frontmost_app: Some("Comet".into()),
        ..Default::default()
    };
    assert!(calls_in("next tab", &comet).is_some());
}

#[test]
fn windows_camera_screenshot_system_media() {
    expect_one(&[
        ("minimize this window", "window_minimize", json!({})),
        ("minimise the window", "window_minimize", json!({})),
        ("maximize the window", "window_maximize", json!({})),
        ("close this window", "window_close", json!({})),
        ("close the current window", "window_close", json!({})),
        (
            "move this window to the next display",
            "window_move_to_display",
            json!({"display": "next"}),
        ),
        (
            "move the window to the primary screen",
            "window_move_to_display",
            json!({"display": "main"}),
        ),
        (
            "move this window to display 2",
            "window_move_to_display",
            json!({"display": "2"}),
        ),
        (
            "move the window to the second monitor",
            "window_move_to_display",
            json!({"display": "2"}),
        ),
        ("open the camera", "camera_open", json!({})),
        ("turn on the camera", "camera_open", json!({})),
        ("open camera", "camera_open", json!({})),
        ("launch the camera app", "camera_open", json!({})),
        ("turn on my webcam", "camera_open", json!({})),
        ("take a screenshot", "system_screenshot", json!({})),
        ("screenshot", "system_screenshot", json!({})),
        (
            "take a screenshot of this window",
            "system_screenshot",
            json!({"target": "window"}),
        ),
        ("lock the screen", "system_lock", json!({})),
        ("lock my laptop", "system_lock", json!({})),
        ("put the computer to sleep", "system_sleep", json!({})),
        ("pause", "media_play_pause", json!({})),
        ("play", "media_play_pause", json!({})),
        ("pause the music", "media_play_pause", json!({})),
        ("resume the video", "media_play_pause", json!({})),
        ("next song", "media_next", json!({})),
        ("skip this track", "media_next", json!({})),
        ("play the next one", "media_next", json!({})),
        ("previous track", "media_previous", json!({})),
        ("what apps are running", "app_list_running", json!({})),
    ]);
}

#[test]
fn apps() {
    expect_one(&[
        ("open Safari", "app_open", json!({"app": "Safari"})),
        ("open safari", "app_open", json!({"app": "safari"})),
        ("open the Notes app", "app_open", json!({"app": "Notes"})),
        ("launch Spotify", "app_open", json!({"app": "Spotify"})),
        (
            "please open Google Chrome",
            "app_open",
            json!({"app": "Google Chrome"}),
        ),
        (
            "start Visual Studio Code",
            "app_open",
            json!({"app": "Visual Studio Code"}),
        ),
        ("open WhatsApp.", "app_open", json!({"app": "WhatsApp"})),
        ("open Two Dots", "app_open", json!({"app": "Two Dots"})),
        ("open 1Password", "app_open", json!({"app": "1Password"})),
        (
            "can you open slack for me",
            "app_open",
            json!({"app": "slack"}),
        ),
        ("quit Slack", "app_quit", json!({"app": "Slack"})),
        ("quit the Safari app", "app_quit", json!({"app": "Safari"})),
        ("close the Slack app", "app_quit", json!({"app": "Slack"})),
        (
            "force quit Chrome",
            "app_quit",
            json!({"app": "Chrome", "force": true}),
        ),
        ("hide Slack", "app_hide", json!({"app": "Slack"})),
        (
            "switch to the Slack app",
            "app_focus",
            json!({"app": "Slack"}),
        ),
        (
            "bring Safari to the front",
            "app_focus",
            json!({"app": "Safari"}),
        ),
        (
            "remove Slack from the dock",
            "dock_remove",
            json!({"app": "Slack"}),
        ),
        (
            "remove Slack from dock",
            "dock_remove",
            json!({"app": "Slack"}),
        ),
        (
            "remove the Slack app from the taskbar",
            "dock_remove",
            json!({"app": "Slack"}),
        ),
        (
            "unpin Slack from the taskbar",
            "dock_remove",
            json!({"app": "Slack"}),
        ),
        (
            "take Slack off the dock",
            "dock_remove",
            json!({"app": "Slack"}),
        ),
        ("add Notes to the dock", "dock_add", json!({"app": "Notes"})),
        (
            "pin Chrome to the taskbar",
            "dock_add",
            json!({"app": "Chrome"}),
        ),
    ]);
}

#[test]
fn compound_commands_match_only_when_every_part_matches() {
    let m = calls("open Safari and turn the volume down 20 percent").unwrap();
    assert_eq!(m.len(), 2);
    assert_eq!(m[0], ("app_open".to_string(), json!({"app": "Safari"})));
    assert_eq!(
        m[1],
        ("audio_change_volume".to_string(), json!({"delta": -20}))
    );
    let m = calls("mute and then turn on dark mode").unwrap();
    assert_eq!(m.len(), 2);
    let m = calls("close this tab then open a new tab").unwrap();
    assert_eq!(m[0].0, "browser_tab_close");
    assert_eq!(m[1].0, "browser_tab_new");
    // A bare app name after an app verb takes that verb.
    let two = calls("open Safari and chrome").expect("verb carried over");
    assert_eq!(two.len(), 2);
    assert_eq!(two[1], ("app_open".to_string(), json!({"app": "chrome"})));
    assert_eq!(
        reason("open Safari and the lights", &FastContext::default()),
        DeferReason::CompoundPartial
    );
    assert_eq!(
        reason("mute and write an email to John", &FastContext::default()),
        DeferReason::CompoundPartial
    );
    assert_eq!(
        reason(
            "mute and then open the weather and then lock the screen and then sleep and mute",
            &FastContext::default()
        ),
        DeferReason::CompoundPartial
    );
}

#[test]
fn must_defer_pronouns_vague_and_unknown() {
    expect_defer(&[
        "turn it up",
        "turn it down",
        "make it darker",
        "close it",
        "close that",
        "open it",
        "open that",
        "open this",
        "mute it",
        "turn the volume down a little",
        "turn the volume down a lot",
        "turn the volume up a bit",
        "make the volume a little less",
        "slightly lower the volume",
        "volume",
        "the volume",
        "increase",
        "decrease",
        "mute everything except music",
        "toggle wifi",
        "toggle dark mode",
        "dark mode",
        "light mode",
        "turn off light mode",
        "play despacito",
        "play some music by Arijit Singh",
        "stop the music",
        "open my notes",
        "open the file report.pdf",
        "open the projects folder",
        "open a new document",
        "open dark mode",
        "open volume",
        "open settings for chrome",
        "open chrome settings",
        "open camera settings",
        "close all tabs",
        "close the window and quit",
        "quit",
        "hide",
        "remove it from the dock",
        "remove from the dock",
        "unpin Slack",
        "switch to Slack",
        "tab",
        "go to tab",
        "go to tab zero",
        "close tab 0",
        "close tab 1000",
        "take a picture",
        "send an email to john",
        "what time is it",
        "tell me a joke",
        "",
        "   ",
        "please",
        "um",
        "ok",
    ]);
}

#[test]
fn must_defer_out_of_range_numbers() {
    for t in [
        "set the volume to 150",
        "increase the volume by 150",
        "decrease the volume by 0",
        "set the brightness to 101",
        "increase brightness by 200",
        "go to tab 0",
        "change tab to 150",
    ] {
        assert!(calls(t).is_none(), "{t:?} must defer");
    }
    assert_eq!(
        reason("set the volume to 150", &FastContext::default()),
        DeferReason::OutOfRange
    );
    assert_eq!(
        reason("decrease the volume by 0", &FastContext::default()),
        DeferReason::OutOfRange
    );
}

#[test]
fn long_text_defers_and_disabled_defers() {
    let long = format!("open Safari {}", "and mute ".repeat(30));
    assert_eq!(reason(&long, &FastContext::default()), DeferReason::NoMatch);
    let f = FastPath::new(&FastPathConfig {
        enabled: false,
        default_step: 10,
        ..Default::default()
    });
    assert!(matches!(
        f.decide("mute", &FastContext::default()),
        Decision::Defer(DeferReason::Disabled)
    ));
    assert_eq!(reason("", &FastContext::default()), DeferReason::Empty);
}

#[test]
fn unavailable_tools_defer() {
    let f =
        FastPath::new(&FastPathConfig::default()).with_available_tools(["app_open".to_string()]);
    assert!(f
        .decide("open Safari", &FastContext::default())
        .matched()
        .is_some());
    assert!(matches!(
        f.decide("mute", &FastContext::default()),
        Decision::Defer(DeferReason::ToolUnavailable)
    ));
}

#[test]
fn rule_names_are_reported() {
    let d = fp().decide("open Safari and mute", &FastContext::default());
    assert_eq!(d.matched().unwrap().rules, vec!["app.open", "volume.mute"]);
}

/// Every call produced by every positive phrase passes the strict schema
/// validation the planner path uses, so the fast path can never emit
/// something the executor contract rejects.
#[test]
fn all_outputs_validate_against_the_spec_schema() {
    let tools = ToolSet::new(
        &ToolCatalog::embedded(),
        &ToolSetOptions::for_platform(Platform::MacOs),
    )
    .unwrap();
    let phrases = [
        "turn the volume down 20%",
        "set the volume to 50",
        "mute",
        "unmute",
        "what is the volume",
        "increase the brightness by 20",
        "set the brightness to 50",
        "turn on dark mode",
        "turn off night shift",
        "turn on wifi",
        "turn on do not disturb",
        "turn on airplane mode",
        "open the settings of bluetooth",
        "close that tab",
        "go to the third tab",
        "switch to the gmail tab",
        "open a new tab",
        "reload the page",
        "minimize this window",
        "move this window to display 2",
        "open the camera",
        "take a screenshot",
        "take a screenshot of this window",
        "lock the screen",
        "put the computer to sleep",
        "pause",
        "next song",
        "previous track",
        "what apps are running",
        "open Safari",
        "quit Slack",
        "force quit Chrome",
        "hide Slack",
        "switch to the Slack app",
        "remove Slack from the dock",
        "add Notes to the dock",
        "set the volume to max",
        "what is the brightness",
        "is dark mode on",
        "is wifi on",
        "is airplane mode on",
    ];
    for p in phrases {
        let m = fp().decide(p, &FastContext::default());
        let m = m.matched().unwrap_or_else(|| panic!("{p:?} should match"));
        for c in &m.calls {
            tools
                .validate(c)
                .unwrap_or_else(|e| panic!("{p:?} produced invalid {c:?}: {e:?}"));
        }
    }
    let ctx = ctx_browser();
    for p in ["next tab", "previous tab"] {
        let m = fp().decide(p, &ctx);
        for c in &m.matched().unwrap().calls {
            tools.validate(c).unwrap();
        }
    }
}

/// Property: no rule can emit a volume or brightness value the schema rejects,
/// for every integer the grammar can express.
#[test]
fn numeric_sweep_never_emits_invalid_arguments() {
    let tools = ToolSet::new(
        &ToolCatalog::embedded(),
        &ToolSetOptions::for_platform(Platform::MacOs),
    )
    .unwrap();
    let f = fp();
    let ctx = FastContext::default();
    for n in 0..=1100 {
        for tpl in [
            "set the volume to {n}",
            "decrease the volume by {n}",
            "increase the volume by {n} percent",
            "brightness {n}",
            "decrease brightness by {n}",
            "go to tab {n}",
            "close tab {n}",
            "set volume to {n}%",
        ] {
            let text = tpl.replace("{n}", &n.to_string());
            if let Decision::Match(m) = f.decide(&text, &ctx) {
                for c in &m.calls {
                    tools
                        .validate(c)
                        .unwrap_or_else(|e| panic!("{text:?} gave invalid {c:?}: {e:?}"));
                }
            }
        }
    }
}

#[test]
fn spoken_numbers_zero_to_hundred_match_digits() {
    const ONES: [&str; 10] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
    ];
    const TEENS: [&str; 10] = [
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 8] = [
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    let mut words: Vec<(String, i64)> = Vec::new();
    for (i, w) in ONES.iter().enumerate() {
        words.push((w.to_string(), i as i64));
    }
    for (i, w) in TEENS.iter().enumerate() {
        words.push((w.to_string(), 10 + i as i64));
    }
    for (ti, t) in TENS.iter().enumerate() {
        words.push((t.to_string(), 20 + 10 * ti as i64));
        for (oi, o) in ONES.iter().enumerate().skip(1) {
            words.push((format!("{t} {o}"), 20 + 10 * ti as i64 + oi as i64));
            words.push((format!("{t}-{o}"), 20 + 10 * ti as i64 + oi as i64));
        }
    }
    words.push(("one hundred".into(), 100));
    words.push(("a hundred".into(), 100));
    words.push(("hundred".into(), 100));
    assert_eq!(words.len(), 10 + 10 + 8 + 8 * 9 * 2 + 3);
    for (w, v) in words {
        let got = calls(&format!("set the volume to {w} percent")).unwrap_or_else(|| panic!("{w}"));
        assert_eq!(got[0].1, json!({"percent": v}), "{w}");
    }
}
