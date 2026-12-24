//! Splitting a spoken request into the steps of a task.
//!
//! A clear sequence ("open Notepad, type this, save it, close it") becomes steps that each run on
//! fresh screen state. Content steps keep their text (quoted text is one piece), steps that refer
//! back ("save it", "close it") and read steps ("collect its pricing") are steps like any other,
//! and a request that is only text ("tell him to open the door and close it") stays whole. At
//! most [`MAX_STEPS`] steps; a longer request goes to the planner whole.

use super::ledger::MAX_STEPS;
use super::steps::{classify, Kind};

/// Verbs a step starts with. A piece that does not start with one is not a step of its own.
const COMMAND_VERBS: &[&str] = &[
    "open", "close", "quit", "exit", "launch", "start", "minimize", "maximize", "hide", "show",
    "switch", "focus", "bring", "click", "tap", "press", "hit", "select", "choose", "type",
    "write", "send", "scroll", "search", "google", "play", "pause", "resume", "skip", "mute",
    "unmute", "like", "unlike", "go", "move", "shift", "snap", "turn", "set", "increase",
    "decrease", "raise", "lower", "reply", "text", "message", "call", "take", "read", "copy",
    "paste", "find", "remove", "delete", "add", "create", "make", "enable", "disable", "toggle",
    "lock", "restart", "navigate", "visit", "refresh", "reload", "zoom", "drag", "swipe", "say",
    "tell", "ask", "remind", "save", "undo", "redo", "rename", "put", "change", "check", "look",
    "scrolls", "dismiss", "accept", "allow", "deny", "react", "double", "right", "collect", "get",
    "gather", "grab", "extract", "fetch", "capture", "keep", "leave", "pick", "enter", "dictate",
];

/// First verbs whose rest is text that may hold "and" or a comma: such a request is not split.
const TEXT_VERBS: &[&str] = &[
    "type", "write", "say", "tell", "search", "google", "ask", "remind", "text", "message",
    "reply", "find", "look",
];

/// Words that may come before the verb of a step.
pub(super) const LEAD: &[&str] = &[
    "could",
    "you",
    "please",
    "can",
    "would",
    "will",
    "uh",
    "um",
    "umm",
    "also",
    "and",
    "then",
    "now",
    "okay",
    "ok",
    "just",
    "kindly",
    "hey",
    "so",
    "yo",
    "well",
    "i",
    "want",
    "to",
    "need",
    "wanna",
    "next",
    "after",
    "that",
    "afterwards",
    "phir",
    "fir",
    "uske",
    "baad",
    "first",
    "finally",
    "lastly",
];

/// Such words that only stand before the first step.
const LEAD_FIRST: &[&str] = &[
    "like", "mean", "sorry", "yeah", "alright", "anyway", "anyways",
];

fn leads(w: &str) -> bool {
    LEAD.contains(&w) || LEAD_FIRST.contains(&w)
}

fn clean(w: &str) -> String {
    w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '&'))
        .to_lowercase()
}

/// The verb that opens a piece, or `None` when it is chatter or a fragment.
fn lead_verb(piece: &str) -> Option<String> {
    let ws: Vec<String> = piece.split_whitespace().map(clean).collect();
    let mut i = 0;
    // "like" and "right" and "go" are verbs and lead words: a verb wins when words follow it.
    while i < ws.len() {
        let w = ws[i].as_str();
        if w.is_empty() {
            i += 1;
            continue;
        }
        if starts_with_go_ahead(&ws[i..]) {
            i += 2;
            continue;
        }
        // "this time please close ...", "one more time, close ...": a lead-in, not a step.
        if matches!(w, "this" | "next" | "one") && ws.get(i + 1).is_some_and(|n| n == "time") {
            i += 2;
            continue;
        }
        if COMMAND_VERBS.contains(&w)
            && !(leads(w) && i + 1 < ws.len() && is_lead_chain(&ws[i + 1..]))
        {
            return Some(w.to_string());
        }
        if leads(w) {
            i += 1;
            continue;
        }
        return None;
    }
    None
}

/// "go ahead and press it", "go on, press it": permission to start, never a step. "Go on" with
/// words after it is a place ("go on YouTube").
fn starts_with_go_ahead(ws: &[String]) -> bool {
    ws.first().is_some_and(|w| w == "go")
        && match ws.get(1).map(String::as_str) {
            Some("ahead") => true,
            Some("on") => ws.len() == 2,
            _ => false,
        }
}

/// Whether every word is a lead word (so a verb-like lead word before them is only a lead).
fn is_lead_chain(ws: &[String]) -> bool {
    ws.iter().all(|w| w.is_empty() || leads(w.as_str()))
}

/// How many words a piece has once the lead words are gone.
fn body_words(piece: &str) -> usize {
    let ws: Vec<String> = piece
        .split_whitespace()
        .map(clean)
        .filter(|w| !w.is_empty())
        .collect();
    let mut i = 0;
    while i < ws.len() {
        let w = ws[i].as_str();
        if starts_with_go_ahead(&ws[i..]) {
            i += 2;
        } else if leads(w) && !COMMAND_VERBS.contains(&w) {
            i += 1;
        } else {
            break;
        }
    }
    ws.len() - i
}

/// Raw pieces of the text with the separator that came before each.
fn pieces(text: &str) -> Vec<(String, String)> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut out: Vec<(String, String)> = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    let mut sep = String::new();
    let flush = |cur: &mut Vec<&str>, sep: &mut String, out: &mut Vec<(String, String)>| {
        if !cur.is_empty() {
            out.push((std::mem::take(sep), cur.join(" ")));
            cur.clear();
        }
    };
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        let c = clean(w);
        let next = words.get(i + 1).map(|n| clean(n));
        let next2 = words.get(i + 2).map(|n| clean(n));
        // Connector words that end a piece (and are dropped).
        let skip = match (c.as_str(), next.as_deref(), next2.as_deref()) {
            ("and", Some("then"), _)
            | ("and", Some("also"), _)
            | ("and", Some("after"), Some("that")) => {
                if next.as_deref() == Some("after") {
                    3
                } else {
                    2
                }
            }
            ("after", Some("that"), _) | ("uske", Some("baad"), _) => 2,
            ("then" | "afterwards" | "phir" | "fir" | "and", _, _) => 1,
            _ => 0,
        };
        if skip > 0 {
            if !cur.is_empty() {
                flush(&mut cur, &mut sep, &mut out);
                sep = "and".to_string();
            } else if sep.is_empty() || sep == "," || sep == "." {
                sep = "and".to_string();
            }
            i += skip;
            continue;
        }
        cur.push(w);
        i += 1;
        // Sentence and clause ends.
        if w.ends_with(['.', '?', '!', ';', ',']) {
            flush(&mut cur, &mut sep, &mut out);
            sep = if w.ends_with(',') {
                ",".into()
            } else {
                ".".into()
            };
        }
    }
    flush(&mut cur, &mut sep, &mut out);
    out
}

/// "click on Ana then Ben Shah and then Cleo in that order" is one click for each name.
pub fn click_list(text: &str) -> Option<Vec<String>> {
    let ws: Vec<&str> = text.split_whitespace().collect();
    let lc: Vec<String> = ws.iter().map(|w| clean(w)).collect();
    let v = lc
        .iter()
        .position(|w| matches!(w.as_str(), "click" | "tap" | "select"))?;
    if lc[..v].iter().any(|w| {
        matches!(
            w.as_str(),
            "open" | "close" | "type" | "send" | "scroll" | "search"
        )
    }) {
        return None;
    }
    let mut from = v + 1;
    while lc
        .get(from)
        .is_some_and(|w| matches!(w.as_str(), "on" | "the" | "first"))
    {
        from += 1;
    }
    let end = (from..ws.len())
        .find(|&i| ws[i].ends_with(['.', '?', '!']))
        .map_or(ws.len(), |i| i + 1);
    let mut items: Vec<Vec<&str>> = vec![Vec::new()];
    let mut i = from;
    while i < end {
        if lc[i] == "then" {
            if let Some(last) = items.last_mut() {
                while last.last().is_some_and(|w| clean(w) == "and") {
                    last.pop();
                }
            }
            items.push(Vec::new());
        } else if let Some(last) = items.last_mut() {
            last.push(ws[i].trim_end_matches([',', '.', '?', '!']));
        }
        i += 1;
    }
    let mut ordered = false;
    if let Some(last) = items.last_mut() {
        for tail in [
            "in the same order",
            "in that order",
            "in this order",
            "in order",
            "one by one",
            "one after the other",
        ] {
            let n = tail.split(' ').count();
            if last.len() > n
                && last[last.len() - n..]
                    .iter()
                    .map(|w| clean(w))
                    .collect::<Vec<_>>()
                    .join(" ")
                    == tail
            {
                last.truncate(last.len() - n);
                ordered = true;
                break;
            }
        }
    }
    let names = items
        .iter()
        .all(|it| (1..=4).contains(&it.len()) && !COMMAND_VERBS.contains(&clean(it[0]).as_str()));
    // "Click Asha Pillai and then Neel Rao": two names are as clear as three.
    let named = items
        .iter()
        .all(|it| it.iter().all(|w| w.starts_with(char::is_uppercase)));
    (names && (items.len() >= 3 || (items.len() == 2 && (ordered || named)))).then(|| {
        items
            .iter()
            .map(|it| format!("click on {}", it.join(" ")))
            .collect()
    })
}

/// The steps of a request that clearly holds several, or `None` for a single request.
pub fn split_steps(text: &str, names_with_and: &[String]) -> Option<Vec<String>> {
    if let Some(v) = click_list(text) {
        return Some(v);
    }
    let base = split_pieces(text, names_with_and);
    let pieces = base
        .clone()
        .unwrap_or_else(|| vec![text.trim().to_string()]);
    let mut out: Vec<String> = Vec::new();
    let mut changed = false;
    for p in pieces {
        match expand_create(&p) {
            Some(v) => {
                changed = true;
                out.extend(v);
            }
            None => out.push(p),
        }
    }
    if !changed || out.len() > super::ledger::MAX_STEPS {
        return base;
    }
    Some(out)
}

/// "create a note that says buy milk" is two steps: make the new note, then type into it. A
/// typed text with no document to take it is never done, so the creating is a step of its own.
pub fn expand_create(piece: &str) -> Option<Vec<String>> {
    let ws: Vec<&str> = piece.split_whitespace().collect();
    let lc: Vec<String> = ws.iter().map(|w| super::steps::clean(w)).collect();
    let v = lc
        .iter()
        .position(|w| matches!(w.as_str(), "create" | "make" | "new"))?;
    let n = (v + 1..lc.len().min(v + 5)).find(|&i| {
        matches!(
            lc[i].as_str(),
            "note" | "document" | "doc" | "file" | "draft" | "memo"
        )
    })?;
    let m = (n..lc.len()).find(|&i| {
        matches!(
            lc[i].as_str(),
            "says" | "saying" | "reading" | "with" | "that"
        ) || ws[i].ends_with(':')
    })?;
    let mut rest: Vec<&str> = ws[m + 1..].to_vec();
    if lc[m] == "with"
        && matches!(
            rest.first().map(|w| super::steps::clean(w)).as_deref(),
            Some("the" | "text" | "content" | "words")
        )
    {
        while rest.first().is_some_and(|w| {
            matches!(
                super::steps::clean(w).as_str(),
                "the" | "text" | "content" | "words"
            )
        }) {
            rest.remove(0);
        }
    }
    if lc[m] == "that"
        && rest
            .first()
            .is_some_and(|w| matches!(super::steps::clean(w).as_str(), "says" | "said" | "reads"))
    {
        rest.remove(0);
    }
    if rest.is_empty() || ws[..m].iter().any(|w| super::steps::clean(w) == "and") {
        return None;
    }
    let head = ws[v..=m].join(" ");
    let head = head.trim_end_matches(':').to_string();
    Some(vec![
        head.replace(" that", "")
            .replace(" says", "")
            .replace(" saying", "")
            .replace(" reading", "")
            .replace(" with", "")
            .trim()
            .to_string(),
        format!("type {}", rest.join(" ")),
    ])
}

/// "bigger, like the whole screen": "like" compares, it is not the press on a heart.
fn compares(piece: &str) -> bool {
    let w: Vec<String> = piece.split_whitespace().map(super::steps::clean).collect();
    matches!(w.as_slice(), [first, next, ..] if first == "like"
        && matches!(next.as_str(), "a" | "an" | "in" | "on" | "the" | "maybe" | "when" | "really" | "before"))
        && !w.iter().any(|x| {
            matches!(
                x.trim_end_matches('s'),
                "video"
                    | "post"
                    | "comment"
                    | "photo"
                    | "picture"
                    | "song"
                    | "tweet"
                    | "reel"
                    | "one"
            )
        })
}

fn split_pieces(text: &str, names_with_and: &[String]) -> Option<Vec<String>> {
    // Quoted text is content: it is kept whole, whatever words are inside it.
    let (text, quotes) = hide_quotes(text);
    // "type hello after opening Notes" is two steps in the other order.
    let text = order_clauses(&text);
    // Keep "Pages and Numbers" in one piece.
    let mut guarded = text.to_string();
    for n in names_with_and {
        if let Some(at) = guarded.to_lowercase().find(&n.to_lowercase()) {
            let end = at + n.len();
            if guarded.is_char_boundary(at) && guarded.is_char_boundary(end) {
                let fixed = guarded[at..end]
                    .replace(" and ", " & ")
                    .replace(" And ", " & ");
                guarded.replace_range(at..end, &fixed);
            }
        }
    }
    let mut steps: Vec<(String, bool)> = Vec::new(); // (text, has_verb)
    let mut first_verb: Option<String> = None;
    for (sep, piece) in pieces(&guarded) {
        let verb = lead_verb(&piece).filter(|_| !compares(&piece));
        // "save", "close" or "send" alone is a step when it follows another one ("type hi, send")
        let alone = !steps.is_empty()
            && verb.as_deref().is_some_and(|v| SINGLE_OK.contains(&v))
            && body_words(&piece) == 1;
        let command = verb.is_some() && (body_words(&piece) >= 2 || alone);
        // "type call mom and send flowers": after a text step, a plain "and" followed by a step
        // that has its own object (not "it", not the document) is more text.
        let continues_text = command
            && sep == "and"
            && steps.last().is_some_and(|l| {
                lead_verb(&l.0)
                    .is_some_and(|v| matches!(v.as_str(), "type" | "write" | "enter" | "dictate"))
            })
            && matches!(
                classify(&piece),
                super::steps::Kind::Message(_)
                    | super::steps::Kind::Other
                    | super::steps::Kind::Play(_)
            );
        if command && !continues_text {
            if first_verb.is_none() {
                first_verb = verb;
            }
            steps.push((piece, true));
        } else if let Some(last) = steps.last_mut() {
            // A tail ("fish and chips", "thanks") belongs to the step before it.
            let word = if sep == "and" { " and" } else { "" };
            last.0 = format!("{}{} {}", last.0, word, piece);
        } else if body_words(&piece) > 3 {
            return None;
        }
        // chatter before the first command is dropped
    }
    let commands = steps.iter().filter(|s| s.1).count();
    if !(2..=MAX_STEPS).contains(&commands) {
        return None;
    }
    // A request that starts with a text verb ("say", "tell", "ask") takes the rest as its text.
    // One that starts with "type", "write" or "search" splits only when a later step is a
    // task verb ("write hello and save it"): the content never holds the next step's verb.
    if let Some(v) = first_verb.as_deref() {
        if STRICT_TEXT_VERBS.contains(&v) {
            return None;
        }
        if TEXT_VERBS.contains(&v)
            && !steps
                .iter()
                .skip(1)
                .any(|s| lead_verb(&s.0).is_some_and(|x| TASK_VERBS.contains(&x.as_str())))
        {
            return None;
        }
    }
    // A step that starts with a text verb takes the rest of the request: leave it whole.
    Some(
        steps
            .into_iter()
            .map(|(t, _)| {
                restore_quotes(
                    t.replace(" & ", " and ")
                        .trim()
                        .trim_end_matches([',', ';']),
                    &quotes,
                )
            })
            .collect(),
    )
}

/// Verbs that make a step by themselves when they follow another step.
const SINGLE_OK: &[&str] = &[
    "save", "close", "send", "type", "write", "paste", "play", "quit",
];

/// The base form of a verb said as "opening", "saving", "typing".
fn base_verb(w: &str) -> Option<String> {
    let stem = w.strip_suffix("ing")?;
    let mut cands = vec![stem.to_string(), format!("{stem}e")];
    if let Some(c) = stem.chars().last() {
        if stem.chars().rev().nth(1) == Some(c) {
            cands.push(stem[..stem.len() - c.len_utf8()].to_string());
        }
    }
    cands
        .into_iter()
        .find(|c| COMMAND_VERBS.contains(&c.as_str()))
}

/// "X after Y" becomes "Y, X" ("type hello after opening Notes" -> "open Notes, type hello");
/// "X before Y" becomes "X, Y"; a leading "after Y, X" loses its "after". Anything else is left.
pub fn order_clauses(text: &str) -> String {
    let ws: Vec<&str> = text.split_whitespace().collect();
    let lower: Vec<String> = ws.iter().map(|w| clean(w)).collect();
    let fix_gerund = |tail: &[&str]| -> Vec<String> {
        let mut v: Vec<String> = tail.iter().map(|w| w.to_string()).collect();
        // skip "you", "i", "which" before the verb
        let at = v
            .iter()
            .position(|w| {
                !matches!(
                    clean(w).as_str(),
                    "you" | "i" | "we" | "having" | "it" | "is" | "done" | "been"
                )
            })
            .unwrap_or(0);
        if let Some(b) = v.get(at).and_then(|w| base_verb(&clean(w))) {
            v[at] = b;
        }
        v.drain(..at);
        v
    };
    let verbs_at = |from: usize, to: usize| -> bool {
        (from..to)
            .any(|i| COMMAND_VERBS.contains(&lower[i].as_str()) || base_verb(&lower[i]).is_some())
    };
    // leading "after ..., ..." (the part before the comma happens first, already in order)
    if lower.first().map(String::as_str) == Some("after")
        && lower.get(1).map(String::as_str) != Some("that")
    {
        if let Some(comma) = ws.iter().position(|w| w.ends_with(',')) {
            let first = fix_gerund(&ws[1..=comma]).join(" ");
            let rest = ws[comma + 1..].join(" ");
            if verbs_at(1, comma + 1) && !rest.is_empty() {
                return format!("{first}, {rest}");
            }
        }
    }
    for (i, w) in lower.iter().enumerate() {
        if i == 0 || i + 1 >= lower.len() {
            continue;
        }
        let next = lower[i + 1].as_str();
        if w == "after"
            && next != "that"
            && next != "this"
            && verbs_at(0, i)
            && verbs_at(i + 1, lower.len())
        {
            let head = ws[..i].join(" ");
            let head = head.trim_end_matches(',').to_string();
            let tail = fix_gerund(&ws[i + 1..]).join(" ");
            return format!("{tail}, {head}");
        }
        if w == "before" && verbs_at(0, i) && verbs_at(i + 1, lower.len()) {
            let head = ws[..i].join(" ");
            let head = head.trim_end_matches(',').to_string();
            let tail = fix_gerund(&ws[i + 1..]).join(" ");
            return format!("{head}, {tail}");
        }
    }
    text.to_string()
}

/// Words that start a step of a task and are never the middle of typed content.
const TASK_VERBS: &[&str] = &[
    "save", "close", "quit", "open", "select", "choose", "pick", "click", "send", "play", "copy",
    "collect", "read", "press", "paste", "keep", "leave", "grab", "launch", "switch",
];

/// First verbs whose whole request is text: never split.
const STRICT_TEXT_VERBS: &[&str] = &["say", "tell", "ask", "remind", "text", "message", "reply"];

/// Replace quoted spans by placeholder words, so what is quoted is one piece of content.
fn hide_quotes(text: &str) -> (String, Vec<String>) {
    let mut out = String::new();
    let mut quotes: Vec<String> = Vec::new();
    let mut cur: Option<String> = None;
    for c in text.chars() {
        match (&mut cur, c) {
            (None, '"' | '\u{201c}') => cur = Some(String::new()),
            (Some(q), '"' | '\u{201d}') => {
                out.push_str(&format!("quotedtext{}", quotes.len()));
                quotes.push(std::mem::take(q));
                cur = None;
            }
            (Some(q), c) => q.push(c),
            (None, c) => out.push(c),
        }
    }
    if let Some(q) = cur {
        // an unclosed quote: keep it as it was
        out.push('"');
        out.push_str(&q);
    }
    (out, quotes)
}

fn restore_quotes(text: &str, quotes: &[String]) -> String {
    let mut t = text.to_string();
    for (i, q) in quotes.iter().enumerate() {
        t = t.replace(&format!("quotedtext{i}"), &format!("\"{q}\""));
    }
    t
}

/// Whether a step after the first works on what the steps before it put on the screen or in the
/// ledger (a click, a scroll, typing, a like, a save, a read, "it"). Steps that stand alone
/// ("quit Slack", "close Notes") are left to the planner as one plan, which already stops at the
/// first call that fails. A search right after a bare new tab or window stands alone too: there
/// is nothing on the empty surface to read, and one naming an app or site does not count as bare.
pub fn needs_screen_state(steps: &[String]) -> bool {
    steps.windows(2).any(|w| {
        let s = &w[1];
        if matches!(classify(s), Kind::Search(_))
            && super::steps::opens_blank(&w[0]).is_some_and(|app| app.is_empty())
        {
            return false;
        }
        nf_screen::is_screen_request(s, false)
            || classify(s).needs_state()
            || lead_verb(s).is_some_and(|v| {
                matches!(
                    v.as_str(),
                    "scroll"
                        | "like"
                        | "unlike"
                        | "type"
                        | "send"
                        | "reply"
                        | "react"
                        | "swipe"
                        | "drag"
                        | "click"
                        | "tap"
                        | "double"
                        | "select"
                        | "choose"
                        | "hit"
                )
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(t: &str) -> Option<Vec<String>> {
        split_steps(t, &["Pages and Numbers".to_string()])
    }

    #[test]
    fn two_names_to_click_are_two_clicks() {
        assert_eq!(
            click_list("Click Asha Pillai and then Neel Rao."),
            Some(vec![
                "click on Asha Pillai".to_string(),
                "click on Neel Rao".to_string()
            ])
        );
        assert_eq!(click_list("click the box and then type hello"), None);
        assert_eq!(click_list("Click the gear and then the first one"), None);
    }

    #[test]
    fn a_comparison_is_not_a_step() {
        assert_eq!(
            split("Uh, could you make this window bigger, like the whole screen?"),
            None
        );
        assert!(split("Open the first post, like the video and scroll down").is_some());
    }

    #[test]
    fn names_joined_by_then_are_one_click_each() {
        assert_eq!(
            split("Could you please click on Ana Rao then Ben and then Cleo in the same order?"),
            Some(vec![
                "click on Ana Rao".into(),
                "click on Ben".into(),
                "click on Cleo".into()
            ])
        );
        assert_eq!(
            split("click on me chat and then mama and then Dev in that order.").map(|v| v.len()),
            Some(3)
        );
        for single in [
            "click on Ben then scroll down",
            "click the then and now playlist",
        ] {
            assert!(
                split(single).is_none_or(|v| !v.iter().any(|s| s == "click on scroll down")),
                "{single}"
            );
        }
    }

    #[test]
    fn go_ahead_is_a_lead_in_and_not_a_step() {
        for one in [
            "So go ahead and tap on Choir roster.",
            "Go ahead and press the orange box.",
            "Okay so go ahead and select the Music profile.",
            "Go ahead, close this tab",
            "Go on and hit Export report",
        ] {
            assert_eq!(split(one), None, "{one}");
        }
        assert_eq!(
            split("go ahead and open Notes and type hello").map(|v| v.len()),
            Some(2)
        );
        assert_eq!(
            split("go on YouTube and search for lofi").map(|v| v.len()),
            Some(2)
        );
    }

    #[test]
    fn a_create_step_with_text_is_two_steps() {
        for (said, head, text) in [
            (
                "create a note that says buy milk",
                "create a note",
                "buy milk",
            ),
            (
                "make a new document saying call the bank",
                "make a new document",
                "call the bank",
            ),
            (
                "create a new note in Notes with the text hello team",
                "create a new note in Notes",
                "hello team",
            ),
            (
                "new note: pick up the parcel",
                "new note",
                "pick up the parcel",
            ),
        ] {
            let v = split(said).unwrap_or_else(|| panic!("{said}"));
            assert_eq!(v, vec![head.to_string(), format!("type {text}")], "{said}");
        }
        // no text, or other steps around it: the other steps still split
        assert!(split("create a note").is_none());
        let v = split("open Notes, create a note that says hi, save it").unwrap();
        assert_eq!(v.len(), 4, "{v:?}");
        assert_eq!(v[2], "type hi");
    }

    #[test]
    fn a_search_in_a_bare_new_tab_stays_one_plan() {
        for said in [
            "open a new tab and search for open router",
            "make a new window and search for cheap flights",
            "could you open another browser tab, then look up the weather",
            "open one more tab and search for reddit",
            "Open a new one more new tab and search for opentherouter.com.",
        ] {
            let v = split(said).unwrap_or_else(|| panic!("{said}"));
            assert!(!needs_screen_state(&v), "{v:?}");
        }
        for said in [
            "open twitter and search for open router",
            "open a new tab on youtube and search for lofi",
            "open a new tab in Edge, search for cheap flights",
            "open a new tab, search for open router and select the first result",
        ] {
            let v = split(said).unwrap_or_else(|| panic!("{said}"));
            assert!(needs_screen_state(&v), "{v:?}");
        }
    }

    #[test]
    fn a_task_of_eight_steps_is_split_in_order() {
        let s = split(
            "open TextEdit, type hello, save it, close it, open Notes, type bye, save it, close it",
        )
        .unwrap();
        assert_eq!(s.len(), 8);
        assert_eq!(s[1], "type hello");
        assert_eq!(s[7], "close it");
        // nine is more than a task holds
        assert_eq!(
            split("open Notes, type a, save it, close it, open Safari, search b, select the first result, play it, close it"),
            None
        );
    }

    #[test]
    fn content_and_back_references_split_like_any_step() {
        assert_eq!(
            split("open Notepad, type this is a test, save it and close it").unwrap(),
            ["open Notepad", "type this is a test", "save it", "close it"]
        );
        assert_eq!(
            split("write hello world and then save it").unwrap(),
            ["write hello world", "save it"]
        );
        assert_eq!(
            split("open Chrome, search open router, collect its pricing and write it on my notepad or notes").unwrap(),
            [
                "open Chrome",
                "search open router",
                "collect its pricing",
                "write it on my notepad or notes"
            ]
        );
        assert_eq!(
            split("open Twitter, search ai news, select the first option and just keep it ready")
                .unwrap()
                .len(),
            4
        );
    }

    #[test]
    fn a_reordered_request_comes_out_in_the_order_it_happens() {
        assert_eq!(
            split("type hello world after opening Notes").unwrap(),
            ["open Notes", "type hello world"]
        );
        assert_eq!(
            split("send Pranit hi after you open WhatsApp").unwrap(),
            ["open WhatsApp", "send Pranit hi"]
        );
        assert_eq!(
            split("open Notes before you type buy milk").unwrap(),
            ["open Notes", "type buy milk"]
        );
        assert_eq!(
            split("after saving the note, close it").unwrap(),
            ["save the note", "close it"]
        );
    }

    #[test]
    fn text_that_holds_a_verb_stays_text_after_a_plain_and() {
        assert_eq!(
            split("open Notes, type call mom and send flowers, save it").unwrap(),
            ["open Notes", "type call mom and send flowers", "save it"]
        );
        assert_eq!(
            split("open Notes, type play chess and save the game, then close it").unwrap(),
            [
                "open Notes",
                "type play chess and save the game",
                "close it"
            ]
        );
        // "and save it" is the document: a step
        assert_eq!(
            split("open Notes, type hello and save it").unwrap(),
            ["open Notes", "type hello", "save it"]
        );
    }

    #[test]
    fn a_short_step_after_another_is_a_step() {
        assert_eq!(
            split("open Notes, type hello, save, close").unwrap(),
            ["open Notes", "type hello", "save", "close"]
        );
    }

    #[test]
    fn quoted_content_is_one_piece() {
        let s = split("open Notes, type \"buy milk, eggs and then bread\", save it").unwrap();
        assert_eq!(
            s,
            [
                "open Notes",
                "type \"buy milk, eggs and then bread\"",
                "save it"
            ]
        );
    }

    #[test]
    fn text_requests_stay_whole() {
        for t in [
            "type fish and chips",
            "search for cats and dogs",
            "tell him to open the door and close the window",
            "write a poem about the sea",
            "say \"open the door and close it\"",
            "open Pages and Numbers",
        ] {
            assert_eq!(split(t), None, "{t}");
        }
    }

    #[test]
    fn steps_that_use_what_came_before_need_the_screen() {
        let st = |t: &str| split(t).unwrap();
        assert!(needs_screen_state(&st("open Notes and save it")));
        assert!(needs_screen_state(&st(
            "open Chrome and collect its pricing"
        )));
        assert!(!needs_screen_state(&st("quit Slack and close Notes")));
    }
}
