//! Requests that hold several steps ("open WhatsApp and click the chat called me, then type
//! hi"). A model that gets the whole sentence plans every step from the screen as it is now, and
//! the second step never sees what the first one did (demo v3: the chat was clicked while the
//! terminal was still in front). A clear chain is split into its steps, each step runs as a
//! request of its own on fresh screen state, and the chain stops at the first step that did not
//! go through.

use super::*;
use nf_fastpath::AppIndex;

/// Most steps one request is split into; a longer one goes to the planner whole.
const MAX_STEPS: usize = 4;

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
    "scrolls", "dismiss", "accept", "allow", "deny", "react", "double", "right",
];

/// First verbs whose rest is text that may hold "and" or a comma: such a request is not split.
const TEXT_VERBS: &[&str] = &[
    "type", "write", "say", "tell", "search", "google", "ask", "remind", "text", "message",
    "reply", "find", "look",
];

/// Words that may come before the verb of a step.
const LEAD: &[&str] = &[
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
    "like",
    "mean",
    "sorry",
    "yeah",
    "alright",
    "anyway",
    "anyways",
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
        // "this time please close ...", "one more time, close ...": a lead-in, not a step.
        if matches!(w, "this" | "next" | "one") && ws.get(i + 1).is_some_and(|n| n == "time") {
            i += 2;
            continue;
        }
        if COMMAND_VERBS.contains(&w)
            && !(LEAD.contains(&w) && i + 1 < ws.len() && is_lead_chain(&ws[i + 1..]))
        {
            return Some(w.to_string());
        }
        if LEAD.contains(&w) {
            i += 1;
            continue;
        }
        return None;
    }
    None
}

/// Whether every word is a lead word (so a verb-like lead word before them is only a lead).
fn is_lead_chain(ws: &[String]) -> bool {
    ws.iter()
        .all(|w| w.is_empty() || LEAD.contains(&w.as_str()))
}

/// How many words a piece has once the lead words are gone.
fn body_words(piece: &str) -> usize {
    piece
        .split_whitespace()
        .map(clean)
        .filter(|w| !w.is_empty())
        .skip_while(|w| LEAD.contains(&w.as_str()) && !COMMAND_VERBS.contains(&w.as_str()))
        .count()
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

/// The steps of a request that clearly holds several, or `None` for a single request.
pub(crate) fn split_chain(text: &str, apps: &AppIndex) -> Option<Vec<String>> {
    if text.contains(['"', '\u{201c}']) {
        return None;
    }
    // Keep "Pages and Numbers" in one piece.
    let mut guarded = text.to_string();
    for n in apps.names_with_and() {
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
        let verb = lead_verb(&piece);
        let command = verb.is_some() && body_words(&piece) >= 2;
        if command {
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
    if first_verb
        .as_deref()
        .is_some_and(|v| TEXT_VERBS.contains(&v))
    {
        return None;
    }
    // A step that starts with a text verb takes the rest of the request: leave it whole.
    Some(
        steps
            .into_iter()
            .map(|(t, _)| {
                t.replace(" & ", " and ")
                    .trim()
                    .trim_end_matches([',', ';'])
                    .to_string()
            })
            .collect(),
    )
}

/// Whether a step after the first works on what the steps before it put on the screen (a click,
/// a scroll, typing, a like). Steps that stand alone ("quit Slack", "close Notes") are left to
/// the planner as one plan, which already stops at the first call that fails.
pub(crate) fn needs_screen_state(steps: &[String]) -> bool {
    steps.iter().skip(1).any(|s| {
        nf_screen::is_screen_request(s, false)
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

/// "try again", "retry", "do that again", "please try that once more": the request before.
pub(crate) fn is_retry(text: &str) -> bool {
    let t: Vec<String> = text
        .split_whitespace()
        .map(clean)
        .filter(|w| !w.is_empty())
        .collect();
    let t: Vec<&str> = t
        .iter()
        .map(String::as_str)
        .filter(|w| {
            !matches!(
                *w,
                "could"
                    | "you"
                    | "please"
                    | "can"
                    | "would"
                    | "uh"
                    | "um"
                    | "okay"
                    | "ok"
                    | "just"
                    | "hey"
                    | "yo"
                    | "so"
                    | "now"
                    | "again"
                    | "once"
                    | "more"
                    | "one"
                    | "time"
                    | "that"
                    | "it"
                    | "this"
                    | "the"
                    | "same"
                    | "thing"
                    | "do"
            )
        })
        .collect();
    let said = text.to_lowercase();
    let asks = said.contains("try") || said.contains("retry") || said.contains("redo");
    asks && t
        .iter()
        .all(|w| matches!(*w, "try" | "retry" | "redo" | "i" | "ask" | "asked"))
        && !t.is_empty()
}

/// The app a request names last with "in", "on", "inside" or "within" ("click the chat called me
/// in WhatsApp"), as spoken. Only a name that ends the request counts.
pub(crate) fn trailing_app(text: &str, apps: &AppIndex) -> Option<String> {
    let ws: Vec<&str> = text
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '&')))
        .filter(|w| !w.is_empty())
        .collect();
    let mut ws: Vec<&str> = ws;
    while ws.last().is_some_and(|w| {
        matches!(
            w.to_lowercase().as_str(),
            "app" | "application" | "window" | "please"
        )
    }) {
        ws.pop();
    }
    for n in (1..=3usize).rev() {
        if ws.len() < n + 1 {
            continue;
        }
        let prep = ws[ws.len() - n - 1].to_lowercase();
        if !matches!(prep.as_str(), "in" | "on" | "inside" | "within") {
            continue;
        }
        let cand = ws[ws.len() - n..].join(" ");
        if apps.resolve(&cand, false).is_some() {
            return Some(cand);
        }
    }
    None
}

impl Agent {
    /// Run one request end to end. A request that holds several clear steps runs them one after
    /// the other, each on fresh state, and stops at the first that did not go through.
    pub async fn handle(&self, tr: Transcript) -> RequestReport {
        // "send this, no wait, don't send, first switch to chat": what was taken back never runs,
        // on any route, chain or not. Only the clauses after the last retraction go on.
        let mut cancel_rule = None;
        let tr = match nf_chains::cancel::resolve(&tr.text) {
            nf_chains::cancel::Resolved::Unchanged => tr,
            nf_chains::cancel::Resolved::Run(text) => {
                cancel_rule = Some(format!("{}:kept `{text}`", nf_chains::cancel::RULE));
                Transcript { text, ..tr }
            }
            nf_chains::cancel::Resolved::Nothing => {
                let mut rep = RequestReport::new(Trace::new().id().to_string(), tr.text.clone());
                rep.rules
                    .push(format!("{}:nothing left", nf_chains::cancel::RULE));
                rep.route = Route::Ignored;
                rep.message = "Cancelled, so I did nothing.".into();
                return rep;
            }
        };
        let mut rep = self.handle_text(tr).await;
        if let Some(r) = cancel_rule {
            rep.rules.insert(0, r);
        }
        rep
    }

    async fn handle_text(&self, tr: Transcript) -> RequestReport {
        // "Could you please try again?" means the request before it.
        let mut tr = tr;
        if is_retry(&tr.text) {
            let last = self
                .last_said
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(last) = last {
                tr.text = last;
            }
        }
        let rep = match self.chain_of(&tr) {
            Some(steps) => self.handle_chain(tr.clone(), steps).await,
            None => self.handle_one(tr.clone()).await,
        };
        if rep.route != Route::Ignored && !is_retry(&tr.text) {
            *self.last_said.lock().unwrap_or_else(|e| e.into_inner()) = Some(tr.text.clone());
        }
        self.record_turn(&tr.text, &rep);
        rep
    }

    /// The steps of the request when it is a chain the fast path and the skills do not take whole.
    fn chain_of(&self, tr: &Transcript) -> Option<Vec<String>> {
        let apps = self.fast.resolver().apps().clone();
        let ctx = self.context_snapshot();
        // A chain also splits when a step depends on what was done before it ("undo", "again",
        // "reopen the tab") and the others do not: the planner would plan it from the wrong state.
        let mixed = |s: &[String]| {
            let history_bound = |x: &String| match self.fast.decide(x, &ctx) {
                Decision::Match(m) => m.rules.iter().any(|r| {
                    r.starts_with("key.undo")
                        || r.starts_with("key.redo")
                        || r.starts_with("key.reopen")
                        || r.starts_with("repeat.")
                }),
                Decision::Defer(_) => false,
            };
            s.iter().any(history_bound) && !s.iter().all(history_bound)
        };
        let steps = split_chain(&tr.text, &apps).filter(|s| needs_screen_state(s) || mixed(s))?;
        if matches!(
            self.fast.decide(&tr.text, &self.context_snapshot()),
            Decision::Match(_)
        ) || self.compose_plan(tr).is_some()
        {
            return None;
        }
        Some(steps)
    }

    fn step_failed(r: &RequestReport) -> bool {
        matches!(
            r.route,
            Route::Error | Route::Cancelled | Route::Refused | Route::Reply
        ) || r.calls.iter().any(|c| c.ok != Some(true))
    }

    async fn handle_chain(&self, tr: Transcript, steps: Vec<String>) -> RequestReport {
        let started = Instant::now();
        let mut merged: Option<RequestReport> = None;
        let mut said: Vec<String> = Vec::new();
        let n = steps.len();
        for (i, step) in steps.into_iter().enumerate() {
            let mut t = tr.clone();
            t.text = step;
            if i > 0 {
                t.words.clear();
                t.stt_latency_ms = None;
            }
            let before = self.chain_before(&CancelToken::default()).await;
            let sub = self.handle_one(t).await;
            let mut failed = Self::step_failed(&sub);
            if !failed {
                if let Some(line) = self
                    .chain_after(before, &sub, &CancelToken::default())
                    .await
                {
                    said.push(line);
                    failed = true;
                }
            }
            let launched = sub.calls.iter().any(|c| {
                matches!(
                    c.tool.as_str(),
                    "app_open" | "app_focus" | "browser_open_url" | "file_open"
                )
            });
            let acted = !sub.calls.is_empty();
            if !sub.message.trim().is_empty() {
                said.push(sub.message.trim().to_string());
            }
            match merged.as_mut() {
                None => merged = Some(sub),
                Some(m) => absorb(m, sub),
            }
            if failed {
                if i + 1 < n {
                    said.push("I stopped there.".into());
                }
                break;
            }
            if i + 1 < n && acted {
                // The next step reads the screen the last one left.
                let cfg = &self.cfg.perception;
                let wait = if launched {
                    cfg.launch_wait_ms
                } else {
                    cfg.start_wait_ms
                };
                Self::nap(Duration::from_millis(wait), &CancelToken::default()).await;
            }
        }
        let mut rep = merged.unwrap_or_else(|| RequestReport::new(String::new(), tr.text.clone()));
        rep.transcript = tr.text.clone();
        rep.message = said.join(" ");
        rep.rules.push("chain".into());
        rep.total_ms = started.elapsed().as_secs_f64() * 1000.0;
        rep
    }

    /// "click the chat called me in WhatsApp" with another app in front: bring WhatsApp up
    /// first (the click must land in it). Does nothing when the app is already in front, is not
    /// running, or the request is not one the skills take whole.
    pub(super) async fn focus_named_app(
        &self,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) {
        let apps = self.fast.resolver().apps().clone();
        let Some(spoken) = trailing_app(&tr.text, &apps) else {
            return;
        };
        let Some(hit) = apps.resolve(&spoken, false) else {
            return;
        };
        if let Some(front) = self.context_snapshot().frontmost_app {
            if apps
                .names_for(&front)
                .iter()
                .any(|n| n.eq_ignore_ascii_case(&hit.name))
                || front.eq_ignore_ascii_case(&hit.name)
            {
                return;
            }
        }
        let running = match self
            .mcp
            .call_tool("app_list_running", json!({}), Self::call_opts(cancel, 1500))
            .await
        {
            Ok(o) if o.ok => context::running_names(&o),
            _ => return,
        };
        let live = running.iter().find(|r| {
            r.eq_ignore_ascii_case(&hit.name)
                || apps
                    .names_for(&hit.name)
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(r))
        });
        let Some(live) = live.cloned() else {
            return;
        };
        let call = ToolCall::new("app_focus", json!({ "app": live }));
        rep.rules.push("focus_named_app".into());
        let _ = self
            .authorize_and_run(vec![call], &tr.text, false, trace, cancel, rep, started)
            .await;
        Self::nap(Duration::from_millis(self.cfg.perception.settle_ms), cancel).await;
    }
}

/// Fold the report of a later step into the report of the chain.
fn absorb(into: &mut RequestReport, sub: RequestReport) {
    into.rules.extend(sub.rules);
    into.resolutions.extend(sub.resolutions);
    into.calls.extend(sub.calls);
    into.refusals.extend(sub.refusals);
    into.floor.extend(sub.floor);
    into.stages.extend(sub.stages);
    into.pointer.extend(sub.pointer);
    into.route = sub.route;
    into.reply = sub.reply;
    into.replanned |= sub.replanned;
    into.web_search = sub.web_search.or(into.web_search.take());
    if sub.planner.is_some() {
        into.planner = sub.planner;
    }
    if sub.skill.is_some() {
        into.skill = sub.skill;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idx() -> AppIndex {
        AppIndex::new([
            "WhatsApp",
            "Safari",
            "Pages and Numbers",
            "Notes",
            "Terminal",
        ])
    }

    fn split(t: &str) -> Option<Vec<String>> {
        split_chain(t, &idx())
    }

    #[test]
    fn steps_come_out_in_order() {
        assert_eq!(
            split("open WhatsApp and then click the chat called me").unwrap(),
            ["open WhatsApp", "click the chat called me"]
        );
        assert_eq!(
            split("Could you open Safari, then scroll down and after that close Notes").unwrap(),
            ["Could you open Safari", "scroll down", "close Notes"]
        );
        assert_eq!(
            split("Uh could you minimize VS Xcode and could you also open WhatsApp?").unwrap(),
            [
                "Uh could you minimize VS Xcode",
                "could you also open WhatsApp?"
            ]
        );
        assert_eq!(split("open Notes. Then scroll down.").unwrap().len(), 2);
        assert_eq!(
            split("open WhatsApp phir click on me chat").unwrap(),
            ["open WhatsApp", "click on me chat"]
        );
    }

    #[test]
    fn try_again_is_a_retry() {
        for t in [
            "Could you please try again?",
            "retry",
            "please try that again",
            "uh try it once more",
        ] {
            assert!(is_retry(t), "{t}");
        }
        for t in [
            "try Safari",
            "open it again",
            "try to open Notes",
            "scroll again",
        ] {
            assert!(!is_retry(t), "{t}");
        }
    }

    #[test]
    fn one_request_stays_whole() {
        for t in [
            "open WhatsApp",
            "open Pages and Numbers",
            "type fish and chips",
            "type hello and then send it",
            "search for cats and dogs",
            "open the Messages on Instagram page",
            "Uh sorry, uh could you please open the Messages on Instagram page?",
            "turn the volume up and down",
            "what is the weather like and why",
            "say \"open the door and close it\"",
        ] {
            assert_eq!(split(t), None, "{t}");
        }
    }

    #[test]
    fn a_tail_that_is_not_a_step_joins_the_step_before() {
        assert_eq!(
            split("open Notes and scroll down and thanks").unwrap(),
            ["open Notes", "scroll down and thanks"]
        );
        assert_eq!(
            split("open Notes then scroll down then close it then quit Terminal then open Safari"),
            None
        );
    }
}
