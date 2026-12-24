//! "Next page", "page three", "the first page": the control of the page that turns it, when the page
//! has one. "The one below that": the neighbour of a thing in its own list. Both are read from what is
//! on the screen; no site and no app is known here.

use crate::counted::made_like;
use crate::tree::Element;

type Frame = (i64, i64, i64, i64);

/// Which page is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// The one after this.
    Next,
    /// The one before this.
    Previous,
    /// The first of them.
    First,
    /// The last of them.
    Last,
    /// The one with this number.
    Nth(u32),
}

/// Which neighbour is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The one below.
    Below,
    /// The one above.
    Above,
    /// The one to the left.
    Left,
    /// The one to the right.
    Right,
    /// The one after it, as a person reads.
    After,
    /// The one before it.
    Before,
}

const NUMBERS: &[&str] = &[
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
];
const NTH: &[&str] = &[
    "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth",
];

/// Words around such a request that change nothing.
const AROUND: &[&str] = &[
    "go", "to", "turn", "open", "show", "take", "me", "move", "switch", "jump", "flip", "the", "a",
    "on", "onto", "of", "please", "can", "could", "you", "would", "uh", "um", "okay", "ok", "so",
    "now", "and", "just", "then", "well", "alright", "yeah", "number", "results", "result", "over",
    "return", "back", "click", "press", "hit", "select", "choose", "pick", "tap", "i", "want",
    "thing", "item", "also", "hey", "there", "here",
];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Read "next page", "go to page 3", "return to the first page". `None` when it says anything besides,
/// and for "back to the last page", which is the way back.
pub fn page_asked(text: &str) -> Option<Page> {
    let w = words(text);
    if w.len() > 12 || !w.iter().any(|x| x == "page") {
        return None;
    }
    let back = w.iter().any(|x| x == "back" || x == "return");
    let mut found = None;
    for x in w.iter().filter(|x| *x != "page") {
        let this = match x.as_str() {
            "next" | "following" => Page::Next,
            "previous" | "prev" if !back => Page::Previous,
            "last" | "final" if !back => Page::Last,
            "first" => Page::First,
            s => {
                let n = s
                    .parse()
                    .ok()
                    .or_else(|| {
                        let at = |l: &[&str]| l.iter().position(|n| *n == s);
                        at(NUMBERS).or_else(|| at(NTH)).map(|i| i as u32 + 1)
                    })
                    .filter(|n| (1..1000).contains(n));
                match n {
                    Some(n) => Page::Nth(n),
                    None if AROUND.contains(&s) => continue,
                    None => return None,
                }
            }
        };
        if found.replace(this).is_some() {
            return None;
        }
    }
    found
}

/// The words of a label without arrows and signs; what is left of "Next ›" is "next".
fn plain(label: &str) -> String {
    words(label).join(" ")
}

/// A label that is only an arrow: 1 onwards, -1 back.
fn arrow(label: &str) -> i32 {
    let l = label.trim();
    let all = |set: &[char]| !l.is_empty() && l.chars().all(|c| set.contains(&c));
    if all(&['\u{203a}', '\u{bb}', '\u{2192}', '>']) {
        1
    } else if all(&['\u{2039}', '\u{ab}', '\u{2190}', '<']) {
        -1
    } else {
        0
    }
}

fn number_of(label: &str) -> Option<u32> {
    let p = plain(label);
    let n = p
        .strip_prefix("go to page ")
        .or_else(|| p.strip_prefix("page "))
        .unwrap_or(&p);
    n.parse().ok()
}

fn mid(f: Frame) -> i64 {
    f.1 + f.3 / 2
}

/// The number of the page that is open, from its address.
fn open_page(els: &[Element]) -> Option<u32> {
    let url = els
        .iter()
        .find(|e| e.is_text_input() && e.value.contains('/'))?
        .value
        .to_lowercase();
    ["/page/", "page=", "/page-", "?p=", "&p="]
        .iter()
        .find_map(|m| {
            let rest = &url[url.find(m)? + m.len()..];
            let n: String = rest.chars().take_while(char::is_ascii_digit).collect();
            n.parse().ok()
        })
}

/// The address of page `n` of the list that is open, when the address holds the number of the page.
pub fn page_address(n: u32, els: &[Element]) -> Option<String> {
    let url = els
        .iter()
        .find(|e| e.is_text_input() && e.value.contains('/'))?
        .value
        .clone();
    // One that is cut short on the screen is no address.
    if url.contains(['\u{2026}', ' ']) || url.ends_with("...") {
        return None;
    }
    let low = url.to_ascii_lowercase();
    let at = ["/page/", "page=", "/page-", "?p=", "&p="]
        .iter()
        .find_map(|m| low.find(m).map(|i| i + m.len()))?;
    let digits = url[at..].bytes().take_while(u8::is_ascii_digit).count();
    (digits > 0).then(|| format!("{}{n}{}", &url[..at], &url[at + digits..]))
}

/// The control that leads to that page, or `None` when the page has none.
pub fn page_control<'a>(page: Page, els: &'a [Element]) -> Option<&'a Element> {
    let from = els.iter().position(|e| e.role == "WebArea").unwrap_or(0);
    let press: Vec<(&Element, Frame)> = els[from..]
        .iter()
        .filter(|e| matches!(e.role.as_str(), "Link" | "Button") && e.enabled)
        .filter_map(|e| Some((e, e.frame?)))
        .collect();
    let numbered: Vec<(u32, &Element, Frame)> = press
        .iter()
        .filter_map(|(e, f)| Some((number_of(&e.label)?, *e, *f)))
        .collect();
    let on_row = |f: Frame| {
        numbered
            .iter()
            .filter(|(_, _, g)| *g != f && (mid(*g) - mid(f)).abs() <= f.3.max(g.3).max(12))
            .count()
    };
    // Of several, the one beside page numbers, then a link, then the lowest: the arrows of a picture
    // show stand higher and alone.
    let best = |v: Vec<(&'a Element, Frame)>| {
        v.into_iter()
            .max_by_key(|(e, f)| (on_row(*f).min(1), e.role == "Link", f.1))
            .map(|(e, _)| e)
    };
    let by = |names: &[&str], starts: &str, way: i32| {
        best(
            press
                .iter()
                .copied()
                .filter(|(e, f)| {
                    let p = plain(&e.label);
                    names.contains(&p.as_str())
                        || p.starts_with(starts)
                        || (arrow(&e.label) == way && on_row(*f) > 0)
                })
                .collect(),
        )
    };
    let nth = |n: u32| {
        numbered
            .iter()
            .filter(|(m, e, f)| *m == n && (on_row(*f) > 0 || plain(&e.label).contains("page")))
            .max_by_key(|(_, _, f)| f.1)
            .map(|(_, e, _)| *e)
    };
    let starting = |p: &str| {
        press
            .iter()
            .find(|(e, _)| plain(&e.label).starts_with(p))
            .map(|(e, _)| *e)
    };
    let previous = || {
        by(
            &[
                "previous",
                "prev",
                "newer",
                "newer posts",
                "previous results",
            ],
            "previous page",
            -1,
        )
        .or_else(|| starting("go to previous page"))
    };
    match page {
        Page::Next => by(
            &[
                "next",
                "older",
                "older posts",
                "older entries",
                "next results",
            ],
            "next page",
            1,
        )
        .or_else(|| starting("go to next page"))
        .or_else(|| {
            // "More" as the last link of a list leads on; higher up it opens something else.
            let low = press.iter().map(|(_, f)| f.1).max()?;
            let top = press.iter().map(|(_, f)| f.1).min()?;
            press
                .iter()
                .filter(|(e, f)| {
                    matches!(plain(&e.label).as_str(), "more" | "load more" | "show more")
                        && (f.1 - top) * 4 >= (low - top) * 3
                })
                .max_by_key(|(_, f)| f.1)
                .map(|(e, _)| *e)
        }),
        Page::Previous => previous(),
        Page::Nth(n) => nth(n),
        Page::First => nth(1)
            .or_else(|| {
                press
                    .iter()
                    .find(|(e, _)| matches!(plain(&e.label).as_str(), "first" | "first page"))
                    .map(|(e, _)| *e)
            })
            .or_else(|| previous().filter(|_| open_page(els) == Some(2))),
        Page::Last => press
            .iter()
            .find(|(e, _)| matches!(plain(&e.label).as_str(), "last" | "last page"))
            .map(|(e, _)| *e)
            .or_else(|| {
                numbered
                    .iter()
                    .filter(|(_, _, f)| on_row(*f) > 0)
                    .max_by_key(|(n, _, _)| *n)
                    .map(|(_, e, _)| *e)
            }),
    }
}

/// A neighbour that is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Beside {
    /// On which side.
    pub side: Side,
    /// What it stands beside, when it was named ("the icon below Home"). `None` for "that".
    pub of: Option<String>,
}

/// What a thing on the screen is called when it has no name.
const KINDS: &[&str] = &[
    "one", "option", "icon", "button", "item", "thing", "link", "entry", "choice", "row", "card",
    "image", "picture", "photo", "video", "result", "post", "file", "folder", "section",
    "category", "setting", "chat", "song", "product",
];
/// Words that stand for the thing that was pressed or named before.
const THAT: &[&str] = &["that", "it", "this", "there", "here", "those", "these"];

/// The side said at the start of `w`, and how many words say it.
fn side_said(w: &[&str]) -> Option<(Side, usize)> {
    Some(match w {
        ["to" | "on", "the", "right", "of", ..] => (Side::Right, 4),
        ["to" | "on", "the", "left", "of", ..] => (Side::Left, 4),
        ["to", "the", "right", ..] => (Side::Right, 3),
        ["to", "the", "left", ..] => (Side::Left, 3),
        ["next", "to", ..] => (Side::After, 2),
        ["below" | "under" | "underneath" | "beneath", ..] => (Side::Below, 1),
        ["above", ..] => (Side::Above, 1),
        ["after" | "beside", ..] => (Side::After, 1),
        ["before", ..] => (Side::Before, 1),
        _ => return None,
    })
}

/// Read "the one below that", "the option which is just under it", "the icon below", "go one down",
/// "the one under Home". `None` when it says anything besides.
pub fn beside_asked(text: &str) -> Option<Beside> {
    let all = words(text);
    let w: Vec<&str> = all.iter().map(String::as_str).collect();
    if w.len() > 26 {
        return None;
    }
    let quiet = |x: &&str| AROUND.contains(x);
    let filler = |x: &&str| {
        matches!(
            *x,
            "which"
                | "is"
                | "s"
                | "that"
                | "just"
                | "right"
                | "directly"
                | "lies"
                | "sits"
                | "stands"
        )
    };
    let calm = |l: &[&str]| {
        l.iter()
            .all(|x| quiet(x) || THAT.contains(x) || *x == "one")
    };
    for (i, x) in w.iter().enumerate() {
        let kind = KINDS.contains(x);
        // "Click just below that": no kind is said, so what it stands beside has to be.
        let press = matches!(
            *x,
            "click" | "press" | "select" | "tap" | "choose" | "pick" | "open"
        );
        if !(kind || press) || !w[..i].iter().all(|x| quiet(x) || KINDS.contains(x)) {
            continue;
        }
        let mut j = i + 1;
        if *x == "one" {
            // "Go one down", "the next one up".
            let way = match w.get(j) {
                Some(&"down") => Some(Side::Below),
                Some(&"up") => Some(Side::Above),
                _ => None,
            };
            if let Some(side) = way.filter(|_| calm(&w[j + 1..])) {
                return Some(Beside { side, of: None });
            }
        }
        while w.get(j).is_some_and(|x| filler(x) || press && *x == "on") {
            j += 1;
        }
        let Some((side, n)) = side_said(&w[j..]) else {
            continue;
        };
        let rest = &w[j + n..];
        if calm(rest) {
            if kind || rest.iter().any(|x| THAT.contains(x)) {
                return Some(Beside { side, of: None });
            }
            continue;
        }
        // The name of what it stands beside.
        let mut name = rest;
        while let [first, more @ ..] = name {
            if matches!(*first, "the" | "a" | "my" | "of" | "to") {
                name = more;
            } else {
                break;
            }
        }
        while let [more @ .., last] = name {
            if matches!(
                *last,
                "please" | "now" | "there" | "here" | "button" | "icon" | "option"
            ) {
                name = more;
            } else {
                break;
            }
        }
        let one_thing = !name
            .iter()
            .any(|x| matches!(*x, "and" | "then" | "in" | "with" | "for"));
        return ((1..=6).contains(&name.len()) && kind && one_thing).then(|| Beside {
            side,
            of: Some(name.join(" ")),
        });
    }
    None
}

/// "You can see it's on Home", "I'm on the Library page": where the speaker says they are.
pub fn where_now(text: &str) -> Option<String> {
    text.split(['.', '?', '!', ',']).find_map(|s| {
        let all = words(s);
        let w: Vec<&str> = all.iter().map(String::as_str).collect();
        let at = w.windows(3).position(|p| {
            matches!(
                p,
                ["it" | "that" | "this", "s" | "is", "on" | "at"]
                    | ["i", "m" | "am", "on" | "at" | "in"]
                    | ["we" | "you", "re" | "are", "on" | "at" | "in"]
            )
        })?;
        let name: Vec<&str> = w[at + 3..]
            .iter()
            .copied()
            .filter(|x| {
                !matches!(
                    *x,
                    "the" | "a" | "right" | "now" | "uh" | "um" | "page" | "tab"
                )
            })
            .collect();
        ((1..=4).contains(&name.len())
            && !name.iter().all(|x| AROUND.contains(x) || THAT.contains(x)))
        .then(|| name.join(" "))
    })
}

/// The thing of the page or window that is called exactly that and can be pressed. Of several the
/// one that stands in a list with others made like it.
pub fn called<'a>(name: &str, els: &'a [Element]) -> Option<&'a Element> {
    let name = plain(name);
    let same = |e: &&Element| {
        e.frame.is_some()
            && (plain(e.lead()) == name || plain(&e.label) == name)
            && (e.is_actionable()
                || matches!(e.role.as_str(), "Row" | "Cell" | "ListItem" | "Image"))
    };
    els.iter().filter(same).max_by_key(|e| {
        (
            made_like(e, els).len().min(3),
            std::cmp::Reverse(e.frame.map_or(0, |f| f.1)),
        )
    })
}

/// The same thing in a later read of the screen: by its name and kind, nearest to where it was.
pub fn again<'a>(it: &Element, els: &'a [Element]) -> Option<&'a Element> {
    let (x, y, ..) = it.frame?;
    els.iter()
        .filter(|e| e.role == it.role && e.label == it.label)
        .filter_map(|e| Some((e, e.frame?)))
        .min_by_key(|(_, f)| (f.0 - x).abs() + (f.1 - y).abs())
        .map(|(e, _)| e)
}

/// The neighbour of `it` among the things that are made like it.
pub fn beside<'a>(it: &Element, side: Side, els: &'a [Element]) -> Option<&'a Element> {
    let here = again(it, els)?;
    let a = here.frame?;
    let list = made_like(here, els);
    let others = || {
        list.iter()
            .copied()
            .filter(|e| e.r#ref != here.r#ref && !e.label.trim().is_empty())
            .filter_map(|e| Some((e, e.frame?)))
    };
    // How much of the narrower one they share, along x or y.
    let share = |p: i64, l: i64, q: i64, m: i64| {
        let both = (p + l).min(q + m) - p.max(q);
        both * 2 >= l.min(m)
    };
    let col = |f: Frame| share(a.0, a.2, f.0, f.2);
    let row = |f: Frame| share(a.1, a.3, f.1, f.3);
    match side {
        Side::Below => others()
            .filter(|(_, f)| col(*f) && f.1 >= a.1 + a.3 / 2)
            .min_by_key(|(_, f)| f.1)
            .map(|(e, _)| e),
        Side::Above => others()
            .filter(|(_, f)| col(*f) && f.1 + f.3 / 2 <= a.1)
            .max_by_key(|(_, f)| f.1)
            .map(|(e, _)| e),
        Side::Right => others()
            .filter(|(_, f)| row(*f) && f.0 >= a.0 + a.2 / 2)
            .min_by_key(|(_, f)| f.0)
            .map(|(e, _)| e),
        Side::Left => others()
            .filter(|(_, f)| row(*f) && f.0 + f.2 / 2 <= a.0)
            .max_by_key(|(_, f)| f.0)
            .map(|(e, _)| e),
        Side::After | Side::Before => {
            let i = list.iter().position(|e| e.r#ref == here.r#ref)?;
            let j = if side == Side::After {
                i + 1
            } else {
                i.checked_sub(1)?
            };
            list.get(j).copied()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_tree;

    #[test]
    fn a_page_is_asked_for_by_its_number_or_its_turn() {
        for (t, p) in [
            ("next page", Page::Next),
            ("Okay, could you go to the next page please?", Page::Next),
            ("previous page", Page::Previous),
            ("go to page 3", Page::Nth(3)),
            ("open page number four", Page::Nth(4)),
            ("the second page", Page::Nth(2)),
            ("return to the first page", Page::First),
            ("take me to the last page", Page::Last),
        ] {
            assert_eq!(page_asked(t), Some(p), "{t}");
        }
        for t in [
            "go back to the previous page",
            "back to the last page",
            "scroll down the page",
            "open the first link on the page",
            "next video",
            "go to the home page",
        ] {
            assert_eq!(page_asked(t), None, "{t}");
        }
    }

    fn label(p: Page, els: &[Element]) -> Option<&str> {
        page_control(p, els).map(|e| e.r#ref.as_str())
    }

    #[test]
    fn the_control_of_the_page_is_found_and_a_picture_show_is_not_it() {
        let els = parse_tree(
            "e1 TextField \"Address\" =\"shop.test/page/2/\" @200,60,600,30\n\
             e2 WebArea \"Shop\" @0,100,1200,800\n\
             \x20 e3 Button \"Next\" @1100,300,40,40\n\
             \x20 e4 Link \"3 reviews\" @300,500,80,20\n\
             \x20 e5 Link \"1\" @400,1700,20,20\n\
             \x20 e6 Link \"3\" @460,1700,20,20\n\
             \x20 e7 Link \"12\" @520,1700,20,20\n\
             \x20 e8 Link \"\u{2190}\" @360,1700,20,20\n\
             \x20 e9 Link \"Next \u{203a}\" @560,1700,60,20",
        );
        assert_eq!(label(Page::Next, &els), Some("e9"));
        assert_eq!(label(Page::Previous, &els), Some("e8"));
        assert_eq!(label(Page::Nth(3), &els), Some("e6"));
        assert_eq!(label(Page::Nth(7), &els), None);
        assert_eq!(label(Page::First, &els), Some("e5"));
        assert_eq!(label(Page::Last, &els), Some("e7"));
    }

    #[test]
    fn the_address_of_a_page_holds_its_number() {
        let at = |url: &str, n| {
            page_address(
                n,
                &parse_tree(&format!("e1 TextField \"Address\" =\"{url}\" @0,0,600,30")),
            )
        };
        assert_eq!(
            at("quotes.test/page/3/", 1).as_deref(),
            Some("quotes.test/page/1/")
        );
        assert_eq!(
            at("shop.test/all?page=12&sort=a", 5).as_deref(),
            Some("shop.test/all?page=5&sort=a")
        );
        assert_eq!(at("shop.test/all", 5), None);
        assert_eq!(at("shop.test/page/about", 5), None);
        assert_eq!(at("shop.test/page/3/lo...", 1), None);
    }

    #[test]
    fn a_page_without_numbers_is_turned_by_what_it_has() {
        let two = parse_tree(
            "e1 TextField \"Address\" =\"quotes.test/page/2/\" @200,60,600,30\n\
             e2 WebArea \"Quotes\" @0,100,1200,800\n\
             \x20 e3 Link \"\u{2190} Previous\" @100,1500,90,20\n\
             \x20 e4 Link \"Next \u{2192}\" @900,1500,70,20",
        );
        assert_eq!(label(Page::Next, &two), Some("e4"));
        assert_eq!(label(Page::First, &two), Some("e3"));
        let news = parse_tree(
            "e2 WebArea \"News\" @0,100,1200,800\n\
             \x20 e3 Link \"More\" @300,110,40,20\n\
             \x20 e4 Link \"A story\" @100,300,400,20\n\
             \x20 e5 Link \"More\" @100,1400,40,20",
        );
        assert_eq!(label(Page::Next, &news), Some("e5"));
        // An article has none: it is scrolled.
        let article = parse_tree(
            "e2 WebArea \"Tea\" @0,100,1200,800\n\
             \x20 e3 Link \"Next article\" @300,700,90,20\n\
             \x20 e4 Link \"2\" @500,400,8,12",
        );
        assert_eq!(label(Page::Next, &article), None);
        assert_eq!(label(Page::Nth(2), &article), None);
    }

    #[test]
    fn a_neighbour_is_asked_for() {
        for (t, s) in [
            ("the one below that", Side::Below),
            ("Okay, now click on the one just below it.", Side::Below),
            ("select the one right under that one", Side::Below),
            ("the one above", Side::Above),
            ("open the one next to it", Side::After),
            ("click the one to the right", Side::Right),
            ("the one to the left of that", Side::Left),
            ("go one down", Side::Below),
            ("could you click on the option which is just under that?", Side::Below),
            (
                "Yeah, could you click the uh could you click on the option which is just under that?",
                Side::Below,
            ),
            ("Uh uh could you please click on the option which is just under there?", Side::Below),
            ("Could you please click uh on the icon below?", Side::Below),
            ("press the button that's right above it", Side::Above),
            ("click just below that", Side::Below),
            ("open the video after this one", Side::After),
        ] {
            assert_eq!(beside_asked(t), Some(Beside { side: s, of: None }), "{t}");
        }
        for (t, s, of) in [
            ("click the icon below Home", Side::Below, "home"),
            (
                "the option under the watch later button please",
                Side::Below,
                "watch later",
            ),
            (
                "open the folder to the right of Documents",
                Side::Right,
                "documents",
            ),
        ] {
            let of = Some(of.to_string());
            assert_eq!(beside_asked(t), Some(Beside { side: s, of }), "{t}");
        }
        for t in [
            "the second one",
            "turn it up one",
            "scroll down",
            "the blue one above the fold",
            "one more",
            "click on the button",
            "click on that link",
            "open the file and then the one with the star",
            "click below",
            "the button on the right",
            "scroll down below that",
            "remind me the day before that",
        ] {
            assert_eq!(beside_asked(t), None, "{t}");
        }
    }

    #[test]
    fn where_one_is_can_be_said_first() {
        let at = |t| where_now(t);
        assert_eq!(
            at("click on uh so now in the in the left you can see it's on home. Could you click the icon below?")
                .as_deref(),
            Some("home")
        );
        assert_eq!(
            at("I'm on the Library page, open the one below").as_deref(),
            Some("library")
        );
        assert_eq!(at("it's on there, click it"), None);
        assert_eq!(at("click the icon below"), None);
        let els = parse_tree(
            "e1 WebArea \"V\" @0,0,1000,800\n\
             \x20 e2 Link \"Home\" @10,100,200,30\n\
             \x20 e3 Link \"Shorts\" @10,135,200,30\n\
             \x20 e4 Link \"Subscriptions\" @10,170,200,30\n\
             \x20 e5 Link \"Shorts\" @400,60,90,40",
        );
        assert_eq!(called("shorts", &els).map(|e| e.r#ref.as_str()), Some("e3"));
        assert_eq!(called("library", &els), None);
        let home = called("Home", &els).expect("home");
        assert_eq!(
            beside(home, Side::Below, &els).map(|e| e.label.as_str()),
            Some("Shorts")
        );
    }

    #[test]
    fn the_neighbour_is_of_the_same_list() {
        let els = parse_tree(
            "e1 Window \"Settings\" @0,0,1000,800\n\
             \x20 e2 Row \"Wi-Fi\" @10,100,200,30\n\
             \x20 e3 Row \"Bluetooth\" @10,135,200,30\n\
             \x20 e4 StaticText \"On\" @150,140,20,20\n\
             \x20 e5 Row \"Network\" @10,170,200,30\n\
             \x20 e6 Button \"Details\" @400,172,80,24",
        );
        let it = &els[2];
        let at = |s| beside(it, s, &els).map(|e| e.label.as_str());
        assert_eq!(at(Side::Below), Some("Network"));
        assert_eq!(at(Side::Above), Some("Wi-Fi"));
        assert_eq!(at(Side::After), Some("Network"));
        assert_eq!(at(Side::Right), None);
        // The last one has none below it.
        assert_eq!(beside(&els[4], Side::Below, &els), None);
        // A grid is read by its rows and columns.
        let grid = parse_tree(
            "e1 WebArea \"Shop\" @0,100,1000,800\n\
             \x20 e2 Image \"A\" @0,100,200,200\n\
             \x20 e3 Image \"B\" @250,100,200,200\n\
             \x20 e4 Image \"C\" @0,350,200,200\n\
             \x20 e5 Image \"D\" @250,350,200,200",
        );
        let at = |i: usize, s| beside(&grid[i], s, &grid).map(|e| e.label.as_str());
        assert_eq!(at(1, Side::Right), Some("B"));
        assert_eq!(at(1, Side::Below), Some("C"));
        assert_eq!(at(2, Side::After), Some("C"));
        assert_eq!(at(4, Side::Left), Some("C"));
    }
}
