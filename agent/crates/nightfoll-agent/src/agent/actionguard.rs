//! Per-action guards (`nf-guard`) on the way to the executor: an already-set switch is not
//! pressed, an action repeated with no change stops and says where, a coordinate click is checked
//! against what is under the point right before it runs. All of it works on roles and labels, for
//! any app. `NIGHTFOLL_GUARDS=off` (or a comma list of `already`, `loop`, `identity`, `readback`)
//! switches them for A/B runs.

use super::*;
use nf_guard::already::{self, Verdict as Already};
use nf_guard::identity::{self, Identity};
use nf_guard::loopguard::{effect_of, LoopGuard, Verdict as Loop};
use nf_guard::readback::{self, Readback};
use nf_screen::Element;

/// Which guards are on.
#[derive(Debug, Clone, Copy)]
pub(super) struct Switches {
    pub already: bool,
    pub looping: bool,
    pub identity: bool,
    pub readback: bool,
    /// The control the user named is not there: say so, press nothing else.
    pub named: bool,
}

impl Switches {
    pub(super) fn from_env() -> Self {
        Self::parse(std::env::var("NIGHTFOLL_GUARDS").ok().as_deref())
    }

    pub(super) fn parse(v: Option<&str>) -> Self {
        match v.map(|s| s.trim().to_lowercase()) {
            None => Self::all(true),
            Some(s) if s.is_empty() || s == "on" || s == "all" => Self::all(true),
            Some(s) if s == "off" || s == "none" => Self::all(false),
            Some(s) => {
                let has = |k: &str| s.split(',').any(|p| p.trim() == k);
                Self {
                    already: has("already"),
                    looping: has("loop"),
                    identity: has("identity"),
                    readback: has("readback"),
                    named: has("named"),
                }
            }
        }
    }

    fn all(on: bool) -> Self {
        Self {
            already: on,
            looping: on,
            identity: on,
            readback: on,
            named: on,
        }
    }
}

/// `NIGHTFOLL_PLANNER_LOGPROBS=1` asks the planner host for token log probabilities (the
/// confidence gate and its calibration). Off by default.
pub(super) fn wants_logprobs() -> bool {
    conf_min().is_some()
        || std::env::var("NIGHTFOLL_PLANNER_LOGPROBS").is_ok_and(|v| v == "1" || v == "on")
}

/// `NIGHTFOLL_CONF_MIN=0.8`: ask instead of acting when the first token of the planner's tool
/// choice has a lower probability. Calibrated on held-out cases.
pub(super) fn conf_min() -> Option<f64> {
    std::env::var("NIGHTFOLL_CONF_MIN")
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| *v > 0.0 && *v <= 1.0)
}

/// The guards of one agent.
pub(super) struct GuardState {
    pub on: Switches,
    /// The calls of a plan the planner was unsure of, waiting for a "yes".
    pending: Mutex<Option<(Instant, Vec<ToolCall>)>>,
    looped: Mutex<LoopGuard>,
    /// Calls the user said yes to as irreversible (their report must not claim the outcome),
    /// and the request they were confirmed for (later steps of it are not asked again).
    confirmed: Mutex<(String, Vec<String>)>,
    t0: Instant,
}

impl Default for GuardState {
    fn default() -> Self {
        Self {
            on: Switches::from_env(),
            looped: Mutex::new(LoopGuard::default()),
            pending: Mutex::new(None),
            confirmed: Mutex::new((String::new(), Vec::new())),
            t0: Instant::now(),
        }
    }
}

impl GuardState {
    fn now(&self) -> u64 {
        self.t0.elapsed().as_millis() as u64
    }
}

/// What to do with the call.
pub(super) enum Pre {
    /// Run it (possibly rewritten).
    Run(ToolCall),
    /// Do not run it; the report says why.
    Skip,
    /// Do not run it and stop the plan: the report holds the question.
    Stop,
}

fn point_of(call: &ToolCall) -> Option<(f64, f64)> {
    let a = &call.arguments;
    Some((a.get("x")?.as_f64()?, a.get("y")?.as_f64()?))
}

fn ref_of(call: &ToolCall) -> Option<&str> {
    call.arguments.get("ref").and_then(Value::as_str)
}

fn is_yes(text: &str) -> bool {
    let t: String = text
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect();
    matches!(
        t.split_whitespace().collect::<Vec<_>>().join(" ").as_str(),
        "yes"
            | "yeah"
            | "yep"
            | "yes please"
            | "do it"
            | "go ahead"
            | "correct"
            | "that one"
            | "sure"
            | "yes do it"
    )
}

impl Agent {
    /// A first plan whose tool choice was below the threshold becomes one specific question
    /// ("I think you want X. Say yes to do it."); the plan waits for the "yes". Reads, and
    /// plans of only reads, never ask.
    pub(super) fn unsure_question(
        &self,
        calls: &[ToolCall],
        conf: Option<f64>,
        tr: &Transcript,
    ) -> Option<String> {
        let min = conf_min()?;
        let conf = conf?;
        if conf >= min || calls.iter().all(|c| perception::is_read_tool(&c.name)) {
            return None;
        }
        let what = calls
            .iter()
            .filter(|c| !perception::is_read_tool(&c.name))
            .map(nf_safety::describe_call)
            .collect::<Vec<_>>()
            .join(", then ");
        tracing::info!(target: "nf_guard", conf, "tool choice below the threshold, asking");
        let _ = tr;
        *self
            .guards
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), calls.to_vec()));
        Some(format!(
            "I am not sure I got that. Do you want me to {what}? Say yes, or tell me what you meant."
        ))
    }

    /// "Yes" to the question above runs the plan that waited.
    pub(super) fn accepted_unsure(&self, tr: &Transcript) -> Option<Vec<ToolCall>> {
        let mut g = self
            .guards
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let (at, calls) = g.take()?;
        (at.elapsed() <= Duration::from_secs(60) && is_yes(&tr.text)).then_some(calls)
    }

    /// The screen as it is now, for a rule that acts on what is not there: what was read for an
    /// earlier request may be of another window, or nothing at all.
    pub(super) async fn fresh_screen(
        &self,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Vec<Element> {
        if self.cfg.perception.enabled {
            if let Some(els) = self.px_elements_req(cancel, rep, self.gate_reuse()).await {
                return els;
            }
        }
        self.known_elements()
    }

    pub(super) fn known_elements(&self) -> Vec<Element> {
        let mut els = self.px.shown();
        if els.is_empty() {
            els = self.px.last_elements();
        }
        els
    }

    /// Take out words for a message box when nobody was to be written to, with the press on that box.
    pub(super) fn drop_unasked_message(
        &self,
        request: &str,
        previous: Option<&str>,
        calls: &mut Vec<ToolCall>,
        rep: &mut RequestReport,
    ) {
        if !self.finish_requests {
            return;
        }
        let els = self.known_elements();
        let Some(i) = calls.iter().position(|c| c.name == "ui_type") else {
            return;
        };
        let text = calls[i]
            .arguments
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let press = calls[..i].iter().rposition(|c| c.name == "ui_click");
        let into = ref_of(&calls[i])
            .and_then(|r| els.iter().find(|e| e.r#ref == r))
            .or_else(|| press.and_then(|p| Self::guard_target(&calls[p], &els)))
            .or_else(|| els.iter().find(|e| e.focused));
        let to_people = into.is_some_and(|e| {
            let l = e.label.to_lowercase();
            ["message", "reply", "comment", "chat"]
                .iter()
                .any(|w| l.contains(w))
        });
        // "Replace flows to get them": a sentence that was misheard, typed as it is into a box the
        // plan picked by itself. Dictation goes where the user already is.
        let squash = |t: &str| -> String {
            t.to_lowercase()
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect()
        };
        let whole = press.is_some()
            && text.split_whitespace().count() > 2
            && squash(&text) == squash(request);
        let misheard = whole && !license::asks_to_write(request);
        if misheard
            || to_people
                && !license::writes_to_someone(request, &text)
                && !previous.is_some_and(|p| license::writes_to_someone(p, &text))
        {
            rep.rules.push("unasked_message".into());
            rep.refusals
                .push("typing that: nothing was to be written (license.unlicensed)".into());
            calls.remove(i);
            if let Some(p) = press {
                calls.remove(p);
            }
        }
    }

    /// The element a click aims at: by ref, else the one under the point.
    pub(super) fn guard_target<'a>(call: &ToolCall, els: &'a [Element]) -> Option<&'a Element> {
        if let Some(r) = ref_of(call) {
            return els.iter().find(|e| e.r#ref == r);
        }
        let (x, y) = point_of(call)?;
        nf_screen::element_at(els, x, y)
    }

    /// The user's own request weighs in, not only the label of the control: a request to delete
    /// everything, empty the trash, end an account or spend money asks before the press that
    /// could commit it (a control named like the act, one the agent cannot name, or the enter key
    /// of a sheet); getting to the place does not ask. A control whose own label is such an act
    /// asks whatever was said. Runs right before the call, after the floor: when the floor just
    /// asked about this very call (empty Trash, a purchase) one yes answers both. `false`: the
    /// user said no (the report holds the answer) and the call must not run.
    pub(super) async fn intent_ok(
        &self,
        call: &ToolCall,
        request: &str,
        floor_asked: bool,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> bool {
        use nf_config::ConfirmPolicy;
        use nf_safety::{Answer, ConfirmPrompt};
        let els = self.known_elements();
        let label = match call.name.as_str() {
            "ui_click" => Self::guard_target(call, &els).map(|e| e.label.clone()),
            "menu_select" => call
                .arguments
                .get("path")
                .and_then(|p| p.as_array())
                .and_then(|a| a.last())
                .and_then(Value::as_str)
                .map(str::to_string),
            _ => None,
        }
        .filter(|l| !l.trim().is_empty());
        if nf_chains::risk::agent_confirm(call, label.as_deref(), request).is_none() {
            return true;
        }
        let known = self.intent_confirmed(request);
        if !known && !floor_asked {
            let what = match &label {
                Some(l) => format!("press \"{l}\""),
                None => format!("go ahead with \"{request}\""),
            };
            let answer = match self.cfg.safety.confirm_policy {
                ConfirmPolicy::Allow => Answer::Yes,
                ConfirmPolicy::Deny => Answer::No,
                ConfirmPolicy::Ask => {
                    let text = format!("{what}, which cannot be undone. Should I go ahead?");
                    let prompt = ConfirmPrompt {
                        items: vec![what.clone()],
                        text,
                    };
                    self.confirmer
                        .confirm(
                            &prompt,
                            Duration::from_secs(self.cfg.safety.confirm_timeout_s),
                            cancel,
                        )
                        .await
                }
            };
            rep.rules.push("intent_confirm".into());
            if answer != Answer::Yes {
                let said = if answer == Answer::No {
                    "declined by user"
                } else {
                    "no answer in time"
                };
                rep.refusals.push(format!("{what}: {said} (risk.intent)"));
                if rep.calls.is_empty() {
                    rep.route = Route::Refused;
                    rep.message = format!("I did not {what}, so nothing was changed.");
                } else {
                    // Steps before it ran: the summary must still say this one did not.
                    rep.guards.push(format!("I did not {what}."));
                }
                return false;
            }
        }
        let mut g = self
            .guards
            .confirmed
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if g.0 != request {
            *g = (request.to_string(), Vec::new());
        }
        g.1.push(call.id.clone());
        true
    }

    /// Calls that set a system switch (dark mode, Wi-Fi, Bluetooth, Night Shift, AirDrop ...) to
    /// the state it already has are dropped, with the sentence that says so. This runs before the
    /// safety question: "turn off Wi-Fi" while it is off must not ask, then do nothing.
    pub(super) async fn drop_system_already(
        &self,
        calls: Vec<ToolCall>,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Vec<ToolCall> {
        if !self.guards.on.already {
            return calls;
        }
        let mut keep = Vec::with_capacity(calls.len());
        for c in calls {
            match self.system_already(&c, cancel, rep).await {
                Some(msg) => {
                    tracing::info!(target: "nf_guard", tool = %c.name, "system switch already set");
                    rep.rules.push("already_set".into());
                    rep.guards.push(msg);
                }
                None => keep.push(c),
            }
        }
        keep
    }

    /// A call that sets a system switch to the state it already has: the sentence that says so.
    /// The state comes from the system getter when there is one (dark mode, Wi-Fi, Bluetooth,
    /// Do Not Disturb, airplane mode), else from the switch of that name on the screen.
    async fn system_already(
        &self,
        call: &ToolCall,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<String> {
        let (key, want) = system_set(call)?;
        let read = |tool: &'static str, args: Value| async move {
            self.mcp
                .call_tool(tool, args, Self::call_opts(cancel, 1500))
                .await
                .ok()
                .filter(|o| o.ok)
        };
        let from_system = match key.as_str() {
            "dark_mode" => read("display_get_dark_mode", json!({}))
                .await
                .and_then(|o| o.data.get("dark_mode").and_then(Value::as_bool)),
            "wifi" | "bluetooth" | "do_not_disturb" | "airplane_mode" => {
                read("system_get_toggle", json!({ "feature": key }))
                    .await
                    .and_then(|o| o.data.get("enabled").and_then(Value::as_bool))
            }
            _ => None,
        };
        let (now, name) = match from_system {
            Some(b) => (b, spoken(&key)),
            None => {
                let shows = |e: &&nf_screen::Element| {
                    already::state_of(e).is_some() && system_key_fits(&key, e.lead())
                };
                let mut els = self.known_elements();
                // A rule that needs no screen leaves nothing read: look once, for this switch.
                if !els.iter().any(|e| shows(&e)) {
                    els = self
                        .px_elements(cancel, rep, Some(Duration::from_millis(1500)))
                        .await
                        .unwrap_or(els);
                }
                let e = els.iter().find(shows)?;
                (already::state_of(e)?, e.lead().to_string())
            }
        };
        (now == want).then(|| {
            format!(
                "{name} is already {}, so I left it.",
                if now { "on" } else { "off" }
            )
        })
    }

    /// The user said yes to this request's irreversible step already.
    pub(super) fn intent_confirmed(&self, request: &str) -> bool {
        let g = self
            .guards
            .confirmed
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        g.0 == request && !g.1.is_empty()
    }

    /// Run the guards for one call before it goes to the executor.
    pub(super) async fn guard_pre(
        &self,
        mut call: ToolCall,
        request: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Pre {
        let on = self.guards.on;
        if call.name != "ui_click" && !(on.looping && !perception::is_read_tool(&call.name)) {
            return Pre::Run(call);
        }
        let mut els = self.known_elements();
        // 0b. The user named a control to switch and the planner pressed another: if none in view
        //     fits the name, it is not there (say where it looked); if one fits, press that one.
        // What was counted or stands beside something is known by its place, not by its name.
        let placed = rep
            .rules
            .iter()
            .any(|r| matches!(r.as_str(), "own.counted" | "own.beside" | "own.buttons"));
        if on.named
            && !placed
            && call.name == "ui_click"
            && nf_guard::named::name_of(request).is_some()
        {
            // A request that names a control to switch must compare with the screen as it is.
            if Self::guard_target(&call, &els).is_none() {
                els = self
                    .px_elements(cancel, rep, Some(Duration::from_millis(1500)))
                    .await
                    .unwrap_or(els);
            }
            // "Type Old Drafts there and tick keep a copy": the box was named in full.
            let whole = |e: &Element| self.parts && super::parts::said_whole(request, e);
            if let Some(target) = Self::guard_target(&call, &els).filter(|e| !whole(e)) {
                match nf_guard::named::check(request, target, &els) {
                    nf_guard::named::Named::Fine => {}
                    nf_guard::named::Named::Snap(r) => {
                        tracing::info!(target: "nf_guard", "named control is another one, pressing it");
                        rep.rules.push("named_snap".into());
                        call.arguments = json!({ "ref": r });
                    }
                    nf_guard::named::Named::Missing(name) => {
                        let (app, title) = self.px.front();
                        let place = match (app.is_empty(), title.is_empty()) {
                            (true, _) => String::new(),
                            (false, true) => app,
                            (false, false) => format!("{app}, {title}"),
                        };
                        let msg = nf_guard::named::missing_sentence(&name, &place, els.len());
                        tracing::info!(target: "nf_guard", %name, "named control not on the screen");
                        rep.rules.push("named_missing".into());
                        rep.route = Route::Reply;
                        rep.message = msg.clone();
                        rep.reply = Some(msg);
                        return Pre::Stop;
                    }
                }
            }
        }
        // 0c. "The first result" is a result, not a toolbar button or a tab: when the planner's
        //     press is a control of another kind, the content is not in what the tree shows.
        if on.named && call.name == "ui_click" {
            if let Some(noun) = Self::guard_target(&call, &els).and_then(|e| {
                // a press in the browser's own bars for something the page lists
                let barred = nf_screen::content_kind(request)
                    .filter(|_| {
                        e.role != "WebArea"
                            && !nf_screen::content_elements(&els)
                                .iter()
                                .any(|c| c.r#ref == e.r#ref)
                    })
                    .map(str::to_string);
                nf_screen::content_mismatch(request, e)
                    .or(barred)
                    .map(|n| (n, e.label.clone()))
            }) {
                let (app, title) = self.px.front();
                let place = match (app.is_empty(), title.is_empty()) {
                    (true, _) => "this window".to_string(),
                    (false, true) => app,
                    (false, false) => format!("{app}, {title}"),
                };
                let msg = format!(
                    "I can not see a {} to press in {place}, only controls like \"{}\", so I pressed nothing.",
                    noun.0, noun.1
                );
                tracing::info!(target: "nf_guard", kind = %noun.0, "content request aimed at a control");
                rep.rules.push("content_not_seen".into());
                rep.route = Route::Reply;
                rep.message = msg.clone();
                rep.reply = Some(msg);
                return Pre::Stop;
            }
        }
        // 1. Already what was asked: read the state first, press nothing.
        if on.already && call.name == "ui_click" {
            if let Some(e) = Self::guard_target(&call, &els) {
                if let Already::Already(msg) = already::check(request, e) {
                    tracing::info!(target: "nf_guard", role = %e.role, "already set, not pressed");
                    rep.rules.push("already_set".into());
                    rep.guards.push(msg);
                    return Pre::Skip;
                }
            }
        }
        // 2. The same action again with nothing changed: say where it is stuck.
        if on.looping {
            let (app, title) = self.px.front();
            let place = match (app.is_empty(), title.is_empty()) {
                (true, _) => String::new(),
                (false, true) => app,
                (false, false) => format!("{app}, {title}"),
            };
            let now = self.guards.now();
            let v = self
                .guards
                .looped
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .check(&call, &els, &place, now);
            if let Loop::Stuck(msg) = v {
                tracing::info!(target: "nf_guard", tool = %call.name, "no progress, stopped");
                rep.rules.push("loop_stopped".into());
                rep.route = Route::Reply;
                rep.message = msg.clone();
                rep.reply = Some(msg);
                return Pre::Stop;
            }
        }
        // 3. A point from the grounder: is the thing under it still the thing that was named?
        if on.identity && call.name == "ui_click" && ref_of(&call).is_none() {
            if let Some((x, y)) = point_of(&call) {
                let key = (x.round() as i64, y.round() as i64);
                let desc = rep
                    .pointer
                    .iter()
                    .rev()
                    .find(|p| p.point == Some(key) && p.source == "grounder")
                    .and_then(|p| p.reference.strip_prefix("screen:").map(str::to_string));
                if let Some(desc) = desc {
                    // With the change stream: one cheap poll, and a new read only when the
                    // screen changed since the grounder looked. Without it: what was read.
                    let fresh = if self.px.has_stream() {
                        self.px_elements(cancel, rep, Some(Duration::ZERO))
                            .await
                            .unwrap_or_default()
                    } else {
                        self.px.last_elements()
                    };
                    match identity::check(&desc, x, y, &fresh) {
                        Identity::Snap(r) => {
                            tracing::info!(target: "nf_guard", "point moved to the element that matches");
                            rep.rules.push("identity_snap".into());
                            call.arguments = json!({ "ref": r });
                        }
                        Identity::Ambiguous(refs) => {
                            rep.rules.push("identity_ambiguous".into());
                            let choices = nf_screen::choices_of(&fresh, &refs);
                            if choices.len() >= 2 {
                                self.ask_which(rep, choices, self.px.epoch());
                                return Pre::Stop;
                            }
                        }
                        Identity::Wrong(_) | Identity::Match(_) | Identity::Unknown => {}
                    }
                }
            }
        }
        Pre::Run(call)
    }

    /// Record what a call that ran did to the screen.
    pub(super) fn guard_post(&self, call: &ToolCall, outcome: &nf_core_types::ToolOutcome) {
        if !self.guards.on.looping {
            return;
        }
        let els = self.known_elements();
        let now = self.guards.now();
        self.guards
            .looped
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .record(call, &els, effect_of(&call.name, outcome), now);
    }

    /// The report sentence for a call: a write the box does not show, a switch and its new state.
    pub(super) fn guard_summary(
        &self,
        call: &ToolCall,
        outcome: &nf_core_types::ToolOutcome,
        base: String,
    ) -> String {
        // A press the user confirmed as irreversible is not reported as a result: the screen
        // after it was not read, so "Clicked" says nothing about the notes being gone.
        if outcome.ok
            && self
                .guards
                .confirmed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .1
                .contains(&call.id)
        {
            let label = Self::guard_target(call, &self.known_elements())
                .map(|e| e.label.clone())
                .filter(|l| !l.is_empty());
            return match label {
                Some(l) => format!("Pressed \"{l}\". I have not checked that it finished."),
                None => "Pressed it. I have not checked that it finished.".into(),
            };
        }
        if !self.guards.on.readback {
            return base;
        }
        summary_with(call, outcome, base)
    }
}

/// The switch a system call sets and the state it asks for: `(key, wanted)`.
fn system_set(call: &ToolCall) -> Option<(String, bool)> {
    let a = &call.arguments;
    let enabled = a.get("enabled").and_then(Value::as_bool)?;
    match call.name.as_str() {
        "display_set_dark_mode" => Some(("dark_mode".into(), enabled)),
        "display_set_night_light" => Some(("night_light".into(), enabled)),
        "system_toggle" => Some((a.get("feature")?.as_str()?.to_string(), enabled)),
        "control_center" if a.get("action").and_then(Value::as_str) == Some("toggle") => {
            let item = a.get("item")?.as_str()?;
            let key: String = item
                .to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
                .join("_");
            let key = if key == "night_shift" {
                "night_light".into()
            } else {
                key
            };
            Some((key, enabled))
        }
        _ => None,
    }
}

fn spoken(key: &str) -> String {
    let t = key.replace('_', " ");
    let mut c = t.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or(t)
}

/// A switch label stands for the system key ("Night Shift" for `night_light`, "Wi-Fi" for `wifi`).
fn system_key_fits(key: &str, label: &str) -> bool {
    let squash = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let (k, l) = (squash(key), squash(label));
    match key {
        "night_light" => l.contains("nightshift") || l.contains("nightlight"),
        "do_not_disturb" => l.contains("donotdisturb") || l == "focus",
        _ => !l.is_empty() && (k == l || l.contains(&k)),
    }
}

/// The sentence for a call that ran, with what the read-back said.
fn summary_with(call: &ToolCall, outcome: &nf_core_types::ToolOutcome, base: String) -> String {
    if !outcome.ok {
        return base;
    }
    if call.name == "ui_type" && readback::of(outcome) == Readback::Missing {
        let n = outcome
            .data
            .get("characters")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        if !base.contains("did not change") {
            return format!("{base} {}", readback::missing_sentence(n));
        }
    }
    if call.name == "ui_click" {
        let took = outcome
            .data
            .get("click_took_effect")
            .and_then(Value::as_bool);
        let now = outcome
            .data
            .get("value_after")
            .and_then(Value::as_str)
            .and_then(already::state_word);
        match (took, now) {
            (Some(true), Some(w)) => return format!("{base} It is now {w}."),
            (Some(false), Some(w)) if !base.contains("still") => {
                return format!("{base} It still shows {w}.")
            }
            _ => {}
        }
    }
    base
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(data: Value) -> nf_core_types::ToolOutcome {
        let mut o = nf_core_types::ToolOutcome::success("Done.");
        o.data = data.as_object().cloned().unwrap_or_default();
        o
    }

    #[test]
    fn a_write_the_box_does_not_show_is_said() {
        let call = ToolCall::new("ui_type", json!({"text": "hello world"}));
        let o = outcome(json!({"characters": 11, "value_holds_text": false}));
        let s = summary_with(&call, &o, "Typed 11 characters.".into());
        assert!(s.contains("box does not show"), "{s}");
        let ok = outcome(json!({"characters": 11, "value_holds_text": true}));
        assert_eq!(summary_with(&call, &ok, "Typed.".into()), "Typed.");
    }

    #[test]
    fn a_press_reports_the_state_it_read_back() {
        let call = ToolCall::new("ui_click", json!({"ref": "e2"}));
        let on = outcome(json!({"value_after": "1", "click_took_effect": true}));
        assert!(summary_with(&call, &on, "Clicked.".into()).ends_with("It is now on."));
        let same = outcome(json!({"value_after": "0", "click_took_effect": false}));
        assert!(summary_with(&call, &same, "Clicked.".into()).ends_with("It still shows off."));
    }

    #[test]
    fn a_system_call_names_the_switch_and_the_state_it_wants() {
        let c = |n: &str, a: Value| ToolCall::new(n, a);
        for (call, want) in [
            (
                c("display_set_dark_mode", json!({"enabled": true})),
                ("dark_mode", true),
            ),
            (
                c("system_toggle", json!({"feature":"wifi","enabled":false})),
                ("wifi", false),
            ),
            (
                c("display_set_night_light", json!({"enabled": false})),
                ("night_light", false),
            ),
            (
                c(
                    "control_center",
                    json!({"action":"toggle","item":"Night Shift","enabled":true}),
                ),
                ("night_light", true),
            ),
            (
                c(
                    "control_center",
                    json!({"action":"toggle","item":"airdrop","enabled":true}),
                ),
                ("airdrop", true),
            ),
        ] {
            assert_eq!(system_set(&call), Some((want.0.to_string(), want.1)));
        }
        // A flip with no wanted state, and any other call, name nothing.
        assert_eq!(
            system_set(&c(
                "control_center",
                json!({"action":"toggle","item":"airdrop"})
            )),
            None
        );
        assert_eq!(system_set(&c("ui_click", json!({"ref":"e1"}))), None);
        assert!(system_key_fits("wifi", "Wi-Fi") && system_key_fits("night_light", "Night Shift"));
        assert!(!system_key_fits("wifi", "Bluetooth"));
    }

    #[test]
    fn switches_come_from_the_env_value() {
        assert!(Switches::parse(None).already);
        assert!(!Switches::parse(Some("off")).looping);
        let s = Switches::parse(Some("loop, identity"));
        assert!(s.looping && s.identity && !s.already && !s.readback);
    }
}
