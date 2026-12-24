//! Deterministic repairs of planner output that the request text settles on its own.
//!
//! The planner sometimes drops a slot the user said out loud. The live demo of 2026-12-20 asked
//! three times for "Reddit on Chrome" and each plan was `browser_open_url {"url":"reddit.com"}`
//! without a browser, so the page opened in the default browser (Safari). A browser named in
//! the request is not a guess, so it is filled in here before the plan runs.

use nf_core_types::ToolCall;
use nf_fastpath::{browser_of_app, browsers_named};
use serde_json::{json, Value};

/// Tools whose `browser` argument picks the browser they act on. Without it the executor takes
/// the frontmost browser, which is how "close Safari's Instagram tab" closed a Comet tab.
const BROWSER_SLOT: &[&str] = &[
    "browser_open_url",
    "browser_tab_new",
    "browser_tab_close",
    "browser_tab_switch",
    "browser_tab_list",
    "browser_reload",
];

/// A spoken address in a tab `match` ("instagram dot com") as the page's own text.
pub(super) fn clean_tab_match(calls: &mut [ToolCall]) -> usize {
    let mut n = 0;
    for c in calls
        .iter_mut()
        .filter(|c| matches!(c.name.as_str(), "browser_tab_close" | "browser_tab_switch"))
    {
        let Some(m) = c.arguments.get("match").and_then(Value::as_str) else {
            continue;
        };
        let fixed = m
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .replace(" dot ", ".");
        if fixed != m {
            if let Some(o) = c.arguments.as_object_mut() {
                o.insert("match".into(), Value::String(fixed));
                n += 1;
            }
        }
    }
    n
}

/// Tools that send an app away; a browser they target is not where the page should open.
const SENDS_AWAY: &[&str] = &["app_quit", "app_hide", "app_close", "window_close"];

fn app_arg(call: &ToolCall) -> Option<&str> {
    call.arguments.get("app").and_then(Value::as_str)
}

/// The one browser the request asks pages to open in, if exactly one is meant. Browsers the
/// plan quits or hides do not count ("open Reddit in Chrome and close Safari" means Chrome).
/// When the request names none, a browser the plan itself focuses or opens counts.
pub(super) fn wanted_browser(request: &str, calls: &[ToolCall]) -> Option<String> {
    let away: Vec<String> = calls
        .iter()
        .filter(|c| SENDS_AWAY.contains(&c.name.as_str()))
        .filter_map(app_arg)
        .map(|a| browser_of_app(a).map_or_else(|| a.to_string(), str::to_string))
        .collect();
    let named: Vec<String> = browsers_named(request)
        .into_iter()
        .filter(|b| !away.iter().any(|a| a.eq_ignore_ascii_case(b)))
        .collect();
    match named.as_slice() {
        [one] => return Some(one.clone()),
        [] => {}
        _ => return None,
    }
    let mut focused: Vec<&'static str> = calls
        .iter()
        .filter(|c| matches!(c.name.as_str(), "app_focus" | "app_open"))
        .filter_map(|c| app_arg(c).and_then(browser_of_app))
        .filter(|b| !away.iter().any(|a| a == b))
        .collect();
    focused.dedup();
    match focused.as_slice() {
        [one] => Some((*one).to_string()),
        _ => None,
    }
}

/// "Open a new tab and search for lamps" planned as a new tab and then an address: opening an
/// address makes a tab of its own, so the two would leave an empty one beside it. One call does
/// both. Returns whether anything changed.
pub(super) fn one_new_tab(calls: &mut Vec<ToolCall>) -> bool {
    let has_url = |c: &ToolCall| {
        c.arguments
            .get("url")
            .and_then(Value::as_str)
            .is_some_and(|u| !u.trim().is_empty())
    };
    let at = calls.windows(2).position(|p| {
        let said = |c: &ToolCall| {
            c.arguments
                .get("browser")
                .and_then(Value::as_str)
                .map(str::to_lowercase)
        };
        p[0].name == "browser_tab_new"
            && !has_url(&p[0])
            && p[1].name == "browser_open_url"
            && has_url(&p[1])
            && (said(&p[0]).is_none() || said(&p[1]).is_none() || said(&p[0]) == said(&p[1]))
    });
    let Some(i) = at else { return false };
    let url = calls[i + 1].arguments["url"].clone();
    let browser = calls[i]
        .arguments
        .get("browser")
        .or_else(|| calls[i + 1].arguments.get("browser"))
        .cloned();
    let mut args = json!({ "url": url });
    if let Some(b) = browser {
        args["browser"] = b;
    }
    calls[i] = ToolCall::new("browser_tab_new", args);
    calls.remove(i + 1);
    true
}

/// Fill a missing `browser` on page-opening calls with the browser the request names.
/// Returns how many calls changed. A browser the planner chose itself is left alone.
pub(super) fn fill_browser(request: &str, calls: &mut [ToolCall]) -> usize {
    let needs = calls.iter().any(|c| {
        BROWSER_SLOT.contains(&c.name.as_str())
            && c.arguments
                .get("browser")
                .and_then(Value::as_str)
                .is_none_or(|b| b.trim().is_empty())
    });
    if !needs {
        return 0;
    }
    let Some(b) = wanted_browser(request, calls) else {
        return 0;
    };
    let mut n = 0;
    for c in calls.iter_mut() {
        if !BROWSER_SLOT.contains(&c.name.as_str()) {
            continue;
        }
        let Some(obj) = c.arguments.as_object_mut() else {
            continue;
        };
        let empty = obj
            .get("browser")
            .and_then(Value::as_str)
            .is_none_or(|s| s.trim().is_empty());
        if empty {
            obj.insert("browser".into(), Value::String(b.clone()));
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn c(name: &str, args: Value) -> ToolCall {
        ToolCall::new(name, args)
    }

    fn browser_of(calls: &[ToolCall], i: usize) -> Option<&str> {
        calls[i].arguments.get("browser").and_then(Value::as_str)
    }

    #[test]
    fn a_new_tab_and_an_address_are_one_tab() {
        let c = |n: &str, a: Value| ToolCall::new(n, a);
        let mut v = vec![
            c("browser_tab_new", json!({})),
            c(
                "browser_open_url",
                json!({"url": "https://a.b/c", "browser": "Comet"}),
            ),
        ];
        assert!(one_new_tab(&mut v));
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "browser_tab_new");
        assert_eq!(
            v[0].arguments,
            json!({"url": "https://a.b/c", "browser": "Comet"})
        );
        let mut two = vec![
            c("browser_tab_new", json!({"browser": "Safari"})),
            c(
                "browser_open_url",
                json!({"url": "https://a.b", "browser": "Comet"}),
            ),
        ];
        assert!(!one_new_tab(&mut two));
        assert!(!one_new_tab(&mut vec![c("browser_tab_new", json!({}))]));
    }

    #[test]
    fn named_browser_fills_the_open_call() {
        // Utterances from the 2026-12-20 demo.
        let mut a = vec![c("browser_open_url", json!({"url": "reddit.com"}))];
        assert_eq!(fill_browser("Search Reddit on Chrome for me.", &mut a), 1);
        assert_eq!(browser_of(&a, 0), Some("Google Chrome"));

        let mut b = vec![
            c("browser_open_url", json!({"url": "reddit.com"})),
            c("app_quit", json!({"app": "Safari"})),
        ];
        let t = "I would want you to explicitly go for uh Chrome to find uh Reddit for me and please close Safari browser.";
        assert_eq!(fill_browser(t, &mut b), 1);
        assert_eq!(browser_of(&b, 0), Some("Google Chrome"));

        let mut d = vec![
            c("app_focus", json!({"app": "Chrome"})),
            c("browser_open_url", json!({"url": "reddit.com"})),
        ];
        assert_eq!(fill_browser("could you get reddit up", &mut d), 1);
        assert_eq!(browser_of(&d, 1), Some("Google Chrome"));
    }

    #[test]
    fn every_browser_tool_gets_the_named_browser() {
        // Demo v3: "close Safari's instagram dot com tab" went to Comet.
        for t in [
            "browser_tab_close",
            "browser_tab_switch",
            "browser_tab_list",
            "browser_reload",
        ] {
            let mut a = vec![c(t, json!({}))];
            let said = "Would you please close Safari Browsers Instagram dot com uh tab?";
            assert_eq!(fill_browser(said, &mut a), 1, "{t}");
            assert_eq!(browser_of(&a, 0), Some("Safari"), "{t}");
        }
        let mut a = vec![c(
            "browser_tab_close",
            json!({"match": "instagram dot com"}),
        )];
        assert_eq!(clean_tab_match(&mut a), 1);
        assert_eq!(a[0].arguments["match"], "instagram.com");
        let mut a = vec![c("browser_tab_close", json!({"browser": "Comet"}))];
        assert_eq!(fill_browser("close the tab in safari", &mut a), 0);
    }

    #[test]
    fn leaves_plans_alone_when_unsure_or_already_set() {
        let mut a = vec![c("browser_open_url", json!({"url": "reddit.com"}))];
        assert_eq!(fill_browser("open reddit", &mut a), 0);
        assert_eq!(browser_of(&a, 0), None);

        let mut b = vec![c(
            "browser_open_url",
            json!({"url": "x.com", "browser": "Safari"}),
        )];
        assert_eq!(fill_browser("open x in chrome", &mut b), 0);
        assert_eq!(browser_of(&b, 0), Some("Safari"));

        // Two browsers both wanted: not ours to choose.
        let mut d = vec![c("browser_open_url", json!({"url": "x.com"}))];
        assert_eq!(fill_browser("compare x in chrome and safari", &mut d), 0);

        // Weak names need a cue.
        let mut e = vec![c("browser_open_url", json!({"url": "x.com"}))];
        assert_eq!(fill_browser("open the edge of tomorrow trailer", &mut e), 0);
        assert_eq!(fill_browser("open it in edge", &mut e), 1);
        assert_eq!(browser_of(&e, 0), Some("Microsoft Edge"));

        // Any browser said as "<name> browser" counts; the executor checks it is installed.
        let mut f = vec![c("browser_open_url", json!({"url": "reddit.com"}))];
        assert_eq!(fill_browser("open reddit in the zen browser", &mut f), 1);
        assert_eq!(browser_of(&f, 0), Some("Zen"));
        let mut g = vec![c("browser_open_url", json!({"url": "reddit.com"}))];
        assert_eq!(
            fill_browser("open reddit in the default browser", &mut g),
            0
        );
    }
}

/// "Close the Wi-Fi you opened" while a menu or panel of ours is open: the planner reads it as
/// switching the thing off, which was not asked. Closing what is open is the Escape key.
/// `recent` are the summaries of the last actions.
pub(super) fn close_the_menu(request: &str, calls: &mut Vec<ToolCall>, recent: &[String]) -> bool {
    let words: Vec<String> = request
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_string)
        .collect();
    let says = |w: &str| words.iter().any(|x| x == w);
    let closes = says("close") || says("dismiss") || says("hide");
    let switches = says("off") || says("disable") || says("disconnect");
    let only_off = !calls.is_empty()
        && calls.iter().all(|c| {
            matches!(c.name.as_str(), "system_toggle" | "control_center")
                && c.arguments.get("enabled").and_then(Value::as_bool) == Some(false)
        });
    let open = recent.iter().any(|s| {
        s.contains("AXMenuBarItem")
            || s.contains("in the menu bar")
            || s.starts_with("Opened Control Center")
    }) || says("open")
        || says("opened");
    if !(closes && !switches && only_off && open) {
        return false;
    }
    *calls = vec![ToolCall::new("ui_key", json!({"chord": "escape"}))];
    true
}

#[cfg(test)]
mod menu_tests {
    use super::*;

    fn off() -> Vec<ToolCall> {
        vec![ToolCall::new(
            "system_toggle",
            json!({"feature": "bluetooth", "enabled": false}),
        )]
    }

    #[test]
    fn close_after_opening_a_menu_means_the_menu() {
        let opened = vec!["Clicked at 1191,15 (AXMenuBarItem).".to_string()];
        for r in [
            "close Bluetooth",
            "please close the one you have opened right now",
        ] {
            let mut c = off();
            assert!(close_the_menu(r, &mut c, &opened), "{r}");
            assert_eq!(c[0].name, "ui_key", "{r}");
        }
        for (r, last) in [
            ("turn Bluetooth off", &opened),
            ("close Bluetooth and switch it off", &opened),
            ("close Bluetooth", &vec!["Opened Safari.".to_string()]),
        ] {
            let mut c = off();
            assert!(!close_the_menu(r, &mut c, last), "{r}");
            assert_eq!(c[0].name, "system_toggle");
        }
    }
}
