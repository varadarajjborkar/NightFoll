//! The page before the browser around it. A browser window holds a web area (the page) and its
//! own bars; "the search box", "the first link" or a video by name mean the page, and the bars
//! are meant only when the request names them. Found by role, so it holds for any browser and
//! any app that shows web content.

use crate::tree::Element;

/// Words by which a request names the program's own bars and not the page.
const BARS: &[&str] = &[
    "tab",
    "tabs",
    "address",
    "url",
    "bookmark",
    "bookmarks",
    "toolbar",
    "extension",
    "extensions",
    "browser",
    "window",
    "reload",
    "refresh",
    "profile",
    "minimize",
    "minimise",
];

/// Whether the request names something of the program around the page.
pub fn names_the_bars(request: &str) -> bool {
    request
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| BARS.contains(&w))
}

/// A field or button that goes to web addresses: the browser's, never the page's search box.
pub fn is_address_field(e: &Element) -> bool {
    let l = e.label.to_lowercase();
    (l.contains("address") && (l.contains("bar") || l.contains("search") || e.is_text_input()))
        || (e.is_text_input() && l.contains("enter website"))
}

/// The search box of the page or app in the front window: the index of its own search field.
/// Inside the web area when the window shows one; never the browser's address bar. `None` when
/// there is none, and when a browser's page was not read (only its bars are in the tree), so a
/// field of the bars never stands in for the page's. A tree that reports no web area at all shows
/// its page below the address bar. The topmost of several.
pub fn page_search_box(elements: &[Element]) -> Option<usize> {
    let page = page_elements(elements);
    let has_web_area = elements.iter().any(|e| e.role == "WebArea");
    if page.is_none() && has_web_area {
        return None;
    }
    // Where the browser's own bars end, when the tree has no web area to say what the page is.
    let bars_end = elements
        .iter()
        .filter(|e| page.is_none() && is_address_field(e))
        .filter_map(|e| e.frame)
        .map(|f| f.1 + f.3)
        .max();
    let has_bars = page.is_none() && elements.iter().any(is_address_field);
    let on_page = |e: &Element| match &page {
        Some(p) => p.iter().any(|x| x.r#ref == e.r#ref),
        None => !has_bars || bars_end.is_some_and(|y| e.frame.is_some_and(|f| f.1 >= y)),
    };
    elements
        .iter()
        .enumerate()
        .filter(|(_, e)| e.enabled && !is_address_field(e) && on_page(e))
        .filter(|(_, e)| {
            e.role == "SearchField"
                || ((e.is_text_input() || e.role == "ComboBox")
                    && (says_search(&e.label) || has_search_button(e, elements)))
        })
        .min_by_key(|(_, e)| e.frame.map_or((i64::MAX, i64::MAX), |f| (f.1, f.0)))
        .map(|(i, _)| i)
}

/// A placeholder of a search box: "Search mail", "Find a plot", "Look up entries".
fn says_search(label: &str) -> bool {
    let l = label.trim().to_lowercase();
    l.contains("search") || l.starts_with("find ") || l.starts_with("look up")
}

/// A "Search" button right after the field, on its line: the field is what it searches.
fn has_search_button(field: &Element, elements: &[Element]) -> bool {
    let Some((x, y, w, h)) = field.frame else {
        return false;
    };
    elements.iter().any(|e| {
        e.role == "Button"
            && e.label.trim().eq_ignore_ascii_case("search")
            && e.frame.is_some_and(|b| {
                b.0 >= x + w - 8 && b.0 <= x + w + 60 && b.1 < y + h && b.1 + b.3 > y
            })
    })
}

/// The elements to match a request against first: the page's, unless the request names the bars.
/// The whole window is tried after them.
pub fn page_first(request: &str, els: &[Element]) -> Option<Vec<Element>> {
    (!names_the_bars(request))
        .then(|| page_elements(els))
        .flatten()
}

/// The elements of the page (inside the largest web area), when there is one with anything in it.
pub fn page_elements(els: &[Element]) -> Option<Vec<Element>> {
    let (x, y, w, h) = els
        .iter()
        .filter(|e| e.role == "WebArea")
        .filter_map(|e| e.frame)
        .max_by_key(|f| f.2 * f.3)?;
    let inside: Vec<Element> = els
        .iter()
        .filter(|e| e.role != "WebArea")
        .filter(|e| {
            e.frame.is_some_and(|f| {
                let (cx, cy) = (f.0 + f.2 / 2, f.1 + f.3 / 2);
                cx >= x && cx <= x + w && cy >= y && cy <= y + h
            })
        })
        .cloned()
        .collect();
    (!inside.is_empty()).then_some(inside)
}

/// Words for a thing a page or a window lists. None of them is ever a control of the program's
/// own bars.
const CONTENT: &[&str] = &[
    "result", "results", "video", "videos", "item", "items", "entry", "article", "post", "posts",
    "link", "links", "product",
];

/// The words that make the noun after them a thing pointed at ("the first", "that"), so that
/// "post it" or "like this" name no content.
const POINTING: &[&str] = &[
    "the", "a", "an", "that", "this", "first", "second", "third", "fourth", "fifth", "last",
    "next", "top", "any", "some", "random", "other", "1st", "2nd", "3rd",
];

/// The kind of content the request asks for ("the first result", "that video"), unless it names
/// the bars or a button.
pub fn content_kind(request: &str) -> Option<&'static str> {
    if names_the_bars(request) {
        return None;
    }
    let lower = request.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if words.iter().any(|w| matches!(*w, "button" | "icon")) {
        return None;
    }
    words.iter().enumerate().find_map(|(i, w)| {
        let kind = CONTENT.iter().find(|c| *c == w).copied()?;
        // "the first blue video": the pointing word is at most two words back
        words[i.saturating_sub(2)..i]
            .iter()
            .any(|p| POINTING.contains(p))
            .then_some(kind)
    })
}

/// What can be a result, a video or an item: what is inside the page when the window shows one
/// (nothing, when the page was not read), else everything but the toolbar and the tab strip.
/// Links put on top of one another and "skip to" links are not seen on the page and are left out.
pub fn content_elements(els: &[Element]) -> Vec<Element> {
    let mut out: Vec<Element> = Vec::new();
    if els.iter().any(|e| e.role == "WebArea") {
        // The children of the web areas by the tree; a popover of the program that lies over the
        // page is not one. A flat tree says it by place.
        let mut under: Option<usize> = None;
        for e in els {
            if under.is_some_and(|d| e.depth <= d) {
                under = None;
            }
            if under.is_some() {
                out.push(e.clone());
            } else if e.role == "WebArea" {
                under = Some(e.depth);
            }
        }
        if out.is_empty() {
            out = page_elements(els).unwrap_or_default();
        }
    } else {
        let mut bar: Option<usize> = None;
        for e in els {
            if bar.is_some_and(|d| e.depth <= d) {
                bar = None;
            }
            // a tab group as low as a strip is the tabs; a tall one holds the content
            let strip =
                e.role == "Toolbar" || (e.role == "TabGroup" && e.frame.is_some_and(|f| f.3 < 60));
            if bar.is_none() && strip {
                bar = Some(e.depth);
            }
            if bar.is_none() {
                out.push(e.clone());
            }
        }
    }
    // One link read twice is still that link: the first of the two stays.
    let links: Vec<Element> = out
        .iter()
        .filter(|e| e.role == "Link" && e.frame.is_some())
        .cloned()
        .collect();
    out.retain(|e| {
        e.role != "Link"
            || (!e.label.trim().to_lowercase().starts_with("skip to ")
                && e.frame.is_none_or(|f| {
                    let mut same = links.iter().filter(|x| x.frame == Some(f));
                    let first = same.next();
                    let twins = same.clone().all(|x| x.label == e.label);
                    same.next().is_none() || twins && first.is_some_and(|x| x.r#ref == e.r#ref)
                }))
    });
    out
}

/// The headlines of a page that lists things: links that hold a heading, top to bottom. "The first
/// result" is one of these, not a chip, an account button or a link of the footer. Empty when the
/// page has fewer than two.
pub fn headline_links(els: &[Element]) -> Vec<Element> {
    let mut out = headlines_in_view(els);
    if out.len() < 2 {
        out.clear();
    }
    out
}

/// The same, also when only one of them is in view.
pub(crate) fn headlines_in_view(els: &[Element]) -> Vec<Element> {
    let holds = |a: (i64, i64, i64, i64), b: (i64, i64, i64, i64)| {
        a.0 <= b.0 + 2 && a.1 <= b.1 + 2 && a.0 + a.2 + 2 >= b.0 + b.2 && a.1 + a.3 + 2 >= b.1 + b.3
    };
    let heads: Vec<(i64, i64, i64, i64)> = els
        .iter()
        .filter(|e| e.role == "Heading" && !e.label.trim().is_empty())
        .filter_map(|e| e.frame)
        .filter(|f| f.2 > 20 && f.3 > 8)
        .collect();
    let mut out: Vec<Element> = els
        .iter()
        .filter(|e| e.role == "Link" && !e.label.trim().is_empty())
        .filter(|e| {
            e.frame
                .is_some_and(|f| heads.iter().any(|h| holds(f, *h) || holds(*h, f)))
        })
        .cloned()
        .collect();
    out.sort_by_key(|e| e.frame.map_or((0, 0), |f| (f.1, f.0)));
    out.dedup_by(|a, b| a.label == b.label);
    let frames: Vec<_> = out.iter().map(|e| e.frame.unwrap_or_default()).collect();
    let mut seen = crate::seen::seen_well(&frames, els).into_iter();
    out.retain(|_| seen.next().unwrap_or(true));
    out
}

/// Where the first headline of the page is, also when it is the only one or only its edge is in
/// view: a page scrolled a little further shows it whole.
pub fn first_headline(els: &[Element]) -> Option<(i64, i64, i64, i64)> {
    let heads: Vec<(i64, i64, i64, i64)> = els
        .iter()
        .filter(|e| e.role == "Heading" && !e.label.trim().is_empty())
        .filter_map(|e| e.frame)
        .filter(|f| f.2 > 20)
        .collect();
    els.iter()
        .filter(|e| e.role == "Link" && !e.label.trim().is_empty())
        .filter_map(|e| e.frame)
        .filter(|f| {
            heads.iter().any(|h| {
                f.0 <= h.0 + 2
                    && f.1 <= h.1 + 2
                    && f.0 + f.2 + 2 >= h.0 + h.2
                    && f.1 + f.3 + 2 >= h.1 + h.3
            })
        })
        .min_by_key(|f| (f.1, f.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_tree;

    #[test]
    fn a_headline_at_the_edge_is_found() {
        let v = parse_tree(
            "e1 WebArea \"q\" @60,188,1320,612\n\
             \x20 e2 Link \"Sign in\" @1260,204,86,40\n\
             \x20 e3 Link \"Buy a keyboard\" @164,760,326,40\n\
             \x20\x20 e4 Heading \"Buy a keyboard\" @164,798,326,2",
        );
        assert!(headline_links(&v).is_empty());
        assert_eq!(first_headline(&v), Some((164, 760, 326, 40)));
        assert_eq!(first_headline(&v[..2]), None);
    }

    #[test]
    fn a_result_is_a_link_that_holds_a_headline() {
        let v = parse_tree(
            "e1 WebArea \"q\" @60,188,1320,612\n\
             \x20 e2 Link \"Images\" @90,200,60,30\n\
             \x20 e3 Link \"Sign in\" @1300,200,60,30\n\
             \x20 e4 Link \"Best desk lamps of the year\" @120,300,500,50\n\
             \x20\x20 e5 Heading \"Best desk lamps of the year\" @120,322,480,26\n\
             \x20 e6 Link \"Lamps for a small desk\" @120,460,500,50\n\
             \x20\x20 e7 Heading \"Lamps for a small desk\" @120,482,480,26",
        );
        let got: Vec<String> = headline_links(&v).into_iter().map(|e| e.r#ref).collect();
        assert_eq!(got, ["e4", "e6"]);
    }

    // A results page read before its results: the bars, the hidden skip links, a button of the
    // page and a popover of the browser over it (the tree of a real Chrome, trial of 22 Dec).
    const UNLOADED: &str = "e1 Window \"q - Search\" @22,30,676,423\n\
         \x20 e2 Toolbar @22,70,676,46\n\
         \x20\x20 e3 Button \"Reload\" @100,76,34,34\n\
         \x20 e4 WebArea \"q - Search\" @22,173,676,280\n\
         \x20\x20 e5 Link \"Skip to main content\" @33,173,110,31\n\
         \x20\x20 e6 Link \"Accessibility help\" @33,173,110,31\n\
         \x20\x20 e7 Button \"Share\" @486,189,41,40\n\
         \x20 e8 Group \"Restore pages?\" @372,110,320,238\n\
         \x20\x20 e9 Link \"usage statistics\" @600,250,100,20";

    #[test]
    fn a_result_is_never_a_control_of_the_bars_or_a_hidden_link() {
        let got: Vec<String> = content_elements(&parse_tree(UNLOADED))
            .into_iter()
            .map(|e| e.r#ref)
            .collect();
        assert_eq!(got, ["e7"]);
        let finder = "e1 Window \"Docs\" @0,0,600,400\n\
             \x20 e2 Toolbar @0,0,600,40\n\
             \x20\x20 e3 Button \"View\" @10,5,30,30\n\
             \x20 e4 Row \"notes.txt\" @0,60,600,24";
        let got: Vec<String> = content_elements(&parse_tree(finder))
            .into_iter()
            .map(|e| e.r#ref)
            .collect();
        assert_eq!(got, ["e1", "e4"]);
        assert_eq!(content_kind("open the first result"), Some("result"));
        assert_eq!(content_kind("play that second video"), Some("video"));
        assert_eq!(content_kind("open a new tab"), None);
        assert_eq!(content_kind("click the reload button"), None);
    }

    fn found(tree: &str) -> Option<String> {
        let els = parse_tree(tree);
        page_search_box(&els).map(|i| els[i].r#ref.clone())
    }

    #[test]
    fn the_search_box_is_the_pages_own_never_the_address_bar() {
        let shop = "e1 Window \"Shop\" @0,30,1440,860\n\
             e2 TextField \"Address and search bar\" @180,82,900,24\n\
             e3 WebArea \"Shop\" @0,116,1440,774\n\
             \x20 e4 ComboBox \"Search products\" @370,130,600,36\n\
             \x20 e5 Link \"Cart\" @1300,130,60,30";
        assert_eq!(found(shop).as_deref(), Some("e4"));
        // a browser whose page was not read has no page search box
        for bars in [
            "e1 Window \"Shop\" @0,30,1440,860\n e2 TextField \"Address and search bar\" @180,82,900,24",
            "e1 Window \"Start\" @0,30,1440,860\n e2 TextField \"Search or enter website name\" @300,50,600,28\n e3 SearchField \"Search tabs\" @20,50,200,28",
        ] {
            assert_eq!(found(bars), None, "{bars}");
        }
        // a page with no search box of its own
        let article = "e1 Window \"News\" @0,30,1440,860\n\
             e2 TextField \"Address and search bar\" @180,82,900,24\n\
             e3 WebArea \"News\" @0,116,1440,774\n\
             \x20 e4 Link \"Home\" @40,130,60,30";
        assert_eq!(found(article), None);
        // a box named by what it does, or by the button that searches it
        for tree in [
            "e1 WebArea \"Garden\" @0,116,1440,774\n\x20 e2 TextField \"Find a plot\" @440,128,520,36",
            "e1 WebArea \"Studio\" @0,116,1440,774\n\x20 e2 TextField \"Type to filter\" @440,128,520,36\n\x20 e3 Button \"Search\" @964,128,70,36",
        ] {
            assert_eq!(found(tree).as_deref(), Some("e2"), "{tree}");
        }
        // a tree with no web area: the page is what lies below the address bar
        let flat = "e1 TextField \"Address and search bar\" @150,30,700,30\n\
             e2 SearchField \"Search\" @700,80,300,30";
        assert_eq!(found(flat).as_deref(), Some("e2"));
        // an app with no web content at all
        let mail = "e1 Window \"Mail\" @0,30,900,600\n e2 SearchField \"\" @600,40,200,24";
        assert_eq!(found(mail).as_deref(), Some("e2"));
    }

    #[test]
    fn a_link_read_twice_stays_once() {
        let els = crate::parse_tree(
            "e1 WebArea \"News\" @60,188,1320,612\n e2 Link \"A long headline\" @200,231,198,17\n e3 Link \"A long headline\" @200,231,198,17\n e4 Link \"One\" @200,300,90,17\n e5 Link \"Other\" @200,300,90,17",
        );
        let refs: Vec<String> = content_elements(&els)
            .into_iter()
            .map(|e| e.r#ref)
            .collect();
        assert_eq!(refs, ["e2"]);
    }
}
