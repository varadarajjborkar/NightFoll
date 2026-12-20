//! Whether a request points backwards, decided from its words alone (under a millisecond).
//!
//! Three cues open the history: a resume cue ("continue that", "back to the paper"), a time cue
//! ("the doc from this morning") and an unfilled slot (the verb needs a target the request does
//! not name: "open the paper", "send it to her"). A request that already names its target, a web
//! address or a file name ("open apple.com", "open budget.xlsx"), has no cue, so nothing is looked
//! up and nothing is injected.

use crate::clean::{names_target, tokens};

const DAY: i64 = 86_400;
const HOUR: i64 = 3_600;

/// A span of time the request refers to, unix seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeWindow {
    /// Start of the span.
    pub from: i64,
    /// End of the span.
    pub to: i64,
    /// What the user said, for the log.
    pub label: &'static str,
}

/// What the words of a request ask of the history.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cue {
    /// "continue", "back to", "where was I".
    pub resume: bool,
    /// "this morning", "yesterday", "two hours ago".
    pub time: Option<TimeWindow>,
    /// The verb needs a target the request does not name.
    pub slot: bool,
    /// The request names a web address or file: a fully specified target.
    pub specified: bool,
    /// Words that may name an app, site or document of the earlier task.
    pub terms: Vec<String>,
    /// Names of what the user called the thing ("paper", "spreadsheet") expanded to what such
    /// things look like in the diary (`pdf`, `arxiv`, `xlsx`).
    pub kinds: Vec<String>,
}

impl Cue {
    /// Whether the history should be consulted.
    pub fn any(&self) -> bool {
        !self.specified && (self.resume || self.time.is_some() || self.slot)
    }
}

const RESUME_PHRASES: &[&str] = &[
    " continue ",
    " pick up ",
    " carry on ",
    " where was i ",
    " where i left ",
    " left off ",
    " what i was ",
    " the one i was ",
    " that thing ",
    " get back to ",
    " go back to ",
];
const RESUME_WORD_NOT_AFTER: &[&str] = &["my", "the", "a", "your", "his", "her", "update"];
const BACK_TO_NOT: &[&str] = &[
    "previous",
    "last",
    "top",
    "start",
    "beginning",
    "home",
    "normal",
    "default",
    "sleep",
    "main",
    "bottom",
    "next",
    "page",
    "tab",
];
const VERBS: &[&str] = &[
    "open", "reopen", "show", "find", "get", "pull", "bring", "send", "share", "attach", "email",
    "forward", "read", "edit", "sign", "print", "finish", "submit", "upload", "review", "check",
    "update", "save", "write", "close", "resume", "look", "fetch", "load", "continue", "launch",
];
const DETERMINERS: &[&str] = &[
    "the", "that", "this", "my", "those", "these", "same", "last",
];
const ADJECTIVES: &[&str] = &[
    "other", "same", "last", "previous", "recent", "old", "new", "first", "second",
];
const PRONOUNS: &[&str] = &["it", "that", "this", "them", "those"];

/// A generic noun and what such a thing looks like in the diary.
const NOUNS: &[(&str, &[&str])] = &[
    ("paper", &["pdf", "arxiv", "paper", "scholar"]),
    ("papers", &["pdf", "arxiv", "paper", "scholar"]),
    (
        "article",
        &["article", "news", "medium", "blog", "wikipedia"],
    ),
    ("doc", &["doc", "docx", "docs", "pages", "pdf", "document"]),
    ("docs", &["doc", "docx", "docs", "pages", "pdf", "document"]),
    (
        "document",
        &["doc", "docx", "docs", "pages", "pdf", "document"],
    ),
    ("pdf", &["pdf"]),
    ("report", &["report", "doc", "docx", "pdf"]),
    (
        "spreadsheet",
        &["xls", "xlsx", "csv", "numbers", "sheets", "excel"],
    ),
    (
        "sheet",
        &["xls", "xlsx", "csv", "numbers", "sheets", "excel"],
    ),
    (
        "presentation",
        &["ppt", "pptx", "key", "keynote", "slides", "powerpoint"],
    ),
    (
        "slides",
        &["ppt", "pptx", "key", "keynote", "slides", "powerpoint"],
    ),
    (
        "deck",
        &["ppt", "pptx", "key", "keynote", "slides", "powerpoint"],
    ),
    ("code", &["xcode", "code", "vscode", "github", "gitlab"]),
    (
        "project",
        &["xcode", "code", "vscode", "github", "gitlab", "xcodeproj"],
    ),
    ("repo", &["github", "gitlab"]),
    ("email", &["mail", "gmail", "outlook"]),
    ("mail", &["mail", "gmail", "outlook"]),
    ("notes", &["notes"]),
    ("photo", &["photos", "png", "jpg", "jpeg", "preview"]),
    ("picture", &["photos", "png", "jpg", "jpeg", "preview"]),
    ("image", &["photos", "png", "jpg", "jpeg", "preview"]),
    ("file", &[]),
    ("folder", &["finder"]),
    ("page", &[]),
    ("site", &[]),
    ("website", &[]),
    ("tab", &[]),
    ("video", &["youtube", "vimeo"]),
    ("recipe", &["recipe"]),
    ("tutorial", &["tutorial"]),
    ("thread", &[]),
    (
        "conversation",
        &["slack", "messages", "whatsapp", "discord"],
    ),
    ("chat", &["slack", "messages", "whatsapp", "discord"]),
];

/// Words that are not names of anything.
const NOT_TERMS: &[&str] = &[
    "continue",
    "resume",
    "back",
    "open",
    "reopen",
    "show",
    "find",
    "get",
    "pull",
    "bring",
    "send",
    "share",
    "attach",
    "email",
    "forward",
    "read",
    "edit",
    "sign",
    "print",
    "finish",
    "submit",
    "upload",
    "review",
    "check",
    "update",
    "save",
    "write",
    "close",
    "look",
    "fetch",
    "load",
    "launch",
    "pick",
    "carry",
    "left",
    "off",
    "was",
    "reading",
    "working",
    "writing",
    "doing",
    "going",
    "using",
    "morning",
    "afternoon",
    "evening",
    "night",
    "today",
    "yesterday",
    "earlier",
    "ago",
    "while",
    "hour",
    "hours",
    "minute",
    "minutes",
    "week",
    "tonight",
    "thing",
    "one",
    "same",
    "last",
    "later",
    "again",
    "where",
    "left",
    "other",
    "day",
    "few",
    "couple",
    "before",
    "start",
    "started",
    "that",
    "this",
];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn start_of_day(ts: i64, off: i64) -> i64 {
    (ts + off).div_euclid(DAY) * DAY - off
}

fn word_num(w: &str) -> Option<i64> {
    match w {
        "a" | "an" | "one" => Some(1),
        "two" => Some(2),
        "three" => Some(3),
        "four" => Some(4),
        "five" => Some(5),
        "six" => Some(6),
        "seven" => Some(7),
        "eight" => Some(8),
        "ten" => Some(10),
        "couple" => Some(2),
        "few" => Some(3),
        _ => w.parse().ok(),
    }
}

fn time_cue(w: &[String], now: i64, off: i64) -> Option<TimeWindow> {
    let joined = format!(" {} ", w.join(" "));
    let has = |p: &str| joined.contains(p);
    let today = start_of_day(now, off);
    let part = |base: i64, label: &'static str| -> Option<TimeWindow> {
        let (a, b) = if has(" morning ") {
            (5, 12)
        } else if has(" afternoon ") {
            (12, 17)
        } else if has(" evening ") {
            (17, 23)
        } else {
            return None;
        };
        let to = (base + b * HOUR).min(now);
        (base + a * HOUR < to).then_some(TimeWindow {
            from: base + a * HOUR,
            to,
            label,
        })
    };
    if has(" last night ") {
        return Some(TimeWindow {
            from: today - 6 * HOUR,
            to: today + 5 * HOUR,
            label: "last night",
        });
    }
    if has(" yesterday ") {
        return Some(part(today - DAY, "yesterday").unwrap_or(TimeWindow {
            from: today - DAY,
            to: today,
            label: "yesterday",
        }));
    }
    if has(" this morning ") || has(" this afternoon ") || has(" this evening ") {
        return part(today, "today part");
    }
    if has(" the other day ") {
        return Some(TimeWindow {
            from: now - 5 * DAY,
            to: now - DAY,
            label: "the other day",
        });
    }
    if has(" last week ") {
        return Some(TimeWindow {
            from: today - 8 * DAY,
            to: today - DAY,
            label: "last week",
        });
    }
    // "two hours ago", "an hour ago", "a few minutes ago", "half an hour ago"
    if let Some(i) = w.iter().position(|x| x == "ago") {
        let unit = i.checked_sub(1).and_then(|j| w.get(j))?;
        let mult = if unit.starts_with("hour") {
            HOUR
        } else if unit.starts_with("minute") || unit == "min" || unit == "mins" {
            60
        } else if unit.starts_with("day") {
            DAY
        } else {
            return None;
        };
        let n = i
            .checked_sub(2)
            .and_then(|j| w.get(j))
            .and_then(|x| word_num(x))
            .unwrap_or(1);
        let centre = now - n * mult;
        let spread = (mult / 2).max(600);
        return Some(TimeWindow {
            from: centre - spread,
            to: (centre + spread).min(now),
            label: "n ago",
        });
    }
    if has(" a while ago ") || has(" a while back ") {
        return Some(TimeWindow {
            from: now - DAY,
            to: now - HOUR,
            label: "a while ago",
        });
    }
    if has(" earlier ") || has(" before lunch ") || has(" earlier today ") {
        let from = if now - today > 2 * HOUR {
            today
        } else {
            now - 12 * HOUR
        };
        return Some(TimeWindow {
            from,
            to: now - 600,
            label: "earlier",
        });
    }
    None
}

fn back_to(w: &[String]) -> bool {
    for i in 0..w.len().saturating_sub(1) {
        if w[i] == "back" && w[i + 1] == "to" {
            let next = w.get(i + 2).map(String::as_str);
            let next = if next == Some("the") {
                w.get(i + 3)
            } else {
                w.get(i + 2)
            };
            return next.is_some_and(|n| !BACK_TO_NOT.contains(&n.as_str()));
        }
    }
    false
}

fn resume_cue(w: &[String]) -> bool {
    let joined = format!(" {} ", w.join(" "));
    for p in RESUME_PHRASES {
        if p.trim() == "go back to" {
            continue;
        }
        if joined.contains(p) {
            if p.trim() == "continue" || p.trim() == "resume" {
                let word = p.trim();
                let idx = w.iter().position(|x| x == word);
                if idx.is_some_and(|i| i > 0 && RESUME_WORD_NOT_AFTER.contains(&w[i - 1].as_str()))
                {
                    continue;
                }
            }
            return true;
        }
    }
    back_to(w) || w.first().is_some_and(|f| f == "resume")
}

fn slot_cue(w: &[String]) -> bool {
    let Some(vi) = w.iter().position(|x| VERBS.contains(&x.as_str())) else {
        return false;
    };
    let after = &w[vi + 1..];
    let det = |i: usize| DETERMINERS.contains(&after[i].as_str());
    for (i, x) in after.iter().enumerate().take(6) {
        // "the Notes app" names an app, whatever the app is called.
        if after
            .get(i + 1)
            .is_some_and(|n| matches!(n.as_str(), "app" | "application" | "program"))
        {
            continue;
        }
        if NOUNS.iter().any(|(n, _)| n == x) {
            // "the paper", "that other doc": a generic noun with nothing that names it.
            if i >= 1 && det(i - 1)
                || i >= 2 && det(i - 2) && ADJECTIVES.contains(&after[i - 1].as_str())
            {
                return true;
            }
        }
    }
    after.iter().take(2).any(|x| PRONOUNS.contains(&x.as_str()))
}

/// Read the cues of `request`. `now` is unix seconds and `utc_offset_s` the local offset from
/// UTC, so "this morning" means the user's morning.
pub fn detect(request: &str, now: i64, utc_offset_s: i64) -> Cue {
    let specified = names_target(request);
    let w = words(request);
    let mut cue = Cue {
        specified,
        ..Cue::default()
    };
    if specified {
        return cue;
    }
    cue.resume = resume_cue(&w);
    cue.time = time_cue(&w, now, utc_offset_s);
    cue.slot = slot_cue(&w);
    for x in &w {
        if let Some((_, kinds)) = NOUNS.iter().find(|(n, _)| n == x) {
            for k in *kinds {
                if !cue.kinds.iter().any(|y| y == k) {
                    cue.kinds.push(k.to_string());
                }
            }
        }
    }
    cue.terms = tokens(request)
        .into_iter()
        .filter(|t| !NOT_TERMS.contains(&t.as_str()) && !NOUNS.iter().any(|(n, _)| n == t))
        .collect();
    cue
}

#[cfg(test)]
mod tests {
    use super::*;

    // Sunday 2026-12-20 15:00:00 UTC.
    const NOW: i64 = 1_797_778_800;

    fn cue(s: &str) -> Cue {
        detect(s, NOW, 0)
    }

    #[test]
    fn resume_cues() {
        for s in [
            "continue that",
            "continue what I was doing",
            "go back to the paper I was reading",
            "back to Chrome",
            "where was I",
            "pick up where I left off",
            "resume",
            "open that thing I was on",
        ] {
            assert!(cue(s).resume && cue(s).any(), "{s}");
        }
    }

    #[test]
    fn plain_requests_have_no_cue() {
        for s in [
            "open Chrome",
            "volume down",
            "turn the volume down 20%",
            "go back",
            "go back to the previous page",
            "go back to the top",
            "update my resume",
            "close that tab",
            "I ate an apple, please open Chrome",
            "open the Apple Music app",
        ] {
            let c = cue(s);
            assert!(!c.resume, "{s}");
            if !c.slot {
                assert!(!c.any(), "{s}");
            }
        }
    }

    #[test]
    fn named_targets_never_open_the_history() {
        for s in [
            "open apple.com",
            "open budget.xlsx",
            "continue reading arxiv.org",
            "open https://example.com/a",
        ] {
            let c = cue(s);
            assert!(c.specified && !c.any(), "{s}");
        }
    }

    #[test]
    fn time_cues_use_the_local_day() {
        let c = cue("open the doc from this morning");
        let t = c.time.unwrap();
        assert_eq!(t.from, NOW - 10 * HOUR);
        assert_eq!(t.to, NOW - 3 * HOUR);
        assert!(c.slot);
        // an offset of +5:30 moves the local midnight
        let c = detect("the doc from this morning", NOW, 19_800);
        // 20:30 local: the morning began 15.5 hours ago
        assert_eq!(c.time.unwrap().from, NOW - 15 * HOUR - 1_800);
        let y = cue("the file from yesterday").time.unwrap();
        assert_eq!((y.from, y.to), (NOW - 39 * HOUR, NOW - 15 * HOUR));
        let a = cue("that email from two hours ago").time.unwrap();
        assert!(a.from < NOW - 2 * HOUR && a.to > NOW - 2 * HOUR && a.to <= NOW);
        let e = cue("the page from earlier").time.unwrap();
        assert_eq!(e.from, NOW - 15 * HOUR);
        assert_eq!(e.to, NOW - 600);
    }

    #[test]
    fn slots_need_a_missing_target() {
        assert!(cue("open the paper").slot);
        assert!(cue("send it to her").slot);
        assert!(cue("ok let's sign it now").slot);
        assert!(!cue("open Chrome").slot);
        assert!(!cue("set the volume to 30").slot);
    }

    #[test]
    fn terms_and_kinds() {
        let c = cue("back to the paper I was reading");
        assert!(c.kinds.contains(&"arxiv".to_string()));
        assert!(c.terms.is_empty(), "{:?}", c.terms);
        let c = cue("go back to Chrome");
        assert_eq!(c.terms, vec!["chrome"]);
    }
}
