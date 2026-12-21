//! "Tap Settings", "open the chat with Rahul", "click the search bar" on a phone: the request
//! is parsed into a name and a kind, then matched against the elements of the phone's
//! accessibility tree (label, content description, and the words of the resource id for an icon
//! that has no label). The matcher is the one the Mac uses ([`match_target`]); this module adds
//! what a touch screen needs: the connectors people say ("chat with Rahul"), "bar" and "box",
//! names taken from resource ids, and the rule that nothing in the status bar or the navigation
//! bar is ever picked.

use crate::route::{match_target, parse_target, Pick, Target};
use crate::tree::Element;
use std::collections::HashMap;

/// A parsed "tap by name" request.
#[derive(Debug, Clone, PartialEq)]
pub struct PhoneTap {
    /// The verb was "open" (an app of that name is then the planner's business, not a screen
    /// guess).
    pub open: bool,
    /// The verb was tap, click, press or touch: the user pointed at something, so a screenshot
    /// may stand in for a tree that lacks it. "select", "choose" and "pick" stay with the tree.
    pub pointing: bool,
    /// What the request points at.
    pub target: Target,
}

const VERBS: &[&str] = &[
    "tap", "click", "press", "touch", "select", "choose", "pick", "open", "hit",
];
const LEAD: &[&str] = &[
    "hey", "ok", "okay", "so", "please", "could", "can", "would", "you", "just", "also", "uh",
    "um", "now", "yo", "kindly", "oh", "well", "actually", "then", "and",
];
const SKIP: &[&str] = &[
    "the", "a", "an", "my", "on", "over", "at", "up", "of", "please",
];
const GLUE: &[&str] = &["with", "named", "called", "labelled", "labeled"];
const ROW_NOUNS: &[&str] = &[
    "chat",
    "conversation",
    "thread",
    "message",
    "contact",
    "email",
    "mail",
    "item",
    "row",
    "entry",
    "result",
];
const PLACES: &[&str] = &[
    "screen",
    "middle",
    "center",
    "centre",
    "corner",
    "edge",
    "coordinates",
    "pixel",
    "pixels",
    "x",
    "y",
    "everywhere",
    "anywhere",
    "somewhere",
];
const NOT_NAMES: &[&str] = &[
    "video",
    "short",
    "reel",
    "post",
    "photo",
    "clip",
    "screen",
    "page",
    "app",
    "phone",
    "it",
    "that",
    "this",
    "them",
    "one",
    "ones",
    "thing",
    "things",
    "stuff",
    "something",
    "anything",
];

fn tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '\u{2019}'))
        .filter(|w| !w.is_empty())
        .map(|w| {
            let w = w.replace('\u{2019}', "'");
            w.strip_suffix("'s").unwrap_or(&w).to_string()
        })
        .collect()
}

/// Parse "tap Settings", "click on the search bar", "open the chat with Rahul", "select the
/// second chat". `None` when the request is not a plain tap on a named thing (no verb, a
/// pronoun, several actions in one sentence, a name that is only "the video").
pub fn parse_phone_tap(text: &str) -> Option<PhoneTap> {
    let mut toks = tokens(text);
    let mut i = 0;
    while i < toks.len() && LEAD.contains(&toks[i].as_str()) {
        i += 1;
    }
    toks.drain(..i);
    let verb = toks.first()?.clone();
    if !VERBS.contains(&verb.as_str()) {
        return None;
    }
    let rest: Vec<String> = toks[1..].to_vec();
    if rest.is_empty() || rest.len() > 9 {
        return None;
    }
    // a place on the screen or a coordinate is not a name
    if rest.iter().any(|w| PLACES.contains(&w.as_str())) {
        return None;
    }
    // one action only: "tap settings and scroll down" is the planner's
    if rest
        .iter()
        .any(|w| matches!(w.as_str(), "and" | "then" | "after" | "before" | "while"))
    {
        return None;
    }
    let mut words: Vec<String> = Vec::new();
    for (k, w) in rest.iter().enumerate() {
        let w = w.as_str();
        if SKIP.contains(&w) {
            continue;
        }
        if GLUE.contains(&w) {
            continue;
        }
        // "chat from Rahul", "message from Priya"
        if w == "from" && k > 0 && ROW_NOUNS.contains(&rest[k - 1].trim_end_matches('s')) {
            continue;
        }
        words.push(match w {
            "bar" | "box" | "textbox" => "field".to_string(),
            "bubble" => "button".to_string(),
            _ => w.to_string(),
        });
    }
    if words.is_empty() {
        return None;
    }
    let target = parse_target(&format!("tap {}", words.join(" ")), false)?;
    if target.name.len() > 4 || target.name.iter().any(|n| NOT_NAMES.contains(&n.as_str())) {
        return None;
    }
    if target.name.is_empty() {
        // "the second chat": an order inside a list needs a list kind, never the whole screen
        let listy = target
            .noun
            .as_deref()
            .is_some_and(|n| ROW_NOUNS.contains(&n));
        if target.quant.is_none() || !listy {
            return None;
        }
    }
    if target.noun.as_deref() == Some("field") && target.name.is_empty() {
        return None;
    }
    Some(PhoneTap {
        open: verb == "open",
        pointing: matches!(verb.as_str(), "tap" | "click" | "press" | "touch"),
        target,
    })
}

/// Words of a resource id (`search_bar`, `searchBar`, `com.app:id/like_button`).
fn id_words(id: &str) -> String {
    let id = id.rsplit(['/', ':']).next().unwrap_or(id);
    let mut out = String::new();
    let mut prev_lower = false;
    for c in id.chars() {
        if c == '_' || c == '-' || c == '.' {
            out.push(' ');
            prev_lower = false;
        } else if c.is_uppercase() && prev_lower {
            out.push(' ');
            out.extend(c.to_lowercase());
            prev_lower = false;
        } else {
            out.extend(c.to_lowercase());
            prev_lower = c.is_lowercase() || c.is_ascii_digit();
        }
    }
    out.trim().to_string()
}

/// Whether the centre of a frame is in the status bar or the navigation bar of a screen of this
/// size (the top 4 percent and the bottom 4.5 percent).
pub fn in_system_bar(frame: (i64, i64, i64, i64), screen: (i64, i64)) -> bool {
    if screen.1 <= 0 {
        return false;
    }
    let cy = (frame.1 + frame.3 / 2) as f64 / screen.1 as f64;
    !(0.04..=0.955).contains(&cy)
}

/// The elements a tap by name may choose from: unlabeled controls get the words of their id,
/// and nothing in the status bar or the navigation bar stays. `text_too` also admits plain text
/// (a label that is not a control, tapped by its centre).
pub fn tappable(
    els: &[Element],
    ids: &HashMap<String, String>,
    screen: (i64, i64),
    text_too: bool,
) -> Vec<Element> {
    els.iter()
        .filter_map(|e| {
            let mut e = e.clone();
            if let Some(f) = e.frame {
                if f.2 < 8 || f.3 < 8 || in_system_bar(f, screen) {
                    return None;
                }
            }
            if e.label.trim().is_empty() {
                if let Some(id) = ids.get(&e.r#ref) {
                    e.label = id_words(id);
                }
            }
            if text_too && e.role == "StaticText" && !e.label.trim().is_empty() {
                e.role = "Button".into();
            }
            Some(e)
        })
        .collect()
}

/// Match a parsed request against the phone's elements. Controls first; when none fits, plain
/// text with that name.
pub fn match_phone(
    t: &PhoneTap,
    els: &[Element],
    ids: &HashMap<String, String>,
    screen: (i64, i64),
) -> Pick {
    let first = match_target(&t.target, &tappable(els, ids, screen, false));
    if !matches!(first, Pick::None) || t.target.name.is_empty() {
        return first;
    }
    match_target(&t.target, &tappable(els, ids, screen, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::parse_tree;

    fn tap(t: &str) -> PhoneTap {
        parse_phone_tap(t).unwrap_or_else(|| panic!("not parsed: {t}"))
    }

    #[test]
    fn plain_taps_and_opens_are_parsed() {
        let t = tap("tap Settings");
        assert_eq!(t.target.name, vec!["settings"]);
        assert!(!t.open && t.pointing);
        let t = tap("Could you please click on the Subscribe button");
        assert_eq!(t.target.name, vec!["subscribe"]);
        assert_eq!(t.target.noun.as_deref(), Some("button"));
        let t = tap("open the chat with Rahul");
        assert!(t.open);
        assert_eq!(t.target.name, vec!["rahul"]);
        assert_eq!(t.target.noun.as_deref(), Some("chat"));
        let t = tap("open Rahul's chat");
        assert_eq!(t.target.name, vec!["rahul"]);
        let t = tap("click the search bar");
        assert_eq!(t.target.name, vec!["search"]);
        assert_eq!(t.target.noun.as_deref(), Some("field"));
        let t = tap("open the second chat");
        assert!(t.target.name.is_empty());
        assert_eq!(t.target.quant, Some(crate::route::Quantifier::Nth(2)));
        let t = tap("select Rahul Verma");
        assert!(!t.pointing);
        assert!(!t.target.name.is_empty());
    }

    #[test]
    fn what_is_not_a_tap_by_name() {
        for t in [
            "tap it",
            "open the video",
            "tap this",
            "tap settings and turn on wifi",
            "open",
            "scroll down",
            "tap the first video",
            "tap the middle of the screen",
            "click on the top left corner",
            "click the first thing",
            "like this short",
            "hello there",
        ] {
            assert_eq!(parse_phone_tap(t), None, "{t}");
        }
    }

    fn chats() -> Vec<Element> {
        parse_tree(
            "e1 Button \"Settings\" @900,100,140,120\n\
             e2 TextField @40,240,820,100\n\
             e3 Row \"Rahul Sharma | hey bro | 10:42\" @0,400,1080,160\n\
             e4 Row \"Priya Nair | ok | Yesterday\" @0,560,1080,160\n\
             e5 Row \"Rahul Verma | call me | Monday\" @0,720,1080,160\n\
             e6 Button \"Subscribe\" @40,2000,360,100\n\
             e7 Button \"Home\" @0,2310,216,90\n\
             e8 StaticText \"Updates\" @40,160,200,60",
        )
    }

    fn ids() -> HashMap<String, String> {
        [("e2".to_string(), "com.demo:id/search_bar".to_string())]
            .into_iter()
            .collect()
    }

    fn pick(t: &str) -> Pick {
        match_phone(&tap(t), &chats(), &ids(), (1080, 2400))
    }

    #[test]
    fn names_match_labels_ids_and_rows() {
        assert!(matches!(pick("tap Settings"), Pick::Ref { r#ref, .. } if r#ref == "e1"));
        assert!(matches!(pick("tap subscribe"), Pick::Ref { r#ref, .. } if r#ref == "e6"));
        assert!(
            matches!(pick("open the chat with Priya"), Pick::Ref { r#ref, .. } if r#ref == "e4")
        );
        assert!(matches!(pick("click the search bar"), Pick::Ref { r#ref, .. } if r#ref == "e2"));
        assert!(matches!(pick("open the second chat"), Pick::Ref { r#ref, .. } if r#ref == "e4"));
        // plain text is a fallback: the heading "Updates" is tapped when nothing else has the name
        assert!(matches!(pick("tap updates"), Pick::Ref { r#ref, .. } if r#ref == "e8"));
    }

    #[test]
    fn two_rahuls_are_a_question_and_the_bottom_bar_is_never_picked() {
        match pick("open the chat with Rahul") {
            Pick::Ambiguous(v) => {
                let refs: Vec<&str> = v.iter().map(|(r, _)| r.as_str()).collect();
                assert_eq!(refs, vec!["e3", "e5"]);
            }
            p => panic!("{p:?}"),
        }
        // "Home" sits at y 2310..2400 of 2400: the navigation bar region
        assert_eq!(pick("tap home"), Pick::None);
        assert_eq!(pick("tap nonexistent"), Pick::None);
    }

    #[test]
    fn resource_id_words() {
        assert_eq!(
            id_words("com.google.android.youtube:id/reel_like_button"),
            "reel like button"
        );
        assert_eq!(id_words("searchBar"), "search bar");
    }

    fn real_watch() -> Vec<Element> {
        parse_tree(include_str!(
            "../../../../exec/android/tests/fixtures/yt_watch_no_sheet.tree"
        ))
    }

    fn real_pick(t: &str) -> Pick {
        match_phone(&tap(t), &real_watch(), &HashMap::new(), (1080, 2408))
    }

    #[test]
    fn the_real_youtube_controls_are_found_by_name() {
        // the normal layout: Home, Shorts, Create, You at the bottom, Search and Ask on top
        assert!(matches!(real_pick("tap Shorts"), Pick::Ref { label, .. } if label == "Shorts"));
        assert!(matches!(real_pick("tap Create"), Pick::Ref { label, .. } if label == "Create"));
        assert!(
            matches!(real_pick("click the search bar"), Pick::Ref { label, .. } if label == "Search")
        );
        assert!(matches!(real_pick("tap search"), Pick::Ref { label, .. } if label == "Search"));
        // this YouTube build has no Subscriptions tab: nothing is tapped
        assert_eq!(real_pick("tap Subscriptions"), Pick::None);
    }
}
