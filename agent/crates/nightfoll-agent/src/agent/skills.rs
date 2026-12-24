//! The generic app skills in the request pipeline: type into the message or search box, open a
//! chat, reply to one message, react, send. The step machines live in `nf-screen::skills`; this
//! file reads the screen for them, runs each move through the safety gate and the floor, waits
//! for the screen to settle and decides what a send needs. Design: `docs/design/app-skills.md`
//! and `docs/design/compose-send.md`.
//!
//! Sending reaches another person. A skill only ever asks for the send as its last move, and the
//! send is made here: an explicit "send ..." request with every check passed is sent after a
//! short, visible, cancellable countdown; anything else (an ambiguous trailing "and send it", a
//! text that is not the one typed, another chat than asked for, an unreadable box) is a question
//! that needs a spoken yes. Typing never sends. Report and logs carry intents and counts, never
//! the typed text.

use super::*;
use nf_screen::{
    ActResult, Decision, Do, Draft, Next, Plan as SkillPlan, Runner, Scene, SendHow, Skill,
    WordTime,
};

/// Receives the one-line status of a running skill ("Sending to Vaibhav in 2s: ...").
pub type StatusFn = Arc<dyn Fn(&str) + Send + Sync>;

/// A draft the agent typed, kept for a later "send it".
#[derive(Default)]
pub(super) struct Drafts {
    last: Mutex<Option<(Instant, Draft)>>,
    /// Text offered after typing ("Add that to the message?"), typed on a spoken yes.
    pending_add: Mutex<Option<(Instant, String)>>,
    hook: Mutex<Option<StatusFn>>,
}

impl Drafts {
    fn set(&self, d: Draft) {
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), d));
    }

    fn offer_add(&self, text: String) {
        *self.pending_add.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), text));
    }

    /// The text offered last, consumed: any next request answers the offer, yes or not.
    fn take_add(&self, ttl: Duration) -> Option<String> {
        self.pending_add
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .filter(|(t, _)| t.elapsed() <= ttl)
            .map(|(_, s)| s)
    }

    fn clear(&self) {
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub(super) fn recent(&self, ttl: Duration) -> Option<Draft> {
        let g = self.last.lock().unwrap_or_else(|e| e.into_inner());
        g.as_ref()
            .filter(|(t, _)| t.elapsed() <= ttl)
            .map(|(_, d)| d.clone())
    }
}

/// How a step of the plan ended.
pub(super) enum Moved {
    Result(ActResult),
    /// The request is finished (refused, cancelled or declined) and the report says why.
    Stop,
}

fn clip(s: &str, n: usize) -> String {
    let one: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if one.chars().count() > n {
        let mut t: String = one.chars().take(n.saturating_sub(3)).collect();
        t.push_str("...");
        t
    } else {
        one
    }
}

fn skill_name(s: &Skill) -> &'static str {
    match s {
        Skill::InAppSearch { .. } => "in_app_search",
        Skill::OpenItem { .. } => "open_item",
        Skill::Compose { .. } => "compose",
        Skill::Send { .. } => "send",
        Skill::ReplyTo { .. } => "reply_to",
        Skill::React { .. } => "react",
    }
}

impl Agent {
    /// Where the one-line status of a skill goes (the on-screen status of the app). Without a
    /// hook the line goes to the log only, without the text.
    pub fn set_status_hook(&self, f: StatusFn) {
        *self.drafts.hook.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    fn status(&self, line: &str) {
        if let Some(h) = self
            .drafts
            .hook
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            h(line);
        }
    }

    /// The offer to add to a draft is no longer open.
    pub(super) fn drop_offer(&self) {
        *self
            .drafts
            .pending_add
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// "Add that to the message?" for a short dictation-like sentence said right after the agent
    /// typed: it is probably more of the message. `true` when the question was asked.
    pub(super) fn offer_add_to_draft(&self, tr: &Transcript, rep: &mut RequestReport) -> bool {
        if !self.cfg.compose.enabled
            || self.drafts.recent(Duration::from_secs(90)).is_none()
            || !tone::is_dictation(&tr.text)
        {
            return false;
        }
        let text = tone::dictation_text(&tr.text);
        if text.is_empty() {
            return false;
        }
        self.drafts.offer_add(text);
        let q = "Add that to the message?".to_string();
        rep.rules.push("offer_add".into());
        rep.route = Route::Reply;
        rep.message = q.clone();
        rep.reply = Some(q);
        true
    }

    /// A yes to "Add that to the message?": the text to type.
    pub(super) fn accepted_add(&self, tr: &Transcript) -> Option<String> {
        let text = self.drafts.take_add(Duration::from_secs(30))?;
        tone::is_yes(&tr.text).then_some(text)
    }

    /// The fast path typed text into whatever had focus: remember it, so a "send it" within the
    /// time limit can send it (after the checks and the countdown, like any send).
    pub(super) fn note_typed(&self, steps: &[PriorStep]) {
        if !self.cfg.compose.enabled {
            return;
        }
        // Words sent with return (a search, a sent message) are no longer a draft.
        let typed = steps
            .iter()
            .rev()
            .take_while(|s| {
                !(s.call.name == "ui_key"
                    && matches!(
                        s.call.arguments.get("chord").and_then(|c| c.as_str()),
                        Some("return" | "enter")
                    ))
            })
            .find(|s| s.outcome.ok && s.call.name == "ui_type")
            .and_then(|s| s.call.arguments.get("text").and_then(|t| t.as_str()));
        if let Some(t) = typed {
            self.drafts.set(Draft {
                text: t.to_string(),
                chat: String::new(),
                recipient_ok: true,
                readback_ok: true,
            });
        }
    }

    /// Read the request as an app-skill plan, when it is one.
    pub(super) fn compose_plan(&self, tr: &Transcript) -> Option<SkillPlan> {
        if !self.cfg.compose.enabled {
            return None;
        }
        let words: Vec<WordTime> = tr
            .words
            .iter()
            .map(|w| WordTime {
                word: w.word.clone(),
                start_ms: w.start_ms,
                end_ms: w.end_ms,
            })
            .collect();
        nf_screen::plan_request(&tr.text, (!words.is_empty()).then_some(&words[..]))
    }

    /// Whether a plan should run before the screen route (an open-only plan runs inside it).
    pub(super) fn plan_runs_first(plan: &SkillPlan) -> bool {
        !matches!(plan.steps.as_slice(), [Skill::OpenItem { .. }])
    }

    /// Whether the window in front has a box messages are written in.
    pub(super) async fn has_message_box(
        &self,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> bool {
        self.skill_scene(cancel, rep)
            .await
            .is_some_and(|s| s.composer().is_some())
    }

    async fn skill_scene(&self, cancel: &CancelToken, rep: &mut RequestReport) -> Option<Scene> {
        self.px_poll(cancel, Some(rep)).await;
        let els = self.px_elements_req(cancel, rep, None).await?;
        let (mut app, title) = self.px.front();
        if app.is_empty() {
            // The cached front app first (a fresh read costs an executor call every step).
            app = match self.context_snapshot().frontmost_app {
                Some(f) => f,
                None => self.refresh_front(cancel).await.unwrap_or_default(),
            };
        }
        Some(Scene::new(els, &app, &title))
    }

    /// Like the post, video or reel in front: read the like button's state, click it once only
    /// when the state is not already what was asked, read it again. `false`: not handled (no
    /// screen to read), the request goes on.
    pub(super) async fn run_like(
        &self,
        intent: nf_screen::LikeIntent,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        use nf_screen::{find_like, LikeState};
        let (old_route, old_message) = (rep.route, rep.message.clone());
        rep.route = Route::Skill;
        rep.skill = Some(crate::report::SkillInfo {
            intent: if intent.unlike { "unlike" } else { "like" }.into(),
            verb: if intent.unlike { "unlike" } else { "like" }.into(),
            why: "like_button".into(),
            steps: vec!["like".into()],
            ..Default::default()
        });
        let g = trace.stage("screen");
        let scene = self.skill_scene(cancel, rep).await;
        g.finish();
        let Some(scene) = scene else {
            rep.route = old_route;
            rep.message = old_message;
            rep.skill = None;
            return false;
        };
        let state = find_like(&scene.els);
        let want_on = !intent.unlike;
        let message = match state {
            LikeState::On { .. } if want_on => "It is already liked, so I left it.".to_string(),
            LikeState::Off { .. } if !want_on => "It is not liked, so I left it.".to_string(),
            LikeState::NotFound if intent.unlike => {
                "I do not see a like button to undo.".to_string()
            }
            LikeState::On { r#ref } | LikeState::Off { r#ref } => {
                let call = ToolCall::new("ui_click", json!({ "ref": r#ref }));
                if let Moved::Stop = self.skill_call(call, tr, trace, cancel, rep, started).await {
                    return true;
                }
                if let Some(i) = rep.skill.as_mut() {
                    i.moves += 1;
                }
                let after = self.skill_scene(cancel, rep).await;
                match after.map(|a| find_like(&a.els)) {
                    Some(LikeState::On { .. }) if want_on => "Liked.".to_string(),
                    Some(LikeState::Off { .. }) if !want_on => "Removed the like.".to_string(),
                    Some(LikeState::NotFound) | None => {
                        "Clicked the like button. I could not read the page to confirm it."
                            .to_string()
                    }
                    Some(_) => "I clicked like, but the page does not show it as liked.".into(),
                }
            }
            LikeState::NotFound => {
                // No like control in the accessibility tree: the grounder finds the button.
                let d = Do::Vision {
                    instruction:
                        "the like button (a heart or a thumbs up) of the video or post in front"
                            .into(),
                };
                if let Moved::Stop = self.skill_do(d, tr, trace, cancel, rep, started).await {
                    return true;
                }
                "Clicked the like button. I could not read its state to confirm it.".to_string()
            }
        };
        rep.message = message;
        true
    }

    /// Run a plan. `false` means it was not for the skills after all (nothing was done) and the
    /// request goes on to the planner; `true` means the report is complete.
    pub(super) async fn run_plan(
        &self,
        plan: SkillPlan,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        let cfg = self.cfg.compose.clone();
        let modifier = if self.platform == Platform::MacOs {
            "cmd"
        } else {
            "ctrl"
        };
        let Decision {
            intent,
            verb,
            span,
            why,
            box_named,
        } = plan.decision.clone();
        let ttl = Duration::from_secs(cfg.draft_ttl_s);
        let info = crate::report::SkillInfo {
            intent: intent.to_string(),
            verb,
            why: why.to_string(),
            span,
            steps: plan
                .steps
                .iter()
                .map(|s| skill_name(s).to_string())
                .collect(),
            ..Default::default()
        };
        tracing::info!(
            target: "nf_skill",
            intent = %info.intent,
            why = %info.why,
            steps = ?info.steps,
            span = ?info.span,
            "app skill plan"
        );
        let (old_route, old_message) = (rep.route, rep.message.clone());
        rep.route = Route::Skill;
        rep.skill = Some(info);
        let mut carried: Option<Draft> = None;
        let mut said: Vec<String> = Vec::new();
        // "In the chat add that ..." names no one and sends nothing: when the window cannot be
        // read, the words still go into whatever field has the focus (never to the planner,
        // which answers a request to type into a chat as a request to send).
        let blind_text = match plan.steps.as_slice() {
            [Skill::Compose {
                text,
                to: nf_screen::Who::Current,
            }] if why == "add_frame" => Some(text.clone()),
            _ => None,
        };
        for (si, skill) in plan.steps.into_iter().enumerate() {
            let expect = match &skill {
                Skill::Send { .. } => carried.clone().or_else(|| self.drafts.recent(ttl)),
                _ => None,
            };
            let mut runner = Runner::new(skill, modifier, expect);
            if box_named {
                runner = runner.explicit_box();
            }
            let mut last: Option<ActResult> = None;
            let mut moves = 0u32;
            loop {
                if cancel.is_cancelled() {
                    rep.route = Route::Cancelled;
                    rep.message = "Cancelled.".into();
                    return true;
                }
                moves += 1;
                if let Some(i) = rep.skill.as_mut() {
                    i.moves += 1;
                }
                if moves > cfg.max_steps + 2 {
                    rep.message = "I got stuck and stopped.".into();
                    return true;
                }
                let g = trace.stage("screen");
                let scene = self.skill_scene(cancel, rep).await;
                g.finish();
                let Some(scene) = scene else {
                    if let (Some(text), 0, 1) = (&blind_text, si, moves) {
                        let call = ToolCall::new("ui_type", json!({ "text": text }));
                        return match self.skill_call(call, tr, trace, cancel, rep, started).await {
                            Moved::Result(r) => {
                                if r.ok {
                                    rep.message = "Typed it. I did not send it.".into();
                                }
                                true
                            }
                            Moved::Stop => true,
                        };
                    }
                    if si == 0 && moves == 1 {
                        rep.route = old_route;
                        rep.message = old_message;
                        rep.skill = None;
                        return false;
                    }
                    rep.message = "I could not read the window any more, so I stopped.".into();
                    return true;
                };
                match runner.next(&scene, last.as_ref()) {
                    Next::Decline => {
                        if si == 0 && moves == 1 {
                            rep.route = old_route;
                            rep.message = old_message;
                            rep.skill = None;
                            return false;
                        }
                        rep.message = "I could not do that here.".into();
                        return true;
                    }
                    Next::Done(m) => {
                        if let Some(d) = runner.draft() {
                            carried = Some(d.clone());
                            self.drafts.set(d.clone());
                        }
                        said.push(m);
                        break;
                    }
                    Next::Ask(q) => {
                        rep.route = Route::Reply;
                        rep.message = q;
                        return true;
                    }
                    Next::Fail(m) => {
                        rep.message = format!("I could not do that: {m}.");
                        return true;
                    }
                    Next::Do(d) => match self.skill_do(d, tr, trace, cancel, rep, started).await {
                        Moved::Result(r) => last = Some(r),
                        Moved::Stop => return true,
                    },
                }
            }
            if matches!(runner.skill(), Skill::Send { .. })
                && said
                    .last()
                    .is_some_and(|m| m == "Sent" || m.starts_with("Pressed send"))
            {
                self.drafts.clear();
            }
        }
        rep.message = said
            .iter()
            .map(|m| format!("{}.", m.trim_end_matches('.')))
            .collect::<Vec<_>>()
            .join(" ");
        if rep.message.is_empty() {
            rep.message = "Done.".into();
        }
        true
    }

    async fn skill_do(
        &self,
        d: Do,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Moved {
        match d {
            Do::Call { tool, args, .. } => {
                self.skill_call(ToolCall::new(tool, args), tr, trace, cancel, rep, started)
                    .await
            }
            Do::Vision { instruction } => {
                let (route, message) = (rep.route, rep.message.clone());
                let before = rep.calls.len();
                let grounded = self
                    .vision_click(&instruction, trace, cancel, rep, started)
                    .await;
                let clicked = grounded.is_some() && rep.calls.len() > before;
                rep.route = route;
                rep.message = message;
                if rep.calls.len() > before {
                    if let Some(c) = rep.calls.last_mut() {
                        c.args = json!({"point": "grounded"});
                    }
                }
                if clicked && self.px.has_stream() {
                    self.px_settle(cancel, rep, self.cfg.perception.start_wait_ms)
                        .await;
                }
                Moved::Result(ActResult {
                    ok: clicked,
                    summary: if clicked {
                        "clicked what the grounder found".into()
                    } else {
                        "the grounder found nothing".into()
                    },
                })
            }
            Do::Send {
                how,
                chat,
                text,
                auto_ok,
                doubt,
            } => {
                self.skill_send(
                    how, &chat, &text, auto_ok, doubt, tr, trace, cancel, rep, started,
                )
                .await
            }
        }
    }

    pub(super) async fn skill_call(
        &self,
        call: ToolCall,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Moved {
        let name = call.name.clone();
        let typed = call
            .arguments
            .get("text")
            .and_then(|v| v.as_str())
            .map(|t| t.chars().count());
        let before = rep.calls.len();
        let steps = self
            .authorize_and_run(vec![call], &tr.text, false, trace, cancel, rep, started)
            .await;
        // What was typed is the user's words; the report keeps the length.
        if let (Some(n), Some(c)) = (typed, rep.calls.get_mut(before)) {
            c.args = json!({ "text": format!("({n} characters)") });
        }
        if rep.route == Route::Cancelled {
            rep.message = "Cancelled.".into();
            return Moved::Stop;
        }
        let Some(step) = steps.last() else {
            // A `screen:` ref that could not be found is already a question to the user.
            if rep.route == Route::Reply && !rep.message.is_empty() {
                return Moved::Stop;
            }
            // The gate or the floor did not let it through.
            let why = rep
                .floor
                .iter()
                .rev()
                .find(|e| e.action == FloorAction::Refused)
                .map(|e| e.detail.clone())
                .or_else(|| rep.refusals.last().cloned())
                .unwrap_or_else(|| "it was not allowed".into());
            rep.route = Route::Refused;
            rep.message = format!("I did not do that: {why}.");
            return Moved::Stop;
        };
        let (ok, summary) = (step.outcome.ok, step.outcome.summary.clone());
        if rep.route == Route::Error {
            return Moved::Stop;
        }
        if ok {
            let wait = if matches!(name.as_str(), "ui_type" | "ui_key") {
                350
            } else {
                self.cfg.perception.start_wait_ms
            };
            if self.px.has_stream() {
                self.px_settle(cancel, rep, wait).await;
            } else {
                Self::nap(Duration::from_millis(self.cfg.perception.settle_ms), cancel).await;
            }
        }
        Moved::Result(ActResult { ok, summary })
    }

    /// The send: ask the policy, count down or ask, then click or press.
    #[allow(clippy::too_many_arguments)]
    async fn skill_send(
        &self,
        how: SendHow,
        chat: &str,
        text: &str,
        auto_ok: bool,
        doubt: &'static str,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Moved {
        use nf_config::ConfirmPolicy;
        let note = |rep: &mut RequestReport, what: &str| {
            if let Some(i) = rep.skill.as_mut() {
                i.sends.push(what.to_string());
                if !doubt.is_empty() {
                    i.doubts.push(doubt.to_string());
                }
            }
        };
        let who = if chat.is_empty() { "this chat" } else { chat };
        if self.cfg.safety.confirm_policy == ConfirmPolicy::Deny {
            note(rep, "denied");
            rep.route = Route::Refused;
            rep.message =
                "I left the message in the box: sending needs a yes and confirmations are turned off."
                    .into();
            return Moved::Stop;
        }
        let proceed = if self.cfg.compose.auto_send && auto_ok {
            match self.countdown(who, text, cancel).await {
                Ok(()) => {
                    note(rep, "auto");
                    true
                }
                Err(why) => {
                    note(rep, "cancelled");
                    rep.message =
                        format!("I did not send it ({why}). The message is still in the box.");
                    false
                }
            }
        } else {
            // A question, always: ConfirmPolicy::Allow does not skip it.
            let why = if doubt.is_empty() {
                String::new()
            } else {
                format!(" ({doubt})")
            };
            let prompt = ConfirmPrompt {
                text: format!("Send to {who}: {}{why}. Should I send it?", clip(text, 80)),
                items: vec![format!("Send to {who}")],
            };
            let a = self
                .confirmer
                .confirm(
                    &prompt,
                    Duration::from_secs(self.cfg.safety.confirm_timeout_s),
                    cancel,
                )
                .await;
            note(
                rep,
                if a == Answer::Yes {
                    "asked_yes"
                } else {
                    "asked_no"
                },
            );
            if a != Answer::Yes {
                rep.message = "I did not send it. The message is still in the box.".into();
            }
            a == Answer::Yes
        };
        if !proceed {
            return Moved::Stop;
        }
        self.caption_hint(&format!("Sending to {who}"));
        let call = match how {
            SendHow::Button(r) => ToolCall::new("ui_click", json!({ "ref": r })),
            SendHow::Enter => ToolCall::new("ui_key", json!({"chord": "enter"})),
        };
        self.skill_call(call, tr, trace, cancel, rep, started).await
    }

    /// A short visible countdown before an automatic send. Cancelled by the abort chord or a
    /// spoken stop (both cancel the request), and by the user touching the mouse or keyboard.
    async fn countdown(&self, who: &str, text: &str, cancel: &CancelToken) -> Result<(), String> {
        let total = Duration::from_millis(self.cfg.compose.auto_send_ms);
        let start = Instant::now();
        let mut shown = u64::MAX;
        loop {
            let el = start.elapsed();
            if el >= total {
                return Ok(());
            }
            if cancel.is_cancelled() {
                return Err("you stopped it".into());
            }
            if let Some(idle) = self.tracker.user_idle() {
                if idle + Duration::from_millis(60) < el {
                    return Err("you used the mouse or keyboard".into());
                }
            }
            let left = ((total - el).as_millis() as u64).div_ceil(1000);
            if left != shown {
                shown = left;
                self.status(&format!("Sending to {who} in {left}s: {}", clip(text, 60)));
            }
            if !Self::nap(Duration::from_millis(50), cancel).await {
                return Err("you stopped it".into());
            }
        }
    }
}
