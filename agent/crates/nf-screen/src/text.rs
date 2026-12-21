//! Small text tests the affordance classifier and the bubble parser share: times, dates,
//! delivery marks, emoji names.

const WEEKDAYS: &[&str] = &[
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "mon",
    "tue",
    "tues",
    "wed",
    "thu",
    "thur",
    "thurs",
    "fri",
    "sat",
    "sun",
];

const MONTHS: &[&str] = &[
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
    "jan",
    "feb",
    "mar",
    "apr",
    "jun",
    "jul",
    "aug",
    "sep",
    "sept",
    "oct",
    "nov",
    "dec",
];

fn trim_punct(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || ".,;:!()[]".contains(c))
}

/// "10:42", "10:42 AM", "9.05pm", "9 pm".
fn clock(s: &str) -> bool {
    let t = s.replace(' ', "");
    let (num, suffix) = match t.find(|c: char| c.is_alphabetic()) {
        Some(i) => (&t[..i], &t[i..]),
        None => (t.as_str(), ""),
    };
    if !matches!(suffix, "" | "am" | "pm" | "a.m." | "p.m.") {
        return false;
    }
    let parts: Vec<&str> = num.split([':', '.']).collect();
    let digits = |p: &str, n: std::ops::RangeInclusive<usize>| {
        n.contains(&p.len()) && p.chars().all(|c| c.is_ascii_digit())
    };
    match parts.as_slice() {
        [h, m] => digits(h, 1..=2) && digits(m, 2..=2),
        [h] => digits(h, 1..=2) && !suffix.is_empty(),
        _ => false,
    }
}

/// Whether a label segment is a time or a day marker: "10:42 AM", "Yesterday", "Mon",
/// "12/10/26", "Dec 12", "5m", "just now".
pub(crate) fn is_time(seg: &str) -> bool {
    let l = seg.to_lowercase();
    let l = trim_punct(&l);
    if l.is_empty() || l.chars().count() > 24 {
        return false;
    }
    if matches!(l, "now" | "just now" | "today" | "yesterday") {
        return true;
    }
    if l.ends_with(" ago") {
        return true;
    }
    if clock(l) {
        return true;
    }
    // "Yesterday at 10:42", "Today at 9 pm", "Mon 10:42"
    let toks: Vec<&str> = l.split_whitespace().collect();
    if toks.len() >= 2 {
        let head = toks[0];
        let day = head == "today" || head == "yesterday" || WEEKDAYS.contains(&head);
        let rest = toks[1..].join(" ");
        let rest = rest.trim_start_matches("at ").trim();
        if day && clock(rest) {
            return true;
        }
    }
    if WEEKDAYS.contains(&l) {
        return true;
    }
    // 12/10/26, 12-10-2026
    let sep: Vec<&str> = l.split(['/', '-']).collect();
    if sep.len() == 3
        && sep
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
    {
        return true;
    }
    // "Dec 12", "12 Dec", "December 12, 2026"
    let t: Vec<String> = l
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    if (2..=3).contains(&t.len())
        && t.iter().any(|w| MONTHS.contains(&w.as_str()))
        && t.iter()
            .all(|w| MONTHS.contains(&w.as_str()) || w.chars().all(|c| c.is_ascii_digit()))
    {
        return true;
    }
    // "5m", "2h", "3d"
    // Split by characters, not bytes: icon fonts put multi-byte glyphs in labels.
    if let Some(d) = l.strip_suffix(['m', 'h', 'd', 'w']) {
        if (1..=3).contains(&d.len()) && d.chars().all(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    false
}

/// A delivery or edit mark.
pub(crate) fn is_status(seg: &str) -> bool {
    let l = seg.to_lowercase();
    let l = trim_punct(&l);
    matches!(
        l,
        "delivered"
            | "read"
            | "seen"
            | "sent"
            | "edited"
            | "pending"
            | "sending"
            | "not delivered"
            | "failed"
            | "starred"
            | "pinned"
            | "forwarded"
    ) || (!l.is_empty() && l.chars().all(|c| "\u{2713}\u{2714}\u{2705} ".contains(c)))
}

/// A day or unread separator inside a conversation ("Today", "Monday", "12 December 2026",
/// "Unread messages", "End-to-end encrypted").
pub(crate) fn is_separator(label: &str) -> bool {
    let l = label.to_lowercase();
    let l = trim_punct(&l);
    if l.is_empty() {
        return true;
    }
    if is_time(l) && !l.contains(':') {
        return true;
    }
    [
        "unread message",
        "new message",
        "end-to-end",
        "end to end",
        "encrypted",
        "messages and calls",
        "scroll to",
        "load more",
        "typing",
        "online",
        "last seen",
        "replying to",
        "reply to ",
        "cancel reply",
    ]
    .iter()
    .any(|p| l.starts_with(p) || l.contains(p) && p.len() > 8)
}

/// Whether the label is only symbols and emoji (a reaction button).
pub(crate) fn is_emoji_label(label: &str) -> bool {
    let t = label.trim();
    !t.is_empty()
        && t.chars().count() <= 8
        && t.chars()
            .all(|c| !c.is_ascii() && !c.is_alphanumeric() || c == '\u{fe0f}')
}

/// One reaction: key, emoji, and the words other apps use for it.
struct Emoji {
    key: &'static str,
    glyph: &'static str,
    names: &'static [&'static str],
}

const EMOJIS: &[Emoji] = &[
    Emoji {
        key: "thumbs_up",
        glyph: "\u{1f44d}",
        names: &[
            "thumbs up",
            "thumb up",
            "thumbsup",
            "thumbs-up",
            "like",
            "+1",
            "thumb",
        ],
    },
    Emoji {
        key: "thumbs_down",
        glyph: "\u{1f44e}",
        names: &["thumbs down", "thumb down", "thumbsdown", "dislike", "-1"],
    },
    Emoji {
        key: "heart",
        glyph: "\u{2764}\u{fe0f}",
        names: &["heart", "love", "red heart", "hearts"],
    },
    Emoji {
        key: "laugh",
        glyph: "\u{1f602}",
        names: &[
            "laugh",
            "laughing",
            "haha",
            "ha ha",
            "lol",
            "funny",
            "joy",
            "face with tears of joy",
            "crying laughing",
        ],
    },
    Emoji {
        key: "wow",
        glyph: "\u{1f62e}",
        names: &[
            "wow",
            "surprised",
            "astonished",
            "face with open mouth",
            "emphasis",
            "exclamation",
        ],
    },
    Emoji {
        key: "sad",
        glyph: "\u{1f622}",
        names: &["sad", "cry", "crying", "tear", "loudly crying face"],
    },
    Emoji {
        key: "pray",
        glyph: "\u{1f64f}",
        names: &["pray", "thanks", "thank you", "folded hands", "namaste"],
    },
    Emoji {
        key: "fire",
        glyph: "\u{1f525}",
        names: &["fire", "lit", "flame"],
    },
    Emoji {
        key: "clap",
        glyph: "\u{1f44f}",
        names: &["clap", "clapping", "applause", "clapping hands"],
    },
    Emoji {
        key: "party",
        glyph: "\u{1f389}",
        names: &["party", "tada", "celebrate", "celebration", "party popper"],
    },
    Emoji {
        key: "question",
        glyph: "\u{2753}",
        names: &["question", "question mark", "huh"],
    },
    Emoji {
        key: "ok",
        glyph: "\u{1f44c}",
        names: &["ok hand", "okay hand"],
    },
    Emoji {
        key: "check",
        glyph: "\u{2705}",
        names: &["check mark", "white check mark"],
    },
];

/// The reaction a spoken or labelled phrase means ("thumbs up", "👍", "Like", "haha").
pub(crate) fn emoji_key(s: &str) -> Option<&'static str> {
    let l = s.to_lowercase();
    let l = l.trim();
    if l.is_empty() {
        return None;
    }
    for e in EMOJIS {
        if l.contains(e.glyph.trim_end_matches('\u{fe0f}')) {
            return Some(e.key);
        }
    }
    let padded = format!(" {l} ");
    // Longest name first, so "thumbs down" beats "thumb".
    let mut best: Option<(usize, &'static str)> = None;
    for e in EMOJIS {
        for n in e.names {
            let hit = if n.starts_with(['+', '-']) {
                l == *n
            } else {
                padded.contains(&format!(" {n} "))
            };
            if hit && best.is_none_or(|(len, _)| n.len() > len) {
                best = Some((n.len(), e.key));
            }
        }
    }
    best.map(|(_, k)| k)
}

/// The glyph for a reaction key.
pub(crate) fn emoji_glyph(key: &str) -> Option<&'static str> {
    EMOJIS.iter().find(|e| e.key == key).map(|e| e.glyph)
}

/// A name to type into an emoji picker's search box.
pub(crate) fn emoji_search_word(key: &str) -> &'static str {
    match key {
        "thumbs_up" => "thumbs up",
        "thumbs_down" => "thumbs down",
        "laugh" => "joy",
        "wow" => "open mouth",
        "pray" => "folded hands",
        "party" => "tada",
        "clap" => "clap",
        "sad" => "cry",
        "question" => "question",
        "ok" => "ok hand",
        "check" => "check mark",
        k => EMOJIS
            .iter()
            .find(|e| e.key == k)
            .map(|e| e.names[0])
            .unwrap_or("heart"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_font_glyphs_never_panic_and_are_not_times() {
        // VS Code codicons and SF Symbols are private-use characters of 3 or 4 bytes; the demo
        // of 2026-12-21 crashed on the label "\u{ec6c}" (byte split inside the glyph).
        for l in [
            "\u{ec6c}",
            "\u{ec6c}m",
            "5\u{ec6c}",
            "\u{f8ff}",
            "\u{100000}",
            "\u{e9}m",
            "\u{1f600}",
        ] {
            assert!(!is_time(l), "{l:?}");
            let _ = is_status(l);
            let _ = is_separator(l);
            let _ = is_emoji_label(l);
        }
        assert!(is_time("5m") && is_time("12h") && is_time("365d") && !is_time("1234m"));
    }

    #[test]
    fn times_and_days() {
        for t in [
            "10:42",
            "10:42 AM",
            "9.05pm",
            "9 pm",
            "Yesterday",
            "Mon",
            "12/10/26",
            "Dec 12",
            "12 December 2026",
            "5m",
            "Yesterday at 10:42",
            "just now",
            "3 min ago",
        ] {
            assert!(is_time(t), "{t}");
        }
        for t in ["see you at 5", "hello", "Vaibhav", "Photos", "ok", "May I?"] {
            assert!(!is_time(t), "{t}");
        }
    }

    #[test]
    fn separators_and_statuses() {
        assert!(is_separator("Today"));
        assert!(is_separator("Unread messages"));
        assert!(is_separator("Replying to Vaibhav"));
        assert!(!is_separator("see you at 5"));
        assert!(!is_separator("10:42"));
        assert!(is_status("Delivered"));
        assert!(!is_status("see you"));
    }

    #[test]
    fn emoji_names_and_glyphs() {
        assert_eq!(emoji_key("thumbs up"), Some("thumbs_up"));
        assert_eq!(emoji_key("a thumbs down"), Some("thumbs_down"));
        assert_eq!(emoji_key("\u{1f44d}"), Some("thumbs_up"));
        assert_eq!(emoji_key("Love"), Some("heart"));
        assert_eq!(emoji_key("HaHa"), Some("laugh"));
        assert_eq!(emoji_key("banana"), None);
        assert!(is_emoji_label("\u{1f44d}"));
        assert!(!is_emoji_label("Reply"));
    }
}
