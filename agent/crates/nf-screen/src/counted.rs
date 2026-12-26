//! "The third folder in the list", "the fourth option in the sidebar", "second button from the
//! right at the top", "the book in the bottom left corner": a thing said by its number or its spot
//! in a part of the window. The part is found on the screen, what stands in it is read in the order
//! a person sees it, and the number is counted there. No app and no site is known here.

use crate::seen;
use crate::tree::Element;

type Frame = (i64, i64, i64, i64);

/// The part of the window that is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    /// What the window or page is about.
    Content,
    /// The list of places at its side.
    Sidebar,
    /// The bar of buttons of the window.
    Toolbar,
    /// The row at the top of what is shown.
    Top,
    /// "In that list": the part that was counted last.
    Same,
}

/// Which one there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Which {
    /// 1 is the first, -1 the last.
    Nth(i64),
    /// The one nearest to this corner or side, as shares of width and height.
    At(Option<f64>, Option<f64>),
}

/// What was asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    /// The number or the spot.
    pub which: Which,
    /// What is counted ("folder", "book"), empty for "the third one".
    pub kind: String,
    /// Where.
    pub area: Area,
}

/// What was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// This one.
    One(String),
    /// There are only so many.
    Only(usize),
}

const NTH: &[&str] = &[
    "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth",
    "eleventh", "twelfth",
];

/// Words of such a request that say nothing of which one.
const AROUND: &[&str] = &[
    "open", "click", "select", "press", "tap", "hit", "choose", "pick", "show", "go", "jump",
    "take", "play", "view", "me", "to", "on", "the", "a", "an", "at", "in", "of", "from", "into",
    "there", "please", "can", "could", "you", "would", "uh", "um", "okay", "ok", "so", "now",
    "and", "just", "yeah", "well", "alright", "that", "this", "very", "side", "corner", "hand",
    "it", "is", "which", "s", "then", "also", "i", "want", "said", "with", "one", "up", "over",
    "counting", "counted", "starting", "window", "screen", "page", "here", "main", "for", "hey",
];

/// What is drawn on a button, or the button itself.
const DRAWN: &[&str] = &[
    "button",
    "icon",
    "sign",
    "symbol",
    "plus",
    "minus",
    "cross",
    "x",
    "arrow",
    "gear",
    "cog",
    "star",
    "heart",
    "bell",
    "logo",
    "menu",
    "dots",
    "magnifier",
    "microphone",
    "mic",
    "camera",
    "pencil",
    "bin",
    "trash",
    "flag",
    "circle",
];

/// Kinds that have a rule of their own, or are no things to press.
const NOT_HERE: &[&str] = &[
    "tab",
    "tabs",
    "result",
    "results",
    "video",
    "videos",
    "image",
    "images",
    "picture",
    "pictures",
    "photo",
    "photos",
    "link",
    "links",
    "app",
    "apps",
    "application",
    "dock",
    "bookmark",
    "bookmarks",
    "windows",
    "word",
    "sentence",
    "paragraph",
    "line",
    "time",
    "level",
    "row",
    "column",
    "desktop",
    "display",
    "monitor",
    "minute",
    "minutes",
    "hour",
    "day",
    "days",
    "week",
    "month",
    "year",
    "percent",
    "degrees",
    "step",
    "steps",
    "half",
    "turn",
    "chance",
];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace(['\u{2019}', '\''], " ")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn ordinal(w: &str) -> Option<i64> {
    if let Some(i) = NTH.iter().position(|n| *n == w) {
        return Some(i as i64 + 1);
    }
    let digits = w.trim_end_matches(char::is_alphabetic);
    (digits.len() < w.len() && matches!(&w[digits.len()..], "st" | "nd" | "rd" | "th"))
        .then(|| digits.parse().ok())
        .flatten()
        .filter(|n| *n > 0)
}

/// Read such a request. `None` when it says anything besides: a name, a second act, a colour.
pub fn asked(text: &str) -> Option<Ask> {
    let w = words(text);
    if w.len() > 20 || w.is_empty() {
        return None;
    }
    let has = |x: &str| w.iter().any(|y| y == x);
    let area = if has("sidebar") || w.windows(2).any(|p| p[0] == "side" && p[1] == "bar") {
        Area::Sidebar
    } else if has("toolbar") || w.windows(2).any(|p| p[0] == "tool" && p[1] == "bar") {
        Area::Toolbar
    } else if w
        .windows(2)
        .any(|p| matches!(p[0].as_str(), "that" | "same") && p[1] == "list")
    {
        Area::Same
    } else {
        Area::Content
    };
    let mut n: Option<i64> = None;
    let mut last = false;
    let mut kinds: Vec<&str> = Vec::new();
    let (mut x, mut y): (Option<f64>, Option<f64>) = (None, None);
    let mut skip = false;
    for (i, s) in w.iter().enumerate() {
        if skip {
            skip = false;
            continue;
        }
        let s = s.as_str();
        match s {
            "left" | "leftmost" => x = Some(0.0),
            "right" | "rightmost" => x = Some(1.0),
            "top" | "upper" | "topmost" => y = Some(0.0),
            "bottom" | "lower" => y = Some(1.0),
            "last" => last = true,
            "sidebar" | "toolbar" | "bar" | "tool" | "list" | "same" | "contents" => {}
            "number" => {
                let v = w.get(i + 1)?;
                n = Some(v.parse().ok().or_else(|| {
                    [
                        "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
                        "ten",
                    ]
                    .iter()
                    .position(|c| c == v)
                    .map(|i| i as i64 + 1)
                })?);
                skip = true;
            }
            _ if ordinal(s).is_some() => {
                // "The second book in the first row" is more than this reads.
                if n.is_some() {
                    return None;
                }
                n = ordinal(s);
            }
            _ if NOT_HERE.contains(&s) => return None,
            _ if AROUND.contains(&s) => {}
            _ => kinds.push(s),
        }
    }
    // One word for what is counted. Two are a name ("the third coffee shop").
    if kinds.len() > 1 {
        return None;
    }
    // "Open Chrome first" says when. What is counted comes after its number.
    let place = |p: &dyn Fn(&str) -> bool| w.iter().position(|x| p(x));
    if let (Some(o), Some(k)) = (
        place(&|x| ordinal(x).is_some() || x == "last"),
        kinds.first().and_then(|k| place(&|x| x == *k)),
    ) {
        if k < o {
            return None;
        }
    }
    let kind = kinds.first().map(|k| (*k).to_string()).unwrap_or_default();
    let from_right = w.windows(3).any(|p| {
        p[0] == "from" && p[1] == "the" && matches!(p[2].as_str(), "right" | "bottom" | "end")
    });
    let from_left = w
        .windows(3)
        .any(|p| p[0] == "from" && p[1] == "the" && matches!(p[2].as_str(), "left" | "top"));
    let which = match (n, last) {
        (Some(n), true) => Which::Nth(-n),
        (Some(n), false) => Which::Nth(if from_right { -n } else { n }),
        (None, true) => Which::Nth(-1),
        // A spot alone needs its thing: "the button at the very left", "the book in the corner".
        _ if !kind.is_empty() && (x.is_some() || y.is_some()) => {
            // "The button at the top" names no single one.
            let sharp = has("corner")
                || has("very")
                || has("leftmost")
                || has("rightmost")
                || has("topmost")
                || (x.is_some() && y.is_some());
            // "The plus at the top right", "the play button at the top right": a picture on a
            // button, not a thing the page lists. In a bar it is counted all the same.
            if !sharp || (area == Area::Content && DRAWN.contains(&kind.as_str())) {
                return None;
            }
            Which::At(x, y)
        }
        _ => return None,
    };
    // "The second one on the left" means a column, not a count from the left.
    let area = match (area, which) {
        (Area::Content, Which::Nth(_)) if y == Some(0.0) && !from_left => Area::Top,
        (Area::Content, Which::Nth(_)) if x.is_some() && !from_right && !from_left => return None,
        (a, _) => a,
    };
    Some(Ask { which, kind, area })
}

fn holds(a: Frame, b: Frame) -> bool {
    a.0 <= b.0 + 2 && a.1 <= b.1 + 2 && a.0 + a.2 + 2 >= b.0 + b.2 && a.1 + a.3 + 2 >= b.1 + b.3
}

fn frame_of(els: &[Element], role: &str) -> Option<Frame> {
    els.iter().filter(|e| e.role == role).find_map(|e| e.frame)
}

/// The list of places at the side of a window: called a sidebar, else a tall and narrow list at its
/// left edge.
fn sidebar(els: &[Element]) -> Option<Frame> {
    let list = |e: &&Element| {
        matches!(
            e.role.as_str(),
            "Outline" | "List" | "Table" | "ScrollArea" | "Group"
        )
    };
    if let Some(f) = els
        .iter()
        .filter(list)
        .filter(|e| e.label.to_lowercase().contains("sidebar"))
        .find_map(|e| e.frame)
    {
        return Some(f);
    }
    let win = frame_of(els, "Window")?;
    els.iter()
        .filter(|e| matches!(e.role.as_str(), "Outline" | "List" | "Table"))
        .filter_map(|e| e.frame)
        .find(|f| f.2 * 20 < win.2 * 9 && f.3 * 2 > win.3 && f.0 < win.0 + win.2 / 6)
}

/// The things of a bar from left to right.
fn in_bar(els: &[Element], bar: Frame) -> Vec<&Element> {
    let mut row: Vec<&Element> = Vec::new();
    for e in els.iter().filter(|e| {
        matches!(
            e.role.as_str(),
            "Button" | "PopUpButton" | "MenuButton" | "RadioButton" | "CheckBox" | "Tab" | "Link"
        )
    }) {
        let Some(f) = e.frame.filter(|f| holds(bar, *f) && f.2 > 5 && f.3 > 5) else {
            continue;
        };
        // The three dots that close, shrink and grow the window have no name and are small.
        if e.label.trim().is_empty() && f.2 <= 18 {
            continue;
        }
        if row
            .iter()
            .any(|o| o.frame.is_some_and(|g| holds(g, f) || holds(f, g)))
        {
            continue;
        }
        row.push(e);
    }
    row.sort_by_key(|e| e.frame.map_or(0, |f| f.0));
    row
}

/// A tile that makes another one or shows the rest.
fn adds_one(e: &Element) -> bool {
    let l = words(&e.label);
    matches!(
        l.iter().map(String::as_str).collect::<Vec<_>>().as_slice(),
        ["add"]
            | ["new"]
            | ["more"]
            | ["add", _]
            | ["show" | "see" | "view" | "load", "more" | "all"]
            | ["see", "all", ..]
            | ["create", ..]
    )
}

/// One size in rows and columns, or one column whatever the width.
fn alike(g: Frame, f: Frame) -> bool {
    let near = |a: i64, b: i64| (a - b).abs() * 8 <= a.max(b).max(16);
    (near(g.2, f.2) && near(g.3, f.3)) || ((g.0 - f.0).abs() <= 6 && near(g.3, f.3))
}

/// Whether two sets of things are parts of one list, seen before and after scrolling: they are
/// made alike. The menu at the head of a page and the wall of cards below it are not.
pub fn one_list(before: &[&Element], after: &[&Element]) -> bool {
    let (Some(a), Some(b)) = (before.first(), after.first()) else {
        return false;
    };
    a.role == b.role && a.frame.zip(b.frame).is_some_and(|(f, g)| alike(f, g))
}

/// The things of `els` that are made like `model`, in reading order: the part of its list that
/// could already be seen before the page was scrolled to it.
pub fn made_like<'a>(model: &Element, els: &'a [Element]) -> Vec<&'a Element> {
    let page = frame_of(els, "WebArea").or_else(|| frame_of(els, "Window"));
    let v: Vec<&Element> = els
        .iter()
        .filter(|e| {
            e.role == model.role
                && one_list(&[model], &[e])
                && page
                    .zip(e.frame)
                    .is_some_and(|(p, f)| f.1 + f.3 / 2 >= p.1 && f.1 + f.3 / 2 <= p.1 + p.3)
        })
        .collect();
    in_rows(seen::counted(v, els))
}

/// The things a list, a table or a wall of cards is made of, in reading order: the set of alike
/// things that takes the most room.
fn main_things<'a>(els: &'a [Element], kind: &str) -> Vec<&'a Element> {
    let page = frame_of(els, "WebArea").or_else(|| frame_of(els, "Window"));
    let Some(page) = page else {
        return Vec::new();
    };
    let web = els.iter().any(|e| e.role == "WebArea");
    let side = sidebar(els).filter(|_| !web);
    let inside = |f: Frame| {
        f.2 > 12
            && f.3 > 8
            && f.0 + f.2 / 2 >= page.0
            && f.0 + f.2 / 2 <= page.0 + page.2
            && f.1 + f.3 / 2 >= page.1
            && f.1 + f.3 / 2 <= page.1 + page.3
            && side.is_none_or(|s| !holds(s, f))
    };
    let from = els.iter().position(|e| e.role == "WebArea").unwrap_or(0);
    let depth = els.get(from).map_or(0, |e| e.depth);
    let end = if web {
        els[from + 1..]
            .iter()
            .position(|e| e.depth <= depth)
            .map_or(els.len(), |n| from + 1 + n)
    } else {
        els.len()
    };
    let named_group = |i: usize| {
        els[i + 1..]
            .iter()
            .take_while(|c| c.depth > els[i].depth)
            .take(6)
            .any(|c| c.is_text_input())
    };
    let units: Vec<(u8, &Element, Frame)> = (from..end)
        .filter_map(|i| {
            let e = &els[i];
            let f = e.frame.filter(|f| inside(*f))?;
            let class = match e.role.as_str() {
                "Row" | "ListItem" => 0,
                "Group" if !web && named_group(i) => 0,
                "Cell" => 1,
                "Link" => 2,
                "Image" if f.2 >= 60 && f.3 >= 60 => 3,
                "Button" if f.2 >= 100 && f.3 >= 40 => 4,
                "Heading" => 5,
                _ => return None,
            };
            (class == 0 || class == 3 || !e.label.trim().is_empty()).then_some((class, e, f))
        })
        .collect();
    // "Folder": where the rows say what they are, only those that say so.
    let says: &[&str] = match kind {
        "folder" | "directory" => &["folder", "directory"],
        "file" => &["file"],
        _ => &[],
    };
    let mut best: (i64, Vec<&Element>) = (0, Vec::new());
    for class in 0..=5u8 {
        let mut sets: Vec<Vec<(&Element, Frame)>> = Vec::new();
        for (_, e, f) in units.iter().filter(|u| u.0 == class) {
            match sets.iter_mut().find(|s| alike(s[0].1, *f)) {
                Some(s) => {
                    if !s.iter().any(|(_, g)| holds(*g, *f) || holds(*f, *g)) {
                        s.push((e, *f));
                    }
                }
                None => sets.push(vec![(e, *f)]),
            }
        }
        for s in sets.into_iter().filter(|s| s.len() >= 3) {
            // "Add", "New", "Show more" at the end of a wall of things is none of them.
            let s: Vec<(&Element, Frame)> = s
                .into_iter()
                .filter(|(e, _)| !adds_one(e) || kind.is_empty())
                .collect();
            // Things that are all called the same are parts of the page, not what it lists.
            let mut called: Vec<&str> = s.iter().map(|(e, _)| e.label.trim()).collect();
            called.sort_unstable();
            called.dedup();
            if s.len() < 3 || (called.len() * 2 < s.len() && !called.iter().all(|c| c.is_empty())) {
                continue;
            }
            let of_kind: Vec<(&Element, Frame)> = s
                .iter()
                .copied()
                .filter(|(e, _)| {
                    let l = e.label.to_lowercase();
                    says.iter().any(|k| l.contains(k))
                })
                .collect();
            let s = if of_kind.len() >= 2 { of_kind } else { s };
            let (l, t) = s.iter().fold((i64::MAX, i64::MAX), |m, (_, f)| {
                (m.0.min(f.0), m.1.min(f.1))
            });
            let (r, b) = s
                .iter()
                .fold((0, 0), |m, (_, f)| (m.0.max(f.0 + f.2), m.1.max(f.1 + f.3)));
            // How much of the page it takes, and how much of that the things themselves fill.
            let room = (r - l) * (b - t);
            let own: i64 = s.iter().map(|(_, f)| f.2 * f.3).sum();
            let score = room / 4 + own + if class == 0 { room / 2 } else { 0 };
            if score > best.0 {
                best = (score, s.iter().map(|(e, _)| *e).collect());
            }
        }
    }
    in_rows(seen::counted(best.1, els))
}

/// In the order a person reads them: row by row, each from the left.
fn in_rows(mut v: Vec<&Element>) -> Vec<&Element> {
    v.sort_by_key(|e| e.frame.map_or((0, 0), |f| (f.1, f.0)));
    // Things that stand side by side are read from the left, also when one starts a little lower.
    let mut rows: Vec<Vec<&Element>> = Vec::new();
    for e in v {
        let f = e.frame.unwrap_or_default();
        match rows.last_mut() {
            Some(r) if r[0].frame.is_some_and(|g| (f.1 - g.1) * 2 < g.3) => r.push(e),
            _ => rows.push(vec![e]),
        }
    }
    rows.into_iter()
        .flat_map(|mut r| {
            r.sort_by_key(|e| e.frame.map_or(0, |f| f.0));
            r
        })
        .collect()
}

/// The round buttons of the page or window, else its boxes, top to bottom. Tabs are drawn as round
/// buttons too and stand in a group of their own.
fn options(els: &[Element]) -> Vec<&Element> {
    let from = els.iter().position(|e| e.role == "WebArea").unwrap_or(0);
    let area = els.get(from).and_then(|e| e.frame);
    let tabs: Vec<Frame> = els
        .iter()
        .filter(|e| e.role == "TabGroup")
        .filter_map(|e| e.frame)
        .filter(|f| f.3 < 60)
        .collect();
    ["RadioButton", "CheckBox"]
        .iter()
        .map(|role| {
            let mut v: Vec<&Element> = els[from..]
                .iter()
                .filter(|e| e.role == *role && e.enabled)
                .filter(|e| {
                    e.frame.is_some_and(|f| {
                        f.2 > 4
                            && area
                                .is_none_or(|a| f.1 + f.3 / 2 >= a.1 && f.1 + f.3 / 2 <= a.1 + a.3)
                            && !tabs.iter().any(|t| holds(*t, f))
                    })
                })
                .collect();
            v.sort_by_key(|e| e.frame.map_or((0, 0), |f| (f.1, f.0)));
            v
        })
        .find(|v| v.len() >= 2)
        .unwrap_or_default()
}

/// Whether a text names a price: "$729", "356 €".
fn has_price(text: &str) -> bool {
    let c: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    let sign = |c: char| matches!(c, '$' | '\u{20ac}' | '\u{a3}' | '\u{20b9}' | '\u{a5}');
    c.windows(2)
        .any(|p| sign(p[0]) && p[1].is_ascii_digit() || p[0].is_ascii_digit() && sign(p[1]))
}

/// The cards of a shop: boxes of one size that each hold a price. What is pressed in one is its link,
/// else its picture, else the card itself.
fn priced(els: &[Element]) -> Vec<&Element> {
    let Some(page) = frame_of(els, "WebArea") else {
        return Vec::new();
    };
    let mut cards: Vec<&Element> = Vec::new();
    for e in els {
        let Some(f) = e
            .frame
            .filter(|f| f.2 >= 80 && f.3 >= 16 && holds(page, *f))
        else {
            continue;
        };
        if !matches!(
            e.role.as_str(),
            "Group" | "ListItem" | "Article" | "Cell" | "Link"
        ) || !has_price(&e.label)
        {
            continue;
        }
        // The group around all of them is none of them.
        let within = els.iter().filter(|x| {
            x.r#ref != e.r#ref
                && x.role == e.role
                && has_price(&x.label)
                && x.frame.is_some_and(|g| g != f && holds(f, g))
        });
        if within.count() >= 2 {
            continue;
        }
        if !cards
            .iter()
            .any(|c| c.frame.is_some_and(|g| holds(g, f) || holds(f, g)))
        {
            cards.push(e);
        }
    }
    let Some(size) = cards.first().and_then(|e| e.frame) else {
        return Vec::new();
    };
    cards.retain(|e| e.frame.is_some_and(|f| (f.2 - size.2).abs() * 8 <= size.2));
    in_rows(cards)
        .into_iter()
        .map(|c| {
            let f = c.frame.unwrap_or_default();
            let part = |role: &str| {
                els.iter().find(|x| {
                    x.role == role && x.frame.is_some_and(|g| g.2 > 20 && g.3 > 8 && holds(f, g))
                })
            };
            part("Link").or_else(|| part("Image")).unwrap_or(c)
        })
        .collect()
}

/// The things of the part that is meant, in the order a person sees them.
pub fn things<'a>(ask: &Ask, els: &'a [Element]) -> Vec<&'a Element> {
    match ask.area {
        Area::Sidebar => {
            let Some(side) = sidebar(els) else {
                return Vec::new();
            };
            let rows = |roles: &[&str]| -> Vec<&'a Element> {
                let mut v: Vec<&Element> = Vec::new();
                for e in els.iter().filter(|e| roles.contains(&e.role.as_str())) {
                    let Some(f) = e.frame else { continue };
                    let in_it = f.0 >= side.0 - 2 && f.0 + f.2 <= side.0 + side.2 + 2;
                    let own = f != side && !v.iter().any(|o| o.frame.is_some_and(|g| holds(g, f)));
                    if in_it && own && !e.label.trim().is_empty() {
                        v.push(e);
                    }
                }
                v
            };
            let mut v = rows(&["Row", "ListItem"]);
            if v.len() < 2 {
                v = rows(&["Link", "Button", "Cell"]);
            }
            // A long list goes on below the edge of its window: that part is not seen.
            if let Some(w) = frame_of(els, "Window") {
                v.retain(|e| {
                    e.frame
                        .is_some_and(|f| f.1 + f.3 / 2 >= w.1 && f.1 + f.3 / 2 <= w.1 + w.3)
                });
            }
            // "Favorites", "Locations": the low rows over a group are its title.
            let mut h: Vec<i64> = v.iter().filter_map(|e| e.frame).map(|f| f.3).collect();
            h.sort_unstable();
            let usual = h.get(h.len() / 2).copied().unwrap_or(0);
            v.retain(|e| e.frame.is_some_and(|f| f.3 * 10 >= usual * 7));
            v.sort_by_key(|e| e.frame.map_or(0, |f| f.1));
            seen::counted(v, els)
        }
        Area::Toolbar | Area::Top => {
            let win = frame_of(els, "Window");
            let web = frame_of(els, "WebArea");
            let bars = els
                .iter()
                .filter(|e| e.role == "Toolbar")
                .filter_map(|e| e.frame)
                .filter(|f| f.2 > 120);
            let bar = match (ask.area, web) {
                (Area::Top, Some(w)) => Some((w.0, w.1, w.2, 100.min(w.3))),
                _ => bars.min_by_key(|f| (f.1, -f.2)),
            };
            let bar = bar.or_else(|| win.map(|w| (w.0, w.1, w.2, 80.min(w.3))));
            bar.map(|b| in_bar(els, b)).unwrap_or_default()
        }
        Area::Content | Area::Same => {
            // "The first one" of a results page is its first result, not a small link below it.
            if matches!(
                ask.kind.as_str(),
                "" | "option" | "item" | "site" | "website"
            ) && crate::spatial::is_search_page(els)
            {
                let heads = crate::page::headline_links(&crate::page::content_elements(els));
                let v: Vec<&Element> = heads
                    .iter()
                    .filter_map(|h| els.iter().find(|e| e.r#ref == h.r#ref))
                    .collect();
                if v.len() >= 2 {
                    return v;
                }
            }
            // The options of a form are its round buttons or its boxes.
            if matches!(ask.kind.as_str(), "option" | "choice" | "answer") {
                let v = options(els);
                if v.len() >= 2 {
                    return v;
                }
            }
            if matches!(
                ask.kind.as_str(),
                "product" | "item" | "card" | "offer" | "deal" | "listing"
            ) {
                let v = priced(els);
                if v.len() >= 2 {
                    return v;
                }
            }
            main_things(els, &ask.kind)
        }
    }
}

/// The thing a request means, or `None` when that part of the window can not be read.
pub fn find(ask: &Ask, els: &[Element]) -> Option<Found> {
    let v = things(ask, els);
    if v.len() < 2 {
        return None;
    }
    match ask.which {
        Which::Nth(n) => {
            let i = if n > 0 {
                usize::try_from(n - 1).ok()?
            } else {
                match v.len().checked_sub(usize::try_from(-n).ok()?) {
                    Some(i) => i,
                    None => return Some(Found::Only(v.len())),
                }
            };
            Some(
                v.get(i)
                    .map_or(Found::Only(v.len()), |e| Found::One(e.r#ref.clone())),
            )
        }
        Which::At(x, y) => {
            let f = |e: &&Element| e.frame.unwrap_or_default();
            let (l, r) = (
                v.iter().map(|e| f(e).0).min()?,
                v.iter().map(|e| f(e).0 + f(e).2).max()?,
            );
            let (t, b) = (
                v.iter().map(|e| f(e).1).min()?,
                v.iter().map(|e| f(e).1 + f(e).3).max()?,
            );
            let far = |e: &&&Element| -> i64 {
                let g = f(e);
                let dx = x.map_or(0, |x| if x < 0.5 { g.0 - l } else { r - g.0 - g.2 });
                let dy = y.map_or(0, |y| if y < 0.5 { g.1 - t } else { b - g.1 - g.3 });
                dx + dy
            };
            v.iter()
                .min_by_key(far)
                .map(|e| Found::One(e.r#ref.clone()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_tree;

    fn a(which: Which, kind: &str, area: Area) -> Option<Ask> {
        Some(Ask {
            which,
            kind: kind.into(),
            area,
        })
    }

    #[test]
    fn numbers_kinds_and_places_are_read() {
        use Which::{At, Nth};
        for (t, want) in [
            (
                "open the third folder in the list",
                a(Nth(3), "folder", Area::Content),
            ),
            (
                "Uh, could you click the fourth option in the sidebar?",
                a(Nth(4), "option", Area::Sidebar),
            ),
            ("now the last one in that list", a(Nth(-1), "", Area::Same)),
            (
                "second button from the right at the top",
                a(Nth(-2), "button", Area::Top),
            ),
            (
                "the button at the very left of the toolbar",
                a(At(Some(0.0), None), "button", Area::Toolbar),
            ),
            (
                "the book in the bottom left corner",
                a(At(Some(0.0), Some(1.0)), "book", Area::Content),
            ),
            ("open the fifth book", a(Nth(5), "book", Area::Content)),
            ("select the 3rd item", a(Nth(3), "item", Area::Content)),
            ("open number four in the list", a(Nth(4), "", Area::Content)),
            (
                "jump to the third section in the contents",
                a(Nth(3), "section", Area::Content),
            ),
        ] {
            assert_eq!(asked(t), want, "{t}");
        }
        for t in [
            "open the second tab",
            "open the third result",
            "click the first link",
            "open the second coffee shop",
            "open Safari",
            "Okay, open Chrome first.",
            "the button at the top",
            "the second one on the left",
            "remind me the first day",
            "set it to the last week",
            "open the second book in the first row",
            "click on the blue button in the corner of the third card",
        ] {
            assert_eq!(asked(t), None, "{t}");
        }
    }

    fn one(t: &str, els: &[Element]) -> Option<Found> {
        find(&asked(t).expect(t), els)
    }

    #[test]
    fn a_shop_counts_its_cards_and_not_its_menu() {
        let mut t = String::from(
            "e1 Window \"Shop\" @0,0,1400,900\n e2 WebArea \"Shop\" @0,100,1400,800\n",
        );
        for i in 0..14 {
            t.push_str(&format!(
                "  e{} Link \"Kind {i}\" @40,{},90,17\n",
                10 + i,
                200 + 20 * i
            ));
        }
        for i in 0..8 {
            let (c, r) = (i % 4, i / 4);
            t.push_str(&format!(
                "  e{} Link \"Cover {i}\" @{},{},200,240\n   e{} Image \"Cover {i}\" @{},{},150,220\n",
                50 + i * 2, 300 + 260 * c, 160 + 330 * r, 51 + i * 2, 320 + 260 * c, 165 + 330 * r
            ));
            t.push_str(&format!(
                "  e{} Link \"Title {i}\" @{},{},180,18\n",
                90 + i,
                300 + 260 * c,
                410 + 330 * r
            ));
        }
        let els = parse_tree(&t);
        assert_eq!(
            one("open the fifth book", &els),
            Some(Found::One("e58".into()))
        );
        assert_eq!(
            one("the book in the bottom left corner", &els),
            Some(Found::One("e58".into()))
        );
        assert_eq!(
            one("open the last book", &els),
            Some(Found::One("e64".into()))
        );
        for t in [
            "See the plus at the top right there? I want it clicked",
            "click the play button at the top right",
        ] {
            assert_eq!(asked(t), None, "{t}");
        }
        assert_eq!(one("open the twelfth book", &els), Some(Found::Only(8)));
    }

    #[test]
    fn the_options_of_a_form_are_counted() {
        let els = parse_tree(
            "e1 Window \"Settings\" @0,0,1400,900\n e2 WebArea \"Settings\" @0,100,1400,800\n  \
             e3 Link \"You\" @20,150,200,40\n  e4 Link \"Privacy\" @20,190,200,40\n  e5 Link \"On startup\" @20,230,200,40\n  \
             e6 RadioButton \"Open the New Tab page\" @420,280,20,20\n  \
             e7 RadioButton \"Continue where you left off\" @420,320,20,20\n  \
             e8 RadioButton \"Open a page\" @420,360,20,20\n e9 TabGroup @80,30,900,36\n  \
             e10 RadioButton \"Settings\" @80,30,200,36",
        );
        assert_eq!(
            one("please select the second option there", &els),
            Some(Found::One("e7".into()))
        );
    }

    #[test]
    fn products_are_what_has_a_price() {
        let els = parse_tree(
            "e1 Window \"Shop\" @0,0,1400,900\n e2 WebArea \"Shop\" @0,100,1400,800\n  \
             e3 Link \"Navigation category\" @150,300,260,40\n  e4 Link \"Navigation category\" @150,340,260,40\n  \
             e5 Link \"Home\" @150,380,260,40\n  e6 Group \"$729 | Asus | $356 | Lenovo | $1238 | Dell\" @440,500,830,300\n   \
             e7 Group \"$729 | Asus\" @440,500,260,300\n    e8 Link \"Asus\" @450,700,120,20\n   \
             e9 Group \"$356 | Lenovo\" @724,500,260,300\n    e10 Image \"item\" @740,520,128,120\n   \
             e11 Group \"$1238 | Dell\" @1009,500,260,300",
        );
        let one = |t: &str| one(t, &els);
        assert_eq!(one("open the first product"), Some(Found::One("e8".into())));
        assert_eq!(
            one("open the second product"),
            Some(Found::One("e10".into()))
        );
        assert_eq!(one("open the last item"), Some(Found::One("e11".into())));
        assert_eq!(one("open the fifth product"), Some(Found::Only(3)));
    }

    #[test]
    fn the_menu_above_a_wall_of_cards_is_another_list() {
        // Four links of the menu are seen, and only the heads of the cards below.
        let top = parse_tree(
            "e1 Window \"Shop\" @0,0,1400,900\n e2 WebArea \"Shop\" @0,100,1400,800\n  \
             e3 Link \"Home\" @300,300,60,20\n  e4 Link \"Basket\" @400,300,62,20\n  \
             e5 Link \"Checkout\" @500,300,64,20\n  e6 Link \"Account\" @600,300,61,20\n  \
             e10 Image \"A\" @300,860,200,200\n  e11 Image \"B\" @540,860,200,200",
        );
        let down = parse_tree(
            "e1 Window \"Shop\" @0,0,1400,900\n e2 WebArea \"Shop\" @0,100,1400,800\n  \
             e10 Image \"A\" @300,480,200,200\n  e11 Image \"B\" @540,480,200,200\n  \
             e12 Image \"C\" @300,760,200,200\n  e13 Image \"D\" @540,760,200,200",
        );
        let ask = asked("open the third product").expect("asked");
        let (a, b) = (things(&ask, &top), things(&ask, &down));
        assert_eq!(a[0].label, "Home");
        assert_eq!(
            b.iter().map(|e| &e.label).collect::<Vec<_>>(),
            ["A", "B", "C", "D"]
        );
        assert!(!one_list(&a, &b));
        assert!(one_list(&b, &b));
        // What little of the cards was in view before is at the edge: not counted yet.
        assert!(made_like(b[0], &top).iter().all(|e| e.role == "Image"));
        assert_eq!(made_like(b[0], &down).len(), 4);
    }

    #[test]
    fn a_sidebar_leaves_out_the_titles_of_its_groups() {
        let els = parse_tree(
            "e1 Window \"Applications\" @260,120,920,436\n\
             \x20 e2 Outline \"sidebar\" @267,171,120,748\n\
             \x20\x20 e3 Row \"Recents\" @268,172,118,32\n\
             \x20\x20\x20 e4 Cell \"Recents\" @278,172,98,32\n\
             \x20\x20 e7 Row \"Shared\" @268,204,118,32\n\
             \x20\x20 e11 Row \"Favorites\" @268,249,118,19\n\
             \x20\x20 e14 Row \"Applications\" @268,268,118,32\n\
             \x20\x20 e18 Row \"Desktop\" @268,300,118,32\n\
             \x20 e110 Group \"Books\" @419,250,190,23\n\
             \x20\x20 e111 TextField =\"Books\" @439,252,61,18\n\
             \x20 e115 Group \"Calendar\" @419,287,190,23\n\
             \x20\x20 e117 TextField =\"Calendar\" @439,289,61,18\n\
             \x20 e120 Group \"Notes\" @419,320,190,23\n\
             \x20\x20 e121 TextField =\"Notes\" @439,322,61,18",
        );
        assert_eq!(
            one("click the third place in the sidebar", &els),
            Some(Found::One("e14".into()))
        );
        assert_eq!(
            one("open the second item", &els),
            Some(Found::One("e115".into()))
        );
        assert_eq!(
            one("select the last item in the sidebar", &els),
            Some(Found::One("e18".into()))
        );
    }

    #[test]
    fn a_tile_that_adds_one_is_not_the_last() {
        let els = parse_tree(
            "e1 Window \"Who is it?\" @0,0,1000,800\n\
             \x20 e5 Button \"Asha\" @100,300,160,160\n\x20 e6 Button \"Neel\" @300,300,160,160\n\
             \x20 e7 Button \"Ravi\" @500,300,160,160\n\x20 e8 Button \"Add\" @700,300,160,160",
        );
        assert_eq!(
            one("select the last profile", &els),
            Some(Found::One("e7".into()))
        );
        let same = parse_tree(
            "e1 WebArea \"Shop\" @0,0,1000,800\n\
             \x20 e5 Link \"Menu\" @0,0,300,60\n\x20 e6 Link \"Menu\" @310,0,300,60\n\x20 e7 Link \"Menu\" @620,0,300,60",
        );
        assert_eq!(one("open the second product", &same), None);
    }

    #[test]
    fn a_bar_is_counted_from_either_end() {
        let els = parse_tree(
            "e1 Window \"Calendar\" @200,86,935,598\n\
             \x20 e58 Button \"previous month\" @997,153,27,27\n\
             \x20 e62 Toolbar @200,86,935,52\n\
             \x20\x20 e66 Button \"Add Event\" @382,86,44,52\n\
             \x20\x20 e70 RadioButton \"Month\" @668,94,60,36\n\
             \x20\x20 e71 RadioButton \"Year\" @729,94,60,36\n\
             \x20\x20 e72 Button \"Search\" @1089,93,38,38\n\
             \x20 e73 Button @218,104,16,16",
        );
        assert_eq!(
            one("second button from the right at the top", &els),
            Some(Found::One("e71".into()))
        );
        assert_eq!(
            one("the button at the very left of the toolbar", &els),
            Some(Found::One("e66".into()))
        );
        assert_eq!(
            one("click the last button in the toolbar", &els),
            Some(Found::One("e72".into()))
        );
    }

    #[test]
    fn a_table_of_files_counts_its_folders() {
        let mut t = String::from("e1 WebArea \"repo\" @0,100,1400,800\n");
        for (i, n) in [
            "bin, (Directory)",
            "compiler, (Directory)",
            "library, (Directory)",
            "LICENSE, (File)",
            "README.md, (File)",
        ]
        .iter()
        .enumerate()
        {
            t.push_str(&format!(" e{} Row \"{n} | a change | 2 days ago\" @40,{},900,40\n  e{} Link \"{n}\" @60,{},90,20\n", 10 + i * 2, 200 + 41 * i, 11 + i * 2, 210 + 41 * i));
        }
        let els = parse_tree(&t);
        assert_eq!(
            one("open the third folder in the list", &els),
            Some(Found::One("e14".into()))
        );
        assert_eq!(
            one("open the first file", &els),
            Some(Found::One("e16".into()))
        );
    }
}
