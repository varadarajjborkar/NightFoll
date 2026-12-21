//! The bottom navigation bar of a phone app, by position: "the second option at the bottom",
//! "get onto the first tab", "click the last icon at the bottom", and "open Shorts" in YouTube
//! (a tab by name). Pure logic over the elements of `ui_tree`: the bar is the bottom-most row of
//! clickable siblings that sit side by side and are about as wide as each other.

use crate::phone_tap::in_system_bar;
use crate::tree::Element;

/// A parsed "the Nth thing at the bottom" request.
#[derive(Debug, Clone, PartialEq)]
pub struct BottomItem {
    /// 1 for the first, 2 for the second and so on; -1 for "last".
    pub ordinal: i32,
    /// "four options": how many the speaker counted, when they said.
    pub counted: Option<usize>,
    /// What the speaker called the item ("option", "tab", "icon").
    pub noun: String,
}

/// What a bottom-bar lookup found.
#[derive(Debug, Clone, PartialEq)]
pub enum NavPick {
    /// The item to tap.
    Item {
        /// Its ref.
        r#ref: String,
        /// Its label.
        label: String,
        /// Whether it is the selected tab already.
        selected: bool,
    },
    /// Cannot tell which one is meant: the labels of the bar, left to right.
    Ask(Vec<(String, String)>),
    /// No bottom bar on this screen.
    NoBar,
}

const NOUNS: &[&str] = &[
    "option", "options", "tab", "tabs", "icon", "icons", "item", "items", "button", "buttons",
    "one", "ones", "entry", "entries",
];
const LOCATORS: &[&str] = &[
    "bottom",
    "below",
    "under",
    "underneath",
    "navigation",
    "nav",
    "down",
    "beneath",
    "toolbar",
];
const VERBS: &[&str] = &[
    "tap", "click", "press", "select", "choose", "pick", "open", "hit", "touch", "go", "get",
    "switch", "move", "jump", "head",
];

fn tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '-'))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn ordinal_of(w: &str) -> Option<i32> {
    Some(match w {
        "first" | "1st" | "one" => 1,
        "second" | "2nd" | "two" => 2,
        "third" | "3rd" | "three" => 3,
        "fourth" | "4th" | "four" => 4,
        "fifth" | "5th" | "five" => 5,
        "last" | "final" | "rightmost" => -1,
        _ => return None,
    })
}

fn count_of(w: &str) -> Option<usize> {
    match w {
        "two" => Some(2),
        "three" => Some(3),
        "four" => Some(4),
        "five" => Some(5),
        "six" => Some(6),
        d => d.parse().ok().filter(|n| (2..=8).contains(n)),
    }
}

/// Parse "get onto the second one and click it" (in a sentence that says they are at the
/// bottom), "tap the third tab", "click the last icon at the bottom", "select the first option
/// below". `None` when it is not a request for an item of the bottom bar by its place.
pub fn parse_bottom_item(text: &str) -> Option<BottomItem> {
    let t = tokens(text);
    if t.is_empty() || t.len() > 60 {
        return None;
    }
    // a verb of reaching for something, anywhere in the request
    if !t.iter().any(|w| VERBS.contains(&w.as_str())) {
        return None;
    }
    // "the second one", "the last icon", "option two": an ordinal word and a noun after it
    // (or the noun first, with a spoken number after: "option two")
    let mut found: Option<(i32, String)> = None;
    for (i, w) in t.iter().enumerate() {
        // the ordinal words proper; "one" and "two" are numbers here only after a noun
        let proper = !matches!(w.as_str(), "one" | "two" | "three" | "four" | "five");
        if proper {
            if let Some(n) = ordinal_of(w) {
                if let Some(noun) = t.get(i + 1).filter(|x| NOUNS.contains(&x.as_str())) {
                    found = Some((n, noun.clone()));
                    break;
                }
            }
        } else if i > 0
            && matches!(
                t[i - 1].as_str(),
                "option" | "tab" | "icon" | "item" | "number"
            )
            && !t.get(i + 1).is_some_and(|x| NOUNS.contains(&x.as_str()))
        {
            if let Some(n) = ordinal_of(w) {
                found = Some((n, t[i - 1].clone()));
                break;
            }
        }
    }
    let (ordinal, noun) = found?;
    let noun = noun.trim_end_matches('s').to_string();
    // where: a place word, or the noun "tab" which is a bottom bar by itself
    let located = t.iter().any(|w| LOCATORS.contains(&w.as_str())) || noun == "tab";
    if !located {
        return None;
    }
    // a counted bar: "four options", "there are 4 tabs"
    let counted = t.windows(2).find_map(|p| {
        NOUNS[..8]
            .contains(&p[1].as_str())
            .then(|| count_of(&p[0]))
            .flatten()
    });
    Some(BottomItem {
        ordinal,
        counted,
        noun,
    })
}

/// A control the bar may hold.
fn is_bar_control(e: &Element) -> bool {
    matches!(
        e.role.as_str(),
        "Button" | "Tab" | "TabItem" | "Image" | "ListItem" | "Link" | "ToolbarButton"
    ) && e.enabled
        && !e.label.trim().is_empty()
}

/// The bottom navigation bar: the bottom-most row of at least three side-by-side controls of a
/// similar size in the lower part of the screen, left to right. Empty when there is none.
pub fn bottom_bar(els: &[Element], screen: (i64, i64)) -> Vec<Element> {
    let (sw, sh) = screen;
    if sw <= 0 || sh <= 0 {
        return Vec::new();
    }
    let cands: Vec<(Element, i64)> = els
        .iter()
        .filter(|e| is_bar_control(e))
        .filter_map(|e| {
            let f = e.frame?;
            let cy = f.1 + f.3 / 2;
            let ok = f.2 >= sw / 14
                && f.2 <= sw / 2
                && f.3 > 0
                && cy * 100 >= sh * 78
                && !in_system_bar(f, screen);
            ok.then(|| (e.clone(), cy))
        })
        .collect();
    let Some(&(_, low)) = cands.iter().max_by_key(|(_, cy)| *cy) else {
        return Vec::new();
    };
    let tol = (sh / 60).max(8);
    let mut row: Vec<Element> = cands
        .iter()
        .filter(|(_, cy)| (cy - low).abs() <= tol)
        .map(|(e, _)| e.clone())
        .collect();
    row.sort_by_key(|e| e.frame.map_or(0, |f| f.0));
    // side by side: no two overlap by more than a third of the narrower one
    row.dedup_by(|b, a| {
        let (fa, fb) = (a.frame.unwrap_or_default(), b.frame.unwrap_or_default());
        let overlap = (fa.0 + fa.2).min(fb.0 + fb.2) - fa.0.max(fb.0);
        overlap * 3 > fa.2.min(fb.2)
    });
    if row.len() < 3 {
        return Vec::new();
    }
    // about as wide as each other
    let widths: Vec<i64> = row.iter().filter_map(|e| e.frame.map(|f| f.2)).collect();
    let (lo, hi) = (
        widths.iter().min().copied().unwrap_or(0),
        widths.iter().max().copied().unwrap_or(0),
    );
    if lo * 2 < hi {
        return Vec::new();
    }
    row
}

fn is_create_button(e: &Element) -> bool {
    matches!(
        e.lead().to_lowercase().as_str(),
        "create" | "add" | "new" | "+" | "post" | "compose" | "new post"
    )
}

/// The item the speaker means. A counted bar that disagrees with the screen (they said four
/// and the bar holds five, none of them a plain Create button) is a question, as is an ordinal
/// past the end.
pub fn pick_bottom(item: &BottomItem, els: &[Element], screen: (i64, i64)) -> NavPick {
    let bar = bottom_bar(els, screen);
    if bar.is_empty() {
        return NavPick::NoBar;
    }
    let labels = |v: &[Element]| -> Vec<(String, String)> {
        v.iter()
            .map(|e| (e.r#ref.clone(), e.lead().to_string()))
            .collect()
    };
    let mut row = bar.clone();
    if let Some(n) = item.counted {
        if row.len() != n {
            // a Create (plus) button is not counted as one of the options
            let without: Vec<Element> = row
                .iter()
                .filter(|e| !is_create_button(e))
                .cloned()
                .collect();
            if without.len() == n {
                row = without;
            } else {
                return NavPick::Ask(labels(&bar));
            }
        }
    }
    let idx = if item.ordinal < 0 {
        row.len().checked_sub(1)
    } else {
        Some(item.ordinal as usize - 1)
    };
    match idx.and_then(|i| row.get(i)) {
        Some(e) => NavPick::Item {
            r#ref: e.r#ref.clone(),
            label: e.lead().to_string(),
            selected: e.selected,
        },
        None => NavPick::Ask(labels(&bar)),
    }
}

/// A tab of the bottom bar by its name ("Shorts"): the item whose label is that name.
pub fn bottom_tab(name: &str, els: &[Element], screen: (i64, i64)) -> NavPick {
    let bar = bottom_bar(els, screen);
    if bar.is_empty() {
        return NavPick::NoBar;
    }
    let want = name.trim().to_lowercase();
    let hit = bar
        .iter()
        .find(|e| e.lead().to_lowercase() == want)
        .or_else(|| bar.iter().find(|e| e.label.to_lowercase().contains(&want)));
    match hit {
        Some(e) => NavPick::Item {
            r#ref: e.r#ref.clone(),
            label: e.lead().to_string(),
            selected: e.selected,
        },
        None => NavPick::NoBar,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::parse_tree;

    const WATCH: &str =
        include_str!("../../../../exec/android/tests/fixtures/yt_watch_no_sheet.tree");
    const SCREEN: (i64, i64) = (1080, 2408);

    fn item(o: i32) -> BottomItem {
        BottomItem {
            ordinal: o,
            counted: None,
            noun: "option".into(),
        }
    }

    #[test]
    fn the_demo_sentences_parse() {
        let p = parse_bottom_item("Uh could you uh so uh uh in YouTube you can see under there are four options. Could you get onto the second one and click it?").unwrap();
        assert_eq!((p.ordinal, p.counted), (2, Some(4)));
        let p = parse_bottom_item("click the second option at the bottom").unwrap();
        assert_eq!((p.ordinal, p.counted), (2, None));
        assert_eq!(parse_bottom_item("tap the first tab").unwrap().ordinal, 1);
        assert_eq!(
            parse_bottom_item("select the last icon at the bottom")
                .unwrap()
                .ordinal,
            -1
        );
        assert_eq!(
            parse_bottom_item("press option three at the bottom")
                .unwrap()
                .ordinal,
            3
        );
        // somewhere under in down you can see four options could you select the f second one
        let p = parse_bottom_item("it's somewhere under in like in down you can see four options could you select the f second one something like that").unwrap();
        assert_eq!((p.ordinal, p.counted), (2, Some(4)));
    }

    #[test]
    fn other_requests_are_left_alone() {
        for t in [
            "click the second one",
            "open the second chat",
            "scroll down",
            "tap Settings",
            "the second option at the bottom",
            "click the second video",
            "open the third result",
            "there are four options",
        ] {
            assert_eq!(parse_bottom_item(t), None, "{t}");
        }
    }

    #[test]
    fn the_bar_of_a_real_youtube_screen_is_found_without_the_seek_bar_and_the_buttons_above() {
        let els = parse_tree(WATCH);
        let bar = bottom_bar(&els, SCREEN);
        let names: Vec<&str> = bar.iter().map(|e| e.lead()).collect();
        assert_eq!(names, ["Home", "Shorts", "Create", "You"]);
        // the second one is Shorts and it is the selected tab already
        match pick_bottom(&item(2), &els, SCREEN) {
            NavPick::Item {
                label, selected, ..
            } => {
                assert_eq!(label, "Shorts");
                assert!(selected);
            }
            p => panic!("{p:?}"),
        }
        match pick_bottom(&item(-1), &els, SCREEN) {
            NavPick::Item { label, .. } => assert_eq!(label, "You"),
            p => panic!("{p:?}"),
        }
    }

    #[test]
    fn a_counted_bar_that_disagrees_asks_unless_a_create_button_explains_it() {
        let els = parse_tree(WATCH);
        // "four options" and four on the screen
        let four = BottomItem {
            counted: Some(4),
            ..item(2)
        };
        assert!(matches!(
            pick_bottom(&four, &els, SCREEN),
            NavPick::Item { .. }
        ));
        // three counted, four seen with Create among them: Home, Shorts, You
        let three = BottomItem {
            counted: Some(3),
            ..item(3)
        };
        match pick_bottom(&three, &els, SCREEN) {
            NavPick::Item { label, .. } => assert_eq!(label, "You"),
            p => panic!("{p:?}"),
        }
        // six counted: cannot tell
        let six = BottomItem {
            counted: Some(6),
            ..item(2)
        };
        match pick_bottom(&six, &els, SCREEN) {
            NavPick::Ask(l) => assert_eq!(l.len(), 4),
            p => panic!("{p:?}"),
        }
        // the fifth of four
        assert!(matches!(
            pick_bottom(&item(5), &els, SCREEN),
            NavPick::Ask(_)
        ));
    }

    #[test]
    fn a_tab_by_name_and_a_screen_with_no_bar() {
        let els = parse_tree(WATCH);
        match bottom_tab("Shorts", &els, SCREEN) {
            NavPick::Item {
                label, selected, ..
            } => assert_eq!((label.as_str(), selected), ("Shorts", true)),
            p => panic!("{p:?}"),
        }
        assert_eq!(bottom_tab("Subscriptions", &els, SCREEN), NavPick::NoBar);
        let none = parse_tree(
            "e1 Button \"Search\" @821,77,114,113\ne2 Button \"More\" @956,77,114,113\n",
        );
        assert_eq!(pick_bottom(&item(1), &none, SCREEN), NavPick::NoBar);
        // two icons are not a bar
        let two =
            parse_tree("e1 Button \"A\" @0,2138,270,135\ne2 Button \"B\" @270,2138,270,135\n");
        assert_eq!(pick_bottom(&item(1), &two, SCREEN), NavPick::NoBar);
    }
}
