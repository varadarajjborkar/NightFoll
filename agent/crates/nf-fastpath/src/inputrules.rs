//! Keyboard and folder commands: "press cmd shift t", "hold shift for a
//! second", "type i will call you back", "open the downloads folder" and the
//! scroll phrasings that carry a point or a position.
//!
//! The same contract as the rest of the fast path: exact or defer. Each rule
//! says what it will not take:
//!
//! * `press` takes a chord only when every word is a modifier or a key; a
//!   bare letter needs the word "key" ("press the s key") because a single
//!   letter after "press" is as likely to be speech noise as a key.
//! * `type` takes text only when nothing in it names a destination, a second
//!   command or a secret, and only on the whole request (never as one part
//!   of a compound, where the text has already lost its punctuation). The
//!   typed text is what the user said, with its case and apostrophes, and it
//!   must equal the matched text letter for letter, so filler such as a
//!   trailing "please" can never be dropped or kept by mistake.
//! * folders are the user's known folders only (Downloads, Documents,
//!   Desktop, Pictures, Music, Movies on macOS or Videos on Windows). The bare
//!   name needs "my" and a name that is not an app; Music and Movies need the
//!   word "folder" because Music is an app, and Desktop needs it because
//!   "show the desktop" means something else.

use crate::engine::DeferReason;
use crate::rules::{call, one, rule, Built, Rule, View};
use nf_core_types::Platform;
use regex::{Captures, Regex};
use serde_json::{json, Map, Value};
use std::sync::OnceLock;

fn modifier(w: &str) -> Option<&'static str> {
    Some(match w {
        "command" | "cmd" => "cmd",
        "control" | "ctrl" => "ctrl",
        "option" | "opt" | "alt" => "alt",
        "shift" => "shift",
        "windows" | "win" | "super" => "win",
        _ => return None,
    })
}

/// A named key, one or two words (`page up`, `up arrow`), as the executors spell it.
fn named_key(words: &[&str]) -> Option<String> {
    let w: Vec<&str> = words.iter().copied().filter(|x| *x != "arrow").collect();
    let k = match w.as_slice() {
        ["space"] | ["spacebar"] | ["space", "bar"] => "space",
        ["enter"] | ["return"] => "enter",
        ["tab"] => "tab",
        ["escape"] | ["esc"] => "esc",
        ["up"] => "up",
        ["down"] => "down",
        ["left"] => "left",
        ["right"] => "right",
        ["home"] => "home",
        ["end"] => "end",
        ["pageup"] | ["page", "up"] => "pageup",
        ["pagedown"] | ["page", "down"] => "pagedown",
        ["backspace"] => "backspace",
        ["minus"] => "-",
        ["equals"] => "=",
        [f] if f.len() <= 3
            && f.starts_with('f')
            && f[1..].parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)) =>
        {
            return Some((*f).to_string())
        }
        ["f", n] if n.parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)) => {
            return Some(format!("f{n}"))
        }
        _ => return None,
    };
    Some(k.to_string())
}

/// What a spoken chord parsed to.
struct Chord {
    chord: String,
    /// Modifiers only, no key.
    modifiers_only: bool,
    /// A plain key with no modifier that the `key.named` rule already covers
    /// or that is too ambiguous to take.
    bare: bool,
}

/// Parse "command shift t", "control c", "page down", "shift". Words are
/// lowercase and separated by spaces or `+`.
fn parse_chord(spoken: &str, key_word: bool) -> Option<Chord> {
    let flat = spoken.replace('+', " ");
    let mut words: Vec<&str> = flat.split_whitespace().filter(|w| *w != "plus").collect();
    // "the" and "key" are filler around a chord.
    words.retain(|w| *w != "the");
    if words.is_empty() || words.len() > 6 {
        return None;
    }
    let mut mods: Vec<&'static str> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        match modifier(words[i]) {
            Some(m) => {
                if mods.contains(&m) {
                    return None;
                }
                mods.push(m);
                i += 1;
            }
            None => break,
        }
    }
    let rest = &words[i..];
    let key: Option<String> = if rest.is_empty() {
        None
    } else if rest.len() == 1
        && rest[0].chars().count() == 1
        && rest[0].chars().all(|c| c.is_ascii_alphanumeric())
    {
        // A single letter or digit: only with a modifier or the word "key".
        if mods.is_empty() && !key_word {
            return None;
        }
        Some(rest[0].to_lowercase())
    } else {
        Some(named_key(rest)?)
    };
    let mut order: Vec<&str> = Vec::new();
    for m in ["cmd", "ctrl", "alt", "shift", "win"] {
        if mods.contains(&m) {
            order.push(m);
        }
    }
    let modifiers_only = key.is_none();
    if modifiers_only && mods.is_empty() {
        return None;
    }
    let bare = mods.is_empty();
    if let Some(k) = &key {
        order.push(k);
    }
    Some(Chord {
        chord: order.join("+"),
        modifiers_only,
        bare,
    })
}

/// Keys the `key.named` rule in `instant.rs` already answers; a bare chord
/// of one of these is left to it so two rules never answer the same words.
fn covered_by_key_named(chord: &str) -> bool {
    matches!(
        chord,
        "esc"
            | "space"
            | "enter"
            | "tab"
            | "up"
            | "down"
            | "left"
            | "right"
            | "pageup"
            | "pagedown"
            | "home"
            | "end"
    )
}

/// Seconds spoken as digits, "a second" or "half a second", in milliseconds.
fn duration_ms(c: &Captures<'_>) -> Option<i64> {
    if let Some(n) = c.name("sec") {
        return Some(n.as_str().parse::<i64>().ok()? * 1000);
    }
    if let Some(n) = c.name("ms") {
        return n.as_str().parse::<i64>().ok();
    }
    if c.name("half").is_some() {
        return Some(500);
    }
    c.name("one").map(|_| 1000)
}

const WORDS_TO_REJECT_IN_TYPED_TEXT: &[&str] = &[
    // a destination or a second command
    "into",
    "in",
    "inside",
    "on",
    "onto",
    "there",
    "here",
    "field",
    "box",
    "bar",
    "textbox",
    "window",
    "document",
    "doc",
    "page",
    "notes",
    "note",
    "chat",
    "message",
    "email",
    "mail",
    "using",
    "with",
    "then",
    "after",
    "and",
    "also",
    "press",
    "hit",
    "click",
    "tap",
    "enter",
    "return",
    "newline",
    "tab",
    "backspace",
    "delete",
    "submit",
    "send",
    // secrets
    "password",
    "passwords",
    "passcode",
    "pin",
    "otp",
    "secret",
    "token",
    "credit",
    "card",
    "cvv",
    "ssn",
    "code",
    "key",
    "login",
    "username",
];

/// First words that make "type X" a request for something other than the
/// literal text X.
const TYPED_TEXT_BAD_FIRST: &[&str] = &[
    "a",
    "an",
    "my",
    "your",
    "our",
    "his",
    "her",
    "their",
    "it",
    "this",
    "that",
    "these",
    "those",
    "something",
    "anything",
    "some",
    "out",
    "to",
    "for",
    "about",
    "of",
    "up",
    "down",
    "the",
    "in",
    "into",
    "on",
    "message",
    "text",
    "email",
    "note",
    "reply",
    "response",
    "comment",
    "letter",
    "paragraph",
    "sentence",
    "word",
    "words",
    "what",
    "how",
    "why",
    "who",
    "whatever",
    "same",
];

fn type_head() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?i)\b(?:type(?: in| out)?|enter (?:the )?text),?\s+").expect("type head")
    })
}

fn alnum(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The text to type, as the user said it, or `None` to leave the request to
/// the planner.
fn typed_text(plain_text: &str, raw: &str) -> Option<String> {
    let words: Vec<String> = plain_text
        .split_whitespace()
        .map(str::to_lowercase)
        .collect();
    if words.is_empty() || words.len() > 25 || plain_text.chars().count() > 120 {
        return None;
    }
    // Keep the first word out of the "bad" list only when it is the text itself;
    // "the" is allowed to start a quotation, so it is checked below.
    if TYPED_TEXT_BAD_FIRST.contains(&words[0].as_str()) && words[0] != "the" {
        return None;
    }
    if words[0] == "the"
        && words
            .get(1)
            .is_none_or(|w| TYPED_TEXT_BAD_FIRST.contains(&w.as_str()))
    {
        return None;
    }
    if words
        .iter()
        .any(|w| WORDS_TO_REJECT_IN_TYPED_TEXT.contains(&w.as_str()))
    {
        return None;
    }
    // "new line", "next line": a line break is a key press, not text.
    if plain_text.to_lowercase().contains("new line")
        || plain_text.to_lowercase().contains("next line")
    {
        return None;
    }
    let head = type_head().find(raw)?;
    let mut t = raw[head.end()..].trim().to_string();
    let quoted = t.len() >= 2
        && ["\"\"", "''", "\u{201c}\u{201d}"].iter().any(|q| {
            t.starts_with(q.chars().next().unwrap_or(' '))
                && t.ends_with(q.chars().last().unwrap_or(' '))
        });
    if quoted {
        t = t[t.chars().next().map_or(1, char::len_utf8)
            ..t.len() - t.chars().last().map_or(1, char::len_utf8)]
            .trim()
            .to_string();
    }
    // "type in hey how are you? Uh WhatsApp?": a hesitation and a short fragment after the
    // sentence is the speaker thinking aloud about where to send it, not text.
    let mut dropped = String::new();
    if let Some(m) = trailing_aside().find(&t) {
        dropped = alnum(&hesitation().replace_all(&t[m.start()..], " "));
        t.truncate(m.start() + 1);
    }
    // Hesitations inside the text are not typed.
    let t = hesitation()
        .replace_all(&t, " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut t = t;
    while t.ends_with(['.', '!', '?', ',', ';', ':']) {
        t.pop();
    }
    let t = t.trim().to_string();
    // The matched words and the spoken words must be the same letters: nothing
    // dropped as filler, nothing added.
    let mut spoken = alnum(plain_text);
    if !dropped.is_empty() && spoken.ends_with(&dropped) {
        spoken.truncate(spoken.len() - dropped.len());
    }
    (!t.is_empty() && alnum(&t) == spoken).then_some(t)
}

fn trailing_aside() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?i)[.?!]\s+(?:uh+|um+|erm?)\s+\S+(?:\s+\S+){0,2}[.?!]?$").expect("aside")
    })
}

fn hesitation() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?i)\b(?:uh+|um+)\b[,.]?").expect("hesitation"))
}

pub(crate) fn known_folder(name: &str, platform: Platform) -> Option<&'static str> {
    Some(match name.to_lowercase().as_str() {
        "downloads" => "~/Downloads",
        "documents" => "~/Documents",
        "desktop" => "~/Desktop",
        "pictures" => "~/Pictures",
        "music" => "~/Music",
        "movies" | "videos" => {
            if platform == Platform::MacOs {
                "~/Movies"
            } else {
                "~/Videos"
            }
        }
        _ => return None,
    })
}

/// Lines (1 to 49) or pixels (50 to 5000) as the spec's scroll convention
/// has it; a bare number counts as lines. `None` means out of range.
fn scroll_amount(n: i64, unit: Option<&str>) -> Option<i64> {
    let pixels = unit.is_some_and(|u| u.starts_with('p'));
    let lines = unit.is_none() || unit.is_some_and(|u| u.starts_with('l') || u.starts_with('n'));
    if lines && (1..=49).contains(&n) || pixels && (50..=5000).contains(&n) {
        Some(n)
    } else {
        None
    }
}

fn signed(dir: &str, n: i64) -> (&'static str, i64) {
    match dir {
        "up" => ("dy", -n),
        "down" => ("dy", n),
        "left" => ("dx", -n),
        _ => ("dx", n),
    }
}

fn scroll_at(c: &Captures<'_>, dir_group: &str, step: i64) -> Built {
    let get = |k: &str| c.name(k).and_then(|m| m.as_str().parse::<i64>().ok());
    let (Some(x), Some(y)) = (get("x"), get("y")) else {
        return Built::Skip;
    };
    if x > 9999 || y > 9999 {
        return Built::Defer(DeferReason::OutOfRange);
    }
    let amount = match get("amt") {
        Some(n) => {
            match scroll_amount(n, c.name("u").map(|m| m.as_str().to_lowercase()).as_deref()) {
                Some(a) => a,
                None => return Built::Defer(DeferReason::OutOfRange),
            }
        }
        None => step,
    };
    let (axis, v) = signed(&c[dir_group].to_lowercase(), amount);
    let mut args = Map::new();
    args.insert(axis.into(), json!(v));
    args.insert("x".into(), json!(x));
    args.insert("y".into(), json!(y));
    one("ui_scroll", Value::Object(args))
}

/// Lines of one scroll step when the user gives no amount (spec convention).
const STEP_LINES: i64 = 5;
const DIR: &str = r"up|down|left|right";
const UNIT: &str = r"lines?|pixels?|px|notches?";

pub(crate) fn input(r: &mut Vec<Rule>) {
    // Press a chord: "press command shift t", "hit control c", "press f5".
    r.push(rule(
        "key.chord",
        0,
        View::Numeric,
        r"(?:press|hit|tap|push) (?P<c>[a-z0-9+ ]{1,40}?)(?P<k> key| keys| button)?",
        |c, _| {
            let key_word = c.name("k").is_some();
            let Some(p) = parse_chord(&c["c"].to_lowercase(), key_word) else {
                return Built::Skip;
            };
            if p.modifiers_only || (p.bare && covered_by_key_named(&p.chord)) {
                return Built::Skip;
            }
            one("ui_key", json!({"chord": p.chord}))
        },
    ));
    // Hold a key: "hold shift for a second", "hold down escape for two seconds".
    r.push(rule(
        "key.hold",
        0,
        View::Numeric,
        r"(?:hold down|press and hold|keep holding|hold) (?P<c>[a-z0-9+ ]{1,30}?)(?P<k> key)? for (?:(?P<sec>[0-9]{1,2}) seconds?|(?P<ms>[0-9]{2,5}) (?:milliseconds?|ms)|(?P<half>half a (?:second|2))|(?P<one>(?:a|1) (?:second|2)))",
        |c, _| {
            let key_word = c.name("k").is_some();
            let Some(p) = parse_chord(&c["c"].to_lowercase(), key_word) else {
                return Built::Skip;
            };
            let Some(ms) = duration_ms(c) else {
                return Built::Skip;
            };
            if !(1..=10_000).contains(&ms) {
                return Built::Defer(DeferReason::OutOfRange);
            }
            one("ui_key", json!({"chord": p.chord, "hold_ms": ms}))
        },
    ));
    // Type text: only literal text, never a destination or a secret.
    r.push(rule(
        "type.text",
        0,
        View::Plain,
        r"(?:type(?: in| out)?|enter (?:the )?text) (?P<t>.+)",
        |c, e| {
            if !e.whole {
                return Built::Skip;
            }
            match typed_text(&c["t"], e.raw) {
                Some(t) => one("ui_type", json!({"text": t})),
                None => Built::Skip,
            }
        },
    ));
    // Known folders.
    r.push(rule(
        "folder.open",
        0,
        View::Plain,
        r"(?:open|show me|show|go to|take me to|bring up|pull up|launch)(?: up)? (?:(?:the|my|our|folder) )*(?P<f>downloads|documents|desktop|pictures|music|movies|videos) folder",
        |c, e| match known_folder(&c["f"], e.platform) {
            Some(p) => one("file_open", json!({"path": p})),
            None => Built::Skip,
        },
    ));
    r.push(rule(
        "folder.open_mine",
        0,
        View::Plain,
        r"(?:open|show me|show|go to|take me to|bring up|pull up)(?: up)? my (?P<f>downloads|documents|pictures)",
        |c, e| {
            // A real app of that name wins ("my pictures" is not an app, but be sure).
            if e.res.is_app_exactly(&c["f"]) {
                return Built::Skip;
            }
            match known_folder(&c["f"], e.platform) {
                Some(p) => one("file_open", json!({"path": p})),
                None => Built::Skip,
            }
        },
    ));
    // Scroll with a point.
    r.push(rule(
        "scroll.at_point_pane",
        0,
        View::Numeric,
        &format!(r"scroll (?:the )?(?:pane |page |area |window |list )?(?:at|over|on) (?P<x>[0-9]{{1,4}}) (?P<y>[0-9]{{1,4}}) (?:to the |to )?(?P<d>{DIR})(?: (?P<amt>[0-9]{{1,4}}) (?P<u>{UNIT}))?"),
        |c, _| scroll_at(c, "d", STEP_LINES),
    ));
    r.push(rule(
        "scroll.at_point",
        0,
        View::Numeric,
        &format!(r"scroll (?:to the )?(?P<d>{DIR})(?: by)?(?: (?P<amt>[0-9]{{1,4}})(?: (?P<u>{UNIT}))?)? (?:at|over|on) (?P<x>[0-9]{{1,4}}) (?P<y>[0-9]{{1,4}})"),
        |c, _| scroll_at(c, "d", STEP_LINES),
    ));
    r.push(rule(
        "scroll.move_then",
        0,
        View::Numeric,
        &format!(r"(?:move|go|point) (?:the (?:mouse|pointer|cursor) )?to (?P<x>[0-9]{{1,4}}) (?P<y>[0-9]{{1,4}}) and scroll (?P<d>{DIR})(?: (?P<amt>[0-9]{{1,4}})(?: (?P<u>{UNIT}))?)?"),
        |c, _| scroll_at(c, "d", STEP_LINES),
    ));
    // A bare number scrolls that many lines: "scroll down 3".
    r.push(rule(
        "scroll.bare_amount",
        0,
        View::Numeric,
        &format!(
            r"scroll (?:the )?(?:page )?(?:to the )?(?P<d>{DIR})(?: by)? (?P<amt>[0-9]{{1,4}})"
        ),
        |c, _| {
            let Some(n) = c["amt"].parse::<i64>().ok() else {
                return Built::Skip;
            };
            match scroll_amount(n, None) {
                Some(a) => {
                    let (axis, v) = signed(&c["d"].to_lowercase(), a);
                    let mut args = Map::new();
                    args.insert(axis.into(), json!(v));
                    one("ui_scroll", Value::Object(args))
                }
                None => Built::Defer(DeferReason::OutOfRange),
            }
        },
    ));
    // The ends of the page.
    r.push(rule(
        "scroll.to_end",
        0,
        View::Numeric,
        r"scroll (?:all the way )?(?:to )?(?:the )?(?P<e>top|bottom)(?: of (?:the )?(?:page|screen|window|list))?",
        |c, e| {
            let top = c["e"].eq_ignore_ascii_case("top");
            let chord = match (e.platform, top) {
                (Platform::MacOs, true) => "home",
                (Platform::MacOs, false) => "end",
                (_, true) => "ctrl+home",
                (_, false) => "ctrl+end",
            };
            Built::Calls(vec![call("ui_key", json!({"chord": chord}))])
        },
    ));
}
