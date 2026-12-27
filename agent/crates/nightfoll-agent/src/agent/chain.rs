//! Requests that hold several steps ("open WhatsApp and click the chat called me, then type
//! hi"). A model that gets the whole sentence plans every step from the screen as it is now, and
//! the second step never sees what the first one did (demo v3: the chat was clicked while the
//! terminal was still in front). A clear chain is split into its steps, each step runs as a
//! request of its own on fresh screen state, and the chain stops at the first step that did not
//! go through. The rules that cut a request into steps are `nf_chains::task::split`.

use super::*;
use nf_fastpath::AppIndex;

fn clean(w: &str) -> String {
    w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '&'))
        .to_lowercase()
}

/// The steps of a request that clearly holds several, or `None` for a single request. The rules
/// live in `nf_chains::task::split`, where the task evals use the same ones.
pub(crate) fn split_chain(text: &str, apps: &AppIndex) -> Option<Vec<String>> {
    let mut steps = nf_chains::task::split::split_steps(text, apps.names_with_and())?;
    // A complaint is not a step. With one step left the whole utterance is read as one request.
    steps.retain(|s| !nf_chains::gate::is_complaint(s));
    (steps.len() > 1).then_some(steps)
}

pub(crate) use nf_chains::task::split::needs_screen_state;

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

/// "Could you demo yourself?", "show me some more demo".
fn asks_for_a_demo(text: &str) -> bool {
    let t = text.to_lowercase();
    [
        "demo yourself",
        "show me a demo",
        "show me some demo",
        "show me some more demo",
        "give me a demo",
    ]
    .iter()
    .any(|p| t.contains(p))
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

/// How long the name that was missing may take.
const UNFINISHED_FOR: Duration = Duration::from_secs(45);

impl Agent {
    /// The request in hand as it was said.
    pub(super) fn whole_request(&self) -> String {
        self.said_whole
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// [`Agent::handle`], and a fault inside it ends that one request and not the program.
    pub async fn handle_safely(&self, tr: Transcript) -> RequestReport {
        use futures_util::FutureExt;
        let said = tr.text.clone();
        let run = std::panic::AssertUnwindSafe(self.handle(tr)).catch_unwind();
        match run.await {
            Ok(rep) => rep,
            Err(_) => {
                tracing::error!(%said, "a fault inside the program, the request was dropped");
                let mut rep = RequestReport::new(Trace::new().id().to_string(), said);
                rep.rules.push("fault".into());
                rep.route = Route::Error;
                rep.message = "Something went wrong inside me. Please say it another way.".into();
                rep
            }
        }
    }

    /// Run one request end to end. A request that holds several clear steps runs them one after
    /// the other, each on fresh state, and stops at the first that did not go through.
    pub async fn handle(&self, tr: Transcript) -> RequestReport {
        // The form in front is read at most once for a sentence, never for the one before it.
        *self.form_seen.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let tr = match super::asked::put_right(&tr.text).filter(|_| self.finish_requests) {
            Some(text) => {
                self.sal.forget_named();
                Transcript {
                    text,
                    words: Vec::new(),
                    ..tr
                }
            }
            None => tr,
        };
        self.learn_browsers(&CancelToken::default()).await;
        *self.said_whole.lock().unwrap_or_else(|e| e.into_inner()) = tr.text.clone();
        let mut tr = tr;
        if self.finish_requests && self.platform != Platform::Android {
            // "Search for um", "Mike Dyson": the name that was missing.
            let mut g = self.unfinished.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((at, verb)) = *g {
                if at.elapsed() > UNFINISHED_FOR {
                    *g = None;
                } else if let Some(name) = super::asked::the_missing_name(&tr.text) {
                    *g = None;
                    tr.text = format!("{verb} {name}");
                    tr.words.clear();
                } else if !is_disfluency_only(&tr.text) {
                    *g = None;
                }
            }
            drop(g);
            if let Some(t) = super::plainwords::without_hums(&tr.text) {
                tr.text = t;
            }
            if let Some(t) = super::plainwords::without_id_say(&tr.text) {
                tr.text = t;
            }
            if let Some(t) = super::asked::without_false_start(&tr.text) {
                tr.text = t;
                tr.words.clear();
            }
        }
        // "Search for this", with text selected: a search for that text.
        if self.finish_requests {
            let cancel = nf_core_types::CancelToken::default();
            if let Some(t) = self.said_of_selection(&tr.text, &cancel).await {
                tracing::info!("the selected text stands for \"this\"");
                tr.text = t;
                tr.words.clear();
            }
        }
        if let Some(q) = super::asked::left_unfinished(&tr.text).filter(|_| self.finish_requests) {
            let verb = match q {
                "Open what?" => "open",
                "Click what?" => "click on",
                "Select what?" => "select",
                _ => "search for",
            };
            *self.unfinished.lock().unwrap_or_else(|e| e.into_inner()) =
                Some((Instant::now(), verb));
            let mut rep = RequestReport::new(Trace::new().id().to_string(), tr.text.clone());
            rep.rules.push("unfinished".into());
            rep.route = Route::Reply;
            rep.message = q.into();
            rep.reply = Some(q.into());
            return rep;
        }
        let mut mended = false;
        let mut form = None;
        if self.finish_requests && self.platform != Platform::Android {
            if super::mended::is_feedback(&tr.text)
                || super::mended::is_let_go(&tr.text)
                || super::mended::only_a_number(&tr.text)
                    && !self.sal_pending()
                    && !nf_screen::keypad::is_a_row_of_keys(&tr.text)
            {
                let mut rep = RequestReport::new(Trace::new().id().to_string(), tr.text.clone());
                rep.rules.push("no_request_in_it".into());
                rep.route = Route::Ignored;
                return rep;
            }
            // "..., note leave it at the door, no actually ring the bell": of a form the
            // correction is one part, the parts before it stand, and "Email" is no app.
            form = self.fills_the_form(&tr.text).await;
            let fixed = match &form {
                Some(els) => super::parts::corrected(&tr.text, els),
                None => super::mended::mended(&tr.text, self.previous_text().as_deref()),
            };
            if let Some(t) = fixed {
                tr.text = t;
                tr.words.clear();
                mended = true;
            }
            let apps = self.fast.resolver().apps().clone();
            let is_app = |n: &str| !n.is_empty() && apps.resolve(n, false).is_some();
            // What the rules read as it stands needs no other words.
            let read = matches!(
                self.fast.decide(&tr.text, &self.context_snapshot()),
                Decision::Match(_)
            );
            if read || form.is_some() {
                tracing::debug!("plain as it stands");
            } else if let Some(t) = super::casual::plain(&tr.text, &is_app) {
                tracing::info!(from = %tr.text, to = %t, "casual words");
                tr.text = t;
                tr.words.clear();
                mended = true;
            } else if super::casual::is_about_an_app(&tr.text, &is_app) && !self.sal_pending() {
                let overstays = tr.text.to_lowercase().contains("welcome");
                if !overstays {
                    let mut rep =
                        RequestReport::new(Trace::new().id().to_string(), tr.text.clone());
                    rep.rules.push("told_of_an_app".into());
                    rep.route = Route::Ignored;
                    return rep;
                }
            } else if !mended
                && self.restate
                && super::casual::may_ask(&tr.text)
                && !self.answers(&tr.text)
                && apps.named_apps(&tr.text).len() < 2
                && !self.sal_pending()
                && self.under_way().is_none()
            {
                // No list holds every way to say a thing: the model says what is meant, and what it
                // says is taken only when the words bear it out.
                let named = apps.named_apps(&tr.text);
                if let Some(t) = self
                    .planner
                    .casual_request(&tr.text, &named)
                    .await
                    .and_then(|c| {
                        // Only what is on this machine: "a few things" is no app.
                        super::casual::checked(&tr.text, &c, &|n: &str| {
                            self.fast.resolver().is_app_exactly(n)
                        })
                    })
                {
                    tracing::info!(from = %tr.text, to = %t, "casual words, by the model");
                    tr.text = t;
                    tr.words.clear();
                    mended = true;
                }
            }
        }
        // Before anything shortens "I didn't ask you to click that" to "click that".
        if self.finish_requests && super::asked::disowns_the_act(&tr.text) {
            let mut rep = RequestReport::new(Trace::new().id().to_string(), tr.text.clone());
            rep.rules.push("not_wanted".into());
            self.sal.forget_named();
            rep.route = Route::Reply;
            rep.message = "Sorry about that.".into();
            rep.reply = Some(rep.message.clone());
            return rep;
        }
        // "send this, no wait, don't send, first switch to chat": what was taken back never runs,
        // on any route, chain or not. Only the clauses after the last retraction go on.
        let mut cancel_rule = None;
        let taken_back = match nf_chains::cancel::resolve(&tr.text) {
            // "Name Omar Sheikh and city Bhopal, but don't join yet": the boxes are still wanted,
            // and what is not is read where the button would be pressed.
            nf_chains::cancel::Resolved::Unchanged => nf_chains::cancel::Resolved::Unchanged,
            _ if form.is_some() => nf_chains::cancel::Resolved::Unchanged,
            r => r,
        };
        let tr = match taken_back {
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
        // Everything after this reads verbs and names: roundabout wording is made plain once, here,
        // before a request is taken for a complaint or cut into steps.
        let mut tr = tr;
        let heard = tr.text.clone();
        // What was heard may stand on the screen, in a caption or a terminal: it is no target there,
        // in the words it was said in as little as in the plain ones.
        self.heard.add(&heard);
        let mut plain_rules = self.said_plainly(&mut tr).await;
        if mended {
            plain_rules.insert(0, "mended".into());
        }
        // "Why don't you open TextEdit, no wait, open Messages?": what is taken back shows only now.
        if !plain_rules.is_empty() {
            if let nf_chains::cancel::Resolved::Run(text) = nf_chains::cancel::resolve(&tr.text) {
                tr.text = text;
            }
        }
        // A complaint or a question about the agent is never a command, on any route.
        if nf_chains::gate::is_complaint(&tr.text) && !self.answers(&tr.text) {
            let mut rep = RequestReport::new(Trace::new().id().to_string(), tr.text.clone());
            rep.rules.push("complaint:no_action".into());
            rep.route = Route::Reply;
            rep.message = "Okay.".into();
            rep.reply = Some(rep.message.clone());
            self.caption_reply(&rep).await;
            return rep;
        }
        // "Demo yourself" names no action: say what can be asked for, and touch nothing.
        if asks_for_a_demo(&tr.text) {
            let mut rep = RequestReport::new(Trace::new().id().to_string(), tr.text.clone());
            rep.rules.push("demo_asked:no_action".into());
            rep.route = Route::Reply;
            rep.message = "I can open apps and sites, click what you name, search the page you are on, scroll, type and handle tabs. Tell me one of those.".into();
            rep.reply = Some(rep.message.clone());
            self.caption_reply(&rep).await;
            return rep;
        }
        self.look_at_host(&tr.text).await;
        let mut rep = self.handle_text(tr).await;
        if !plain_rules.is_empty() {
            rep.rules.splice(0..0, plain_rules);
            rep.transcript = heard;
        }
        if let Some(r) = cancel_rule {
            rep.rules.insert(0, r);
        }
        self.caption_reply(&rep).await;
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
        // Named things to click in order are clicks, one each: a row that is already open does
        // not change when clicked, so no step waits for a change.
        let steps = match self.chain_of(&tr) {
            Some(s) if self.is_about_one_form(&tr.text, &s).await => None,
            // "Read the letter, fill in the form for that patient and press Save": what is read is
            // needed by the step after it. Something to open first is a step of its own.
            Some(s)
                if nf_screen::form::wants_form_filled(&tr.text)
                    && !s.first().is_some_and(|f| {
                        let f = f.trim_start().to_lowercase();
                        f.starts_with("open ") || f.starts_with("go to ")
                    }) =>
            {
                None
            }
            s => s,
        };
        let rep = match steps {
            Some(_) if nf_chains::task::split::click_list(&tr.text).is_some() => {
                let steps = nf_chains::task::split::click_list(&tr.text).unwrap_or_default();
                self.handle_chain(tr.clone(), steps, false).await
            }
            Some(steps) if self.runs_as_task(&tr.text) => self.handle_task(tr.clone(), steps).await,
            Some(steps) => self.handle_chain(tr.clone(), steps, true).await,
            None => self.handle_one(tr.clone()).await,
        };
        if rep.route != Route::Ignored && !is_retry(&tr.text) {
            *self.last_said.lock().unwrap_or_else(|e| e.into_inner()) = Some(tr.text.clone());
        }
        self.record_turn(&tr.text, &rep);
        // Another kind of question to the model may have pushed it out: it is read again meanwhile.
        self.planner.keep_warm();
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
        // Steps that work on what the steps before them left (a click, typing, a save, "it", a
        // read) split; independent ones ("quit Slack and close Notes") stay one plan.
        let steps = split_chain(&tr.text, &apps).filter(|s| needs_screen_state(s) || mixed(s))?;
        // "send hi after opening WhatsApp" is judged in the order it happens.
        let ordered = Transcript {
            text: nf_chains::task::split::order_clauses(&tr.text),
            ..tr.clone()
        };
        // A compound the fast path takes whole ("open Chrome and play the video") runs as a
        // task too, so each step is checked on screen; only the old chain path leaves it whole.
        let whole = matches!(
            self.fast.decide(&ordered.text, &self.context_snapshot()),
            Decision::Match(_)
        );
        // (opens and searches the fast path knows how to chain stay whole: a step of those kinds
        // has nothing on screen to judge that a step of the others does not)
        let judged = steps.iter().any(|st| {
            matches!(
                nf_chains::task::classify(st),
                nf_chains::task::Kind::Play(_)
                    | nf_chains::task::Kind::Type(_)
                    | nf_chains::task::Kind::TypeValue(_)
                    | nf_chains::task::Kind::Save
                    | nf_chains::task::Kind::Close(_)
                    | nf_chains::task::Kind::Message(_)
                    | nf_chains::task::Kind::Send
                    | nf_chains::task::Kind::Read(_)
                    | nf_chains::task::Kind::Select(_)
            )
        });
        if (whole && !(judged && self.runs_as_task(&tr.text)))
            || self.compose_plan(&ordered).is_some()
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

    async fn handle_chain(
        &self,
        tr: Transcript,
        steps: Vec<String>,
        verify: bool,
    ) -> RequestReport {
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
            if !failed && verify {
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
        // "He ghosted me on WhatsApp" is told, and brings nothing up.
        if super::casual::is_banter(&tr.text) {
            return;
        }
        // "Right click on Calculator": its icon where it is in view, not the program.
        if self.has_how() {
            return;
        }
        let apps = self.fast.resolver().apps().clone();
        let Some(spoken) = trailing_app(&tr.text, &apps) else {
            return;
        };
        let Some(hit) = apps.resolve(&spoken, false) else {
            return;
        };
        // "Open YouTube on Safari": the address is opened in that browser, which brings it along.
        let ask = format!(" {} ", finish::asking_part(&tr.text).to_lowercase());
        if nf_chains::observe::is_browser(&hit.name)
            && [" open ", " go to ", " visit "]
                .iter()
                .any(|v| ask.contains(v))
        {
            return;
        }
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
pub(super) fn absorb(into: &mut RequestReport, sub: RequestReport) {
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
        // more than eight steps is not a task: the planner gets it whole
        assert_eq!(
            split("open Notes then scroll down then close it then quit Terminal then open Safari then scroll down then close it then quit Notes then open Safari"),
            None
        );
        // "type hello and then send it" is two steps now: type, then send what was typed
        assert_eq!(
            split("type hello and then send it").unwrap(),
            ["type hello", "send it"]
        );
    }
}
