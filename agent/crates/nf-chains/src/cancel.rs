//! Cancel and negation inside one utterance: "send this message, no no wait, don't send a
//! message, first switch to chat from work" asks for exactly one thing, the switch.
//!
//! Runs before the gate and every route. It splits the utterance into clauses, finds the words
//! that take back what came before ("no no", "wait", "hold on", "never mind", "scratch that",
//! "actually no", "sorry I mean") and the clauses that negate an action ("don't send"), and
//! returns only what still stands. A negated clause never runs; a cancel marker drops everything
//! said before it; clauses after the last marker run. When something was cancelled and nothing is
//! left, the answer is [`Resolved::Nothing`]: the safe result is to do nothing.
//!
//! Pure and stateless. Nothing here knows an app, a site or a phrase of one demo: the markers are
//! the general ways people retract a request, the verbs come from [`crate::gate`].

use crate::gate::{action_verb, is_verb, skip_leading, tokens};

/// What is left of an utterance after retractions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    /// No retraction in it: use the text as it is.
    Unchanged,
    /// Run only this text.
    Run(String),
    /// Everything that asked for something was taken back: do nothing.
    Nothing,
}

/// Why the answer is what it is, for logs.
pub const RULE: &str = "cancelled";

#[derive(Debug, Clone)]
struct Word {
    raw: String,
    norm: String,
    /// The raw word ended a sentence or a comma clause.
    brk: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Marker {
    /// Takes back everything said before.
    Cancel,
    /// "sorry I mean X": takes back what was said before, when an action follows.
    Replace,
}

enum Item {
    Seg(Vec<usize>),
    Mark(Marker),
    Neg(Vec<usize>),
}

fn words(text: &str) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    for raw in text.split_whitespace() {
        let brk = raw.ends_with(['.', '?', '!', ';', ',', ':']);
        let norm = tokens(raw).into_iter().next().unwrap_or_default();
        if norm.is_empty() {
            if brk {
                if let Some(l) = out.last_mut() {
                    l.brk = true;
                }
            }
            continue;
        }
        out.push(Word {
            raw: raw.to_string(),
            norm,
            brk,
        });
    }
    out
}

fn n(ws: &[Word], i: usize) -> &str {
    ws.get(i).map(|w| w.norm.as_str()).unwrap_or("")
}

/// Pronouns and question words after which "don't" is a statement, not a negated command.
fn is_subject(w: &str) -> bool {
    matches!(
        w,
        "i" | "you"
            | "we"
            | "they"
            | "he"
            | "she"
            | "it"
            | "who"
            | "that"
            | "which"
            | "why"
            | "how"
            | "what"
            | "if"
            | "when"
            | "because"
    )
}

/// A marker that starts at `i`: its length in words and kind.
fn marker_at(ws: &[Word], i: usize) -> Option<(usize, Marker)> {
    let w = n(ws, i);
    let fillers = |mut j: usize| {
        while matches!(
            n(ws, j),
            "no" | "wait" | "stop" | "hold" | "uh" | "um" | "umm" | "okay" | "ok" | "sorry"
        ) && j < ws.len()
        {
            j += 1;
        }
        j
    };
    match w {
        "no" | "nope" => {
            let nx = n(ws, i + 1);
            if matches!(
                nx,
                "no" | "nope" | "wait" | "stop" | "hold" | "never" | "cancel"
            ) {
                return Some((fillers(i) - i, Marker::Cancel));
            }
            if nx == "i" && matches!(n(ws, i + 2), "mean" | "meant") {
                return Some((3, Marker::Replace));
            }
            if matches!(nx, "don't" | "dont") || (nx == "do" && n(ws, i + 2) == "not") {
                return Some((1, Marker::Cancel));
            }
            None
        }
        "wait" => {
            // "I'll wait", "I can wait", "we will wait": the speaker's own patience, not a
            // retraction. A retraction "wait" starts a clause; it has no subject or modal before it.
            if i > 0
                && matches!(
                    n(ws, i - 1),
                    "i" | "i'll"
                        | "ill"
                        | "i'm"
                        | "we"
                        | "we'll"
                        | "you"
                        | "you'll"
                        | "will"
                        | "can"
                        | "could"
                        | "would"
                        | "to"
                        | "gonna"
                        | "shall"
                )
            {
                return None;
            }
            let prev_marker = i > 0 && matches!(n(ws, i - 1), "no" | "wait");
            let nx = n(ws, i + 1);
            let own_break = ws[i].brk;
            let tail = i + 1 >= ws.len();
            let lead = matches!(
                nx,
                "wait"
                    | "no"
                    | "don't"
                    | "dont"
                    | "do"
                    | "stop"
                    | "hold"
                    | "actually"
                    | "never"
                    | "cancel"
                    | "sorry"
                    | "i"
                    | "uh"
                    | "um"
                    | "okay"
                    | "ok"
                    | "scratch"
            );
            if prev_marker || own_break || tail || lead {
                return Some((fillers(i) - i, Marker::Cancel));
            }
            None
        }
        "hold" if matches!(n(ws, i + 1), "on" | "up" | "everything") => Some((2, Marker::Cancel)),
        "never" if n(ws, i + 1) == "mind" => Some((2, Marker::Cancel)),
        "nevermind" => Some((1, Marker::Cancel)),
        "scratch" if matches!(n(ws, i + 1), "that" | "it" | "this") => Some((2, Marker::Cancel)),
        "forget" if matches!(n(ws, i + 1), "that" | "it" | "this") => {
            end_or_break_at(ws, i + 2).then_some((2, Marker::Cancel))
        }
        "forget" if n(ws, i + 1) == "about" && matches!(n(ws, i + 2), "that" | "it" | "this") => {
            end_or_break_at(ws, i + 3).then_some((3, Marker::Cancel))
        }
        "cancel" if matches!(n(ws, i + 1), "that" | "it" | "this") => {
            end_or_break_at(ws, i + 2).then_some((2, Marker::Cancel))
        }
        "stop" => {
            // "Scroll down until I say stop": the word is named, not said.
            if i > 0 && matches!(n(ws, i - 1), "say" | "says" | "saying" | "said") {
                return None;
            }
            let nx = n(ws, i + 1);
            if ws[i].brk || i + 1 >= ws.len() || matches!(nx, "stop" | "wait") {
                return Some((1, Marker::Cancel));
            }
            if matches!(nx, "it" | "that" | "this" | "please") && end_or_break_at(ws, i + 2) {
                return Some((2, Marker::Cancel));
            }
            None
        }
        "actually" if matches!(n(ws, i + 1), "no" | "don't" | "dont" | "never" | "wait") => {
            let k = if matches!(n(ws, i + 1), "no" | "wait") {
                2
            } else {
                1
            };
            Some((k, Marker::Cancel))
        }
        "on" if n(ws, i + 1) == "second" && n(ws, i + 2) == "thought" => Some((3, Marker::Cancel)),
        "sorry" if n(ws, i + 1) == "i" && matches!(n(ws, i + 2), "mean" | "meant") => {
            Some((3, Marker::Replace))
        }
        "i" if matches!(n(ws, i + 1), "mean" | "meant") => Some((2, Marker::Replace)),
        _ => None,
    }
}

fn end_or_break_at(ws: &[Word], i: usize) -> bool {
    // `i` is the index after the marker words: a break or the end must sit on the last one.
    i >= ws.len() || (i > 0 && ws[i - 1].brk) || matches!(n(ws, i), "please" | "now" | "uh" | "um")
}

/// Whether a negated command starts at `i` ("don't send", "do not open", "never close"), and the
/// words it takes (the verb is the first verb after the negation).
fn neg_start(ws: &[Word], i: usize) -> bool {
    let w = n(ws, i);
    let after = match w {
        "don't" | "dont" => i + 1,
        "do" if n(ws, i + 1) == "not" => i + 2,
        "never" => i + 1,
        _ => return false,
    };
    if i > 0 && is_subject(n(ws, i - 1)) {
        return false;
    }
    let mut j = after;
    while matches!(n(ws, j), "please" | "ever" | "just" | "actually") {
        j += 1;
    }
    is_verb(n(ws, j))
}

fn split(ws: &[Word]) -> Vec<Item> {
    let mut items = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    let flush = |cur: &mut Vec<usize>, items: &mut Vec<Item>| {
        if !cur.is_empty() {
            items.push(Item::Seg(std::mem::take(cur)));
        }
    };
    let mut i = 0;
    while i < ws.len() {
        if let Some((len, kind)) = marker_at(ws, i) {
            flush(&mut cur, &mut items);
            items.push(Item::Mark(kind));
            i += len.max(1);
            continue;
        }
        if neg_start(ws, i) {
            // "open Safari but don't close it": the "but" belongs to neither clause.
            while cur
                .last()
                .is_some_and(|&k| matches!(n(ws, k), "but" | "and" | "then"))
            {
                cur.pop();
            }
            flush(&mut cur, &mut items);
            let mut neg = vec![i];
            let mut j = i + 1;
            while j < ws.len()
                && !ws[j - 1].brk
                && !matches!(n(ws, j), "and" | "but" | "then")
                && marker_at(ws, j).is_none()
            {
                neg.push(j);
                j += 1;
            }
            items.push(Item::Neg(neg));
            i = j;
            while matches!(n(ws, i), "and" | "but" | "then") {
                i += 1;
            }
            continue;
        }
        if n(ws, i) == "then" && !cur.is_empty() {
            flush(&mut cur, &mut items);
        }
        cur.push(i);
        if ws[i].brk {
            flush(&mut cur, &mut items);
        }
        i += 1;
    }
    flush(&mut cur, &mut items);
    items
}

fn norm_of(ws: &[Word], idx: &[usize]) -> Vec<String> {
    idx.iter().map(|&i| ws[i].norm.clone()).collect()
}

fn verb_of(ws: &[Word], idx: &[usize]) -> Option<String> {
    let norms = norm_of(ws, idx);
    let body = skip_leading(&norms);
    let body: Vec<&String> = body
        .iter()
        .filter(|w| {
            !matches!(
                w.as_str(),
                "don't" | "dont" | "do" | "not" | "never" | "ever"
            )
        })
        .collect();
    body.iter().find(|w| is_verb(w)).map(|w| (*w).clone())
}

/// Whether a clause asks for something, also after a restart of the speaker: "first con uh first
/// switch to chat" is a request to switch.
fn acts(norms: &[String]) -> bool {
    if action_verb(norms).is_some() {
        return true;
    }
    (1..norms.len().min(5)).any(|i| {
        matches!(
            norms[i - 1].as_str(),
            "uh" | "um" | "umm" | "uhh" | "first" | "then" | "and" | "so" | "okay"
        ) && action_verb(&norms[i..]).is_some()
    })
}

/// Resolve the retractions in `text`.
pub fn resolve(text: &str) -> Resolved {
    let ws = words(text);
    let items = split(&ws);
    if !items
        .iter()
        .any(|it| matches!(it, Item::Mark(_) | Item::Neg(_)))
    {
        return Resolved::Unchanged;
    }
    let is_action = |idx: &[usize]| acts(&norm_of(&ws, idx));
    let mut kept: Vec<Vec<usize>> = Vec::new();
    // The verb of the last clause taken back: "open the notes, no wait, the thesis" still opens.
    let mut dropped: Option<usize> = None;
    let mut cancelled = false;
    let mut negated = false;
    for (pos, it) in items.iter().enumerate() {
        match it {
            Item::Mark(kind) => {
                if *kind == Marker::Replace {
                    // "I mean" replaces only when an action follows it.
                    let next = items.get(pos + 1);
                    let acts = matches!(next, Some(Item::Seg(s)) if is_action(s));
                    if !acts {
                        continue;
                    }
                    // "Swap A for B, I mean remove one and add the other" explains, and needs
                    // the names said before.
                    if let Some(Item::Seg(s)) = next {
                        let w = norm_of(&ws, s);
                        if w.iter()
                            .any(|x| matches!(x.as_str(), "one" | "other" | "both" | "them"))
                        {
                            continue;
                        }
                    }
                }
                if let Some(s) = kept.iter().rev().find(|s| is_action(s)) {
                    cancelled = true;
                    let v = action_verb(&norm_of(&ws, s));
                    dropped = s.iter().copied().find(|&i| Some(&ws[i].norm) == v.as_ref());
                }
                kept.clear();
            }
            Item::Neg(idx) => {
                negated = true;
                let v = verb_of(&ws, idx);
                kept.retain(|s| {
                    let same = v.is_some() && action_verb(&norm_of(&ws, s)) == v;
                    if same {
                        cancelled = true;
                    }
                    !same
                });
            }
            Item::Seg(idx) => kept.push(idx.clone()),
        }
    }
    // A marker that took nothing back ("I mean it is good", "wait") leaves the text as it is.
    if !cancelled && !negated {
        return Resolved::Unchanged;
    }
    let rest: Vec<&Vec<usize>> = kept.iter().filter(|s| is_action(s)).collect();
    let said = |lead: &str| {
        let t = kept
            .iter()
            .flat_map(|s| s.iter().map(|&i| ws[i].raw.as_str()))
            .collect::<Vec<_>>()
            .join(" ");
        Resolved::Run(format!("{lead}{t}"))
    };
    if rest.is_empty() {
        let first = kept
            .iter()
            .flatten()
            .map(|&i| ws[i].norm.as_str())
            .find(|w| {
                !matches!(
                    *w,
                    "uh" | "um" | "umm" | "okay" | "ok" | "and" | "so" | "sorry" | "no"
                )
            });
        match (first, dropped) {
            // The thing was corrected, not the wish: the verb goes on with the new thing.
            (Some("the" | "my" | "a" | "an" | "his" | "her" | "their"), Some(v)) => {
                return said(&format!("{} ", ws[v].raw));
            }
            // "Don't save it, just throw the changes away."
            (Some("just" | "only" | "instead"), _) => return said(""),
            _ => {}
        }
        return if cancelled || negated {
            Resolved::Nothing
        } else {
            Resolved::Unchanged
        };
    }
    let out = kept
        .iter()
        .flat_map(|s| s.iter().map(|&i| ws[i].raw.as_str()))
        .collect::<Vec<_>>()
        .join(" ");
    if out.split_whitespace().eq(text.split_whitespace()) {
        Resolved::Unchanged
    } else {
        Resolved::Run(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(t: &str) -> String {
        match resolve(t) {
            Resolved::Run(s) => s,
            Resolved::Unchanged => "<unchanged>".into(),
            Resolved::Nothing => "<nothing>".into(),
        }
    }

    #[test]
    fn the_demo_cancel_keeps_only_the_switch() {
        let r = run("Uh send this message No no wait wait, don't send a message. First con uh first switch to chat from work.");
        assert!(r.contains("switch to chat from work"), "{r}");
        assert!(!r.to_lowercase().contains("send"), "{r}");
    }

    #[test]
    fn paraphrased_cancels_in_other_apps() {
        assert_eq!(
            run("delete this email, no wait, don't delete it"),
            "<nothing>"
        );
        assert_eq!(run("share it. Hold on, never mind"), "<nothing>");
        assert_eq!(run("open Spotify, scratch that, open Notes"), "open Notes");
        assert_eq!(
            run("Close Slack. Actually no, minimize Slack."),
            "minimize Slack."
        );
        assert_eq!(
            run("play the song. Wait, stop. Open Safari please"),
            "Open Safari please"
        );
        assert_eq!(run("reply to Maya, cancel that"), "<nothing>");
    }

    #[test]
    fn a_correction_replaces_the_earlier_action() {
        assert_eq!(
            run("do a new tab. Sorry, I mean do a new chat."),
            "do a new chat."
        );
        assert_eq!(
            run("open the camera app, I mean open the photos app"),
            "open the photos app"
        );
    }

    #[test]
    fn a_negated_clause_alone_is_not_run() {
        assert_eq!(run("don't send it"), "<nothing>");
        assert_eq!(run("please do not close the window"), "<nothing>");
        assert_eq!(run("never delete that file"), "<nothing>");
    }

    #[test]
    fn a_negation_of_something_else_keeps_the_request() {
        assert_eq!(run("open Safari but don't close Terminal"), "open Safari");
        assert_eq!(run("don't close Safari and open Chrome"), "open Chrome");
        assert_eq!(
            run("open Mail, don't scroll, then switch to Notes"),
            "open Mail, switch to Notes"
        );
    }

    #[test]
    fn a_trailing_own_wait_is_not_a_retraction() {
        for t in [
            "Uh could you please close Chat GPT tab? I'll wait.",
            "please archive this email, I will wait",
            "open the Settings app. I can wait.",
            "scroll down, we'll wait",
            "could you mute Slack? I'm gonna wait",
        ] {
            assert_eq!(resolve(t), Resolved::Unchanged, "{t}");
        }
        // A retraction that precedes the request still replaces it.
        assert_eq!(run("close Slack. Wait, open Notes"), "open Notes");
        assert_eq!(run("close it, no wait"), "<nothing>");
    }

    #[test]
    fn ordinary_requests_and_statements_are_untouched() {
        for t in [
            "open Safari",
            "wait for the page to load",
            "wait 5 seconds then click Next",
            "hold the shift key and click",
            "stop the music",
            "cancel the download",
            "I don't know why it did that",
            "I mean it is a good idea",
            "we don't need that",
            "send this message",
            "no",
            "never mind",
            "wait",
            "forget everything",
        ] {
            assert_eq!(resolve(t), Resolved::Unchanged, "{t}");
        }
    }

    #[test]
    fn a_corrected_thing_keeps_the_verb() {
        let run = |t: &str| resolve(t);
        assert_eq!(
            run("Open lecture seven notes, um, no wait, the thesis, the older draft."),
            Resolved::Run("Open the thesis, the older draft.".into())
        );
        assert_eq!(
            run("No no, don't save it, just throw the changes away."),
            Resolved::Run("just throw the changes away.".into())
        );
        assert_eq!(
            run("Swap out Safari for Comet, I mean remove one and add the other."),
            Resolved::Unchanged
        );
        assert_eq!(run("Send this message, no no wait."), Resolved::Nothing);
    }
}
