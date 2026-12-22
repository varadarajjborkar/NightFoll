//! The turn before this one: what was asked and how it went.
//!
//! A user who is not understood says it again in other words: "Cross as in the red one", "I meant
//! the last X tab", "as in use backspace", "I asked you to delete it". Read alone those say
//! nothing, so a correction or clarification carries the previous request and its outcome to the
//! planner as a `previous request:` line. The license check also reads the previous utterance, so
//! "more" after "turn the volume down" still names the effect. Pure text; no app is named.

use super::*;

/// A turn older than this is not what a clarification refers to.
const TURN_TTL: Duration = Duration::from_secs(300);
/// How long after an action a task still counts as under way.
const CHAIN_TTL: Duration = Duration::from_secs(120);
/// Most characters of an outcome carried to the planner.
const OUTCOME_CHARS: usize = 220;

/// One finished turn.
pub(super) struct Turn {
    text: String,
    outcome: String,
    at: Instant,
}

/// The last real turn.
#[derive(Default)]
pub(super) struct Turns {
    last: Mutex<Option<Turn>>,
    /// The last turn in which something was done.
    acted: Mutex<Option<Turn>>,
}

/// Words that may open an utterance without being what it says.
const LEAD: &[&str] = &[
    "uh", "um", "uhm", "er", "ah", "hmm", "okay", "ok", "so", "well", "oh", "and", "but", "sorry",
    "wait", "hey", "yeah", "please", "no",
];

/// Verbs of saying and wanting: "I said", "I asked you", "I just wanted", "I meant".
const SAY_VERBS: &[&str] = &[
    "said",
    "say",
    "meant",
    "mean",
    "asked",
    "ask",
    "told",
    "tell",
    "wanted",
    "want",
    "mentioned",
    "requested",
    "wished",
];

/// Whether the utterance opens as a correction or a clarification of the one before it:
/// "I meant ...", "no, ...", "as in ...", "I asked you to ...", "I said ...", "not that one".
pub(crate) fn is_clarification(text: &str) -> bool {
    let all: Vec<String> = text
        .to_lowercase()
        .replace('\u{2019}', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    if all.is_empty() {
        return false;
    }
    // "no" opens a correction itself ("no, the other one"), also behind another lead word.
    if all
        .iter()
        .take(3)
        .any(|w| matches!(w.as_str(), "no" | "nope" | "nah"))
        && all.len() > 1
    {
        return true;
    }
    // "Cross as in the red one": the clarifying "as in" sits a word or two into the sentence.
    if all.windows(2).take(5).any(|p| p[0] == "as" && p[1] == "in") {
        return true;
    }
    let ws: Vec<&str> = all
        .iter()
        .map(String::as_str)
        .skip_while(|w| LEAD.contains(w))
        .collect();
    // "not that one", "that's not what I meant", "not the first"
    if matches!(ws.first(), Some(&"not")) && ws.len() > 1 {
        return true;
    }
    if ws.len() >= 3
        && matches!(ws[0], "that" | "that's" | "thats" | "it" | "it's")
        && ws[1..4.min(ws.len())].contains(&"not")
    {
        return true;
    }
    // "I (just|really|actually) (said|meant|asked ...)", "what I meant", "I did not say"
    let mut it = ws.iter().copied().peekable();
    if ws.first() == Some(&"what") {
        it.next();
    }
    if matches!(it.peek(), Some(&"i")) {
        it.next();
        while matches!(
            it.peek(),
            Some(
                &"just"
                    | &"really"
                    | &"actually"
                    | &"only"
                    | &"already"
                    | &"did"
                    | &"didn't"
                    | &"do"
                    | &"not"
            )
        ) {
            it.next();
        }
        if it.peek().is_some_and(|w| SAY_VERBS.contains(w)) {
            return true;
        }
    }
    // "you didn't ...", "you did not ...": a correction of what was done (the gate reads it too)
    nf_chains::gate::is_correction(text)
}

impl Agent {
    /// Remember a finished turn. An empty input (only "uh") is not a turn.
    pub(super) fn record_turn(&self, text: &str, rep: &RequestReport) {
        if rep.rules.iter().any(|r| r == "empty_input") {
            return;
        }
        let turn = Turn {
            text: text.trim().to_string(),
            outcome: outcome_of(rep),
            at: Instant::now(),
        };
        if rep
            .calls
            .iter()
            .any(|c| c.ok == Some(true) && !perception::is_read_tool(&c.tool))
        {
            *self.turns.acted.lock().unwrap_or_else(|e| e.into_inner()) = Some(Turn {
                text: turn.text.clone(),
                outcome: turn.outcome.clone(),
                at: turn.at,
            });
        }
        *self.turns.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(turn);
    }

    /// The request last acted on and how it went, while that task is under way.
    pub(super) fn under_way(&self) -> Option<String> {
        let g = self.turns.acted.lock().unwrap_or_else(|e| e.into_inner());
        g.as_ref().filter(|t| t.at.elapsed() <= CHAIN_TTL).map(|t| {
            format!(
                "They asked: \"{}\" -> {}",
                t.text.replace('"', "'"),
                t.outcome
            )
        })
    }

    /// The text of the turn before this one, while it is recent.
    pub(super) fn previous_text(&self) -> Option<String> {
        let g = self.turns.last.lock().unwrap_or_else(|e| e.into_inner());
        g.as_ref()
            .filter(|t| t.at.elapsed() <= TURN_TTL)
            .map(|t| t.text.clone())
    }

    /// Whether `text` corrects or clarifies a turn that is still recent.
    pub(super) fn is_follow_up(&self, text: &str) -> bool {
        self.previous_text().is_some() && is_clarification(text)
    }

    /// The `previous request:` line for the planner when `text` corrects or clarifies the turn
    /// before it; `None` for every other utterance.
    pub(super) fn previous_request_line(&self, text: &str) -> Option<String> {
        if !is_clarification(text) {
            return None;
        }
        let g = self.turns.last.lock().unwrap_or_else(|e| e.into_inner());
        let t = g.as_ref().filter(|t| t.at.elapsed() <= TURN_TTL)?;
        Some(format!(
            "previous request: \"{}\" -> {}",
            t.text.replace('"', "'"),
            t.outcome
        ))
    }
}

/// How a request went, in one short line: done, failed, refused, asked or answered.
fn outcome_of(rep: &RequestReport) -> String {
    let clip = |s: &str| -> String {
        let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
        if s.chars().count() > OUTCOME_CHARS {
            let cut: String = s.chars().take(OUTCOME_CHARS).collect();
            format!("{cut}...")
        } else {
            s
        }
    };
    if let Some(r) = rep.refusals.first() {
        return format!("refused: {}", clip(r));
    }
    let msg = clip(&rep.message);
    match rep.route {
        Route::Reply => format!("asked or answered: {msg}"),
        Route::Refused => format!("refused: {msg}"),
        Route::Cancelled => "cancelled".to_string(),
        Route::Error => format!("error: {msg}"),
        Route::Ignored => "nothing was done".to_string(),
        _ if rep.calls.is_empty() => format!("nothing ran: {msg}"),
        _ if rep.succeeded() => format!("done: {msg}"),
        _ => format!("failed: {msg}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrections_and_clarifications_are_recognised_in_any_wording() {
        for t in [
            "Cross, Cross as in the red one, red option,",
            "I meant the last X tab",
            "as in use backspace to completely delete it.",
            "Uh I asked you to delete whatever is typed in there.",
            "I said open trash.",
            "no, the other one",
            "No the blue folder",
            "I just wanted the second tab",
            "I did not say close it",
            "not that one",
            "that's not what I meant",
            "Sorry, I meant the Notes app",
            "what I meant was the chat",
            "Close, as in the window",
            "You didn't search Reddit on Chrome.",
        ] {
            assert!(is_clarification(t), "{t}");
        }
        for t in [
            "open Safari",
            "scroll down",
            "close the tab",
            "okay",
            "Please press cross on finder",
            "turn the volume down twenty percent",
            "I need to see the notifications",
            "yes",
            "I'll close it",
            "the other tab",
            "",
        ] {
            assert!(!is_clarification(t), "{t}");
        }
    }
}
