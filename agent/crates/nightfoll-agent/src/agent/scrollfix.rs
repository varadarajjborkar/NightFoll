//! How far a scroll with no amount goes.
//!
//! "Scroll down" used to move 5 lines (200 pixels): a third of a page, so the user said it again
//! and again. A scroll the user gave no amount for moves about 80 percent of the visible height of
//! the scroll area (a page with a little of the old page left for orientation). Words escalate it
//! ("more", "even more", "a lot"), soften it ("a little") and repeat it ("two times"). A count of
//! things ("pass two more posts", "skip three videos") moves by the height of one thing when the
//! list in view shows them, else by half a screen for each. An amount the user gave ("5 lines",
//! "300 pixels"), the ends of a page and a scroll aimed at a place are left as they are.
//!
//! The pure part is [`plan`]; the agent reads the geometry from the accessibility tree.

use super::*;
use nf_screen::Element;

/// Share of the visible height of one default scroll.
const PAGE_SHARE: f64 = 0.8;
/// Share of one scroll the user called small.
const LITTLE_SHARE: f64 = 0.3;
/// "More".
const MORE_SHARE: f64 = 1.2;
/// "Even more", "a lot".
const LOT_SHARE: f64 = 2.0;
/// Most screens one scroll may travel.
const MAX_SCREENS: f64 = 3.0;
/// Share of the visible height of one thing when the list shows none to measure.
const UNKNOWN_ITEM_SHARE: f64 = 0.5;
/// Most repeats of one scroll.
const MAX_REPEATS: usize = 10;

/// A scroll the planner or the rules gave with no amount of its own: lines (under 50) or the one
/// page step of the rules (600 pixels).
pub(crate) fn is_default_scroll(call: &ToolCall) -> bool {
    if call.name != "ui_scroll" {
        return false;
    }
    let a = &call.arguments;
    if ["x", "y", "ref", "dx"].iter().any(|k| a.get(*k).is_some()) {
        return false;
    }
    match a.get("dy").and_then(Value::as_i64) {
        Some(dy) => dy.abs() < 50 || dy.abs() == 600,
        None => false,
    }
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('\u{2019}', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// A count spoken or typed: "two", "3", "twice".
fn count_of(w: &str) -> Option<usize> {
    const NAMES: &[&str] = &[
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    ];
    if w == "twice" {
        return Some(2);
    }
    if w == "once" {
        return Some(1);
    }
    if let Some(i) = NAMES.iter().position(|n| *n == w) {
        return Some(i);
    }
    w.parse::<usize>().ok().filter(|n| *n <= 50)
}

const UNITS: &[&str] = &["line", "lines", "pixel", "pixels", "px", "notch", "notches"];
const THINGS: &[&str] = &[
    "post", "posts", "video", "videos", "reel", "reels", "short", "shorts", "item", "items", "row",
    "rows", "chat", "chats", "message", "messages", "email", "emails", "photo", "photos",
    "picture", "pictures", "tweet", "tweets", "result", "results", "story", "stories", "comment",
    "comments", "entry", "entries", "file", "files", "song", "songs", "card", "cards", "article",
    "articles",
];
const SCREENS: &[&str] = &["page", "pages", "screen", "screens"];

/// What the utterance asks of the scroll.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Plan {
    /// Pixels of one scroll, always positive; the sign is the call's.
    pub px: i64,
    /// How many times it is done.
    pub repeats: usize,
}

/// Pixels and repeats for a scroll the utterance gave no amount for. `view`: the visible height of
/// the scroll area; `item`: the height of one thing of the list in view, when it is measured.
/// `None` when the utterance names an amount of its own (leave the call alone).
pub(crate) fn plan(text: &str, view: i64, item: Option<i64>) -> Option<Plan> {
    let w = words(text);
    // The end of a page, or a named amount: not ours.
    let has = |s: &str| w.iter().any(|x| x == s);
    if has("top")
        || has("bottom")
        || has("end")
        || has("beginning")
        || has("start")
        || (has("all") && has("way"))
    {
        return None;
    }
    for (i, x) in w.iter().enumerate() {
        if UNITS.contains(&x.as_str()) && i > 0 && count_of(&w[i - 1]).is_some() {
            return None;
        }
    }
    // "scroll down 3": a bare number right after the direction is lines.
    for p in w.windows(2) {
        if matches!(p[0].as_str(), "up" | "down" | "left" | "right")
            && p[1].parse::<usize>().is_ok()
        {
            return None;
        }
    }
    let view = view.max(120) as f64;
    // "pass two more posts", "skip three videos", "two pages down".
    let mut n_things: Option<(usize, bool)> = None;
    for (i, x) in w.iter().enumerate() {
        let thing = THINGS.contains(&x.as_str());
        let screen = SCREENS.contains(&x.as_str());
        if !(thing || screen) {
            continue;
        }
        // the count sits right before the noun, or before "more"/"other"/"next"
        let mut j = i;
        while j > 0
            && matches!(
                w[j - 1].as_str(),
                "more" | "other" | "next" | "extra" | "further"
            )
        {
            j -= 1;
        }
        if j > 0 {
            if let Some(n) = count_of(&w[j - 1]) {
                n_things = Some((n.max(1), screen));
                break;
            }
        }
    }
    if let Some((n, screen)) = n_things {
        let one = if screen {
            PAGE_SHARE * view
        } else {
            match item {
                Some(h) => h as f64,
                None => UNKNOWN_ITEM_SHARE * view,
            }
        };
        let px = (one * n as f64).min(MAX_SCREENS * view);
        return Some(Plan {
            px: px.round().max(50.0) as i64,
            repeats: 1,
        });
    }
    // "two times", "twice", "3 times"
    let mut repeats = 1;
    for (i, x) in w.iter().enumerate() {
        if matches!(x.as_str(), "times" | "time") && i > 0 {
            if let Some(n) = count_of(&w[i - 1]) {
                repeats = n.clamp(1, MAX_REPEATS);
            }
        }
        if x == "twice" {
            repeats = 2;
        }
    }
    let little = ["little", "bit", "slightly", "tad", "small", "touch", "tiny"]
        .iter()
        .any(|s| has(s));
    let lot = has("lot") || has("lots") || has("far") || has("way") || has("much") || has("big");
    let more = has("more") || has("further") || has("keep") || has("another");
    let even = has("even") || lot;
    let share = if lot || (more && even) {
        LOT_SHARE
    } else if more && little {
        (PAGE_SHARE + LITTLE_SHARE) / 2.0
    } else if more {
        MORE_SHARE
    } else if little {
        LITTLE_SHARE
    } else {
        PAGE_SHARE
    };
    let px = (share * view).min(MAX_SCREENS * view);
    Some(Plan {
        px: px.round().max(50.0) as i64,
        repeats,
    })
}

/// The visible height of the scroll area and the height of one list item in it, from the
/// elements of the tree in view.
pub(crate) fn geometry(els: &[Element]) -> (Option<i64>, Option<i64>) {
    let area = |e: &&Element| {
        matches!(
            e.role.as_str(),
            "ScrollArea" | "WebArea" | "List" | "Table" | "Outline" | "TextArea" | "Collection"
        ) && e.frame.is_some_and(|f| f.2 > 100 && f.3 > 100)
    };
    let best = els
        .iter()
        .filter(area)
        .max_by_key(|e| e.frame.map_or(0, |f| f.2 * f.3));
    let window = els
        .iter()
        .filter(|e| e.role == "Window")
        .filter_map(|e| e.frame)
        .max_by_key(|f| f.2 * f.3);
    let view = best.and_then(|e| e.frame).or(window).map(|f| f.3);
    // Rows of the same height inside it: one item.
    let mut hs: Vec<i64> = els
        .iter()
        .filter(|e| matches!(e.role.as_str(), "Row" | "ListItem" | "Cell" | "Article"))
        .filter_map(|e| e.frame)
        .filter(|f| view.is_none_or(|v| f.3 >= 30 && f.3 * 2 <= v))
        .map(|f| f.3)
        .collect();
    hs.sort_unstable();
    let item = (hs.len() >= 3).then(|| hs[hs.len() / 2]);
    (view, item)
}

impl Agent {
    /// "Scroll the comments": the wheel over that part of the page, by most of what is in view of it.
    pub(super) async fn scroll_a_part(
        &self,
        text: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<ToolCall> {
        let before = self.previous_text();
        let r = nf_screen::region_scroll(text, before.as_deref())?;
        let els = self.fresh_screen(cancel, rep).await;
        let ((x, y), high) = nf_screen::region(&r.noun, &els)?;
        let little = words(text)
            .iter()
            .any(|w| matches!(w.as_str(), "little" | "bit" | "slightly"));
        let share = if little { LITTLE_SHARE } else { PAGE_SHARE };
        let px = ((high as f64) * share).round().max(80.0) as i64;
        rep.rules.push("own.scroll_part".into());
        Some(ToolCall::new(
            "ui_scroll",
            json!({ "x": x, "y": y, "dy": r.dir * px }),
        ))
    }

    /// Give every default scroll of `calls` its distance, and repeat it when asked.
    pub(super) async fn fit_scrolls(
        &self,
        request: &str,
        calls: &mut Vec<ToolCall>,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) {
        if !calls.iter().any(is_default_scroll) {
            return;
        }
        let mut els = self.px.last_elements();
        if geometry(&els).0.is_none() {
            if let Ok(o) = self
                .mcp
                .call_tool(
                    "ui_tree",
                    json!({"max_depth": 12, "max_nodes": 300}),
                    Self::call_opts(cancel, 3000),
                )
                .await
            {
                if o.ok {
                    els = nf_screen::parse_tree(
                        o.data.get("tree").and_then(Value::as_str).unwrap_or(""),
                    );
                }
            }
        }
        let (view, item) = geometry(&els);
        let at = nf_screen::side_point(request, &els);
        let Some(p) = plan(request, view.unwrap_or(700), item) else {
            return;
        };
        let single = calls.len() == 1;
        let mut out: Vec<ToolCall> = Vec::new();
        for c in calls.drain(..) {
            if !is_default_scroll(&c) {
                out.push(c);
                continue;
            }
            let dy = c.arguments.get("dy").and_then(Value::as_i64).unwrap_or(1);
            let signed = if dy < 0 { -p.px } else { p.px };
            let n = if single { p.repeats } else { 1 };
            for _ in 0..n {
                let mut args = json!({ "dy": signed });
                if let Some((x, y)) = at {
                    args["x"] = json!(x);
                    args["y"] = json!(y);
                }
                out.push(ToolCall::new("ui_scroll", args));
            }
        }
        rep.rules.push(format!(
            "scroll.fit:{}px x{} of {}px",
            p.px,
            p.repeats,
            view.unwrap_or(700)
        ));
        *calls = out;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(t: &str) -> Option<i64> {
        plan(t, 1000, None).map(|p| p.px)
    }

    #[test]
    fn the_default_is_most_of_the_visible_height() {
        for t in [
            "scroll down",
            "Pre scroll down.",
            "please scroll",
            "go down a page",
        ] {
            assert_eq!(px(t), Some(800), "{t}");
        }
        // another height, another distance
        assert_eq!(plan("scroll down", 500, None).map(|p| p.px), Some(400));
    }

    #[test]
    fn words_escalate_and_soften() {
        assert_eq!(px("scroll a little"), Some(300));
        assert_eq!(px("scroll down a bit"), Some(300));
        assert_eq!(px("scroll more"), Some(1200));
        assert_eq!(px("scroll down a bit more"), Some(550));
        assert_eq!(px("scroll even more"), Some(2000));
        assert_eq!(px("scroll down a lot"), Some(2000));
        assert_eq!(px("scroll way more"), Some(2000));
        // never more than three screens
        assert!(plan("scroll a lot", 1000, None).unwrap().px <= 3000);
    }

    #[test]
    fn a_count_of_times_repeats() {
        let p = plan("Scroll even more, go down two times", 1000, None).unwrap();
        assert_eq!((p.px, p.repeats), (2000, 2));
        let p = plan("scroll down three times", 1000, None).unwrap();
        assert_eq!((p.px, p.repeats), (800, 3));
        assert_eq!(plan("scroll twice", 1000, None).unwrap().repeats, 2);
        assert_eq!(
            plan("scroll 40 times", 1000, None).unwrap().repeats,
            MAX_REPEATS
        );
    }

    #[test]
    fn a_count_of_things_moves_by_their_height() {
        // the list shows its items: their height; else half a screen each
        let p = plan(
            "A scroll such that we just pass by two more posts.",
            1000,
            Some(320),
        )
        .unwrap();
        assert_eq!((p.px, p.repeats), (640, 1));
        let p = plan(
            "A scroll such that we just pass by two more posts.",
            1000,
            None,
        )
        .unwrap();
        assert_eq!(p.px, 1000);
        for (t, want) in [
            ("skip three videos", 1500),
            ("scroll past 2 chats", 1000),
            ("go down two pages", 1600),
            ("move down one email", 500),
        ] {
            assert_eq!(px(t), Some(want), "{t}");
        }
    }

    #[test]
    fn an_amount_the_user_gave_and_the_ends_are_left_alone() {
        for t in [
            "scroll down 5 lines",
            "scroll up 300 pixels",
            "scroll down 3",
            "scroll to the bottom",
            "go all the way down",
            "scroll to the top",
        ] {
            assert_eq!(plan(t, 1000, None), None, "{t}");
        }
    }

    #[test]
    fn only_a_scroll_with_no_place_and_no_amount_is_a_default() {
        let c = |a: Value| ToolCall::new("ui_scroll", a);
        assert!(is_default_scroll(&c(json!({"dy": 5}))));
        assert!(is_default_scroll(&c(json!({"dy": -5}))));
        assert!(is_default_scroll(&c(json!({"dy": 600}))));
        assert!(!is_default_scroll(&c(json!({"dy": 1500}))));
        assert!(!is_default_scroll(&c(json!({"dy": 5, "x": 1, "y": 2}))));
        assert!(!is_default_scroll(&c(json!({"dx": 5}))));
        assert!(!is_default_scroll(&ToolCall::new(
            "ui_key",
            json!({"chord": "a"})
        )));
    }

    #[test]
    fn geometry_reads_the_area_and_the_row_height() {
        let els = nf_screen::parse_tree(
            "e1 Window \"Feed\" @0,0,1200,900\n e2 ScrollArea \"\" @0,100,1200,800\n e3 Row \"a\" @0,100,1200,200\n e4 Row \"b\" @0,300,1200,200\n e5 Row \"c\" @0,500,1200,210\n e6 Row \"d\" @0,710,1200,190",
        );
        assert_eq!(geometry(&els), (Some(800), Some(200)));
        assert_eq!(geometry(&[]), (None, None));
    }
}
