//! Window layouts (macOS): split between apps, ratios, sides, grids, bigger and smaller. Every phrase
//! ends in `window_arrange`; vague or unfit requests are left to the planner.

use nf_config::FastPathConfig;
use nf_core_types::{ContextSnapshot, Platform};
use nf_fastpath::{AppIndex, Decision, FastPath};
use serde_json::{json, Value};

fn fp(platform: Platform) -> FastPath {
    FastPath::new(&FastPathConfig::default())
        .with_apps(AppIndex::new([
            "Comet", "WhatsApp", "Notes", "Terminal", "Safari", "Slack", "Spotify", "Zoom",
        ]))
        .with_platform(platform)
}

fn run(text: &str) -> Option<Vec<(String, Value)>> {
    match fp(Platform::MacOs).decide(text, &ContextSnapshot::default()) {
        Decision::Match(m) => Some(m.calls.into_iter().map(|c| (c.name, c.arguments)).collect()),
        Decision::Defer(_) => None,
    }
}

fn args(text: &str) -> Value {
    let c = run(text).unwrap_or_else(|| panic!("{text:?} deferred"));
    assert_eq!(c.len(), 1, "{text:?} gave {c:?}");
    assert_eq!(c[0].0, "window_arrange", "{text:?}");
    // app names come back as spoken: compare them in lower case
    let mut v = c[0].1.clone();
    if let Some(ws) = v.get_mut("windows").and_then(|w| w.as_array_mut()) {
        for w in ws {
            let l = w["app"].as_str().unwrap().to_lowercase();
            w["app"] = json!(l);
        }
    }
    v
}

fn apps(v: &Value) -> Vec<String> {
    v["windows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["app"].as_str().unwrap().to_lowercase())
        .collect()
}

#[test]
fn split_the_window_between_two_apps_is_fifty_fifty() {
    for t in [
        "split the window between Comet and WhatsApp",
        "split the screen between comet and whatsapp",
        "tile Comet and WhatsApp",
        "put Comet and WhatsApp side by side",
        "share the screen between Comet and WhatsApp",
        "arrange the windows of Comet and WhatsApp",
        "please line up Comet and WhatsApp side by side",
    ] {
        let a = args(t);
        assert_eq!(apps(&a), ["comet", "whatsapp"], "{t}");
        assert!(
            a.get("ratios").is_none() && a.get("direction").is_none(),
            "{t}: {a}"
        );
    }
}

#[test]
fn ratios_in_digits_words_and_fractions() {
    for (t, r) in [
        (
            "split the window between Comet and WhatsApp seventy thirty",
            json!([70.0, 30.0]),
        ),
        (
            "split the screen between Notes and Terminal 70/30",
            json!([70.0, 30.0]),
        ),
        ("tile Comet and WhatsApp at 60 40", json!([60.0, 40.0])),
        (
            "tile Comet and WhatsApp in a ratio of two thirds one third",
            json!([2.0, 1.0]),
        ),
        (
            "split the screen between Slack and Safari at three quarters",
            json!([3.0, 1.0]),
        ),
        (
            "tile Comet and WhatsApp 70 percent 30 percent",
            json!([70.0, 30.0]),
        ),
        (
            "split the window between Comet and WhatsApp eighty twenty",
            json!([80.0, 20.0]),
        ),
    ] {
        let a = args(t);
        assert_eq!(a["ratios"], r, "{t}: {a}");
    }
    // equal is the default, so "fifty fifty" and "half and half" send no ratios
    for t in [
        "split the window between Comet and WhatsApp fifty fifty",
        "tile Comet and WhatsApp half and half",
    ] {
        let a = args(t);
        assert!(
            a.get("ratios").is_none_or(|r| r == &json!([50.0, 50.0])),
            "{t}: {a}"
        );
    }
}

#[test]
fn three_and_four_apps_make_thirds_and_quarters() {
    let a = args("split the screen between Comet WhatsApp and Notes");
    assert_eq!(apps(&a), ["comet", "whatsapp", "notes"]);
    assert!(a.get("direction").is_none(), "{a}");
    let a = args("tile Comet, WhatsApp, Notes and Terminal");
    assert_eq!(apps(&a), ["comet", "whatsapp", "notes", "terminal"]);
    assert_eq!(a["direction"], "grid");
    let a = args("tile Comet WhatsApp and Notes in a grid");
    assert_eq!(a["direction"], "grid");
    let a = args("split the screen between Comet WhatsApp Notes and Terminal in thirds");
    assert_eq!(apps(&a).len(), 4);
    assert!(a.get("direction").is_none());
    let a = args("tile Comet WhatsApp and Notes 50 25 25");
    assert_eq!(a["ratios"], json!([50.0, 25.0, 25.0]));
}

#[test]
fn stacked_layouts() {
    let a = args("stack Comet and WhatsApp");
    assert_eq!(a["direction"], "rows");
    let a = args("put Notes and Terminal one above the other");
    assert_eq!(a["direction"], "rows");
    assert_eq!(apps(&a), ["notes", "terminal"]);
}

#[test]
fn sides_decide_the_order_and_the_big_window() {
    let a = args("put WhatsApp on the left and Comet on the right");
    assert_eq!(apps(&a), ["whatsapp", "comet"]);
    let a = args("Comet on the right and WhatsApp on the left");
    assert_eq!(apps(&a), ["whatsapp", "comet"], "the left one goes first");
    let a = args("Comet on the top and Notes on the bottom");
    assert_eq!(apps(&a), ["comet", "notes"]);
    assert_eq!(a["direction"], "rows");
    let a = args("put Comet on the left and Notes Terminal on the right");
    assert_eq!(a["direction"], "main_left");
    assert_eq!(apps(&a), ["comet", "notes", "terminal"]);
    let a = args("put Comet on the right and Notes and Terminal on the left seventy thirty");
    assert_eq!(a["direction"], "main_right");
    assert_eq!(
        a["ratios"],
        json!([30.0, 70.0]),
        "spoken left to right, sent as main then rest"
    );
    let a = args("Comet on the left and WhatsApp on the right seventy thirty");
    assert_eq!(a["ratios"], json!([70.0, 30.0]));
    assert!(run("put Comet on the left and Notes on the left").is_none());
    assert!(run("put Comet on the left and Notes on the top").is_none());
}

#[test]
fn changing_the_ratio_of_the_last_split() {
    for (t, r) in [
        ("make the split seventy thirty", json!([70.0, 30.0])),
        ("change the split to 60 40", json!([60.0, 40.0])),
        ("make it 70 30", json!([70.0, 30.0])),
        ("set the ratio to two thirds one third", json!([2.0, 1.0])),
        ("make the split 70 percent", json!([70.0])),
        ("resize them seventy five twenty five", json!([75.0, 25.0])),
    ] {
        let a = args(t);
        assert_eq!(a["ratios"], r, "{t}");
        assert!(a.get("windows").is_none(), "{t}");
    }
    let a = args("make the split equal");
    assert_eq!(a["ratios"], json!([1, 1]));
}

#[test]
fn a_lone_percent_is_not_a_split() {
    // volume and brightness own these
    assert!(run("make it 70 percent").is_none_or(|c| c[0].0 != "window_arrange"));
    assert!(run("set the volume to 70 percent").is_none_or(|c| c[0].0 != "window_arrange"));
    assert!(run("make the brightness 40 percent").is_none_or(|c| c[0].0 != "window_arrange"));
}

#[test]
fn layout_of_the_last_arrangement() {
    assert_eq!(args("put them in a grid"), json!({"direction": "grid"}));
    assert_eq!(
        args("arrange the windows in quarters"),
        json!({"direction": "grid"})
    );
    assert_eq!(args("stack them"), json!({"direction": "rows"}));
    assert_eq!(
        args("put them side by side"),
        json!({"direction": "columns"})
    );
    assert_eq!(args("make it a grid"), json!({"direction": "grid"}));
}

#[test]
fn bigger_and_smaller_for_an_app_a_side_or_the_front_window() {
    assert_eq!(
        args("make Comet bigger"),
        json!({"windows": [{"app": "comet"}], "adjust": "bigger"})
    );
    assert_eq!(
        args("make WhatsApp smaller"),
        json!({"windows": [{"app": "whatsapp"}], "adjust": "smaller"})
    );
    assert_eq!(
        args("make the Comet window a bit bigger"),
        json!({"windows": [{"app": "comet"}], "adjust": "bigger", "step": 5})
    );
    assert_eq!(
        args("make Notes a lot smaller"),
        json!({"windows": [{"app": "notes"}], "adjust": "smaller", "step": 20})
    );
    assert_eq!(
        args("make the left one bigger"),
        json!({"which": "left", "adjust": "bigger"})
    );
    assert_eq!(
        args("make the right window smaller"),
        json!({"which": "right", "adjust": "smaller"})
    );
    assert_eq!(
        args("make the bottom one a little bigger"),
        json!({"which": "bottom", "adjust": "bigger", "step": 5})
    );
    assert_eq!(
        args("enlarge Terminal"),
        json!({"windows": [{"app": "terminal"}], "adjust": "bigger"})
    );
    assert_eq!(
        args("shrink Slack a bit"),
        json!({"windows": [{"app": "slack"}], "adjust": "smaller", "step": 5})
    );
    assert_eq!(
        args("give Comet more room"),
        json!({"windows": [{"app": "comet"}], "adjust": "bigger"})
    );
    assert_eq!(
        args("give Comet a bit less space"),
        json!({"windows": [{"app": "comet"}], "adjust": "smaller", "step": 5})
    );
}

#[test]
fn a_window_to_a_percent_of_the_screen() {
    assert_eq!(
        args("make Comet 60 percent"),
        json!({"windows": [{"app": "comet"}], "percent": 60.0})
    );
    assert_eq!(
        args("make the left one seventy percent of the screen"),
        json!({"which": "left", "percent": 70.0})
    );
    assert_eq!(
        args("set Notes to 40 percent of the screen"),
        json!({"windows": [{"app": "notes"}], "percent": 40.0})
    );
    // a bare "set X to N percent" may be a volume request for the app
    assert!(run("set Spotify to 50 percent").is_none_or(|c| c[0].0 != "window_arrange"));
}

#[test]
fn what_stays_with_the_planner() {
    for t in [
        "split the screen",
        "split Comet",
        "tile Comet and Comet",
        "tile Comet and Fantasia",
        "split the window between Comet and WhatsApp 70 20 10",
        "make it bigger",
        "make the text bigger",
        "make the volume bigger",
        "share the screen with Zoom",
        "put Comet and WhatsApp",
    ] {
        assert!(
            run(t).is_none_or(|c| c.iter().all(|(n, _)| n != "window_arrange")),
            "{t:?} must not arrange windows: {:?}",
            run(t)
        );
    }
    assert!(matches!(
        fp(Platform::Windows).decide("tile Comet and WhatsApp", &ContextSnapshot::default()),
        Decision::Defer(_)
    ));
}

#[test]
fn the_tool_is_never_planned_for_other_platforms() {
    for t in [
        "make Comet bigger",
        "put them in a grid",
        "make the split seventy thirty",
    ] {
        match fp(Platform::Windows).decide(t, &ContextSnapshot::default()) {
            Decision::Match(m) => {
                assert!(m.calls.iter().all(|c| c.name != "window_arrange"), "{t}")
            }
            Decision::Defer(_) => {}
        }
    }
}
