//! Comments on a phone: "open the comments", "read the top 3 comments", "what are people
//! saying", "close the comments". Pure logic over the accessibility tree: parse the request,
//! find the comment button, say whether a comments sheet is open and read the comments from it.
//! Nothing here types or posts: reading a comment never needs more than a tap on the button
//! that opens the sheet and, to close it, the back key.

use crate::tree::Element;
use std::collections::HashMap;

/// What the user asked to do with the comments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentsAction {
    /// Open the sheet.
    Open,
    /// Open it if needed and read the first `n` comments.
    Read {
        /// How many comments to read.
        n: usize,
    },
    /// Close the sheet.
    Close,
}

/// Default number of comments read out.
pub const DEFAULT_N: usize = 5;

const LEAD: &[&str] = &[
    "hey", "ok", "okay", "so", "please", "could", "can", "would", "you", "just", "also", "uh",
    "um", "now", "yo", "kindly", "oh", "well", "actually", "and", "then", "i", "want", "to",
    "wanna", "need",
];
const DROP: &[&str] = &[
    "the", "a", "an", "me", "my", "out", "aloud", "please", "all", "for", "to", "up", "of",
];
const COMMENT_WORDS: &[&str] = &[
    "comment",
    "comments",
    "commentary",
    "commenters",
    "commenter",
];
const SECTION: &[&str] = &[
    "section", "sheet", "panel", "box", "tray", "drawer", "window", "list", "thread", "button",
    "icon", "bubble", "area",
];
const WHERE_NOUNS: &[&str] = &[
    "short", "shorts", "reel", "reels", "video", "videos", "post", "clip", "it", "one", "this",
    "that", "screen", "page", "here",
];
const SAYERS: &[&str] = &[
    "people",
    "they",
    "everyone",
    "everybody",
    "folks",
    "viewers",
    "others",
    "users",
    "commenters",
    "comments",
    "comment",
    "public",
];

fn tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn number(w: &str) -> Option<usize> {
    if let Ok(n) = w.parse::<usize>() {
        return (1..=20).contains(&n).then_some(n);
    }
    Some(match w {
        "one" | "a" => 1,
        "two" | "couple" => 2,
        "three" => 3,
        "four" => 4,
        "five" => 5,
        "six" => 6,
        "seven" => 7,
        "eight" => 8,
        "nine" => 9,
        "ten" => 10,
        _ => return None,
    })
}

/// Parse a comments request. `None` for anything else, in particular for writing one ("comment
/// nice video", "post a comment"): that is a send and never a comments request.
pub fn parse_comments(text: &str) -> Option<CommentsAction> {
    let mut t = tokens(text);
    if t.len() > 16 {
        return None;
    }
    let mut i = 0;
    while i < t.len() && LEAD.contains(&t[i].as_str()) && !is_verb(&t[i]) {
        i += 1;
    }
    // "I want to like ..." must not eat "like" when it is the verb: LEAD stops at verbs
    t.drain(..i);
    // a trailing "on this video" / "of this short" says where, not what
    while t.last().is_some_and(|w| WHERE_NOUNS.contains(&w.as_str())) {
        t.pop();
        while t.last().is_some_and(|w| {
            matches!(
                w.as_str(),
                "on" | "of" | "for" | "under" | "in" | "from" | "this" | "the" | "that" | "about"
            )
        }) {
            t.pop();
        }
    }
    let core: Vec<&str> = t
        .iter()
        .map(String::as_str)
        .filter(|w| !DROP.contains(w))
        .collect();
    let first = *core.first()?;
    let has_comment = core.iter().any(|w| COMMENT_WORDS.contains(w));
    // "what are people saying", "what do the comments say", "tell me what people think"
    if let Some(at) = core.iter().position(|w| *w == "what" || *w == "whats") {
        let tail = &core[at..];
        let says = tail.iter().any(|w| {
            matches!(
                *w,
                "saying"
                    | "say"
                    | "says"
                    | "think"
                    | "thinking"
                    | "writing"
                    | "commenting"
                    | "written"
            )
        });
        let who = tail.iter().any(|w| SAYERS.contains(w));
        if says
            && who
            && core[..at].iter().all(|w| {
                matches!(
                    *w,
                    "tell" | "show" | "see" | "read" | "check" | "find" | "out" | "know"
                )
            })
        {
            return Some(CommentsAction::Read { n: DEFAULT_N });
        }
    }
    if !has_comment || core.len() > 9 {
        return None;
    }
    // everything but the comment word and the section word must be a known modifier
    let rank = core.iter().position(|w| {
        matches!(
            *w,
            "top" | "first" | "best" | "latest" | "newest" | "recent" | "popular" | "main"
        )
    });
    let count = core
        .iter()
        .enumerate()
        .find_map(|(k, w)| {
            let next = core.get(k + 1);
            number(w).filter(|_| {
                next.is_some_and(|n| COMMENT_WORDS.contains(n))
                    || (k > 0 && matches!(core[k - 1], "top" | "first"))
            })
        })
        .filter(|_| first != "comment");
    let singular_top = rank.is_some() && core.contains(&"comment") && !core.contains(&"comments");
    let n = count.unwrap_or(if singular_top { 1 } else { DEFAULT_N });
    let ranked = rank.is_some() || count.is_some();
    match first {
        "read" | "check" | "hear" | "summarise" | "summarize" => Some(CommentsAction::Read { n }),
        "close" | "hide" | "dismiss" | "exit" | "shut" | "collapse" => {
            if core
                .iter()
                .filter(|w| !COMMENT_WORDS.contains(w) && !SECTION.contains(w))
                .count()
                <= 1
            {
                Some(CommentsAction::Close)
            } else {
                None
            }
        }
        "open" | "show" | "view" | "see" | "display" | "expand" | "go" | "pull" | "bring"
        | "tap" | "click" | "press" | "look" | "scroll" | "get" => {
            if first == "scroll" {
                return None;
            }
            if ranked {
                Some(CommentsAction::Read { n })
            } else {
                Some(CommentsAction::Open)
            }
        }
        // "top comment", "the comments" alone
        "top" | "first" | "best" | "comments" | "comment" if core.len() <= 3 && ranked => {
            Some(CommentsAction::Read { n })
        }
        _ => None,
    }
}

fn is_verb(w: &str) -> bool {
    matches!(
        w,
        "read"
            | "open"
            | "show"
            | "view"
            | "see"
            | "close"
            | "check"
            | "hide"
            | "dismiss"
            | "go"
            | "look"
            | "tap"
            | "click"
            | "press"
            | "get"
    )
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}

fn is_input(e: &Element) -> bool {
    e.is_text_input() || e.role == "SecureTextField"
}

fn adds_comment(s: &str) -> bool {
    let l = lower(s);
    // YouTube's add field is just "Comment..." (with the ellipsis character or three dots)
    if matches!(l.trim(), "comment\u{2026}" | "comment..." | "comment") {
        return true;
    }
    [
        "add a comment",
        "add comment",
        "add a public comment",
        "write a comment",
        "leave a comment",
        "comment as",
        "add a reply",
    ]
    .iter()
    .any(|p| l.contains(p))
}

/// A sheet title: "Comments", "Comments (3)", "Comments, 992" and YouTube's "Comments. 992".
fn is_title(e: &Element) -> bool {
    let l = lower(e.label.trim());
    matches!(e.role.as_str(), "StaticText" | "Heading" | "Group")
        && (l == "comments"
            || ["comments ", "comments,", "comments."]
                .iter()
                .any(|p| l.starts_with(p)))
}

/// Labels only a comments sheet has: the like, dislike and sort controls of its comments.
fn is_sheet_control(label: &str) -> bool {
    let l = lower(label);
    [
        "like this comment",
        "dislike this comment",
        "like this reply",
        "dislike this reply",
        "sort comments",
    ]
    .iter()
    .any(|p| l.starts_with(p))
}

/// Whether a comments sheet is open: its "Comments" title, the field that adds one, or the
/// like and sort controls only comments have (a sheet whose title scrolled out of the tree).
pub fn sheet_open(els: &[Element]) -> bool {
    els.iter().any(|e| {
        if !e.enabled {
            return false;
        }
        let field = is_input(e) && (adds_comment(&e.label) || adds_comment(&e.value));
        is_title(e) || field || is_sheet_control(&e.label)
    })
}

/// What stands at a screen point that a tap there must not touch: a like, dislike, reply, menu,
/// sort, close or add-a-comment control, or any other labelled control that is not a comments
/// button. `None` when the point is on nothing labelled (a playing Short hides its buttons from
/// the tree, so a point on nothing is the normal case) or on a control about comments.
pub fn unsafe_spot(els: &[Element], x: f64, y: f64) -> Option<String> {
    els.iter()
        .filter(|e| {
            e.frame.is_some_and(|f| {
                let (fx, fy, fw, fh) = (f.0 as f64, f.1 as f64, f.2 as f64, f.3 as f64);
                x >= fx && x <= fx + fw && y >= fy && y <= fy + fh
            }) && !e.label.trim().is_empty()
                && matches!(
                    e.role.as_str(),
                    "Button" | "Row" | "Link" | "TextField" | "SecureTextField" | "Switch"
                )
        })
        // the smallest control under the point is the one a tap lands on
        .min_by_key(|e| e.frame.map_or(i64::MAX, |f| f.2 * f.3))
        .filter(|e| !is_comment_button_label(&e.label))
        .map(|e| e.label.clone())
}

/// Words that make a label about something else than opening the comments.
const NOT_THE_BUTTON: &[&str] = &[
    "add",
    "write",
    "leave",
    "post",
    "reply",
    "replies",
    "hide",
    "close",
    "no comments",
    "turn off",
    "turned off",
    "disabled",
    "like this",
    "dislike",
    "this comment",
    "this reply",
    "sort",
    "action menu",
    "comment\u{2026}",
    "comment...",
];

/// Whether a label is that of the control that opens the comments ("Comments", "View 2.3K
/// comments", "Comment") and of nothing else on the sheet or beside it.
fn is_comment_button_label(label: &str) -> bool {
    let l = lower(label);
    l.contains("comment") && !NOT_THE_BUTTON.iter().any(|b| l.contains(b))
}

/// The ref of the button that opens the comments of the Short, Reel or video in view.
pub fn find_comment_button(els: &[Element], screen: (i64, i64)) -> Option<String> {
    let mid = screen.1 / 2;
    els.iter()
        .filter(|e| {
            e.enabled
                && matches!(
                    e.role.as_str(),
                    "Button" | "Image" | "ToolbarButton" | "Link" | "Group" | "Row"
                )
                && is_comment_button_label(&e.label)
                && !is_title(e)
                && e.frame.is_some_and(|f| {
                    f.2 >= 8 && f.3 >= 8 && !crate::phone_tap::in_system_bar(f, screen)
                })
        })
        .min_by_key(|e| {
            let f = e.frame.unwrap_or((0, 0, 0, 0));
            ((f.1 + f.3 / 2 - mid).abs(), e.label.chars().count() as i64)
        })
        .map(|e| e.r#ref.clone())
}

/// One comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    /// The name or handle, without a leading `@` (empty when the app shows none).
    pub author: String,
    /// What was written.
    pub text: String,
}

fn is_time_ago(l: &str) -> bool {
    let l = l
        .trim()
        .trim_start_matches(['\u{b7}', '\u{2022}', '-', ' ']);
    if l.ends_with(" ago") || l == "just now" || l == "yesterday" || l == "now" {
        return true;
    }
    let digits = l.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return false;
    }
    let unit = l[digits..].trim();
    matches!(
        unit,
        "s" | "m"
            | "h"
            | "d"
            | "w"
            | "y"
            | "mo"
            | "sec"
            | "secs"
            | "min"
            | "mins"
            | "hr"
            | "hrs"
            | "hour"
            | "hours"
            | "day"
            | "days"
            | "week"
            | "weeks"
            | "month"
            | "months"
            | "year"
            | "years"
    )
}

fn is_count(l: &str) -> bool {
    let t = l.trim().replace([',', '.'], "");
    let t = t.trim_end_matches(['k', 'm', 'b']);
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit())
}

/// Labels that are chrome around a comment, not a comment.
fn is_meta(l: &str) -> bool {
    let l = lower(l);
    let l = l
        .trim()
        .trim_matches(['(', ')', '\u{b7}', '\u{2022}', '.', ' ']);
    if l.is_empty() || is_time_ago(l) || is_count(l) {
        return true;
    }
    const EXACT: &[&str] = &[
        "reply",
        "replies",
        "like",
        "liked",
        "dislike",
        "share",
        "more",
        "translate",
        "see translation",
        "read more",
        "show more",
        "edited",
        "top",
        "newest",
        "newest first",
        "top comments",
        "comments",
        "comment",
        "comment\u{2026}",
        "comment...",
        "sort by",
        "sort comments",
        "pinned",
        "pinned comment",
        "top comment",
        "creator",
        "verified",
        "close",
        "back",
        "send",
        "post",
        "cancel",
        "ok",
        "report",
        "copy",
        "delete",
        "options",
        "menu",
        "more options",
        "emoji",
        "gif",
        "heart",
        "hearted",
        "author",
        "fan",
        "follow",
        "following",
        "unfollow",
        "subscribe",
        "subscribed",
        "member",
        "creator heart",
    ];
    if EXACT.contains(&l) {
        return true;
    }
    const PREFIX: &[&str] = &[
        "view ",
        "hide ",
        "show ",
        "see ",
        "reply to",
        "like this ",
        "dislike",
        "action menu",
        "drag handle",
        "pinned by",
        "hearted by",
        "liked by",
        "sort",
        "add a ",
        "add comment",
        "write a ",
        "leave a ",
        "comment as",
        "more replies",
        "load more",
        "no comments",
        "comments are",
        "comments turned",
    ];
    if PREFIX.iter().any(|p| l.starts_with(p)) {
        return true;
    }
    (l.ends_with(" replies")
        || l.ends_with(" reply")
        || l.ends_with(" likes")
        || l.ends_with(" like"))
        && l.split_whitespace().count() <= 4
}

fn is_cta(l: &str) -> bool {
    matches!(
        lower(l).trim(),
        "shop now"
            | "learn more"
            | "install"
            | "download"
            | "sign up"
            | "book now"
            | "get offer"
            | "apply now"
            | "visit site"
            | "visit website"
            | "watch more"
            | "order now"
            | "get quote"
            | "contact us"
            | "why this ad"
            | "ad"
            | "ads"
            | "sponsored"
            | "promoted"
            | "advertisement"
    ) || lower(l).starts_with("sponsored")
        || lower(l).starts_with("ad \u{b7}")
}

fn is_pin(l: &str) -> bool {
    let l = lower(l);
    l.starts_with("pinned by")
        || l == "pinned"
        || l == "pinned comment"
        || l.starts_with("pinned \u{b7}")
}

fn is_author(l: &str) -> bool {
    let l = l.trim();
    if l.starts_with('@') {
        return l.len() > 1 && l.split_whitespace().count() == 1;
    }
    let n = l.chars().count();
    (2..=30).contains(&n)
        && !l.contains(char::is_whitespace)
        && l.chars()
            .all(|c| c.is_alphanumeric() || c == '.' || c == '_')
        && (l.contains('.') || l.contains('_') || l.chars().any(|c| c.is_ascii_digit()))
        && !is_count(l)
}

/// `@handle \u{b7} 2 days ago` (or with a bullet): the handle and what follows it.
fn handle_and_age(l: &str) -> Option<(&str, &str)> {
    if !l.starts_with('@') {
        return None;
    }
    let (a, rest) = l
        .split_once(" \u{b7} ")
        .or_else(|| l.split_once(" \u{2022} "))?;
    (is_author(a.trim())).then_some((a.trim(), rest.trim()))
}

fn clean_author(a: &str) -> String {
    a.trim().trim_start_matches('@').trim().to_string()
}

/// A label that holds a whole comment: `author | text | 2d | Reply` or `@author, 2 days ago, text`.
fn whole_comment(label: &str) -> Option<Comment> {
    if label.contains(" | ") {
        let parts: Vec<&str> = label.split(" | ").map(str::trim).collect();
        if is_author(parts[0]) {
            let body: Vec<&str> = parts[1..]
                .iter()
                .copied()
                .filter(|p| !is_meta(p) && !is_pin(p) && !is_cta(p))
                .collect();
            if !body.is_empty() {
                return Some(Comment {
                    author: clean_author(parts[0]),
                    text: body.join(" "),
                });
            }
        }
    } else if label.starts_with('@') && label.contains(", ") {
        let (a, rest) = label.split_once(", ")?;
        if is_author(a) {
            let body: Vec<&str> = rest
                .split(", ")
                .map(str::trim)
                .filter(|p| !is_meta(p))
                .collect();
            if !body.is_empty() {
                return Some(Comment {
                    author: clean_author(a),
                    text: body.join(", "),
                });
            }
        }
    }
    None
}

/// Read the comments off a sheet in tree order. `full` holds the whole text of labels the tree
/// cut short (ref to text). Ads, pinned notes, counts, times and buttons are skipped; the
/// comment that was pinned stays.
pub fn read_comments(els: &[Element], full: &HashMap<String, String>) -> Vec<Comment> {
    let start = els.iter().position(is_title).map_or(0, |i| i + 1);
    let texts: Vec<(&Element, String)> = els[start..]
        .iter()
        .filter(|e| e.enabled && !is_input(e))
        .filter_map(|e| {
            let t = full
                .get(&e.r#ref)
                .cloned()
                .unwrap_or_else(|| e.label.clone());
            let t = t.trim().to_string();
            (!t.is_empty()).then_some((e, t))
        })
        .collect();
    let structured = texts
        .iter()
        .any(|(_, t)| is_author(t) || whole_comment(t).is_some() || handle_and_age(t).is_some());
    let mut out: Vec<Comment> = Vec::new();
    let mut author: Option<String> = None;
    let mut in_ad = false;
    for (e, t) in &texts {
        if is_cta(t) {
            in_ad = true;
            continue;
        }
        if let Some(c) = whole_comment(t) {
            if !in_ad {
                out.push(c);
            }
            author = None;
            continue;
        }
        // an aggregate row of a handle and the controls under it, with no text: the handle only
        if t.contains(" | ") && !is_pin(t) {
            if let Some(first) = t.split(" | ").next().filter(|f| is_author(f)) {
                author = Some(clean_author(first));
                in_ad = false;
                continue;
            }
        }
        // "@rahul_k \u{b7} 2 days ago" in one label: the handle, then the age
        if let Some((a, rest)) = handle_and_age(t) {
            author = Some(clean_author(a));
            in_ad = false;
            if !is_meta(rest) && !rest.is_empty() {
                out.push(Comment {
                    author: clean_author(a),
                    text: rest.to_string(),
                });
                author = None;
            }
            continue;
        }
        if is_pin(t) || is_meta(t) {
            continue;
        }
        if structured {
            if is_author(t) {
                author = Some(clean_author(t));
                in_ad = false;
                continue;
            }
            if in_ad {
                continue;
            }
            if e.role == "Button" {
                // a control (the player's buttons behind the sheet), not a comment
                continue;
            }
            if let Some(a) = author.take() {
                out.push(Comment {
                    author: a,
                    text: t.clone(),
                });
            }
            // anything else between comments (a reply preview, a caption) is not a comment
        } else if !in_ad && e.role != "Button" {
            out.push(Comment {
                author: String::new(),
                text: t.clone(),
            });
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|c| seen.insert((c.author.clone(), c.text.clone())));
    out
}

fn clip_words(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n {
        return s;
    }
    let cut: String = s.chars().take(n).collect();
    let cut = cut
        .rsplit_once(' ')
        .map_or(cut.as_str(), |(a, _)| a)
        .to_string();
    format!("{cut}...")
}

/// The comments as a short spoken text: a lead-in, then "name says: text" per comment.
pub fn spoken(comments: &[Comment], n: usize) -> String {
    let list: Vec<&Comment> = comments.iter().take(n.max(1)).collect();
    if list.is_empty() {
        return "I could not read any comments.".into();
    }
    let say = |c: &Comment| {
        let mut t = clip_words(&c.text, 220);
        if !t.ends_with(['.', '!', '?']) {
            t.push('.');
        }
        if c.author.is_empty() {
            t
        } else {
            format!("{} says: {t}", c.author)
        }
    };
    if list.len() == 1 {
        return format!("The top comment. {}", say(list[0]));
    }
    let body: Vec<String> = list
        .iter()
        .enumerate()
        .map(|(i, c)| format!("{}. {}", i + 1, say(c)))
        .collect();
    format!("The top {} comments. {}", list.len(), body.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::parse_tree;

    fn act(t: &str) -> Option<CommentsAction> {
        parse_comments(t)
    }

    #[test]
    fn the_utterances_that_open_read_and_close() {
        for t in [
            "open the comments",
            "open comments",
            "show me the comments",
            "show the comments on this short",
            "view the comments",
            "tap the comments button",
            "pull up the comments",
            "bring up the comments",
            "could you please open the comment section",
            "go to the comments",
        ] {
            assert_eq!(act(t), Some(CommentsAction::Open), "{t}");
        }
        for t in [
            "read the comments",
            "read me the comments",
            "read out the comments on this reel",
            "check the comments",
            "what are people saying",
            "what are people saying about this video",
            "what are they saying",
            "what do the comments say",
            "tell me what people are saying",
            "what is everyone saying",
        ] {
            assert_eq!(act(t), Some(CommentsAction::Read { n: DEFAULT_N }), "{t}");
        }
        assert_eq!(
            act("read the top comment"),
            Some(CommentsAction::Read { n: 1 })
        );
        assert_eq!(
            act("read the top 3 comments"),
            Some(CommentsAction::Read { n: 3 })
        );
        assert_eq!(
            act("read me the first two comments"),
            Some(CommentsAction::Read { n: 2 })
        );
        assert_eq!(
            act("show me the top comments"),
            Some(CommentsAction::Read { n: 5 })
        );
        for t in [
            "close the comments",
            "close comments",
            "hide the comments",
            "dismiss the comment section",
            "please close the comments on this short",
        ] {
            assert_eq!(act(t), Some(CommentsAction::Close), "{t}");
        }
    }

    #[test]
    fn writing_a_comment_is_never_a_comments_request() {
        for t in [
            "comment nice video",
            "post a comment saying nice",
            "add a comment",
            "write a comment that this is great",
            "reply to the top comment",
            "like the top comment",
            "next short",
            "open youtube",
            "scroll the comments",
        ] {
            assert_eq!(act(t), None, "{t}");
        }
    }

    fn sheet() -> Vec<Element> {
        parse_tree(
            "e1 Button \"Comment\" @920,1400,120,120\n\
             e2 StaticText \"Comments\" @60,920,540,70\n\
             e3 Button \"Close\" @940,920,100,80\n\
             e4 TextField @60,1010,960,100 =\"Add a comment...\"\n\
             e5 StaticText \"Pinned by @travel.with.asha\" @140,1240,840,60\n\
             e6 StaticText \"@rahul_k\" @140,1300,840,60\n\
             e7 StaticText \"2 days ago\" @140,1360,840,60\n\
             e8 StaticText \"This one made my whole week\" @140,1420,840,60\n\
             e9 Button \"Reply\" @140,1490,160,60\n\
             e10 StaticText \"Sponsored\" @140,1600,840,50\n\
             e11 StaticText \"Fast shoes for slow days\" @140,1650,840,60\n\
             e12 Button \"Shop now\" @140,1720,260,70\n\
             e13 StaticText \"@priya.n\" @140,1830,840,60\n\
             e14 StaticText \"1 day ago\" @140,1890,840,60\n\
             e15 StaticText \"Which lake is this? I need to go there this summer with my whole fam...\" @140,1950,840,60\n\
             e16 Button \"View 3 replies\" @140,2010,300,60\n\
             e17 StaticText \"@dev_m\" @140,2130,840,60\n\
             e18 StaticText \"first\" @140,2250,840,60",
        )
    }

    #[test]
    fn a_sheet_is_recognised_and_a_feed_is_not() {
        assert!(sheet_open(&sheet()));
        let feed =
            parse_tree("e1 Button \"Like\" @0,0,100,100\ne2 Button \"Comment\" @0,200,100,100");
        assert!(!sheet_open(&feed));
        let reels = parse_tree("e1 Button \"View 342 comments\" @900,1400,120,120");
        assert!(!sheet_open(&reels));
    }

    #[test]
    fn comments_are_read_with_authors_and_without_ads_pins_and_chrome() {
        let mut full = HashMap::new();
        full.insert(
            "e15".to_string(),
            "Which lake is this? I need to go there this summer with my whole family and a very long list of snacks".to_string(),
        );
        let c = read_comments(&sheet(), &full);
        assert_eq!(c.len(), 3, "{c:?}");
        assert_eq!(
            c[0],
            Comment {
                author: "rahul_k".into(),
                text: "This one made my whole week".into()
            }
        );
        assert_eq!(c[1].author, "priya.n");
        assert!(c[1].text.ends_with("list of snacks"), "{}", c[1].text);
        assert_eq!(
            c[2],
            Comment {
                author: "dev_m".into(),
                text: "first".into()
            }
        );
        let say = spoken(&c, 2);
        assert!(
            say.starts_with("The top 2 comments. 1. rahul_k says: This one made my whole week."),
            "{say}"
        );
        assert!(!say.contains("dev_m"));
        assert_eq!(
            spoken(&c, 1),
            "The top comment. rahul_k says: This one made my whole week."
        );
        assert_eq!(spoken(&[], 3), "I could not read any comments.");
    }

    #[test]
    fn rows_that_hold_a_whole_comment_are_read() {
        let els = parse_tree(
            "e1 StaticText \"Comments\" @0,0,100,40\n\
             e2 Row \"rahul_k | Love this! | 2d | Reply\" @0,100,1080,100\n\
             e3 Row \"@priya.n, 1 day ago, Which lake is this\" @0,200,1080,100\n\
             e4 Row \"travel.with.asha | Pinned | Thanks all | 3d\" @0,300,1080,100",
        );
        let c = read_comments(&els, &HashMap::new());
        assert_eq!(c.len(), 3, "{c:?}");
        assert_eq!(c[0].text, "Love this!");
        assert_eq!(c[1].text, "Which lake is this");
        assert_eq!(c[2].text, "Thanks all");
    }

    #[test]
    fn a_handle_and_its_age_in_one_label() {
        let els = parse_tree(
            "e1 StaticText \"Comments\" @0,0,100,40\n\
             e2 StaticText \"@rahul_k \u{b7} 2 days ago\" @0,100,1080,60\n\
             e3 StaticText \"Love this one\" @0,160,1080,60\n\
             e4 StaticText \"@priya.n \u{b7} 1 day ago\" @0,300,1080,60\n\
             e5 StaticText \"Which lake?\" @0,360,1080,60",
        );
        let c = read_comments(&els, &HashMap::new());
        assert_eq!(c.len(), 2, "{c:?}");
        assert_eq!(
            (c[1].author.as_str(), c[1].text.as_str()),
            ("priya.n", "Which lake?")
        );
    }

    #[test]
    fn the_comment_button_is_found_and_the_add_field_is_not() {
        let els = parse_tree(
            "e1 Button \"Like\" @920,1180,120,120\n\
             e2 Button \"Add a comment\" @0,2200,900,100\n\
             e3 Button \"View 342 comments\" @920,1400,120,120\n\
             e4 Button \"Comment\" @920,30,120,60",
        );
        assert_eq!(find_comment_button(&els, (1080, 2400)), Some("e3".into()));
        assert_eq!(find_comment_button(&els[..2], (1080, 2400)), None);
    }

    // ---- real YouTube trees (anonymised, rendered by the executor: exec/android/tests/real_trees.rs)

    fn real_sheet() -> Vec<Element> {
        parse_tree(include_str!(
            "../../../../exec/android/tests/fixtures/yt_comments_open.tree"
        ))
    }

    fn real_no_sheet() -> Vec<Element> {
        parse_tree(include_str!(
            "../../../../exec/android/tests/fixtures/yt_watch_no_sheet.tree"
        ))
    }

    #[test]
    fn the_real_youtube_sheet_is_recognised_and_the_page_without_it_is_not() {
        assert!(sheet_open(&real_sheet()));
        assert!(!sheet_open(&real_no_sheet()));
    }

    #[test]
    fn the_sheet_is_recognised_without_its_title() {
        // the title scrolled away or the tree was cut: the like and sort controls say enough
        let els: Vec<Element> = real_sheet()
            .into_iter()
            .filter(|e| !e.label.starts_with("Comment") && e.role != "TextField")
            .collect();
        assert!(!els.iter().any(is_title));
        assert!(sheet_open(&els));
        // the add field alone ("Comment..." is the whole placeholder on YouTube)
        assert!(sheet_open(&parse_tree(
            "e1 TextField =\"Comment\u{2026}\" @68,2151,946,94"
        )));
    }

    #[test]
    fn the_title_forms_of_real_apps() {
        for t in [
            "Comments",
            "Comments. 992",
            "Comments, 992",
            "Comments (992)",
        ] {
            let els = parse_tree(&format!("e1 Group \"{t}\" @0,715,945,136"));
            assert!(sheet_open(&els), "{t}");
        }
        assert!(!sheet_open(&parse_tree(
            "e1 Group \"Commentary\" @0,715,945,136"
        )));
    }

    #[test]
    fn no_control_of_the_real_sheet_is_the_comments_button() {
        // the reply icon of a comment was tapped as "the comments button" on the real phone
        assert_eq!(find_comment_button(&real_sheet(), (1080, 2408)), None);
        assert_eq!(find_comment_button(&real_no_sheet(), (1080, 2408)), None);
        for l in [
            "Like this comment along with 2.3K other people",
            "Dislike this comment",
            "Reply",
            "Action menu",
            "Sort comments",
            "Comment\u{2026}",
        ] {
            let els = parse_tree(&format!("e1 Button \"{l}\" @900,1400,120,120"));
            assert_eq!(find_comment_button(&els, (1080, 2408)), None, "{l}");
        }
        let ok = parse_tree("e1 Button \"View 2.3K comments\" @900,1400,120,120");
        assert_eq!(find_comment_button(&ok, (1080, 2408)), Some("e1".into()));
    }

    #[test]
    fn a_tap_on_a_reply_like_or_menu_control_is_refused() {
        let els = real_sheet();
        // (458,1133) is the Reply icon of the first comment: where the real phone was tapped
        for (x, y) in [
            (458.0, 1133.0),
            (158.0, 1135.0),
            (315.0, 1135.0),
            (1010.0, 920.0),
            (500.0, 2200.0),
        ] {
            assert!(unsafe_spot(&els, x, y).is_some(), "({x},{y})");
        }
        // nothing labelled there: a playing Short hides its buttons
        assert_eq!(unsafe_spot(&real_no_sheet(), 990.0, 1333.0), None);
        // a comments button is the thing to tap
        let b = parse_tree("e1 Button \"Comments. 2.3K\" @900,1400,120,120");
        assert_eq!(unsafe_spot(&b, 960.0, 1460.0), None);
        // another labelled control is not
        assert_eq!(
            unsafe_spot(&real_no_sheet(), 540.0, 1100.0),
            Some("Pause video".into())
        );
    }

    #[test]
    fn the_real_sheet_gives_no_invented_comments() {
        // YouTube draws the comment text itself: the tree has handles, counts and controls only
        let c = read_comments(&real_sheet(), &HashMap::new());
        assert!(c.is_empty(), "{c:?}");
    }
}
