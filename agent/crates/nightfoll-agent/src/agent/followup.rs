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
/// Commands kept in the rolling log.
const LOG_TURNS: usize = 10;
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
    /// The last [`LOG_TURNS`] turns, oldest first.
    log: Mutex<Vec<Turn>>,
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

/// Whether the utterance leans on the one before it without correcting it: "and Daybook too",
/// "same for this one", "another one at eight", "the newer one".
pub(crate) fn carries_on(text: &str) -> bool {
    let low = text.to_lowercase().replace('\u{2019}', "'");
    let all: Vec<&str> = low
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .collect();
    let body: Vec<&str> = all
        .iter()
        .copied()
        .skip_while(|w| LEAD.contains(w))
        .collect();
    if body.is_empty() || body.len() > 14 {
        return false;
    }
    let has = |w: &str| body.contains(&w);
    let lead_and = all
        .iter()
        .take_while(|w| LEAD.contains(w))
        .any(|w| *w == "and");
    lead_and
        || has("too")
        || has("same")
        || has("another")
        || has("again")
        || low.contains("as well")
        || (body.len() <= 6
            && !super::evidence::clearly_asks(text)
            && (matches!(body[0], "the" | "that" | "this" | "both" | "all") || has("one")))
}

/// The opposite of `last` when `text` asks for it and names nothing else.
fn turn_back(text: &str, last: &ToolCall) -> Option<ToolCall> {
    let low = text.to_lowercase();
    let w: Vec<&str> = low
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty() && !LEAD.contains(w))
        .collect();
    let has = |l: &[&str]| w.iter().any(|x| l.contains(x));
    if w.len() > 8 || !has(&["it", "that", "again", "back"]) || low.trim_end().ends_with('?') {
        return None;
    }
    match last.name.as_str() {
        "display_set_dark_mode" => {
            let was = last.arguments.get("enabled").and_then(Value::as_bool)?;
            let acts = has(&[
                "switch", "change", "turn", "set", "put", "make", "go", "bring",
            ]);
            let to = if has(&["light", "bright"]) {
                false
            } else if has(&["dark"]) {
                true
            } else if has(&["back"]) && has(&["how", "was", "before", "normal", "back"]) {
                !was
            } else {
                return None;
            };
            acts.then(|| ToolCall::new("display_set_dark_mode", json!({ "enabled": to })))
        }
        "menu_select" => {
            let mut path: Vec<String> = last
                .arguments
                .get("path")?
                .as_array()?
                .iter()
                .filter_map(|p| p.as_str().map(str::to_string))
                .collect();
            let command = path.last()?.clone();
            let (verb, thing) = command.split_once(' ')?;
            let other = match verb {
                "Hide" if has(&["show", "bring", "unhide", "back"]) => "Show",
                "Show" if has(&["hide", "away", "remove"]) => "Hide",
                _ => return None,
            };
            // "Show the toolbar again" names something: only the thing that was hidden is meant.
            let words: Vec<String> = thing
                .to_lowercase()
                .split_whitespace()
                .map(str::to_string)
                .collect();
            const PLAIN: &[&str] = &[
                "show", "bring", "unhide", "back", "hide", "away", "remove", "it", "that", "again",
                "the", "get", "can", "you", "me", "now",
            ];
            if !w
                .iter()
                .all(|x| PLAIN.contains(x) || words.iter().any(|t| t == x))
            {
                return None;
            }
            *path.last_mut()? = format!("{other} {thing}");
            Some(ToolCall::new("menu_select", json!({ "path": path })))
        }
        _ => None,
    }
}

impl Agent {
    /// Remember a finished turn. An empty input (only "uh") is not a turn.
    pub(super) fn record_turn(&self, text: &str, rep: &RequestReport) {
        if rep.rules.iter().any(|r| r == "empty_input") {
            return;
        }
        self.note_own_acts(rep);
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
        let mut log = self.turns.log.lock().unwrap_or_else(|e| e.into_inner());
        log.push(Turn {
            text: turn.text.clone(),
            outcome: turn.outcome.clone(),
            at: turn.at,
        });
        let extra = log.len().saturating_sub(LOG_TURNS);
        log.drain(..extra);
        drop(log);
        *self.turns.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(turn);
    }

    /// The commands before this one and how each went, oldest first, as a chat goes on. Written
    /// from what ran, never by a model.
    pub(super) fn rolling(&self, text: &str) -> Vec<(String, String)> {
        let g = self.turns.log.lock().unwrap_or_else(|e| e.into_inner());
        // Without the log only a sentence that leans on the one before it carries that one.
        // "Old photos", after "which folder?": a few words with no command in them answer.
        let answers = g.last().is_some_and(|t| t.outcome.contains('?'))
            && text.split_whitespace().count() <= 6
            && !super::evidence::clearly_asks(text);
        let from = if self.rolling_log {
            0
        } else if answers || is_clarification(text) || carries_on(text) {
            // "And the other one too", "old photos": what the first of them asked for counts for all.
            let mut i = g.len().saturating_sub(1);
            while i > 0 && g.len() - i < 3 && carries_on(&g[i].text) {
                i -= 1;
            }
            i
        } else {
            g.len()
        };
        g[from..]
            .iter()
            .filter(|t| t.at.elapsed() <= TURN_TTL)
            .map(|t| (t.text.clone(), t.outcome.clone()))
            .collect()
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

    /// What came of the turn before this one, while it is recent.
    pub(super) fn last_outcome(&self) -> Option<String> {
        let g = self.turns.log.lock().unwrap_or_else(|e| e.into_inner());
        // "Yeah, sure." in between changes nothing.
        g.iter()
            .rev()
            .find(|t| t.outcome != "nothing was done")
            .filter(|t| t.at.elapsed() <= TURN_TTL)
            .map(|t| t.outcome.clone())
    }

    /// The text of the turn before this one, while it is recent.
    pub(super) fn previous_text(&self) -> Option<String> {
        let g = self.turns.last.lock().unwrap_or_else(|e| e.into_inner());
        g.as_ref()
            .filter(|t| t.at.elapsed() <= TURN_TTL)
            .map(|t| t.text.clone())
    }

    /// "Switch it back to light" after dark mode, "show it again" after Hide Sidebar: the last act
    /// the other way round.
    pub(super) fn turned_back(&self, text: &str, rep: &mut RequestReport) -> Option<Vec<ToolCall>> {
        if !self.finish_requests {
            return None;
        }
        let last = self
            .context_snapshot()
            .last_call
            .filter(|l| l.age_s <= 120)?;
        let call = turn_back(text, &last.call)?;
        rep.rules.push("turned_back".into());
        Some(vec![call])
    }

    /// "And Daybook too", "and do the same for this one": the act of the last request on the app
    /// that is named now, or on the one in front for "this".
    pub(super) async fn same_again(
        &self,
        tr: &Transcript,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Vec<ToolCall>> {
        if !self.finish_requests || !carries_on(&tr.text) {
            return None;
        }
        let low = tr.text.to_lowercase();
        let w: Vec<&str> = low
            .split(|c: char| !(c.is_alphanumeric() || c == '\''))
            .filter(|w| !w.is_empty() && !LEAD.contains(w))
            .collect();
        let same = w.contains(&"same");
        let too = w.last() == Some(&"too") || low.contains("as well");
        // "Open Helium browser, one and the same": it says what to do, and that is not the last act.
        let says_an_act = w.iter().any(|x| {
            matches!(
                *x,
                "open" | "launch" | "start" | "close" | "quit" | "minimize" | "maximize" | "hide"
            )
        });
        if same && says_an_act {
            return None;
        }
        if !(same || too) || (nf_chains::gate::has_request(&tr.text) && !same) || w.len() > 9 {
            return None;
        }
        let last = self.context_snapshot().last_call?;
        const ACTS: &[&str] = &[
            "app_open",
            "app_quit",
            "app_hide",
            "dock_add",
            "dock_remove",
            "window_minimize",
            "window_maximize",
            "window_close",
        ];
        if last.age_s > 120
            || !ACTS.contains(&last.call.name.as_str())
            || last.call.arguments.get("app").is_none()
        {
            return None;
        }
        let front = self.refresh_front(cancel).await;
        let named = self.fast.resolver().apps().named_apps(&tr.text);
        let app = match named.as_slice() {
            [one] => self
                .fast
                .resolver()
                .apps()
                .resolve(one, false)
                .map(|h| h.name.clone())?,
            [] if low.contains("this one") || low.contains("this window") => front?,
            // An app that does not run now: its name as said ("And Daybook too").
            [] if too => {
                let name: Vec<&str> = tr
                    .text
                    .split_whitespace()
                    .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
                    .filter(|w| !LEAD.contains(&w.to_lowercase().as_str()))
                    .filter(|w| w.starts_with(char::is_uppercase))
                    .collect();
                if name.is_empty() || name.len() > 3 {
                    return None;
                }
                name.join(" ")
            }
            _ => return None,
        };
        rep.rules.push("same_again".into());
        Some(vec![ToolCall::new(&last.call.name, json!({ "app": app }))])
    }

    /// The words of the request, with those of the one before it where it leans on that.
    pub(super) fn with_before(&self, text: &str) -> String {
        let log = self.rolling(text);
        // The whole log is a chat to read, not one request.
        let from = if self.rolling_log {
            log.len().saturating_sub(1)
        } else {
            0
        };
        log[from..]
            .iter()
            .map(|(t, _)| t.as_str())
            .chain([text])
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Whether `text` corrects or clarifies a turn that is still recent.
    pub(super) fn is_follow_up(&self, text: &str) -> bool {
        self.previous_text().is_some() && is_clarification(text)
    }

    /// The `previous request:` line for the planner when `text` corrects or clarifies the turn
    /// before it; `None` for every other utterance.
    pub(super) fn previous_request_line(&self, text: &str) -> Option<String> {
        if !is_clarification(text) && !(self.finish_requests && carries_on(text)) {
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
    fn the_last_act_is_turned_round() {
        let dark = ToolCall::new("display_set_dark_mode", json!({ "enabled": true }));
        let hide = ToolCall::new("menu_select", json!({ "path": ["View", "Hide Sidebar"] }));
        let light = turn_back("okay switch it back to light", &dark).expect("a call");
        assert_eq!(light.arguments, json!({ "enabled": false }));
        assert_eq!(
            turn_back("Change it back.", &dark).map(|c| c.arguments),
            Some(json!({ "enabled": false }))
        );
        for t in ["show it again", "bring it back", "Show the sidebar again"] {
            let c = turn_back(t, &hide).expect(t);
            assert_eq!(
                c.arguments,
                json!({ "path": ["View", "Show Sidebar"] }),
                "{t}"
            );
        }
        assert!(turn_back("show me the toolbar again", &hide).is_none());
        assert!(turn_back("is it dark now?", &dark).is_none());
        assert!(turn_back("open it again", &dark).is_none());
    }

    #[test]
    fn a_short_answer_leans_on_the_request_before_it() {
        for t in [
            "The recipes one.",
            "The one in the bottom row.",
            "And the other one too.",
            "The newer one, v4.",
        ] {
            assert!(carries_on(t), "{t}");
        }
        assert!(!carries_on("Open the notes"));
    }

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
