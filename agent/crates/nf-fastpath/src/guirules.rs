//! macOS GUI commands the fast path answers without the planner: Control Center and the other
//! menu bar status items, the menus of the front app, Control Center tiles and the Dock.
//!
//! Names come from the knowledge file (`guidata`), matched by exact name or a single close
//! sound-alike. "click on command center" and "open the control centre" both mean the Control
//! Center icon; "open wifi" stays the Wi-Fi settings pane, so every other status item needs a cue
//! word ("wifi icon", "battery menu", "wifi in the menu bar").

use crate::guidata;
use crate::rules::{app_slot, call, one, rule, Built, Refs, Rule, View};
use nf_core_types::Platform;
use serde_json::{json, Value};

const OPEN: &str = r"(?:do one thing open|kindly open|just open|open up|open|show me|show|bring up|pull up|click on|click|press|tap|hit|go to|launch|start)(?: up)?";
/// Words after a status item name that say "the icon at the top", not the settings pane.
const CUE: &str = r"(?P<cue>icon|button|menu|panel|tray|widget|item|menu bar icon|menu bar item|menu bar menu|in the menu bar|on the menu bar|at the top|in the top bar|on the top bar|from the menu bar)";
/// Where a menu bar item is said to be, after its name.
const PLACE: &str = r"(?: (?:which|that) (?:is|you can see)(?: there| up there)?(?: on (?:the|my) screen)?)?(?: (?:at|on|in) the (?:very )?top(?: (?:left|right))?(?: hand)?(?: corner| side)?(?: of (?:the|my) screen)?| (?:at|on|in) the (?:top )?(?:left|right) corner)?";
const TOP: &str = r" (?:at|on|in) the (?:very )?top(?: (?:left|right))?(?: hand)?(?: corner| side)?(?: of (?:the|my) screen)?";
const MENU_VERBS: &str = r"(?:open|show me|show|go to|pull down|pull up|bring up|display|click on|click|press|tap|hit|select|choose)(?: on)?";

fn menu_call(path: Vec<String>) -> Built {
    one("menu_select", json!({ "path": path }))
}

/// Item text of a menu path as spoken; the executor matches it loosely.
fn item(spoken: &str) -> Option<String> {
    let s = spoken.trim();
    if s.is_empty() || s.split_whitespace().count() > 6 {
        return None;
    }
    let first = s.split_whitespace().next()?.to_lowercase();
    // "it", "that one": a reference, not a menu item
    if ["it", "that", "this", "them", "one", "something"].contains(&first.as_str()) {
        return None;
    }
    Some(s.to_string())
}

/// Splits "export as pdf then ..." tails the user chains with "then".
fn chain(rest: &str) -> Vec<String> {
    rest.split(" and then ")
        .flat_map(|p| p.split(" then "))
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(String::from)
        .collect()
}

fn toggle_call(id: &str, verb: &str) -> Built {
    let enabled: Option<bool> = match verb {
        "turn on" | "switch on" | "enable" | "start" | "put on" => Some(true),
        "turn off" | "switch off" | "disable" | "stop" | "put off" => Some(false),
        _ => None,
    };
    match (id, enabled) {
        ("dark_mode", Some(v)) => one("display_set_dark_mode", json!({"enabled": v})),
        ("night_shift", Some(v)) => one("display_set_night_light", json!({"enabled": v})),
        _ => {
            let mut a = json!({"action": "toggle", "item": id});
            if let Some(v) = enabled {
                a["enabled"] = Value::Bool(v);
            }
            one("control_center", a)
        }
    }
}

pub(crate) fn guirules(r: &mut Vec<Rule>) {
    // ---- status items: Control Center first
    r.push(rule(
        "gui.extra",
        0,
        View::Plain,
        &format!(r"(?:{OPEN}|select|choose)(?: on)? (?:the |my )?(?P<x>[a-z][a-z ]{{2,30}}?)(?:(?P<at>{TOP}){PLACE}| {CUE}{PLACE})?"),
        |c, env| {
            if env.platform != Platform::MacOs {
                return Built::Skip;
            }
            let Some(id) = guidata::extra(c["x"].trim()) else {
                return Built::Skip;
            };
            if id == "control_center" {
                return one("control_center", json!({"action": "open"}));
            }
            // any other status item needs a cue word or its place at the top, or it is a
            // settings pane or an app
            if c.name("cue").is_none() && c.name("at").is_none() {
                return Built::Skip;
            }
            one("menubar_click", json!({"item": id}))
        },
    ));
    // The Notification Center has no icon of its own: macOS opens it from the clock at the right
    // end of the menu bar. "notifications" alone stays the settings pane.
    r.push(rule(
        "gui.notification_center",
        0,
        View::Plain,
        &format!(
            r"{OPEN} (?:the |my )*(?:notification|notifications) (?:center|centre|panel|tray|widgets?|list)(?: panel| window| menu)?"
        ),
        |_, env| {
            if env.platform != Platform::MacOs {
                return Built::Skip;
            }
            one("menubar_click", json!({"item": "clock"}))
        },
    ));
    r.push(rule(
        "gui.extra_cue_first",
        0,
        View::Plain,
        &format!(r"{OPEN} (?:the |my )?menu bar (?P<x>[a-z][a-z ]{{2,30}}?)(?: icon| item| menu)?"),
        |c, env| {
            if env.platform != Platform::MacOs {
                return Built::Skip;
            }
            match guidata::extra(c["x"].trim()) {
                Some("control_center") => one("control_center", json!({"action": "open"})),
                Some(id) => one("menubar_click", json!({"item": id})),
                None => Built::Skip,
            }
        },
    ));
    // closing is the rule `panel.close` of osrules: a menu bar panel closes on Escape
    // ---- Control Center tiles: "turn off airdrop", "enable stage manager", "switch off wifi from control center"
    r.push(rule(
        "gui.tile",
        0,
        View::Plain,
        r"(?P<v>turn on|turn off|switch on|switch off|enable|disable|toggle|flip|start|stop|put on|put off)(?: the)? (?P<x>[a-z][a-z ]{2,30}?)(?P<cc> (?:from|in|using|through|via|on|with|inside) (?:the |my )?(?:control center|control centre|command center|command centre))?",
        |c, env| {
            if env.platform != Platform::MacOs {
                return Built::Skip;
            }
            let spoken = c["x"].trim();
            let verb = c["v"].to_lowercase();
            if let Some(id) = guidata::tile(spoken) {
                // dark mode and night shift are the display rules' unless Control Center is named
                if ["dark_mode", "night_shift"].contains(&id) && c.name("cc").is_none() {
                    return Built::Skip;
                }
                return toggle_call(id, &verb);
            }
            // wifi, bluetooth, dark mode and night shift have their own rules without the suffix
            if c.name("cc").is_some() {
                if let Some(id) = ["wifi", "bluetooth", "dark mode", "night shift"]
                    .iter()
                    .find(|n| guidata::lookup_name_is(n, spoken))
                {
                    return toggle_call(&id.replace(' ', "_"), &verb);
                }
            }
            Built::Skip
        },
    ));
    // ---- front app menus
    r.push(rule(
        "gui.menu_open",
        0,
        View::Plain,
        &format!(r"{MENU_VERBS} (?:the |my )?(?P<m>[a-z][a-z ]{{1,20}}?) menu(?: of the (?:front|current|active) app| bar)?"),
        |c, env| {
            if env.platform != Platform::MacOs {
                return Built::Skip;
            }
            match guidata::menu_title(c["m"].trim()) {
                Some(t) => menu_call(vec![t]),
                None => Built::Skip,
            }
        },
    ));
    r.push(rule(
        "gui.apple_menu",
        0,
        View::Plain,
        // The verb may be left out ("on the Apple logo"), and where it is may be said after.
        &format!(
            r"(?:i mean )?(?:(?:could|can|would) you )?(?:please )?(?:{MENU_VERBS} |on )(?:on )?(?:the |my )?apple (?:logo|icon|button|symbol){PLACE}"
        ),
        |_, env| {
            if env.platform == Platform::MacOs {
                menu_call(vec!["Apple".into()])
            } else {
                Built::Skip
            }
        },
    ));
    r.push(rule(
        "gui.menu_then",
        0,
        View::Plain,
        &format!(r"{MENU_VERBS} (?:the |my )?(?P<m>[a-z][a-z ]{{1,20}}?)(?: menu)?,? (?:then|and then|and|after that|next)(?: click| click on| choose| select| press| go to| open| pick)?(?: the)? (?P<rest>[a-z0-9][a-z0-9 ]{{1,60}}?)(?: option| item| menu item| button)?"),
        |c, env| {
            if env.platform != Platform::MacOs {
                return Built::Skip;
            }
            let Some(t) = guidata::menu_title(c["m"].trim()) else {
                return Built::Skip;
            };
            let mut path = vec![t];
            for part in chain(c["rest"].trim()) {
                match item(&part) {
                    Some(i) => path.push(i),
                    None => return Built::Skip,
                }
            }
            if path.len() > 4 {
                return Built::Skip;
            }
            menu_call(path)
        },
    ));
    r.push(rule(
        "gui.menu_item_from",
        0,
        View::Plain,
        r"(?:choose|select|click on|click|press|pick|hit|use|open)(?: the)? (?P<i>[a-z0-9][a-z0-9 ]{1,40}?) (?:from|in|under|inside|on) (?:the |my )?(?P<m>[a-z][a-z ]{1,20}?) menu",
        |c, env| {
            if env.platform != Platform::MacOs {
                return Built::Skip;
            }
            let (Some(t), Some(i)) = (guidata::menu_title(c["m"].trim()), item(c["i"].trim())) else {
                return Built::Skip;
            };
            menu_call(vec![t, i])
        },
    ));
    r.push(rule(
        "gui.menu_from_first",
        0,
        View::Plain,
        r"(?:from|in|under) (?:the |my )?(?P<m>[a-z][a-z ]{1,20}?) menu,? (?:choose|select|click on|click|press|pick|hit|use|open)(?: the)? (?P<i>[a-z0-9][a-z0-9 ]{1,40}?)",
        |c, env| {
            if env.platform != Platform::MacOs {
                return Built::Skip;
            }
            let (Some(t), Some(i)) = (guidata::menu_title(c["m"].trim()), item(c["i"].trim())) else {
                return Built::Skip;
            };
            menu_call(vec![t, i])
        },
    ));
    // ---- Dock items: "click Safari in the dock" opens or raises that app
    r.push(rule(
        "gui.dock_item",
        0,
        View::Plain,
        r"(?:click on|click|press|tap|open|launch|hit)(?: on)? (?:the )?(?P<a>{NAME})(?: icon| app)? (?:in|from|on|at) (?:the |my )(?:dock|taskbar|task bar)",
        |c, env| {
            if env.platform != Platform::MacOs {
                return Built::Skip;
            }
            match app_slot(c, env, Refs::None) {
                Ok((name, res)) => Built::Rich(vec![call("app_open", json!({"app": name}))], res, None),
                Err(b) => b,
            }
        },
    ));
}
