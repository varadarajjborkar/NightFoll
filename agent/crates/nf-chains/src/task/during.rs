//! What a new utterance means while a task runs.
//!
//! One foreground, one cursor: two tasks never interleave. A stop word cancels the task. A
//! correction amends the step in hand or a later one ("no, send it to Aaryan"). Anything else is a
//! new request: it is queued, the user is told so, and it runs after the task finishes.

use super::ledger::Ledger;
use super::steps::{classify, clean, Kind};

/// What was heard.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// Stop the task now.
    Cancel,
    /// A correction: the corrected request, with the retraction words removed.
    Amend(String),
    /// A new request: run it after the task.
    Queue(String),
}

/// Words a stop request is made of.
const STOP_WORDS: &[&str] = &["stop", "cancel", "abort", "halt", "enough", "nevermind"];
const STOP_FILL: &[&str] = &[
    "it",
    "that",
    "this",
    "the",
    "task",
    "please",
    "everything",
    "now",
    "uh",
    "um",
    "okay",
    "ok",
    "doing",
    "all",
    "of",
    "and",
    "no",
    "wait",
    "hold",
    "on",
    "right",
    "thats",
    "that's",
    "just",
    "never",
    "mind",
    "forget",
    "right",
    "there",
    "here",
    "yes",
    "oh",
    "hey",
    "yo",
    "i",
    "said",
    "stopping",
    "do",
    "not",
    "dont",
    "don't",
    "continue",
    "go",
    "anymore",
    "more",
    "any",
    "kindly",
];

/// Words that start a correction.
const RETRACT: &[&str] = &[
    "no", "nope", "nah", "actually", "wait", "sorry", "oops", "not", "instead", "rather",
];

/// Whether the utterance is only a stop request ("stop", "cancel that", "never mind, stop it").
pub fn is_stop(text: &str) -> bool {
    let ws: Vec<String> = text
        .split_whitespace()
        .map(clean)
        .filter(|w| !w.is_empty())
        .collect();
    if ws.is_empty() || ws.len() > 8 {
        return false;
    }
    let has_stop = ws.iter().any(|w| STOP_WORDS.contains(&w.as_str()))
        || ws.windows(2).any(|p| p[0] == "never" && p[1] == "mind")
        || ws
            .windows(2)
            .any(|p| p[0] == "forget" && matches!(p[1].as_str(), "it" | "that"));
    has_stop
        && ws
            .iter()
            .all(|w| STOP_WORDS.contains(&w.as_str()) || STOP_FILL.contains(&w.as_str()))
}

/// The correction inside an utterance: the words after the retraction marker, when they say what
/// to do instead. `None` when it does not start with a retraction.
pub fn correction_of(text: &str) -> Option<String> {
    let ws: Vec<&str> = text.split_whitespace().collect();
    let mut i = 0;
    let mut marked = false;
    while i < ws.len() {
        let c = clean(ws[i]);
        let two = ws.get(i + 1).map(|w| clean(w)).unwrap_or_default();
        if c.is_empty() || matches!(c.as_str(), "uh" | "um" | "umm" | "so" | "hey") {
            i += 1;
        } else if RETRACT.contains(&c.as_str()) {
            marked = true;
            i += 1;
        } else if (c == "i" && matches!(two.as_str(), "meant" | "mean" | "said" | "wanted"))
            || (c == "make" && two == "it")
            || (c == "change" && two == "it")
        {
            marked = true;
            i += 2;
            if matches!(c.as_str(), "make" | "change") {
                // "make it ..." keeps "it" as part of the rest
                i -= 1;
            }
        } else if marked && matches!(c.as_str(), "i" | "just" | "please") {
            i += 1;
        } else {
            break;
        }
    }
    if !marked || i >= ws.len() {
        return None;
    }
    let rest = ws[i..].join(" ");
    let k = classify(&rest);
    let has_verb = !matches!(k, Kind::Other) || nf_chains_has_verb(&rest);
    has_verb.then_some(rest)
}

fn nf_chains_has_verb(text: &str) -> bool {
    crate::gate::has_verb(text)
}

/// Lead-in clauses that only say when the new request runs ("until you do that, ...").
const QUEUE_LEADS: &[&str] = &[
    "until you do that",
    "until you are done",
    "until you finish",
    "when you are done",
    "when you re done",
    "when you finish",
    "once you are done",
    "once you finish",
    "after you finish",
    "after you are done",
    "after that",
    "after this",
    "when that is done",
    "meanwhile",
    "in the meantime",
    "also",
    "and also",
    "and then",
    "then",
];

/// The request to queue, without the clause that says when it runs.
pub fn queue_request(text: &str) -> String {
    let t = text.trim();
    let low = t.to_lowercase();
    for lead in QUEUE_LEADS {
        if let Some(rest) = low.strip_prefix(lead) {
            if rest.is_empty() || rest.starts_with([',', ' ', '.']) {
                let cut = t.len() - rest.len();
                let tail = t[cut..].trim_start_matches([',', ' ', '.']).trim();
                if !tail.is_empty() {
                    return tail.to_string();
                }
            }
        }
    }
    t.to_string()
}

/// Classify what was said while a task runs.
pub fn hear(text: &str) -> Heard {
    if is_stop(text) {
        return Heard::Cancel;
    }
    if let Some(rest) = correction_of(text) {
        return Heard::Amend(rest);
    }
    Heard::Queue(queue_request(text))
}

/// The line to say when a request is queued.
pub fn queued_line(text: &str, running: &str) -> String {
    let t = text.trim().trim_end_matches(['.', '?', '!']);
    let r = running.trim().trim_end_matches(['.', '?', '!']);
    let r: String = if r.chars().count() > 50 {
        format!("{}...", r.chars().take(50).collect::<String>())
    } else {
        r.to_string()
    };
    format!("Queued: \"{t}\". I will do it after I finish \"{r}\".")
}

/// Split the words after "send" into the contact and the message, using the names the screen
/// shows. `None` when no name in the roster is in it.
pub fn split_message(rest: &str, roster: &[String]) -> Option<(String, String)> {
    super::contacts::pick(rest, roster).map(|p| (p.name, p.text))
}

/// Apply a correction to the task: it replaces the step in hand, or a later step of the same
/// kind, and keeps what the old step carried (the message text) when the correction only names
/// another target. Returns the index changed. `roster` is the contacts the screen shows.
pub fn amend(ledger: &mut Ledger, correction: &str, roster: &[String]) -> Option<usize> {
    let new_kind = classify(correction);
    let open: Vec<usize> = ledger
        .steps
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            matches!(
                s.status,
                super::ledger::Status::Pending | super::ledger::Status::Running
            )
        })
        .map(|(i, _)| i)
        .collect();
    let same = |a: &Kind, b: &Kind| std::mem::discriminant(a) == std::mem::discriminant(b);
    let at = open
        .iter()
        .copied()
        .find(|&i| same(&ledger.steps[i].kind, &new_kind))
        .or_else(|| open.first().copied())?;
    let mut text = correction.to_string();
    if let (Kind::Message(old), Kind::Message(new)) = (&ledger.steps[at].kind, &new_kind) {
        if let (Some((_, old_text)), Some((new_name, new_text))) =
            (split_message(old, roster), split_message(new, roster))
        {
            let keep = if new_text.trim().is_empty() || is_pronoun_text(&new_text) {
                old_text
            } else {
                new_text
            };
            text = format!("send {new_name} {keep}");
        }
    }
    if text == correction {
        // No contact names to merge by: the planner gets the correction and what it replaces.
        let old = ledger.steps[at].text.clone();
        if !old.is_empty() && old != correction {
            text = format!("{correction} (this replaces: {old})");
        }
    }
    ledger.amend(at, &text).then_some(at)
}

fn is_pronoun_text(t: &str) -> bool {
    t.split_whitespace().map(clean).all(|w| {
        matches!(
            w.as_str(),
            "it" | "that" | "this" | "the" | "same" | "message"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_words_cancel() {
        for t in [
            "stop",
            "Stop it.",
            "cancel that",
            "never mind",
            "no wait stop",
            "uh stop please",
            "forget it",
            "abort",
        ] {
            assert!(is_stop(t), "{t}");
            assert_eq!(hear(t), Heard::Cancel, "{t}");
        }
        for t in [
            "stop the music",
            "open Comet",
            "don't stop me now i want to open notes",
            "play the video",
        ] {
            assert!(!is_stop(t), "{t}");
        }
    }

    #[test]
    fn a_correction_amends_and_a_new_request_queues() {
        assert_eq!(
            hear("no, send it to Aaryan"),
            Heard::Amend("send it to Aaryan".into())
        );
        assert_eq!(
            hear("actually I meant open Notes"),
            Heard::Amend("open Notes".into())
        );
        assert_eq!(
            hear("until you do that, open Comet and play the video"),
            Heard::Queue("open Comet and play the video".into())
        );
        assert_eq!(queue_request("when you are done open Notes"), "open Notes");
        assert_eq!(queue_request("also open Comet"), "open Comet");
        assert_eq!(hear("open Comet"), Heard::Queue("open Comet".into()));
        // a bare "no" says nothing to amend
        assert!(matches!(hear("no"), Heard::Queue(_)));
    }

    #[test]
    fn the_queued_line_names_both_requests() {
        let l = queued_line("open Comet and play the video", "open Notes, type hello");
        assert!(l.starts_with("Queued: \"open Comet and play the video\""));
        assert!(l.contains("after I finish"));
    }

    fn roster() -> Vec<String> {
        [
            "Pranit Shetty",
            "Prajwal Rao",
            "Aaryan Bains",
            "Aryan Singhal",
            "Mom",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    #[test]
    fn the_name_and_the_message_are_split_by_the_names_on_screen() {
        assert_eq!(
            split_message("Pranit Shetty hi", &roster()),
            Some(("Pranit Shetty".into(), "hi".into()))
        );
        assert_eq!(
            split_message("hello there to Mom", &roster()),
            Some(("Mom".into(), "hello there".into()))
        );
        let (n, t) = split_message("Ryan Bains saying I am late", &roster()).unwrap();
        assert_eq!(n, "Aaryan Bains");
        assert_eq!(t, "I am late");
    }

    #[test]
    fn a_correction_keeps_the_message_and_changes_the_contact() {
        let mut l = Ledger::new(
            "open WhatsApp and send Pranit hi",
            &["open WhatsApp".into(), "send Pranit Shetty hi".into()],
        );
        l.finish(0, "opened WhatsApp", "front", "front", true);
        let at = amend(&mut l, "send it to Aaryan Bains", &roster()).unwrap();
        assert_eq!(at, 1);
        assert_eq!(l.steps[1].text, "send Aaryan Bains hi");
    }
}
