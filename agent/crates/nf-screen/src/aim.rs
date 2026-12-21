//! Where a pointer action may land: the checks that keep a guessed point from becoming a click.
//!
//! The planner never sees frames, only refs and labels, so a raw `x`,`y` it writes is a guess.
//! These pure helpers decide what to do with such a point ([`vet_point`]), turn the spoken
//! request into the description the grounder is asked about ([`describe`]), and check a point
//! the grounder returned against the accessibility elements under it ([`check_grounded`]).
//! No I/O; labels are data and are never logged here.

use crate::names::{topic_overlap, topic_words};
use crate::tree::Element;

const LEADING: &[&str] = &[
    "uh", "um", "uhh", "umm", "er", "hmm", "okay", "ok", "alright", "yeah", "yep", "so", "well",
    "then", "now", "and", "could", "can", "would", "will", "you", "please", "just", "kindly", "i",
    "want", "wanna", "need", "like", "to", "let's", "lets", "try", "again", "also", "hey", "mean",
];
const VERBS: &[&str] = &[
    "click", "press", "tap", "hit", "select", "choose", "pick", "open", "double", "right", "left",
    "hover", "drag", "move", "scroll", "swipe", "go", "switch",
];
const TRAILING: &[&str] = &[
    "please", "now", "for", "me", "there", "again", "thanks", "thank", "you", "right", "okay",
    "ok", "uh", "um",
];
/// Words that name no thing on their own.
const VAGUE: &[&str] = &[
    "the",
    "a",
    "an",
    "this",
    "that",
    "it",
    "here",
    "there",
    "one",
    "ones",
    "ok",
    "okay",
    "yes",
    "no",
    "window",
    "screen",
    "page",
    "first",
    "second",
    "third",
    "last",
    "next",
    "thing",
    "on",
    "in",
    "of",
    "to",
    "up",
    "down",
    "left",
    "right",
    "more",
    "much",
    "bit",
    "little",
    "some",
    "any",
    "all",
    "everything",
    "something",
    "uh",
    "um",
    "mouse",
    "pointer",
    "cursor",
    "item",
    "and",
];
/// Words that say what kind of control it is, not which one.
const KIND: &[&str] = &[
    "button",
    "icon",
    "link",
    "profile",
    "tab",
    "chat",
    "field",
    "menu",
    "option",
    "main",
    "which",
    "is",
    "named",
    "called",
    "app",
    "bar",
    "box",
    "entry",
    "row",
    "result",
    "file",
    "folder",
    "conversation",
    "contact",
    "account",
    "user",
    "video",
    "on",
];
const DIRECTION: &[&str] = &[
    "up", "down", "left", "right", "more", "again", "twice", "fast", "faster", "slowly", "bit",
    "little", "lot", "much", "a", "the", "even", "further", "back", "top", "bottom",
];

fn clean_word(w: &str) -> &str {
    w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '#'))
}

fn lower(w: &str) -> String {
    clean_word(w).to_lowercase()
}

/// The thing a spoken pointer request names, with openers, the verb and closers removed
/// ("Uh could you please click on uh command centre?" gives "command centre"). Case and
/// spelling are kept for the grounder. `None` when nothing names a thing ("click it", "ok").
pub fn describe(request: &str) -> Option<String> {
    // Only the clause with the pointing verb names the thing; a negated one names nothing.
    let scoped;
    let request = match crate::scope::scope(request) {
        crate::scope::Scope::Clause(s) => {
            scoped = s.text;
            scoped.as_str()
        }
        crate::scope::Scope::Negated => return None,
        crate::scope::Scope::Whole => {
            scoped = crate::scope::lead_request(request);
            scoped.as_str()
        }
    };
    let mut words: Vec<&str> = request.split_whitespace().collect();
    // openers and politeness
    let mut i = 0;
    while i < words.len() && LEADING.contains(&lower(words[i]).as_str()) {
        i += 1;
    }
    words.drain(..i);
    // the verb phrase, once: "click on", "double click on", "go to". A stray word before it
    // ("Video click on shorts") is speech noise.
    let lead = words
        .iter()
        .take(3)
        .position(|w| VERBS.contains(&lower(w).as_str()));
    if let Some(k) = lead.filter(|k| *k > 0) {
        words.drain(..k);
    }
    let mut j = 0;
    while j < words.len() && VERBS.contains(&lower(words[j]).as_str()) {
        j += 1;
    }
    if j > 0 {
        words.drain(..j);
        if words
            .first()
            .is_some_and(|w| matches!(lower(w).as_str(), "on" | "to" | "over" | "at"))
        {
            words.remove(0);
        }
    }
    // "on the screen" says where, not what
    for tail in [
        ["on", "the", "screen"].as_slice(),
        ["on", "screen"].as_slice(),
    ] {
        let n = words.len();
        if n > tail.len()
            && words[n - tail.len()..]
                .iter()
                .map(|w| lower(w))
                .eq(tail.iter().map(|t| t.to_string()))
        {
            words.truncate(n - tail.len());
        }
    }
    // closers
    while words
        .last()
        .is_some_and(|w| TRAILING.contains(&lower(w).as_str()) || clean_word(w).is_empty())
    {
        words.pop();
    }
    // hesitations inside, and a word said twice in a row
    let mut out: Vec<String> = Vec::new();
    for w in words {
        let l = lower(w);
        if matches!(l.as_str(), "uh" | "um" | "uhh" | "umm" | "er" | "hmm") {
            continue;
        }
        if out.last().is_some_and(|p| lower(p) == l) {
            continue;
        }
        out.push(w.to_string());
    }
    // a spelled-out word ("s. h. o. r. t. s.") is already in the words before it
    let mut kept: Vec<String> = Vec::new();
    let mut k = 0;
    while k < out.len() {
        let mut e = k;
        while e < out.len() && lower(&out[e]).chars().count() == 1 && out[e].ends_with('.') {
            e += 1;
        }
        if e - k >= 3 {
            k = e;
        } else {
            kept.push(out[k].clone());
            k += 1;
        }
    }
    let text = kept.join(" ");
    let text =
        text.trim_matches(|c: char| c == ',' || c == '.' || c == '?' || c == '!' || c == ' ');
    (!is_vague(text)).then(|| text.to_string())
}

/// True when `desc` says only what kind of control it is ("the chat button", "a tab"), not which.
pub fn names_only_a_kind(desc: &str) -> bool {
    let mut any = false;
    for w in desc.split_whitespace() {
        let l = lower(w);
        if l.is_empty() || matches!(l.as_str(), "the" | "a" | "an" | "that" | "this") {
            continue;
        }
        if !KIND.contains(&l.as_str()) {
            return false;
        }
        any = true;
    }
    any
}

/// What a scroll request names as the area to scroll: the words after "in", "on", "over" or
/// "inside" ("scroll down in the comments" gives "the comments"). `None` for a bare direction.
pub fn describe_area(request: &str) -> Option<String> {
    let words: Vec<&str> = request.split_whitespace().collect();
    let at = words.iter().position(|w| {
        matches!(
            lower(w).as_str(),
            "in" | "on" | "over" | "inside" | "within"
        )
    })?;
    let rest: Vec<&str> = words[at + 1..]
        .iter()
        .copied()
        .filter(|w| !DIRECTION.contains(&lower(w).as_str()) || lower(w) == "the")
        .collect();
    describe(&format!("click {}", rest.join(" ")))
}

/// True when `desc` cannot name a thing: empty, a bare ordinal or pronoun, a `#1` style
/// placeholder, or a single filler such as "ok".
pub fn is_vague(desc: &str) -> bool {
    let d = desc.trim();
    if d.is_empty() || d.starts_with('#') {
        return true;
    }
    d.split_whitespace().all(|w| {
        let l = lower(w);
        l.is_empty() || VAGUE.contains(&l.as_str()) || l.chars().all(|c| c.is_ascii_digit())
    })
}

/// The smallest element with a frame that contains the screen point.
pub fn element_at(els: &[Element], x: f64, y: f64) -> Option<&Element> {
    els.iter()
        .filter(|e| !e.label.trim().is_empty())
        .filter(|e| {
            e.frame.is_some_and(|(fx, fy, w, h)| {
                w > 0
                    && h > 0
                    && x >= fx as f64
                    && x <= (fx + w) as f64
                    && y >= fy as f64
                    && y <= (fy + h) as f64
            })
        })
        .min_by_key(|e| e.frame.map_or(i64::MAX, |(_, _, w, h)| w * h))
}

/// Centre of an element frame.
pub fn centre(e: &Element) -> Option<(f64, f64)> {
    e.frame
        .map(|(x, y, w, h)| (x as f64 + w as f64 / 2.0, y as f64 + h as f64 / 2.0))
}

/// How well a spoken description fits an element label, 0 to 100: the share of the description's
/// topic words found in the label (prefix and sound-alike, as the name matcher does).
pub fn label_fit(desc: &str, e: &Element) -> u32 {
    let topic: Vec<String> = topic_words(desc)
        .into_iter()
        .filter(|w| !KIND.contains(&w.as_str()) && !VAGUE.contains(&w.as_str()))
        .collect();
    if topic.is_empty() {
        return 0;
    }
    let best = topic_overlap(&topic, &e.label).max(topic_overlap(&topic, e.lead()));
    (best * 100.0).round() as u32
}

/// Whether the request itself gave this point: the digits of both coordinates are in it.
fn dictated(request: &str, x: f64, y: f64) -> bool {
    let nums: Vec<i64> = request
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse().ok())
        .collect();
    let has = |v: f64| nums.iter().any(|n| (*n - v.round() as i64).abs() <= 1);
    has(x) && has(y)
}

/// What to do with raw coordinates a planner wrote.
#[derive(Debug, Clone, PartialEq)]
pub enum Vet {
    /// The user said the numbers: run as written.
    Keep,
    /// The point lies in an element the planner was shown and its label fits the request: use
    /// this ref (the executor clicks its centre).
    Snap(String),
    /// A guess: find this description on the screen instead.
    Describe(String),
    /// A guess and nothing to look for (a scroll with no named area): drop the point and let the
    /// executor use the window in front.
    Drop,
    /// A guess and nothing to look for: ask the user.
    Ask,
}

/// Decide what to do with a planner's raw point `(x, y)` on `tool`. `shown` are the elements the
/// planner saw in its context block (refs and labels, no frames); `request` is what the user said.
pub fn vet_point(tool: &str, request: &str, x: f64, y: f64, shown: &[Element]) -> Vet {
    if dictated(request, x, y) {
        return Vet::Keep;
    }
    let desc = if tool == "ui_scroll" {
        describe_area(request)
    } else {
        describe(request)
    };
    if let Some(e) = element_at(shown, x, y) {
        let fits = desc.as_deref().is_some_and(|d| label_fit(d, e) >= 50);
        if fits {
            return Vet::Snap(e.r#ref.clone());
        }
    }
    match (desc, tool) {
        (Some(d), _) => Vet::Describe(d),
        (None, "ui_scroll") => Vet::Drop,
        (None, _) => Vet::Ask,
    }
}

/// What the elements under a grounded point say about it.
#[derive(Debug, Clone, PartialEq)]
pub enum Check {
    /// The point lies in an element whose label fits the description: click that element.
    Confirmed(String),
    /// No element evidence either way (no tree, nothing under the point, or an unlabelled one).
    Unchecked,
}

/// Check a point the grounder returned (screen coordinates) against the accessibility elements.
pub fn check_grounded(desc: &str, x: f64, y: f64, els: &[Element]) -> Check {
    match element_at(els, x, y) {
        Some(e) if label_fit(desc, e) >= 60 => Check::Confirmed(e.r#ref.clone()),
        _ => Check::Unchecked,
    }
}

/// True when every element with a frame lies outside the captured region `(x, y, w, h)`: the
/// window the user attends to is on another display than the one the capture shows.
pub fn off_capture(els: &[Element], region: (f64, f64, f64, f64)) -> bool {
    let (rx, ry, rw, rh) = region;
    let mut any = false;
    for e in els {
        if let Some((x, y, w, h)) = e.frame {
            if w <= 0 || h <= 0 {
                continue;
            }
            any = true;
            let (cx, cy) = (x as f64 + w as f64 / 2.0, y as f64 + h as f64 / 2.0);
            if cx >= rx && cx <= rx + rw && cy >= ry && cy <= ry + rh {
                return false;
            }
        }
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::parse_tree;

    fn els() -> Vec<Element> {
        parse_tree(
            "e1 Window \"Who's using Chrome?\" @0,0,800,600\n\
             e2 Button \"Varad\" @100,200,150,150\n\
             e3 Button \"Guest\" @300,200,150,150\n\
             e4 Button \"Add\" @500,200,150,150",
        )
    }

    #[test]
    fn spoken_requests_become_descriptions() {
        for (said, want) in [
            (
                "Uh Could you please click on uh command centre?",
                Some("command centre"),
            ),
            ("Please click on WhatsApp.", Some("WhatsApp")),
            (
                "Could you click on Aryan Bains's there?",
                Some("Aryan Bains's"),
            ),
            (
                "Uh Select the main uh main profile, which is Vadharajpurka, the second one.",
                Some("the main profile, which is Vadharajpurka, the second one"),
            ),
            (
                "Video click on shorts s. h. o. r. t. s. on the screen.",
                Some("shorts"),
            ),
            ("click it", None),
            ("ok", None),
            ("Uh yeah um", None),
            ("click on this", None),
            ("click the second one", None),
        ] {
            assert_eq!(describe(said).as_deref(), want, "{said}");
        }
    }

    #[test]
    fn a_scroll_names_an_area_only_after_a_preposition() {
        assert_eq!(
            describe_area("scroll down in the comments").as_deref(),
            Some("the comments")
        );
        assert_eq!(describe_area("scroll down"), None);
        assert_eq!(describe_area("scroll a bit more"), None);
        assert_eq!(
            describe_area("Could you scroll down in uh these shorts").as_deref(),
            Some("these shorts")
        );
    }

    #[test]
    fn vague_descriptions_are_recognised() {
        for v in [
            "",
            "#1",
            "ok",
            "it",
            "the second one",
            "window",
            "this one",
            "12",
        ] {
            assert!(is_vague(v), "{v}");
        }
        for v in ["Varad", "the Docs link", "send button", "Shorts"] {
            assert!(!is_vague(v), "{v}");
        }
    }

    #[test]
    fn a_guessed_point_is_snapped_only_when_the_label_fits() {
        let e = els();
        // inside Varad, the user asked for Varad: keep the element
        assert_eq!(
            vet_point("ui_click", "click on the Varad profile", 150.0, 250.0, &e),
            Vet::Snap("e2".into())
        );
        // inside Guest, the user asked for Varad: a guess, find Varad by name
        assert_eq!(
            vet_point("ui_click", "click on the Varad profile", 350.0, 250.0, &e),
            Vet::Describe("the Varad profile".into())
        );
        // nowhere near anything shown
        assert_eq!(
            vet_point("ui_click", "click on WhatsApp", 433.0, 854.0, &e),
            Vet::Describe("WhatsApp".into())
        );
        // nothing shown at all
        assert_eq!(
            vet_point("ui_click", "click on Varad", 150.0, 250.0, &[]),
            Vet::Describe("Varad".into())
        );
    }

    #[test]
    fn coordinates_the_user_said_are_kept() {
        let e = els();
        assert_eq!(
            vet_point("ui_click", "click at 433 854", 433.0, 854.0, &e),
            Vet::Keep
        );
        assert_eq!(
            vet_point("ui_click", "click at 433", 433.0, 854.0, &e),
            Vet::Ask
        );
    }

    #[test]
    fn nothing_to_look_for_asks_or_drops() {
        assert_eq!(vet_point("ui_click", "click it", 10.0, 10.0, &[]), Vet::Ask);
        assert_eq!(vet_point("ui_move", "hover", 10.0, 10.0, &[]), Vet::Ask);
        assert_eq!(
            vet_point("ui_scroll", "scroll down", 720.0, 421.0, &[]),
            Vet::Drop
        );
        assert_eq!(
            vet_point("ui_scroll", "scroll down in the feed", 720.0, 421.0, &[]),
            Vet::Describe("the feed".into())
        );
    }

    #[test]
    fn a_grounded_point_is_confirmed_by_the_element_under_it() {
        let e = els();
        assert_eq!(
            check_grounded("the Varad profile", 160.0, 260.0, &e),
            Check::Confirmed("e2".into())
        );
        // under the point is Guest, not Varad: no confirmation
        assert_eq!(
            check_grounded("the Varad profile", 350.0, 250.0, &e),
            Check::Unchecked
        );
        // nothing under the point
        assert_eq!(check_grounded("Varad", 790.0, 590.0, &[]), Check::Unchecked);
    }

    #[test]
    fn the_smallest_element_wins() {
        let e = els();
        assert_eq!(
            element_at(&e, 150.0, 250.0).map(|x| x.r#ref.as_str()),
            Some("e2")
        );
        assert_eq!(
            element_at(&e, 20.0, 20.0).map(|x| x.r#ref.as_str()),
            Some("e1")
        );
        assert!(element_at(&e, 900.0, 20.0).is_none());
    }

    #[test]
    fn a_window_on_another_display_is_off_the_capture() {
        let e = els();
        assert!(!off_capture(&e, (0.0, 0.0, 1440.0, 900.0)));
        assert!(off_capture(&e, (1440.0, 0.0, 1440.0, 900.0)));
        assert!(!off_capture(&[], (0.0, 0.0, 1440.0, 900.0)));
    }
}
