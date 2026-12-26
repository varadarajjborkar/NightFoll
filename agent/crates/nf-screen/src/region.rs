//! "Scroll the comments", "scroll them down" with a video beside them: a part of the page called by
//! what it holds. Web pages have no scroll areas in the accessibility tree, so the part is found by
//! its heading, or by the many things in it that bear the name. No site is known here.

use crate::tree::Element;

/// A scroll of a part: which way, and what the part holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionScroll {
    /// -1 is up, 1 is down.
    pub dir: i64,
    /// The word for what is in it, in the singular ("comment").
    pub noun: String,
}

/// Words that name the page as a whole, a way or an amount, and no part of it.
const NO_PART: &[&str] = &[
    "up",
    "down",
    "left",
    "right",
    "the",
    "those",
    "these",
    "that",
    "this",
    "in",
    "on",
    "through",
    "of",
    "to",
    "a",
    "an",
    "little",
    "bit",
    "more",
    "please",
    "back",
    "again",
    "section",
    "box",
    "part",
    "area",
    "panel",
    "side",
    "instead",
    "for",
    "me",
    "my",
    "it",
    "them",
    "they",
    "all",
    "way",
    "top",
    "bottom",
    "end",
    "page",
    "screen",
    "site",
    "website",
    "window",
    "video",
    "videos",
    "feed",
    "app",
    "now",
    "then",
    "also",
    "and",
    "just",
    "slowly",
    "further",
    "once",
    "twice",
    "times",
    "time",
    "one",
    "two",
    "three",
    "lot",
    "much",
    "even",
    "until",
    "till",
    "i",
    "say",
    "stop",
    "you",
    "can",
    "see",
    "where",
    "with",
    "so",
    "uh",
    "um",
    "no",
    "yeah",
    "okay",
    "over",
    "there",
    "here",
    "from",
    "by",
    "at",
    "is",
    "are",
    "which",
    "what",
    "or",
    "but",
    "first",
    "keep",
    "scroll",
    "scrolling",
    "too",
    "as",
    "well",
];
/// Parts people point back at with "them": looked for in the words around.
const PARTS: &[&str] = &[
    "comment",
    "reply",
    "description",
    "transcript",
    "suggestion",
    "recommendation",
    "playlist",
    "queue",
    "lyric",
    "review",
    "result",
    "message",
];

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .replace('\u{2019}', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn single(w: &str) -> String {
    match w {
        "replies" => "reply".into(),
        _ => w
            .strip_suffix('s')
            .filter(|s| s.len() > 2 && !s.ends_with('s'))
            .unwrap_or(w)
            .to_string(),
    }
}

/// Read such a request. The last scroll that is not taken back counts. `before` is the request that
/// came before, for "scroll them".
pub fn region_scroll(text: &str, before: Option<&str>) -> Option<RegionScroll> {
    let clause = text
        .split(['.', '?', '!'])
        .map(words)
        .rfind(|w| w.iter().any(|x| x == "scroll"))?;
    let at = clause.iter().rposition(|x| x == "scroll")?;
    // "Don't sc uh, could you scroll the comments": a request begins anew after its opening.
    let from = clause[..at]
        .iter()
        .rposition(|x| matches!(x.as_str(), "could" | "can" | "please"))
        .unwrap_or(0);
    if clause[from..at]
        .iter()
        .any(|x| matches!(x.as_str(), "don't" | "not" | "stop" | "never" | "didn't"))
    {
        return None;
    }
    let after = &clause[at + 1..];
    let dir = if after.iter().any(|x| x == "up") {
        -1
    } else {
        1
    };
    let known = |w: &[String]| {
        w.iter()
            .rev()
            .map(|x| single(x))
            .find(|x| PARTS.contains(&x.as_str()))
    };
    let back = after.iter().any(|x| x == "them" || x == "those");
    let noun = after
        .iter()
        .take(6)
        .find(|x| !NO_PART.contains(&x.as_str()) && x.len() > 3)
        .map(|x| single(x))
        .or_else(|| {
            back.then(|| known(&words(text)).or_else(|| known(&words(before?))))
                .flatten()
        })?;
    Some(RegionScroll { dir, noun })
}

/// Where the part is: a point in it for the wheel, and how much of it is in view.
pub fn region(noun: &str, els: &[Element]) -> Option<((i64, i64), i64)> {
    let win = els
        .iter()
        .filter(|e| matches!(e.role.as_str(), "WebArea" | "Window"))
        .filter_map(|e| e.frame.map(|f| (e.role == "WebArea", f)))
        .max_by_key(|(web, f)| (*web, f.2 * f.3))
        .map(|(_, f)| f)?;
    let seen = |f: (i64, i64, i64, i64)| {
        f.2 > 3 && f.3 > 3 && f.1 >= win.1 && f.1 + f.3 / 2 < win.1 + win.3 && f.0 >= win.0
    };
    let bears = |e: &Element| words(&e.label).iter().any(|w| single(w) == noun);
    let bottom = win.1 + win.3;
    // Its heading: "Comments 3". The part goes on below it.
    let head = els
        .iter()
        .filter(|e| e.role == "Heading" && bears(e) && words(&e.label).len() <= 6)
        .filter_map(|e| e.frame)
        .find(|f| seen(*f));
    if let Some(f) = head {
        let top = f.1 + f.3;
        let high = bottom - top;
        if high > 80 {
            let x = f.0 + (f.2 / 2).max(90).min(win.0 + win.2 - f.0 - 10);
            return Some(((x, top + (high / 2).min(260)), high));
        }
    }
    // The things in it: "Like this comment", four times below each other.
    let mut all: Vec<(i64, i64, i64, i64)> = els
        .iter()
        .filter(|e| e.role != "Heading" && bears(e))
        .filter_map(|e| e.frame)
        .filter(|f| seen(*f))
        .collect();
    all.sort_by_key(|f| f.0);
    let mid = all.get(all.len() / 2)?.0;
    all.retain(|f| (f.0 - mid).abs() < 160);
    all.sort_by_key(|f| f.1);
    let mut lines = all.clone();
    lines.dedup_by(|a, b| (a.1 - b.1).abs() < 20);
    if lines.len() < 3 {
        return None;
    }
    let f = lines[lines.len() / 2];
    Some(((f.0 + f.2 / 2, f.1 + f.3 / 2), bottom - lines[0].1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_tree;

    fn r(t: &str, b: Option<&str>) -> Option<(i64, String)> {
        region_scroll(t, b).map(|r| (r.dir, r.noun))
    }

    // The words of the demo of 26 December.
    #[test]
    fn a_part_is_named_by_what_it_holds() {
        let c = |d: i64| Some((d, "comment".to_string()));
        for t in [
            "Scroll the comments.",
            "Now you can see comments on the right side. Please scroll them down.",
            "You can see comments on the right side, please scroll them down.",
            "Could you scroll back up? Yeah alright. That's it, that's it. Don't sc uh don't scroll anymore when until I say. Uh could you scroll the comments instead?",
            "scroll down in the comment section",
            "Yeah alright. Don't sc uh Uh could you scroll the comments instead?",
        ] {
            assert_eq!(r(t, None), c(1), "{t}");
        }
        assert_eq!(r("scroll the comments up", None), c(-1));
        assert_eq!(r("Scroll them.", Some("Scroll the comments")), c(1));
        assert_eq!(r("scroll up the replies", None), Some((-1, "reply".into())));
    }

    #[test]
    fn a_scroll_of_the_page_names_no_part() {
        for t in [
            "Scroll down.",
            "scroll up the page",
            "Scroll down again a little",
            "scroll up to back to that video",
            "scroll all the way to the bottom",
            "don't scroll the comments",
            "open the comments",
            "Scroll them.",
        ] {
            assert_eq!(r(t, None), None, "{t}");
        }
    }

    #[test]
    fn a_part_is_found_by_its_heading_or_by_what_is_in_it() {
        let page = "e1 Window \"w\" @60,45,1320,755\n\
            \x20 e15 WebArea \"A short\" @60,188,1320,612\n\
            \x20  e69 Button \"View 3 comments\" @698,408,48,48\n\
            \x20  e79 Heading \"Comments 3\" @819,267,352,28\n\
            \x20  e101 CheckBox \"Like this comment along with 2 other people\" @847,374,32,32";
        assert_eq!(
            region("comment", &parse_tree(page)),
            Some(((995, 547), 505))
        );
        assert_eq!(region("review", &parse_tree(page)), None);
        let list = "e1 Window \"w\" @0,0,1200,800\n\
            e2 Button \"View 90 comments\" @400,400,48,48\n\
            e3 Button \"Like this comment\" @800,200,30,30\n\
            e4 Button \"Like this comment\" @800,300,30,30\n\
            e5 Button \"Like this comment\" @800,400,30,30";
        assert_eq!(
            region("comment", &parse_tree(list)),
            Some(((815, 315), 600))
        );
        // One button that opens them is not the part itself.
        assert_eq!(region("comment", &parse_tree(&list[..80])), None);
    }
}
