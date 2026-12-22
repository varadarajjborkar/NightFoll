//! What a step is bound to: the site or app the step before opened or brought to the front.
//!
//! "open twitter, then search mac mini review, select the first option": the search belongs to
//! the site just opened, not to a search engine the planner happens to prefer. A search or select
//! step is checked against the site (the page address) or the app (the front app) the last open
//! step left, unless the user names another place in the step itself. The same module reads back
//! the query a planner used, so a search for a mangled query is caught, and writes the step as the
//! planner should hear it. No site or app is special: any host or app name the open step made.

use nf_core_types::ToolCall;

/// Where the steps after an open step happen.
#[derive(Debug, Clone, PartialEq)]
pub enum Binding {
    /// A site: the name as spoken ("twitter") and the host that was opened ("twitter.com").
    Site {
        /// As the user said it.
        name: String,
        /// The host of the page that was opened, without "www.".
        host: String,
    },
    /// An app, by the name the open call used.
    App(String),
}

impl Binding {
    /// What an open step left, from the calls it ran: the last site or app it opened. `spoken`
    /// is the step's own target ("twitter").
    pub fn from_open(spoken: &str, calls: &[ToolCall]) -> Option<Binding> {
        for c in calls.iter().rev() {
            let arg = |k: &str| c.arguments.get(k).and_then(|v| v.as_str()).unwrap_or("");
            match c.name.as_str() {
                "browser_open_url" => {
                    // a jump to the first result lands on a site only the page can name
                    let host = if crate::unit::jump_target(arg("url")).is_some() {
                        "?".to_string()
                    } else {
                        host_of(arg("url"))
                    };
                    if !host.is_empty() {
                        let name = spoken
                            .split_whitespace()
                            .map(|w| w.trim_matches(|ch: char| !ch.is_alphanumeric() && ch != '.'))
                            .find(|w| !w.is_empty() && !matches!(*w, "the" | "my" | "up" | "to"))
                            .unwrap_or(&host)
                            .to_string();
                        return Some(Binding::Site { name, host });
                    }
                }
                "app_open" | "app_focus" => {
                    let a = arg("app");
                    if !a.is_empty() {
                        return Some(Binding::App(a.to_string()));
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Short words for the `task:` block and logs.
    pub fn label(&self) -> String {
        match self {
            Binding::Site { name, host } => {
                if name.to_lowercase() == host.to_lowercase() {
                    host.clone()
                } else {
                    format!("{name} ({host})")
                }
            }
            Binding::App(a) => a.clone(),
        }
    }
}

/// The host of an address, lower case, without "www.".
pub fn host_of(url: &str) -> String {
    let u = url.trim();
    let rest = u.split("://").nth(1).unwrap_or(u);
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim_start_matches("www.")
        .to_lowercase();
    if host.contains('.') {
        host
    } else {
        String::new()
    }
}

/// Sites and apps well known enough that "on <name>" in a search step is the user naming another
/// place to search.
const NAMED_PLACES: &[&str] = &[
    "google",
    "bing",
    "duckduckgo",
    "youtube",
    "amazon",
    "wikipedia",
    "reddit",
    "github",
    "twitter",
    "x",
    "facebook",
    "instagram",
    "linkedin",
    "spotify",
    "netflix",
    "whatsapp",
    "chrome",
    "safari",
    "firefox",
    "edge",
    "maps",
    "flipkart",
    "stackoverflow",
];

const PLACE_PREPS: &[&str] = &["on", "in", "at", "via", "using", "from", "with", "inside"];

/// Whether the step itself names where to go ("search cats on youtube", "look it up on
/// wikipedia.org"): then the user's place wins over the one the step before opened.
pub fn names_place(text: &str) -> bool {
    let ws: Vec<String> = text
        .split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric() && c != '.')
                .to_lowercase()
        })
        .collect();
    for (i, w) in ws.iter().enumerate() {
        let dotted = w.contains('.')
            && w.split('.').count() >= 2
            && w.split('.')
                .all(|p| !p.is_empty() && p.chars().all(char::is_alphanumeric));
        if dotted && w.rsplit('.').next().is_some_and(|t| t.len() >= 2) {
            return true;
        }
        if PLACE_PREPS.contains(&w.as_str()) {
            if let Some(n) = ws.get(i + 1) {
                if NAMED_PLACES.contains(&n.as_str()) {
                    return true;
                }
            }
        }
    }
    false
}

/// The place a step names ("search cats on youtube" is "youtube"), lower case.
pub fn named_place(text: &str) -> Option<String> {
    let ws: Vec<String> = text
        .split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric() && c != '.')
                .to_lowercase()
        })
        .collect();
    for (i, w) in ws.iter().enumerate() {
        if PLACE_PREPS.contains(&w.as_str()) {
            if let Some(n) = ws.get(i + 1) {
                if NAMED_PLACES.contains(&n.as_str()) || names_place(&format!("on {n}")) {
                    return Some(n.clone());
                }
            }
        }
    }
    None
}

/// Whether the step names a place other than the one the step before opened: "search cats on
/// twitter" after "open twitter" stays on the site, "on youtube" goes elsewhere.
pub fn names_other(text: &str, bound: Option<&Binding>) -> bool {
    let Some(place) = named_place(text) else {
        return names_place(text);
    };
    match bound {
        Some(Binding::Site { name, host }) => {
            let (n, h) = (name.to_lowercase(), host.to_lowercase());
            let alias = |a: &str, b: &str| matches!((a, b), ("x", "twitter") | ("twitter", "x"));
            let same = place == n
                || h.split('.').any(|l| l == place)
                || alias(&place, &n)
                || h.split('.').any(|l| alias(&place, l));
            !same
        }
        Some(Binding::App(a)) => !a.to_lowercase().contains(&place),
        None => true,
    }
}

/// A search text without the place the user named at its end: "cats on youtube" is the query
/// "cats" searched on youtube; "weather in pune" keeps its words.
pub fn strip_place(q: &str) -> String {
    let ws: Vec<&str> = q.split_whitespace().collect();
    if ws.len() >= 3 {
        let (prep, name) = (ws[ws.len() - 2], ws[ws.len() - 1]);
        if names_place(&format!("{prep} {name}")) {
            return ws[..ws.len() - 2].join(" ");
        }
    }
    q.to_string()
}

/// The step as the planner should hear it: a typed text without the pointing word the user said
/// before it ("type this buy milk" is the text "buy milk"), a search that says where.
pub fn planner_text(kind: &super::steps::Kind, said: &str, bound: Option<&Binding>) -> String {
    use super::steps::Kind;
    let clean = nf_screen::without_hesitation(said);
    match kind {
        Kind::Open(a) if said.contains(" dot ") => format!("open {a}"),
        Kind::Type(t) if !t.trim().is_empty() => format!("type {}", t.trim()),
        Kind::Search(q) => match bound {
            Some(Binding::Site { name, .. }) if !names_other(said, bound) => {
                format!("search for {} on {name}", q.trim())
            }
            _ => clean.clone(),
        },
        _ => said.to_string(),
    }
}

/// An open step said for the planner as a site, when it is one: a single word that no installed
/// app answers to (`is_app` false), said while a browser or a site is what the steps before left
/// in front ("open x" after "open Edge" is the site, not a search for the letter).
pub fn open_site_text(bound: Option<&Binding>, target: &str, is_app: bool) -> Option<String> {
    let in_browser = match bound {
        Some(Binding::App(a)) => crate::observe::is_browser(a),
        Some(Binding::Site { .. }) => true,
        None => false,
    };
    let t = target.trim();
    (in_browser && !is_app && !t.is_empty() && !t.contains(char::is_whitespace) && !t.contains('.'))
        .then(|| format!("open the {t} website"))
}

/// Encode a query for an address (`%XX` for everything but letters, digits and `-._~`).
pub fn percent_encode(q: &str) -> String {
    let mut out = String::new();
    for b in q.trim().bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The search box of the page itself (not the address bar): its ref.
pub fn page_search_box(before: &crate::observe::Observation) -> Option<String> {
    before
        .elements
        .as_ref()?
        .iter()
        .find(|e| {
            e.label != "Address and search bar"
                && (e.role == "SearchField"
                    || (e.is_text_input() && e.label.to_lowercase().contains("search")))
        })
        .map(|e| e.r#ref.clone())
}

/// How a search step is done without asking a planner to pick the way: in the search box of the
/// site the step before opened, or by the web search address in a browser. The query is the
/// user's words, exactly. `None` when neither fits (the planner decides, told where).
pub fn search_calls(
    before: &crate::observe::Observation,
    bound: Option<&Binding>,
    query: &str,
    said: &str,
) -> Option<Vec<ToolCall>> {
    use serde_json::json;
    if names_other(said, bound) || query.trim().is_empty() {
        return None;
    }
    match bound {
        Some(Binding::Site { .. }) => {
            let r = page_search_box(before)?;
            Some(vec![
                ToolCall::new("ui_click", json!({ "ref": r })),
                ToolCall::new("ui_type", json!({ "text": query.trim() })),
            ])
        }
        _ => {
            let front = before.front_app.as_deref().unwrap_or("");
            let in_browser = crate::observe::is_browser(front)
                || matches!(bound, Some(Binding::App(a)) if crate::observe::is_browser(a));
            in_browser.then(|| {
                vec![ToolCall::new(
                    "browser_open_url",
                    json!({"url": format!("https://www.google.com/search?q={}", percent_encode(query))}),
                )]
            })
        }
    }
}

/// Decode `%XX` escapes and `+`.
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < b.len() => {
                let h = std::str::from_utf8(&b[i + 1..i + 3]).ok();
                match h.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    Some(v) => {
                        out.push(v);
                        i += 3;
                    }
                    None => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

/// The text a search step searched for, from what it ran: the query of an address it opened or
/// the text it typed, whichever came last. `None` when it ran neither.
pub fn query_used(calls: &[ToolCall]) -> Option<String> {
    for c in calls.iter().rev() {
        match c.name.as_str() {
            "browser_open_url" => {
                let url = c
                    .arguments
                    .get("url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let query = url.split_once('?').map(|x| x.1).unwrap_or("");
                let q = query
                    .split(['&', '#'])
                    .find_map(|p| {
                        ["q=", "query=", "search_query=", "text=", "k="]
                            .iter()
                            .find_map(|k| p.strip_prefix(k))
                    })
                    .map(percent_decode);
                if q.is_some() {
                    return q;
                }
            }
            "ui_type" => {
                if let Some(t) = c.arguments.get("text").and_then(|v| v.as_str()) {
                    return Some(t.to_string());
                }
            }
            _ => {}
        }
    }
    None
}

/// Everything typed by `ui_type` calls, in order, as one text.
pub fn typed_all(calls: &[ToolCall]) -> Option<String> {
    let parts: Vec<&str> = calls
        .iter()
        .filter(|c| c.name == "ui_type")
        .filter_map(|c| c.arguments.get("text").and_then(|v| v.as_str()))
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.concat())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::steps::{classify, Kind};
    use serde_json::json;

    fn call(name: &str, args: serde_json::Value) -> ToolCall {
        ToolCall::new(name, args)
    }

    #[test]
    fn an_open_step_binds_the_site_or_app_it_opened() {
        let b = Binding::from_open(
            "twitter",
            &[call(
                "browser_open_url",
                json!({"url": "https://www.twitter.com/home"}),
            )],
        );
        assert_eq!(
            b,
            Some(Binding::Site {
                name: "twitter".into(),
                host: "twitter.com".into()
            })
        );
        let b = Binding::from_open(
            "the Comet browser",
            &[call("app_open", json!({"app": "Comet"}))],
        );
        assert_eq!(b, Some(Binding::App("Comet".into())));
        // any site, any app
        let b = Binding::from_open(
            "mastodon.social",
            &[call(
                "browser_open_url",
                json!({"url": "https://mastodon.social/"}),
            )],
        );
        assert_eq!(b.unwrap().label(), "mastodon.social");
        assert_eq!(
            Binding::from_open("x", &[call("ui_click", json!({}))]),
            None
        );
    }

    #[test]
    fn a_step_that_names_a_place_keeps_its_own() {
        assert!(names_place("search cats on youtube"));
        assert!(names_place("look up rust in wikipedia"));
        assert!(names_place("search the docs on docs.rs"));
        assert!(!names_place("search weather in pune"));
        assert!(!names_place("search for mac mini review"));
        assert!(!names_place("search sale on the mini"));
        let tw = Binding::Site {
            name: "twitter".into(),
            host: "x.com".into(),
        };
        assert!(!names_other("search cats on twitter", Some(&tw)));
        assert!(!names_other("search cats in x", Some(&tw)));
        assert!(names_other("search cats on youtube", Some(&tw)));
        assert!(names_other("search cats on twitter", None));
        assert_eq!(strip_place("cats on youtube"), "cats");
        assert_eq!(strip_place("weather in pune"), "weather in pune");
        assert_eq!(strip_place("rust in x"), "rust");
        assert_eq!(strip_place("on youtube"), "on youtube");
    }

    #[test]
    fn the_planner_hears_the_text_and_the_place() {
        let site = Some(Binding::Site {
            name: "twitter".into(),
            host: "twitter.com".into(),
        });
        let k = classify("type this renew the library card");
        assert_eq!(
            planner_text(&k, "type this renew the library card", None),
            "type renew the library card"
        );
        let k = classify("search for mac mini review");
        assert_eq!(
            planner_text(&k, "search for mac mini review", site.as_ref()),
            "search for mac mini review on twitter"
        );
        let said = "search cats on youtube";
        assert_eq!(planner_text(&classify(said), said, site.as_ref()), said);
        let app = Some(Binding::App("Notes".into()));
        let said = "look up groceries";
        assert_eq!(planner_text(&classify(said), said, app.as_ref()), said);
        assert!(matches!(
            classify("select the first option"),
            Kind::Select(_)
        ));
    }

    #[test]
    fn a_name_that_is_no_app_is_a_site_inside_a_browser() {
        let edge = Binding::App("Microsoft Edge".into());
        assert_eq!(
            open_site_text(Some(&edge), "x", false).as_deref(),
            Some("open the x website")
        );
        assert_eq!(open_site_text(Some(&edge), "twitter", true), None);
        assert_eq!(open_site_text(Some(&edge), "photo shop", false), None);
        assert_eq!(
            open_site_text(Some(&Binding::App("Notes".into())), "x", false),
            None
        );
        assert_eq!(open_site_text(None, "x", false), None);
    }

    #[test]
    fn a_search_is_done_in_the_sites_own_box_or_by_the_web_address() {
        use crate::observe::Observation;
        use nf_screen::parse_tree;
        let site = Binding::Site {
            name: "twitter".into(),
            host: "x.com".into(),
        };
        let page = Observation {
            elements: Some(parse_tree(
                "e1 Window \"Home / X\" @0,0,9,9\n e2 TextField \"Address and search bar\" =\"x.com\" @0,0,9,9\n e3 SearchField \"Search\" @700,50,100,30",
            )),
            front_app: Some("Safari".into()),
            ..Default::default()
        };
        let c = search_calls(
            &page,
            Some(&site),
            "mac mini review",
            "search mac mini review",
        )
        .unwrap();
        assert_eq!(c[0].name, "ui_click");
        assert_eq!(c[1].arguments["text"], "mac mini review");
        // another place named: not ours; no box on the site: the planner decides
        assert!(search_calls(&page, Some(&site), "cats", "search cats on youtube").is_none());
        let bare = Observation {
            front_app: Some("Safari".into()),
            elements: Some(parse_tree("e1 Window \"x\" @0,0,9,9")),
            ..Default::default()
        };
        assert!(search_calls(&bare, Some(&site), "cats", "search cats").is_none());
        // no site bound, a browser in front: the web address, the query exact
        let c = search_calls(&bare, None, "together ai", "look up together ai").unwrap();
        assert_eq!(
            c[0].arguments["url"],
            "https://www.google.com/search?q=together+ai"
        );
        let notes = Observation {
            front_app: Some("Notes".into()),
            ..Default::default()
        };
        assert!(search_calls(&notes, None, "x", "search x").is_none());
        assert_eq!(percent_encode("c++ & r"), "c%2B%2B+%26+r");
    }

    #[test]
    fn the_query_a_planner_used_is_read_back() {
        let c = [call(
            "browser_open_url",
            json!({"url": "https://duckduckgo.com/?q=%5Ctogether+ai"}),
        )];
        assert_eq!(query_used(&c).as_deref(), Some("\\together ai"));
        let c = [call("ui_type", json!({"text": "open router"}))];
        assert_eq!(query_used(&c).as_deref(), Some("open router"));
        assert_eq!(query_used(&[call("ui_click", json!({}))]), None);
        assert_eq!(percent_decode("a%20b+c%zz%"), "a b c%zz%");
    }
}
