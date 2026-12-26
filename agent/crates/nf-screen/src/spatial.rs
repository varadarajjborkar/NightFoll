//! "The openrouter link in the center": what a person says to point at a thing.
//!
//! Three clues are put together, none of them exact: what kind of thing it is (a link, a picture,
//! a button), what it says, and roughly where it stands. "Center" is a region with soft edges,
//! not a point; a name is compared without spaces ("open router" is openrouter.ai); what was
//! talked about just before weighs a little. One clear winner is taken, close ones are asked
//! about, and when nothing carries the name that was said nothing is found.

use crate::Element;

type Frame = (i64, i64, i64, i64);

/// A kind of thing people name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A link.
    Link,
    /// A picture, photo or pin.
    Picture,
    /// A video or its thumbnail.
    Video,
    /// A button.
    Button,
    /// A small button, mostly without words.
    Icon,
    /// A box to type in.
    Field,
}

/// What was said about the thing.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    /// The kind, when one was named.
    pub kind: Option<Kind>,
    /// Share of the width and height the place words mean; `None` for an axis nothing was said of.
    pub place: Option<(Option<f64>, Option<f64>)>,
    /// Name words, lowercase.
    pub names: Vec<String>,
    /// "The fourth picture": 1-based; 0 is the last.
    pub nth: Option<usize>,
    /// The picture is described by what is on it ("the photo with two dogs").
    pub shows: bool,
}

/// What was found for the words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// This one.
    One(String),
    /// Two or three that fit about equally.
    Few(Vec<String>),
    /// Only looking at the picture itself can tell.
    Look,
    /// Nothing here fits.
    Nothing,
}

const FILL: &[&str] = &[
    "uh",
    "um",
    "could",
    "you",
    "please",
    "can",
    "would",
    "the",
    "a",
    "an",
    "that",
    "this",
    "which",
    "is",
    "are",
    "in",
    "on",
    "at",
    "of",
    "to",
    "from",
    "it",
    "one",
    "click",
    "select",
    "selec",
    "open",
    "press",
    "tap",
    "hit",
    "choose",
    "pick",
    "go",
    "ahead",
    "and",
    "now",
    "okay",
    "ok",
    "yeah",
    "yes",
    "no",
    "so",
    "just",
    "screen",
    "page",
    "window",
    "side",
    "part",
    "area",
    "there",
    "here",
    "right",
    "me",
    "my",
    "i",
    "we",
    "with",
    "has",
    "have",
    "slightly",
    "little",
    "bit",
    "somewhere",
    "around",
    "near",
    "about",
    "towards",
    "more",
    "or",
    "less",
    "exactly",
    "bottom",
    "top",
    "left",
    "center",
    "centre",
    "middle",
    "corner",
    "upper",
    "lower",
    "up",
    "down",
    "above",
    "below",
    "centered",
    "asked",
    "want",
    "mean",
    "meant",
    "kind",
    "like",
    "called",
    "named",
    "saying",
    "says",
    "said",
    "link",
    "links",
    "url",
    "picture",
    "pictures",
    "photo",
    "photos",
    "image",
    "images",
    "pic",
    "pin",
    "thumbnail",
    "video",
    "button",
    "icon",
    "logo",
    "box",
    "field",
    "first",
    "second",
    "third",
    "fourth",
    "fifth",
    "sixth",
    "last",
    "1st",
    "2nd",
    "3rd",
    "4th",
];

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn squash(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Read the kind, the place and the name out of a request.
pub fn said(text: &str) -> Said {
    let w = words(text);
    let has = |l: &[&str]| w.iter().any(|x| l.contains(&x.as_str()));
    let pair = |a: &str, b: &str| w.windows(2).any(|p| p[0] == a && p[1] == b);
    let kind = if has(&["link", "links", "url"]) {
        Some(Kind::Link)
    } else if has(&[
        "picture", "pictures", "photo", "photos", "image", "images", "pic", "pin",
    ]) {
        Some(Kind::Picture)
    } else if has(&["thumbnail"]) || has(&["video"]) {
        Some(Kind::Video)
    } else if has(&["icon"]) {
        Some(Kind::Icon)
    } else if has(&["button"]) {
        Some(Kind::Button)
    } else if has(&["box", "field"]) {
        Some(Kind::Field)
    } else {
        None
    };
    // "Right" is a place only as one: "on the right", "top right", not "right, now click it".
    let right = [
        ("the", "right"),
        ("top", "right"),
        ("bottom", "right"),
        ("upper", "right"),
        ("lower", "right"),
        ("right", "side"),
        ("right", "corner"),
    ]
    .iter()
    .any(|(a, b)| pair(a, b));
    let left = has(&["left"]);
    let middle = has(&["center", "centre", "middle", "centered"]);
    let mut x = match (left, right) {
        (true, false) => Some(0.12),
        (false, true) => Some(0.88),
        _ => None,
    };
    let mut y = match (has(&["top", "upper"]), has(&["bottom", "lower"])) {
        (true, false) => Some(0.12),
        (false, true) => Some(0.88),
        _ => None,
    };
    if middle {
        // "Center left" is the middle of the left side, "top center" the middle of the top.
        match (x, y) {
            (None, None) => (x, y) = (Some(0.5), Some(0.5)),
            (Some(_), None) => y = Some(0.5),
            (None, Some(_)) => x = Some(0.5),
            _ => {}
        }
        // "Slightly above the center".
        if let Some(v) = y.as_mut().filter(|v| **v == 0.5) {
            if has(&["above", "up", "higher"]) {
                *v -= 0.12;
            } else if has(&["below", "down"]) {
                *v += 0.12;
            }
        }
    }
    let nth = [
        ["first", "1st"],
        ["second", "2nd"],
        ["third", "3rd"],
        ["fourth", "4th"],
        ["fifth", "5th"],
        ["sixth", "6th"],
    ]
    .iter()
    .position(|p| has(p))
    .map(|i| i + 1)
    .or_else(|| has(&["last"]).then_some(0));
    let shows = kind == Some(Kind::Picture)
        && nth.is_none()
        && has(&["with", "has", "showing", "shows", "where", "of"]);
    let mut names: Vec<String> = w
        .iter()
        .filter(|x| !FILL.contains(&x.as_str()))
        .cloned()
        .collect();
    // "C could you click on ...": the start of a word that was said again.
    if names.iter().any(|n| n.len() > 2) {
        names.retain(|n| n.chars().count() > 1);
    }
    Said {
        kind,
        place: (x.is_some() || y.is_some()).then_some((x, y)),
        names,
        nth,
        shows,
    }
}

/// Where a thing stands, in words a person would use: "top left", "middle", "right".
pub fn place_of(f: Frame, area: Frame) -> &'static str {
    let (x, y) = share(f, area);
    let col = usize::from(x > 0.34) + usize::from(x > 0.66);
    let row = usize::from(y > 0.34) + usize::from(y > 0.66);
    [
        ["top left", "top middle", "top right"],
        ["left", "middle", "right"],
        ["bottom left", "bottom middle", "bottom right"],
    ][row][col]
}

fn share(f: Frame, area: Frame) -> (f64, f64) {
    (
        ((f.0 + f.2 / 2 - area.0) as f64 / area.2.max(1) as f64).clamp(0.0, 1.0),
        ((f.1 + f.3 / 2 - area.1) as f64 / area.3.max(1) as f64).clamp(0.0, 1.0),
    )
}

/// What "the screen" is for places: the page in a browser, else the window, else all there is.
pub fn area_of(els: &[Element]) -> Option<Frame> {
    let big = |f: &Frame| f.2 > 100 && f.3 > 100;
    let of = |role: &str| {
        els.iter()
            .filter(|e| e.role == role)
            .filter_map(|e| e.frame.filter(big))
            .max_by_key(|f| f.2 * f.3)
    };
    of("WebArea").or_else(|| of("Window")).or_else(|| {
        let f: Vec<Frame> = els.iter().filter_map(|e| e.frame).collect();
        let x = f.iter().map(|f| f.0).min()?;
        let y = f.iter().map(|f| f.1).min()?;
        let r = f.iter().map(|f| f.0 + f.2).max()?;
        let b = f.iter().map(|f| f.1 + f.3).max()?;
        Some((x, y, r - x, b - y))
    })
}

fn holds(a: Frame, b: Frame) -> bool {
    a.0 <= b.0 + 2 && a.1 <= b.1 + 2 && a.0 + a.2 + 2 >= b.0 + b.2 && a.1 + a.3 + 2 >= b.1 + b.3
}

/// The text of a link that is an address: what people call "a link".
fn looks_like_an_address(label: &str) -> bool {
    let l = label.trim().to_lowercase();
    l.contains("://")
        || l.starts_with("www.")
        || l.split_whitespace().next().is_some_and(|w| {
            let host = w.split('/').next().unwrap_or("");
            host.rsplit_once('.').is_some_and(|(a, b)| {
                a.len() > 1
                    && (2..=6).contains(&b.len())
                    && b.chars().all(|c| c.is_ascii_lowercase())
            })
        })
}

fn is_kind(e: &Element, k: Kind) -> bool {
    let big = |w: i64, h: i64| e.frame.is_some_and(|f| f.2 >= w && f.3 >= h);
    match k {
        Kind::Link => e.role == "Link",
        Kind::Picture => {
            (e.role == "Image" && big(80, 80))
                || (matches!(e.role.as_str(), "Link" | "Button") && big(110, 110))
        }
        Kind::Video => {
            matches!(e.role.as_str(), "Link" | "Image" | "Button" | "Video") && big(110, 60)
        }
        Kind::Button => matches!(e.role.as_str(), "Button" | "PopUpButton" | "MenuButton"),
        Kind::Icon => {
            matches!(
                e.role.as_str(),
                "Button" | "PopUpButton" | "MenuButton" | "Image" | "Link"
            ) && e.frame.is_some_and(|f| f.2 <= 90 && f.3 <= 90)
        }
        Kind::Field => matches!(
            e.role.as_str(),
            "TextField" | "TextArea" | "SearchField" | "ComboBox"
        ),
    }
}

/// How much of the name a label carries, 0 to 1. Spaces do not count.
fn name_fit(names: &[String], label: &str) -> f64 {
    if names.is_empty() {
        return 0.0;
    }
    let l = squash(label);
    let all: String = names.concat();
    if all.len() > 2 && l.contains(&all) {
        return 1.0;
    }
    let own = words(label);
    let n = names
        .iter()
        .filter(|n| {
            own.iter().any(|o| {
                o == *n
                    || (n.len() > 3
                        && o.len() > 3
                        && (o.starts_with(n.as_str()) || n.starts_with(o)))
            })
        })
        .count();
    n as f64 / names.len() as f64
}

/// Kinds of things that are also names of links: the sections of a search page or a profile.
const KINDS: &[&str] = &["images", "pictures", "photos", "videos", "links", "posts"];

/// Whether a request names one of those.
pub fn says_a_kind(text: &str) -> bool {
    words(text).iter().any(|w| KINDS.contains(&w.as_str()))
}

/// "Click on images" on a page with a link called "Images": the word is its name, not a kind of
/// thing. The one thing in view that is called so, when no number and no place goes with it.
pub fn called_by_its_kind(text: &str, s: &Said, els: &[Element]) -> Option<String> {
    let said = words(text);
    if s.nth.is_some() || !says_a_kind(text) || s.names.iter().any(|n| !KINDS.contains(&n.as_str()))
    {
        return None;
    }
    let mut hits = els.iter().filter(|e| {
        let l = words(&e.label);
        e.enabled
            && e.is_actionable()
            && l.len() == 1
            && KINDS.contains(&l[0].as_str())
            && said.contains(&l[0])
    });
    let one = hits.next()?;
    hits.next().is_none().then(|| one.r#ref.clone())
}

/// The button that closes a preview, a viewer or a dialog of the page itself: inside the page and
/// called only that. The "Close" of a tab or of a bar of the browser is outside of it.
pub fn page_close(els: &[Element]) -> Option<&Element> {
    let area = els
        .iter()
        .filter(|e| e.role == "WebArea")
        .find_map(|e| e.frame)?;
    // The bars of the browser may lie over the page: what comes after the page in the tree at a
    // lower depth is theirs.
    let from = els.iter().position(|e| e.role == "WebArea")?;
    let depth = els[from].depth;
    els[from + 1..]
        .iter()
        .take_while(|e| e.depth > depth)
        .filter(|e| e.enabled && matches!(e.role.as_str(), "Button" | "Link"))
        .filter(|e| {
            e.frame
                .is_some_and(|f| holds(area, f) && f.2 <= 120 && f.3 <= 80 && f.2 > 5)
        })
        .filter(|e| {
            let l = words(&e.label);
            let x = e.label.trim();
            matches!(x, "\u{d7}" | "\u{2715}" | "\u{2716}" | "X")
                || (matches!(
                    l.first().map(String::as_str),
                    Some("close" | "dismiss" | "exit")
                ) && l[1..].iter().all(|w| {
                    matches!(
                        w.as_str(),
                        "this"
                            | "the"
                            | "image"
                            | "photo"
                            | "picture"
                            | "preview"
                            | "viewer"
                            | "dialog"
                            | "popup"
                            | "modal"
                            | "overlay"
                            | "gallery"
                            | "lightbox"
                            | "tool"
                            | "esc"
                            | "panel"
                            | "window"
                            | "fullscreen"
                            | "full"
                            | "screen"
                    )
                }))
        })
        .last()
}

/// Where the preview at the side of a page begins, when one is open: its pictures are not those of
/// the page.
fn side_preview(els: &[Element]) -> Option<i64> {
    let area = els
        .iter()
        .filter(|e| e.role == "WebArea")
        .find_map(|e| e.frame)?;
    let c = page_close(els)?.frame?;
    let left = els
        .iter()
        .filter(|e| matches!(e.role.as_str(), "Link" | "Image" | "Heading" | "Group"))
        .filter_map(|e| e.frame)
        .filter(|f| {
            f.1 > c.1 && f.2 > 250 && f.0 < c.0 && f.0 + f.2 + 60 >= c.0 && f.2 * 4 < area.2 * 3
        })
        .map(|f| f.0)
        .min()?;
    (left - area.0 > area.2 / 4).then_some(left)
}

/// The pictures of a page in the order a person counts them: rows from the top, each from the
/// left. A picture inside a link is one picture, and a row is what starts at about one height.
pub fn pictures(els: &[Element]) -> Vec<&Element> {
    let mut out: Vec<&Element> = Vec::new();
    let side = side_preview(els);
    for e in els.iter().filter(|e| is_kind(e, Kind::Picture)) {
        let Some(f) = e.frame else { continue };
        if side.is_some_and(|x| f.0 + 8 >= x) {
            continue;
        }
        match out
            .iter()
            .position(|o| o.frame.is_some_and(|g| holds(g, f) || holds(f, g)))
        {
            // The part that can be pressed stands for both.
            Some(i) if e.role == "Link" && out[i].role != "Link" => out[i] = e,
            Some(_) => {}
            None => out.push(e),
        }
    }
    let mut out = crate::seen::counted(out, els);
    out.sort_by_key(|e| e.frame.map_or((0, 0), |f| (f.1, f.0)));
    let mut rows: Vec<(i64, Vec<&Element>)> = Vec::new();
    for e in out {
        let f = e.frame.unwrap_or_default();
        match rows.last_mut().filter(|(y, _)| f.1 - *y < 40) {
            Some((_, r)) => r.push(e),
            None => rows.push((f.1, vec![e])),
        }
    }
    rows.into_iter()
        .flat_map(|(_, mut r)| {
            r.sort_by_key(|e| e.frame.map_or(0, |f| f.0));
            r
        })
        .collect()
}

/// Whether the page is the results page of a search engine, by its title.
pub fn is_search_page(els: &[Element]) -> bool {
    els.iter().any(|e| {
        let l = e.label.to_lowercase();
        e.role == "WebArea"
            && [
                "google search",
                "bing",
                "duckduckgo",
                "brave search",
                "yahoo",
                "ecosia",
                "startpage",
            ]
            .iter()
            .any(|n| l.contains(n))
    })
}

/// The site an address in a label belongs to, when the address is its front page: "Instagram
/// https://www.instagram.com" is instagram, a page below it is not.
fn host_name(label: &str) -> Option<String> {
    let l = label.to_lowercase();
    let url = l
        .split_whitespace()
        .find(|w| w.contains("://") || w.starts_with("www."))?;
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    if !path.trim_matches(['/', '.', '\u{2026}']).is_empty() {
        return None;
    }
    let host = host.trim_end_matches('.');
    host.split('.').next().map(squash).filter(|h| !h.is_empty())
}

/// The link of the page that carries the whole name, written together or apart, when it is the
/// only one: "that open router" is the link openrouter.ai/models. `None` when something of the
/// page is called exactly that, which is for the matching by name.
pub fn page_link(names: &[String], els: &[Element]) -> Option<String> {
    let area = els
        .iter()
        .filter(|e| e.role == "WebArea")
        .filter_map(|e| e.frame)
        .max_by_key(|f| f.2 * f.3)?;
    let name = names.concat();
    let said = names.join(" ");
    let on_page = |e: &&Element| {
        e.frame
            .is_some_and(|f| f.2 > 3 && f.3 > 3 && holds(area, f))
            && e.enabled
    };
    if els
        .iter()
        .filter(on_page)
        .any(|e| e.is_actionable() && e.label.trim().eq_ignore_ascii_case(&said))
    {
        return None;
    }
    let hits: Vec<&Element> = els
        .iter()
        .filter(on_page)
        .filter(|e| e.role == "Link" && squash(&e.label).contains(&name))
        .collect();
    let alone = |v: &[&Element]| {
        let first = v.first()?;
        v.iter()
            .all(|e| {
                squash(&e.label) == squash(&first.label)
                    || e.frame
                        .zip(first.frame)
                        .is_some_and(|(a, b)| holds(a, b) || holds(b, a))
            })
            .then(|| first.r#ref.clone())
    };
    // Several results carry the name: the site that is called so is meant, not a page about it.
    let own: Vec<&Element> = hits
        .iter()
        .copied()
        .filter(|e| host_name(&e.label).is_some_and(|h| h == name))
        .collect();
    if let Some(e) = own.first() {
        return Some(e.r#ref.clone());
    }
    alone(&hits).or_else(|| {
        let urls: Vec<&Element> = hits
            .into_iter()
            .filter(|e| looks_like_an_address(&e.label))
            .collect();
        alone(&urls)
    })
}

/// Find what was described. `context` holds words of the requests just before ("open router" was
/// searched a moment ago); they only tip the scale.
pub fn find(s: &Said, els: &[Element], context: &[String]) -> Found {
    let Some(area) = area_of(els) else {
        return Found::Nothing;
    };
    if s.shows {
        // "The picture of the dog" with a file "dog on sofa.jpg": a name after all.
        let named = els
            .iter()
            .any(|e| is_kind(e, Kind::Picture) && name_fit(&s.names, &e.label) > 0.5);
        return if named { Found::Nothing } else { Found::Look };
    }
    if let (Some(n), Some(Kind::Picture)) = (s.nth, s.kind) {
        let mut p = pictures(els);
        // "The first photo on the right side": the column at that side, from the top.
        if let Some((Some(x), _)) = s.place.filter(|(x, _)| *x != Some(0.5)) {
            let side = |e: &&Element| e.frame.map_or(0, |f| f.0 + f.2 / 2);
            let edge = if x > 0.5 {
                p.iter().map(side).max()
            } else {
                p.iter().map(side).min()
            };
            let wide = p.first().and_then(|e| e.frame).map_or(0, |f| f.2);
            if let Some(c) = edge {
                p.retain(|e| (side(e) - c).abs() * 2 < wide.max(80));
            }
            p.sort_by_key(|e| e.frame.map_or(0, |f| f.1));
        }
        let hit = if n == 0 { p.last() } else { p.get(n - 1) };
        return hit.map_or(Found::Nothing, |e| Found::One(e.r#ref.clone()));
    }
    let on_page = |e: &Element| {
        e.frame
            .is_some_and(|f| f.2 > 3 && f.3 > 3 && holds(area, f))
    };
    let mut scored: Vec<(f64, &Element)> = els
        .iter()
        .filter(|e| e.enabled && on_page(e))
        .filter(|e| match s.kind {
            Some(k) => is_kind(e, k),
            None => e.is_actionable(),
        })
        .filter_map(|e| {
            let f = e.frame?;
            let name = name_fit(&s.names, &e.label);
            if !s.names.is_empty() && name < 0.6 {
                return None;
            }
            let place = s.place.map_or(0.0, |(x, y)| {
                let (a, b) = share(f, area);
                let d = x.map_or(0.0, |x| (x - a).powi(2)) + y.map_or(0.0, |y| (y - b).powi(2));
                (-d / (0.30f64 * 0.30)).exp()
            });
            let mut score = 3.0 * name + 2.0 * place;
            if s.kind == Some(Kind::Link) && looks_like_an_address(&e.label) {
                score += 0.7;
            }
            if name_fit(context, &e.label) >= 0.6 {
                score += 0.6;
            }
            // "Models" is called just that, "Model Fallbacks" only holds the word.
            if !s.names.is_empty() && squash(e.lead()) == s.names.concat() {
                score += 0.5;
            }
            // A whole card or a word: what is larger is what is seen first.
            score += 0.2 * ((f.2 * f.3) as f64 / 40_000.0).min(1.0);
            Some((score, e))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let Some((top, best)) = scored.first().copied() else {
        return Found::Nothing;
    };
    let apart = |e: &Element| {
        !e.frame
            .zip(best.frame)
            .is_some_and(|(a, b)| holds(a, b) || holds(b, a))
    };
    let close: Vec<String> = scored
        .iter()
        .skip(1)
        .filter(|(v, e)| top - v < 0.18 && apart(e))
        .map(|(_, e)| e.r#ref.clone())
        .take(2)
        .collect();
    // "Models at the top" with two called so: the higher one, when it is clearly higher.
    let edge = |e: &Element| -> Option<f64> {
        let (a, b) = share(e.frame?, area);
        let off = |want: f64, is: f64| {
            (!(0.25..=0.75).contains(&want)).then(|| (want.round() - is).abs())
        };
        match s.place? {
            (Some(x), None) => off(x, a),
            (None, Some(y)) => off(y, b),
            _ => None,
        }
    };
    if !close.is_empty() {
        let mut by: Vec<(f64, &Element)> = scored
            .iter()
            .filter(|(v, _)| top - v < 0.18)
            .filter_map(|(_, e)| Some((edge(e)?, *e)))
            .collect();
        by.sort_by(|a, b| a.0.total_cmp(&b.0));
        if let [(first, e), (next, _), ..] = by.as_slice() {
            if next - first > 0.06 && squash(e.lead()) == s.names.concat() {
                return Found::One(e.r#ref.clone());
            }
        }
    }
    if close.is_empty() {
        Found::One(best.r#ref.clone())
    } else {
        let mut all = vec![best.r#ref.clone()];
        all.extend(close);
        Found::Few(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_tree;

    // A search page of a social site: a post with a link in it, a little above the middle.
    const FEED: &str = "e1 Window \"open router - Search\" @0,30,1440,870\n\
        e2 RadioButton \"open router - Search - Memory usage - 282 MB\" @200,34,180,30\n\
        e3 WebArea \"open router - Search\" @0,120,1440,780\n\
        e4 Link \"Home\" @60,200,120,40\n\
        e5 Link \"Ana Rao\" @480,300,90,20\n\
        e6 Link \"2h\" @600,300,30,20\n\
        e7 Link \"openrouter.ai/models\" @500,420,260,24\n\
        e8 Link \"Terms of Service\" @1100,700,120,18\n\
        e9 Link \"Notifications\" @60,260,160,40";

    fn one(t: &str, tree: &str, ctx: &[&str]) -> Found {
        let c: Vec<String> = ctx.iter().map(|s| (*s).to_string()).collect();
        find(&said(t), &parse_tree(tree), &c)
    }

    const DOCS: &str = "e1 Window \"Docs\" @0,30,1440,870\n\
        e2 WebArea \"Docs\" @0,110,1440,790\n\
        e3 Link \"Models\" @330,120,60,20\n\
        e4 Link \"Models\" @20,270,200,24\n\
        e5 Link \"Model Fallbacks\" @20,400,200,24\n\
        e6 Link \"Images\" @500,120,60,20\n\
        e7 Image \"A red bird\" @300,500,200,200\n\
        e8 Image \"A blue bird\" @600,500,200,200";

    #[test]
    fn a_thing_called_just_that_wins_over_one_that_holds_the_word() {
        for t in [
            "click the models on the left side of the page",
            "Could you please click models on the left of the page",
        ] {
            assert_eq!(one(t, DOCS, &[]), Found::One("e4".into()), "{t}");
        }
    }

    #[test]
    fn of_two_with_one_name_the_place_decides() {
        assert_eq!(
            one("click on models at the top", DOCS, &[]),
            Found::One("e3".into())
        );
    }

    #[test]
    fn a_preview_has_its_own_close_and_its_own_pictures() {
        let els = parse_tree(
            "e1 Window \"q\" @60,45,1320,755\n\
             \x20 e14 WebArea \"red panda - Search\" @60,188,1320,612\n\
             \x20\x20 e70 Button \"Red panda\" @85,424,214,146\n\
             \x20\x20 e76 Button \"Cubs are Named\" @309,424,214,201\n\
             \x20\x20 e82 Button \"Kids\" @532,424,214,150\n\
             \x20\x20 e88 Button \"Next image\" @1194,428,40,40\n\
             \x20\x20 e90 Button \"Close\" @1290,428,40,40\n\
             \x20\x20 e91 Link \"Visit Kids\" @788,474,542,122\n\
             \x20\x20\x20 e92 Image \"Kids\" @967,474,184,122\n\
             \x20 e123 Button \"Close\" @1336,146,28,28\n\
             \x20 e131 Button \"Close\" @1334,195,24,22",
        );
        assert_eq!(page_close(&els).map(|e| e.r#ref.as_str()), Some("e90"));
        let p: Vec<&str> = pictures(&els).iter().map(|e| e.r#ref.as_str()).collect();
        assert_eq!(p, ["e70", "e76", "e82"]);
        let no: Vec<Element> = els.iter().filter(|e| e.r#ref != "e90").cloned().collect();
        assert_eq!(page_close(&no), None);
        assert_eq!(pictures(&no).len(), 4);
    }

    #[test]
    fn a_link_may_be_called_images() {
        let els = parse_tree(DOCS);
        let by = |t: &str| called_by_its_kind(t, &said(t), &els);
        assert_eq!(by("click on images"), Some("e6".into()));
        assert_eq!(by("click on the second image"), None);
        assert_eq!(by("click on videos"), None);
        assert_eq!(by("click on the image of the red bird"), None);
    }

    #[test]
    fn a_link_a_name_and_a_rough_place_are_one_description() {
        for t in [
            "could you please click on the open router link in the center of the screen",
            "click on the openrouter link slightly above the middle",
            "Now could you please select click on the link which is in the center of the screen.",
        ] {
            assert_eq!(
                one(t, FEED, &["open", "router"]),
                Found::One("e7".into()),
                "{t}"
            );
        }
        // Without anything said before, the address in the middle is still what a link is.
        assert_eq!(
            one("click on the link in the center", FEED, &[]),
            Found::One("e7".into())
        );
        assert_eq!(
            one("click the link at the bottom right", FEED, &[]),
            Found::One("e8".into())
        );
        assert_eq!(
            one("click on the pinterest link in the center", FEED, &[]),
            Found::Nothing
        );
    }

    #[test]
    fn the_page_comes_before_the_tabs() {
        let n: Vec<String> = ["open", "router"].map(String::from).to_vec();
        assert_eq!(page_link(&n, &parse_tree(FEED)).as_deref(), Some("e7"));
        let exact = format!("{FEED}\n e20 Link \"Open Router\" @480,500,90,20");
        assert_eq!(page_link(&n, &parse_tree(&exact)), None);
    }

    #[test]
    fn the_site_itself_comes_before_pages_about_it() {
        let page = "e1 WebArea \"Instagram - Google Search\" @0,120,1440,780\n\
            e2 Link \"Instagram - Apps on Google Play play.google.com https://play.google.com/store\" @200,520,500,50\n\
            e3 Link \"Instagram  Instagram https://www.instagram.com\" @200,300,500,50\n\
            e4 Link \"More results from instagram.com\" @200,420,300,20";
        let n = vec!["instagram".to_string()];
        assert_eq!(page_link(&n, &parse_tree(page)).as_deref(), Some("e3"));
        assert_eq!(host_name("X https://www.instagram.com/reels"), None);
    }

    #[test]
    fn right_is_a_place_only_as_one() {
        assert_eq!(said("right, click the link").place, None);
        assert_eq!(
            said("the button on the right").place,
            Some((Some(0.88), None))
        );
        assert_eq!(
            said("the top right corner").place,
            Some((Some(0.88), Some(0.12)))
        );
        assert_eq!(said("in the center").place, Some((Some(0.5), Some(0.5))));
    }

    // It pressed the first picture of the page (demo of 26 December).
    #[test]
    fn a_picture_on_a_side_is_counted_in_its_column() {
        let grid = "e1 WebArea \"Pins\" @0,100,1400,800\n\
            e3 Link \"Pin one\" @20,200,240,300\n\
            e5 Link \"Pin two\" @280,204,240,180\n\
            e6 Link \"Pin three\" @540,200,240,350\n\
            e7 Link \"Pin four\" @800,206,240,200\n\
            e8 Link \"Pin five\" @280,400,240,200\n\
            e9 Link \"Pin six\" @800,420,240,200";
        for (t, want) in [
            ("select the first photo on the right side", "e7"),
            ("select the second photo on the right side", "e9"),
            ("click the first picture on the left", "e3"),
            ("select the first photo", "e3"),
        ] {
            assert_eq!(one(t, grid, &[]), Found::One(want.into()), "{t}");
        }
    }

    #[test]
    fn pictures_are_counted_as_they_are_seen() {
        let grid = "e1 WebArea \"Pins\" @0,100,1400,800\n\
            e2 Button \"Screenshots\" @1293,110,40,40\n\
            e3 Link \"Pin one\" @20,200,240,300\n\
            e4 Image \"a cat\" @20,200,240,280\n\
            e5 Link \"Pin two\" @280,204,240,180\n\
            e6 Link \"Pin three\" @540,200,240,350\n\
            e7 Link \"Pin four\" @800,206,240,200\n\
            e8 Link \"Pin five\" @280,400,240,200";
        assert_eq!(
            one(
                "could you select the fourth picture on the screen",
                grid,
                &[]
            ),
            Found::One("e7".into())
        );
        assert_eq!(
            one("open the first image", grid, &[]),
            Found::One("e3".into())
        );
        assert_eq!(one("the last photo", grid, &[]), Found::One("e8".into()));
        assert_eq!(
            one("click on the photo which has two dogs", grid, &[]),
            Found::Look
        );
    }

    #[test]
    fn a_place_has_a_name() {
        let area = (0, 0, 900, 900);
        assert_eq!(place_of((10, 10, 50, 50), area), "top left");
        assert_eq!(place_of((420, 380, 60, 60), area), "middle");
        assert_eq!(place_of((800, 800, 60, 60), area), "bottom right");
    }
}
