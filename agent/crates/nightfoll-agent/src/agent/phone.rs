//! The phone as a second executor of the agent core.
//!
//! The host agent (the Mac) owns the microphone and the planner. When a request is for the phone
//! (`--target phone`, `[devices] default = "phone"`, or "on my phone, ..."), it is served by a
//! second [`Agent`] built for `Platform::Android`: its own MCP client on `nf-exec-android`, its
//! own tool slice checked against the 0.4.0 draft, its own planner prompt notes and its own
//! rules ([`PhoneRules`]). The phone agent starts on the first phone request, never before, so a
//! Mac-only session never needs adb.
//!
//! The Mac pipeline is not used for the phone: its screen route, attention and perception read
//! `ui_tree` and `window_list` on every request, which on a phone costs seconds. The phone
//! pipeline is: fast rules, the like skill, then the planner, with one bounded replan.

mod comments;
mod like;
mod nav;
mod tap;

use super::*;
use nf_core_types::DeviceTarget;
use nf_fastpath::{split_device, PhoneDecision, PhoneRules, PhoneStep};
use std::collections::HashMap;

/// The question the grounder is asked for a like button.
const LIKE_TARGET: &str =
    "the like button (a heart or a thumbs up icon) of the Short, Reel or video in view";

/// How long after a fast phone action "again" still repeats it.
const REPEAT_WINDOW: Duration = Duration::from_secs(120);

/// Apps that play a feed of short videos: a like there is likely on a playing video, whose
/// buttons are not in the accessibility tree.
const SHORT_VIDEO_APPS: &[&str] = &[
    "youtube",
    "instagram",
    "tiktok",
    "facebook",
    "snapchat",
    "moj",
    "josh",
    "chingari",
];

/// One read of the phone's accessibility tree: the elements, the resource ids of the controls
/// that have one, the whole text of labels the tree line cut short, and the screen size.
#[derive(Clone, Default)]
pub(super) struct Seen {
    pub els: Vec<nf_screen::Element>,
    pub ids: HashMap<String, String>,
    pub full: HashMap<String, String>,
    pub screen: (i64, i64),
}

/// Phone-side state of an [`Agent`].
pub(super) struct PhoneHub {
    /// The executor to start the phone agent with (tests inject one); the default is built from
    /// `[devices.phone]` when this is empty.
    exec: Mutex<Option<ExecutorChoice>>,
    /// The phone agent, once started.
    agent: tokio::sync::Mutex<Option<Arc<Agent>>>,
    rules: PhoneRules,
    /// The last `ui_tree` text and when it was read.
    tree: Mutex<Option<(Instant, Seen)>>,
    /// The last fast phone action that can be repeated ("again"), and when it ran.
    last: Mutex<Option<(Instant, ToolCall)>>,
    /// When a request last named the phone (for `sticky_s`).
    last_named: Mutex<Option<Instant>>,
}

impl PhoneHub {
    pub(super) fn new(cfg: &Config) -> Self {
        Self {
            exec: Mutex::new(None),
            agent: tokio::sync::Mutex::new(None),
            rules: PhoneRules::new(cfg.devices.phone.volume_step, cfg.fastpath.enabled),
            tree: Mutex::new(None),
            last: Mutex::new(None),
            last_named: Mutex::new(None),
        }
    }

    fn forget_tree(&self) {
        *self.tree.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Where a request goes.
pub(super) enum Routed {
    /// The host serves it (possibly with the device words removed).
    Host(Transcript),
    /// The phone agent served it.
    Done(Box<RequestReport>),
}

/// Names of the apps on the phone, for the app index. Empty when the executor cannot say.
pub(super) async fn installed_names(mcp: &McpClient) -> Vec<String> {
    let opts = CallOptions {
        timeout: Some(Duration::from_secs(8)),
        cancel: None,
        retry_after_crash: false,
        meta: None,
    };
    match mcp
        .call_tool("app_list_installed", json!({"limit": 200}), opts)
        .await
    {
        Ok(o) if o.ok => o.data["apps"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x["name"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// The configuration of the phone agent: the host's, with everything that reads a computer's
/// windows, tabs or files switched off.
fn phone_config(host: &Config) -> Config {
    let mut c = host.clone();
    c.tools_spec = None;
    c.executor.strict_tool_list = false;
    c.executor.snap_px = 0.0;
    c.history.enabled = false;
    c.context.machine = false;
    c.context.rich = false;
    c.context.ref_fast = false;
    c.perception.enabled = false;
    c.perception.stream = false;
    c.attention.enabled = false;
    // The planner point guard re-looks up a raw x,y on a computer's screen with the grounder
    // (calibrated on Mac screens); a phone keeps the coordinates and refs its own tree gives.
    c.pointer.guard_planner_points = false;
    c.pointer.record = false;
    c.compose.enabled = false;
    c.fastpath.bookmarks = false;
    // Drift and pacing stay off (each costs a round trip per touch). The protected-surface list
    // is on: one `app_list_running` per touch (about 0.2 s) yields the package and the focused
    // activity, which the floor compares with the Android list (refuse or ask first). A phone
    // that asks must not be silenced by `confirm_policy = allow`: that setting is for the Mac.
    if c.safety.confirm_policy == nf_config::ConfirmPolicy::Allow {
        c.safety.confirm_policy = nf_config::ConfirmPolicy::Ask;
    }
    let f = &mut c.safety.floor;
    f.target_drift = false;
    f.drift_window_title = false;
    f.click_pacing_ms = 0;
    if f.protected.enabled {
        let extra = std::mem::take(&mut f.protected.extra_apps);
        f.protected = nf_config::ProtectedConfig::android();
        f.protected.extra_apps = extra;
    }
    f.input_yield.enabled = false;
    f.emergency_abort.enabled = false;
    c
}

/// The action word a request starts with (after fillers), when it is one the phone's fast rules
/// know: such a request is an action, not a chat.
fn action_verb(text: &str) -> Option<String> {
    const VERBS: &[&str] = &[
        "scroll", "swipe", "tap", "click", "press", "touch", "open", "launch", "close", "go",
        "back", "home", "next", "previous", "skip", "play", "pause", "mute", "unmute", "volume",
        "turn", "switch", "lower", "raise", "increase", "decrease", "like", "unlike", "rewind",
        "select", "choose", "pick", "hit", "start",
    ];
    const LEAD: &[&str] = &[
        "ok", "okay", "so", "uh", "um", "please", "alright", "now", "hey", "just", "then", "and",
        "can", "could", "you", "would", "kindly", "yeah",
    ];
    let lower = text.to_lowercase();
    let word = lower
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .find(|w| !LEAD.contains(w))?;
    VERBS.contains(&word).then(|| word.to_string())
}

/// The last sentence of a long utterance, when it has at least two words.
fn last_sentence(text: &str) -> Option<String> {
    let t = text.trim().trim_end_matches(['.', '?', '!']);
    let last = t.rsplit(['.', '?', '!']).next()?.trim();
    (last.split_whitespace().count() >= 2).then(|| last.to_string())
}

fn is_short_video_app(front: Option<&str>) -> bool {
    front.is_some_and(|f| {
        let f = f.to_lowercase();
        SHORT_VIDEO_APPS.iter().any(|a| f.contains(a))
    })
}

impl Agent {
    /// Use this executor for the phone instead of starting `nf-exec-android` (tests, embedding).
    /// Must be called before the first phone request.
    pub fn set_phone_executor(&self, choice: ExecutorChoice) {
        *self.phone.exec.lock().unwrap_or_else(|e| e.into_inner()) = Some(choice);
    }

    /// The phone agent, started on first use.
    pub async fn phone_agent(&self) -> Result<Arc<Agent>, String> {
        let mut slot = self.phone.agent.lock().await;
        if let Some(a) = slot.as_ref() {
            return Ok(a.clone());
        }
        let injected = self
            .phone
            .exec
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let choice = injected.unwrap_or_else(|| {
            let p = &self.cfg.devices.phone;
            let mut args = Vec::new();
            if !p.serial.is_empty() {
                args.push("--device".to_string());
                args.push(p.serial.clone());
            }
            args.extend(p.args.iter().cloned());
            ExecutorChoice::Process {
                path: self.cfg.phone_executor_path(),
                args,
            }
        });
        let opts = AgentOptions {
            platform: Platform::Android,
            executor: choice,
            confirmer: self.confirmer.clone(),
            installed_override: None,
            previous_installed: None,
        };
        let agent = Box::pin(Agent::new(phone_config(&self.cfg), opts))
            .await
            .map_err(|e| format!("{e:#}"))?;
        let agent = Arc::new(agent);
        *slot = Some(agent.clone());
        Ok(agent)
    }

    /// Decide which device serves `tr`. The phone agent itself and a host with the phone turned
    /// off keep every request.
    pub(super) async fn phone_route(&self, tr: Transcript) -> Routed {
        let pc = &self.cfg.devices.phone;
        if self.platform == Platform::Android || !pc.enabled {
            return Routed::Host(tr);
        }
        let default = DeviceTarget::parse(&self.cfg.devices.default).unwrap_or_default();
        let (spoken, rest) = if pc.spoken {
            split_device(&tr.text)
        } else {
            (None, tr.text.clone())
        };
        // A follow-up right after "on my phone, ..." stays on the phone; naming the Mac ends it.
        let sticky = Duration::from_secs(pc.sticky_s);
        let stuck = spoken.is_none()
            && !sticky.is_zero()
            && self
                .phone
                .last_named
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some_and(|at| at.elapsed() <= sticky);
        let target = match spoken {
            Some(t) => t,
            None if stuck => DeviceTarget::Phone,
            None => default,
        };
        {
            let mut g = self
                .phone
                .last_named
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            match (spoken, target) {
                (Some(DeviceTarget::Phone), _) => *g = Some(Instant::now()),
                (Some(DeviceTarget::Host), _) => *g = None,
                (None, DeviceTarget::Phone) if stuck => *g = Some(Instant::now()),
                _ => {}
            }
        }
        let mut tr = tr;
        if spoken.is_some() && !rest.is_empty() {
            tr.text = rest;
        }
        if target == DeviceTarget::Host {
            return Routed::Host(tr);
        }
        let started = Instant::now();
        let mut rep = RequestReport::new(Trace::new().id().to_string(), tr.text.clone());
        if spoken.is_some() && tr.text.trim().is_empty() {
            rep.route = Route::Reply;
            rep.message = "What should I do on your phone?".into();
            rep.reply = Some(rep.message.clone());
            return Routed::Done(Box::new(rep));
        }
        match self.phone_agent().await {
            Ok(a) => {
                let mut rep = Box::pin(a.handle_one(tr)).await;
                rep.rules.insert(0, "device.phone".into());
                Routed::Done(Box::new(rep))
            }
            Err(e) => {
                tracing::warn!(error = %e, "phone executor did not start");
                // a phone that is not there must not keep catching the follow-ups
                *self
                    .phone
                    .last_named
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = None;
                rep.route = Route::Error;
                rep.message = format!(
                    "I could not reach your phone: {}",
                    e.lines().next().unwrap_or("it did not answer")
                );
                rep.total_ms = started.elapsed().as_secs_f64() * 1000.0;
                Routed::Done(Box::new(rep))
            }
        }
    }

    /// Whether `text` is a bare "again" and the last request was a repeatable move that just ran.
    pub(super) fn phone_repeat_pending(&self, text: &str) -> bool {
        self.phone.rules.is_repeat(text)
            && self
                .phone
                .last
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .is_some_and(|(at, _)| at.elapsed() <= REPEAT_WINDOW)
    }

    /// Whether `tr` is a remark to ignore, silently: a long utterance (a story, a complaint about
    /// the agent) that holds no request. Short utterances are never judged here, and a story that
    /// ends in a plain request ("anyways, open shorts") is a request.
    pub(super) fn phone_remark(&self, tr: &Transcript, rep: &mut RequestReport) -> bool {
        if !self.cfg.chains.gate
            || tr.text.split_whitespace().count() <= nf_chains::gate::LONG_UTTERANCE
        {
            return false;
        }
        let g = nf_chains::gate::classify(&tr.text);
        if g.kind != nf_chains::gate::Kind::Remark {
            return false;
        }
        rep.rules.push(format!("gate_remark:{}", g.why));
        rep.route = Route::Ignored;
        true
    }

    /// The front app on the phone: the cache when it has one, else one `app_list_running`.
    async fn phone_front(&self, cancel: &CancelToken) -> Option<String> {
        match self.context_snapshot().frontmost_app {
            Some(f) => Some(f),
            None => self.refresh_front(cancel).await,
        }
    }

    /// One request on the phone: fast rules, the like skill, else the planner.
    pub(super) async fn phone_pipeline(
        &self,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) {
        if is_filler(&tr.text) {
            rep.route = Route::Ignored;
            return;
        }
        // "again", "one more": the last repeatable action, if it just ran and nothing asked
        // about it; whatever else is said now forgets it
        let prev = self
            .phone
            .last
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        // "scroll for me again" repeats the last scroll in whichever direction it went
        let prev = match (self.phone.rules.bare_verb_again(&tr.text), prev) {
            (Some(verb), Some((at, call)))
                if at.elapsed() <= REPEAT_WINDOW
                    && call.name
                        == if verb == "scroll" {
                            "ui_scroll"
                        } else {
                            "ui_swipe"
                        } =>
            {
                rep.rules.push("phone.repeat".into());
                rep.route = Route::Fast;
                self.run_phone_steps(vec![PhoneStep::Call(call)], tr, trace, cancel, rep, started)
                    .await;
                self.keep_for_repeat(rep);
                return;
            }
            (_, prev) => prev,
        };
        if self.phone.rules.is_repeat(&tr.text) {
            match prev.filter(|(at, _)| at.elapsed() <= REPEAT_WINDOW) {
                Some((_, call)) => {
                    rep.rules.push("phone.repeat".into());
                    rep.route = Route::Fast;
                    self.run_phone_steps(
                        vec![PhoneStep::Call(call)],
                        tr,
                        trace,
                        cancel,
                        rep,
                        started,
                    )
                    .await;
                    self.keep_for_repeat(rep);
                }
                None => {
                    rep.route = Route::Reply;
                    rep.message = "I have nothing to repeat.".into();
                    rep.reply = Some(rep.message.clone());
                }
            }
            return;
        }
        let mut decision = {
            let g = trace.stage("fastpath");
            let front = self.context_snapshot().frontmost_app;
            let d = self.phone.rules.decide(&tr.text, front.as_deref());
            g.finish();
            d
        };
        // "Could you like this video?" is a like whatever the rule set says.
        if matches!(decision, PhoneDecision::Defer(_)) {
            if let Some(i) = nf_screen::parse_like(&tr.text) {
                decision = PhoneDecision::Match {
                    steps: vec![PhoneStep::Like { unlike: i.unlike }],
                    rules: vec!["phone.like"],
                };
            }
        }
        // A rule that needs to know the front app ("next video"): read it once and look again.
        if matches!(
            decision,
            PhoneDecision::Defer(nf_fastpath::DeferReason::NoMatch)
        ) && self.context_snapshot().frontmost_app.is_none()
        {
            let g = trace.stage("context");
            let front = self.refresh_front(cancel).await;
            g.finish();
            let g = trace.stage("fastpath");
            let d = self.phone.rules.decide(&tr.text, front.as_deref());
            g.finish();
            if matches!(d, PhoneDecision::Match { .. }) {
                decision = d;
            }
        }
        // A story that ends in a plain command ("... I guess. Anyways, open shorts."): the rules
        // look at its last sentence.
        if matches!(decision, PhoneDecision::Defer(_))
            && tr.text.split_whitespace().count() > nf_chains::gate::LONG_UTTERANCE
        {
            if let Some(last) = last_sentence(&tr.text) {
                let front = self.context_snapshot().frontmost_app;
                let d = self.phone.rules.decide(&last, front.as_deref());
                if matches!(d, PhoneDecision::Match { .. }) {
                    decision = d;
                }
            }
        }
        if let PhoneDecision::Match { steps, rules } = decision {
            rep.rules.extend(rules.iter().map(|r| r.to_string()));
            rep.route = Route::Fast;
            let capped = rules.iter().any(|r| r.ends_with(".capped"));
            self.run_phone_steps(steps, tr, trace, cancel, rep, started)
                .await;
            if capped {
                rep.message = format!("{} I stopped at 10.", rep.message.trim());
            }
            self.keep_for_repeat(rep);
            return;
        }
        // Comments of a Short, Reel or video, and a tap on something named on the screen.
        if let Some(action) = nf_screen::parse_comments(&tr.text) {
            self.phone_comments(action, trace, cancel, rep, started)
                .await;
            return;
        }
        // "the second option at the bottom": by place, from the tree, never a swipe
        if let Some(item) = nf_screen::parse_bottom_item(&tr.text) {
            self.phone_bottom_item(&item, tr, trace, cancel, rep, started)
                .await;
            return;
        }
        if let Some(t) = nf_screen::parse_phone_tap(&tr.text) {
            if self
                .phone_tap_name(&t, tr, trace, cancel, rep, started)
                .await
            {
                return;
            }
        }
        // A remark ("I know it won't, but anyways") is not a request: the same gate as the Mac,
        // before the planner can answer it with chat.
        if self.gate_remark(tr, rep) {
            return;
        }
        self.phone_plan(tr, trace, cancel, rep, started).await;
    }

    /// Run calls in plans of at most five (the floor refuses a plan of more than six calls; a
    /// counted scroll is up to ten). Stops at the first plan that was refused or did not run.
    async fn run_calls_in_plans(
        &self,
        calls: Vec<ToolCall>,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Vec<PriorStep> {
        let mut out = Vec::new();
        for chunk in calls.chunks(5) {
            let steps = self
                .authorize_and_run(chunk.to_vec(), &tr.text, false, trace, cancel, rep, started)
                .await;
            let stop = steps.len() < chunk.len()
                || steps.iter().any(|s| !s.outcome.ok)
                || matches!(rep.route, Route::Cancelled | Route::Refused);
            out.extend(steps);
            if stop {
                break;
            }
        }
        out
    }

    /// Remember the last call of a fast request for "again": only a plain move, a scroll, a
    /// volume step, a track skip or a back press, only when every call worked and the floor said
    /// nothing (a question or a refusal is never repeated).
    fn keep_for_repeat(&self, rep: &RequestReport) {
        const REPEATABLE: &[&str] = &[
            "ui_swipe",
            "ui_scroll",
            "audio_change_volume",
            "media_next",
            "media_previous",
        ];
        let ok = rep.floor.is_empty()
            && rep.route == Route::Fast
            && !rep.calls.is_empty()
            && rep.calls.iter().all(|c| c.ok == Some(true));
        let last = rep.calls.last().filter(|c| {
            REPEATABLE.contains(&c.tool.as_str())
                || (c.tool == "device_nav" && c.args["target"] == "back")
        });
        if let (true, Some(c)) = (ok, last) {
            *self.phone.last.lock().unwrap_or_else(|e| e.into_inner()) =
                Some((Instant::now(), ToolCall::new(&c.tool, c.args.clone())));
        }
    }

    async fn phone_plan(
        &self,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) {
        match self.plan(tr, trace, cancel, rep, &[], false).await {
            Ok(Some(calls)) => {
                rep.route = Route::Planner;
                let steps = self
                    .authorize_and_run(calls, &tr.text, false, trace, cancel, rep, started)
                    .await;
                self.phone.forget_tree();
                if rep.route == Route::Cancelled || rep.route == Route::Refused {
                    return;
                }
                if rep.route == Route::Reply && steps.is_empty() {
                    return;
                }
                let fixable = steps.iter().any(Self::replan_fixable);
                if fixable && !cancel.is_cancelled() {
                    rep.replanned = true;
                    match self.plan(tr, trace, cancel, rep, &steps, false).await {
                        Ok(Some(calls)) => {
                            let retry = self
                                .authorize_and_run(
                                    calls, &tr.text, false, trace, cancel, rep, started,
                                )
                                .await;
                            self.phone.forget_tree();
                            self.remember(&tr.text, &retry);
                            self.finish_message(rep);
                            return;
                        }
                        Ok(None) => return,
                        Err(msg) => tracing::warn!(%msg, "phone replan failed"),
                    }
                }
                self.remember(&tr.text, &steps);
                self.finish_message(rep);
            }
            Ok(None) => {
                // "Scroll for me" with no direction is not a question: scroll down in the view
                // that is in front (the user decided the phone does not ask). A swipe names what
                // it moves ("swipe the notification away"), so it keeps its answer.
                if rep.route == Route::Reply {
                    let call = (action_verb(&tr.text).as_deref() == Some("scroll"))
                        .then(|| ToolCall::new("ui_scroll", json!({ "dy": 800 })));
                    if let Some(c) = call {
                        rep.rules.push("phone.default_direction".into());
                        rep.route = Route::Fast;
                        rep.reply = None;
                        rep.message.clear();
                        self.run_phone_steps(
                            vec![PhoneStep::Call(c)],
                            tr,
                            trace,
                            cancel,
                            rep,
                            started,
                        )
                        .await;
                        self.keep_for_repeat(rep);
                        return;
                    }
                }
                // A request that starts with an action word is never answered with chat: a small
                // planner sometimes explains scrolling instead of scrolling. A question back
                // ("which app?") is fine.
                if rep.route == Route::Reply && !rep.message.contains('?') {
                    if let Some(verb) = action_verb(&tr.text) {
                        rep.message = format!(
                            "I did not do anything: I could not turn \"{verb}\" into a phone action. Please say it another way."
                        );
                        rep.reply = None;
                    }
                }
            }
            Err(msg) => {
                rep.route = Route::Error;
                rep.message = msg;
            }
        }
    }

    /// Run the steps of a fast match in order: tool calls in batches, likes by the skill.
    async fn run_phone_steps(
        &self,
        steps: Vec<PhoneStep>,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) {
        let mut pending: Vec<ToolCall> = Vec::new();
        let mut done: Vec<PriorStep> = Vec::new();
        let mut likes: Vec<String> = Vec::new();
        for step in steps {
            match step {
                PhoneStep::Call(c) => pending.push(c),
                PhoneStep::Tab { name } => {
                    if !pending.is_empty() {
                        let batch = std::mem::take(&mut pending);
                        done.extend(
                            self.run_calls_in_plans(batch, tr, trace, cancel, rep, started)
                                .await,
                        );
                        self.phone.forget_tree();
                        if matches!(rep.route, Route::Cancelled | Route::Refused) {
                            return;
                        }
                    }
                    // the app must be open: a failed app_open ends the request there
                    if done.iter().any(|s| !s.outcome.ok) || cancel.is_cancelled() {
                        break;
                    }
                    likes.push(
                        self.phone_open_tab(&name, tr, trace, cancel, rep, started)
                            .await,
                    );
                }
                PhoneStep::Like { unlike } => {
                    if !pending.is_empty() {
                        let batch = std::mem::take(&mut pending);
                        done.extend(
                            self.run_calls_in_plans(batch, tr, trace, cancel, rep, started)
                                .await,
                        );
                        self.phone.forget_tree();
                        if matches!(rep.route, Route::Cancelled | Route::Refused) {
                            return;
                        }
                    }
                    likes.push(self.phone_like(unlike, trace, cancel, rep, started).await);
                    if cancel.is_cancelled() {
                        rep.route = Route::Cancelled;
                        return;
                    }
                }
            }
        }
        if !pending.is_empty() {
            done.extend(
                self.run_calls_in_plans(pending, tr, trace, cancel, rep, started)
                    .await,
            );
            self.phone.forget_tree();
        }
        if matches!(rep.route, Route::Cancelled | Route::Refused) {
            return;
        }
        if likes.is_empty() {
            // A failed fast call that the planner can fix (an app the alias table does not
            // know) gets one replan, like the host pipeline.
            let fixable = done.iter().any(|s| {
                !s.outcome.ok
                    && s.outcome.error.as_ref().is_some_and(|e| {
                        matches!(e.code, ErrorCode::NotFound | ErrorCode::Ambiguous)
                    })
            });
            if fixable && !cancel.is_cancelled() {
                rep.replanned = true;
                if let Ok(Some(calls)) = self.plan(tr, trace, cancel, rep, &done, false).await {
                    let retry = self
                        .authorize_and_run(calls, &tr.text, false, trace, cancel, rep, started)
                        .await;
                    self.phone.forget_tree();
                    self.remember(&tr.text, &retry);
                    self.finish_message(rep);
                    return;
                }
            }
            self.remember(&tr.text, &done);
            self.finish_message(rep);
            return;
        }
        self.remember(&tr.text, &done);
        // The like's own taps and reads are not worth a sentence: say what the skill found.
        let mut parts: Vec<String> = rep
            .calls
            .iter()
            .filter(|c| !matches!(c.tool.as_str(), "ui_tree" | "screen_capture" | "ui_click"))
            .map(|c| match c.ok {
                Some(true) => c.summary.clone(),
                _ => format!("Failed: {}", c.summary),
            })
            .collect();
        parts.extend(likes);
        rep.message = parts.join(" ");
    }

    // ---- ui_tree with a short cache -------------------------------------------------------

    async fn phone_seen(&self, trace: &Trace, cancel: &CancelToken) -> Option<Seen> {
        let max_age = Duration::from_millis(self.cfg.devices.phone.tree_cache_ms);
        let cached = self
            .phone
            .tree
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .filter(|(at, _)| at.elapsed() <= max_age)
            .map(|(_, t)| t.clone());
        if let Some(t) = cached {
            return Some(t);
        }
        let g = trace.stage("ui_tree");
        let o = self
            .mcp
            .call_tool("ui_tree", json!({}), Self::call_opts(cancel, 20_000))
            .await;
        g.finish();
        let o = match o {
            Ok(o) if o.ok => o,
            _ => return None,
        };
        let strings = |k: &str| -> HashMap<String, String> {
            o.data[k]
                .as_object()
                .map(|m| {
                    m.iter()
                        .filter_map(|(r, v)| v.as_str().map(|s| (r.clone(), s.to_string())))
                        .collect()
                })
                .unwrap_or_default()
        };
        let seen = Seen {
            els: nf_screen::parse_tree(o.data["tree"].as_str().unwrap_or("")),
            ids: strings("ids"),
            full: strings("full"),
            screen: (
                o.data["screen"]["width"].as_i64().unwrap_or(0),
                o.data["screen"]["height"].as_i64().unwrap_or(0),
            ),
        };
        *self.phone.tree.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((Instant::now(), seen.clone()));
        Some(seen)
    }

    async fn phone_tree(
        &self,
        trace: &Trace,
        cancel: &CancelToken,
    ) -> Option<Vec<nf_screen::Element>> {
        self.phone_seen(trace, cancel).await.map(|s| s.els)
    }

    // ---- likes ----------------------------------------------------------------------------

    /// Like (or unlike) the Short, Reel or post in front and say what happened. The accessibility
    /// tree is read first unless a short-video app is in front (its playing video hides the
    /// button, and the read takes seconds); when the tree has no like button the screenshot goes
    /// to the grounder. Never taps twice and never taps when unsure.
    async fn phone_like(
        &self,
        unlike: bool,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> String {
        let (old_route, why) = (rep.route, "like_button");
        rep.route = Route::Skill;
        rep.skill = Some(crate::report::SkillInfo {
            intent: if unlike { "unlike" } else { "like" }.into(),
            verb: if unlike { "unlike" } else { "like" }.into(),
            why: why.into(),
            steps: vec!["like".into()],
            ..Default::default()
        });
        let vision = self.cfg.devices.phone.vision_like;
        let front = self.phone_front(cancel).await;
        let tree_first = !(vision && is_short_video_app(front.as_deref()));
        let mut said = None;
        if tree_first {
            said = self.like_by_tree(unlike, trace, cancel, rep, started).await;
        }
        let said = match said {
            Some(s) => s,
            None if vision && !cancel.is_cancelled() => {
                if let Some(i) = rep.skill.as_mut() {
                    i.why = "vision".into();
                    i.steps.push("ground".into());
                }
                self.like_by_vision(unlike, trace, cancel, rep, started)
                    .await
            }
            None => "I do not see a like button on the screen.".to_string(),
        };
        if rep.route == Route::Skill {
            rep.route = old_route;
        }
        said
    }

    /// The like button from the accessibility tree. `None`: the tree has none (or cannot be read).
    async fn like_by_tree(
        &self,
        unlike: bool,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Option<String> {
        use nf_screen::{find_like, LikeState};
        let els = self.phone_tree(trace, cancel).await?;
        let want_on = !unlike;
        let r = match find_like(&els) {
            LikeState::NotFound => return None,
            LikeState::On { .. } if want_on => {
                return Some("It is already liked, so I left it.".into())
            }
            LikeState::Off { .. } if !want_on => {
                return Some("It is not liked, so I left it.".into())
            }
            LikeState::On { r#ref } | LikeState::Off { r#ref } => r#ref,
        };
        let click = ToolCall::new("ui_click", json!({ "ref": r }));
        let steps = self
            .authorize_and_run(vec![click], "like", false, trace, cancel, rep, started)
            .await;
        self.phone.forget_tree();
        if !steps.iter().all(|s| s.outcome.ok) {
            return Some(
                Self::stale_note(&steps)
                    .unwrap_or_else(|| "I could not tap the like button.".into()),
            );
        }
        let after = self.phone_tree(trace, cancel).await.map(|e| find_like(&e));
        let now_on = match &after {
            Some(LikeState::On { .. }) => Some(true),
            Some(LikeState::Off { .. }) => Some(false),
            _ => None,
        };
        let facts = like::LikeFacts::from_tree(now_on, want_on);
        tracing::info!(target: "nf_like", status = facts.status(), evidence = facts.evidence, "like by tree");
        Some(match after {
            Some(LikeState::On { .. }) if want_on => "Liked.".into(),
            Some(LikeState::Off { .. }) if !want_on => "Removed the like.".into(),
            Some(LikeState::NotFound) | None => {
                "Tapped the like button. I could not read the page to confirm it.".into()
            }
            Some(_) => "I tapped like, but the page does not show it as liked.".into(),
        })
    }

    /// The like button from a screenshot: ground it, tap once, look again.
    async fn like_by_vision(
        &self,
        unlike: bool,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> String {
        use like::{after, before, plausible_spot, probe_side, After, Before, Frame, CONTROL_X};
        let want_on = !unlike;
        let min = self.cfg.devices.phone.like_min_change;
        let shot = match self.capture_shot(trace, cancel).await {
            Ok(s) => s,
            Err(m) => return format!("{m} I did not tap anything."),
        };
        let frame = match Frame::decode(&shot.bytes) {
            Ok(f) => f,
            Err(m) => return format!("{m}. I did not tap anything."),
        };
        let (w, h) = frame.size();
        let grounded = match self.ground_in(&shot, trace, LIKE_TARGET).await {
            Ok((g, _, _)) => g,
            Err(m) => return format!("{m} I did not tap anything."),
        };
        let p = grounded.point;
        if !plausible_spot(p.x, p.y, w, h) {
            return "I could not find the like button on this screen, so I left it.".into();
        }
        let side = probe_side(w);
        let ink_a = frame.ink(p.x, p.y, side);
        if let Ok(dir) = std::env::var("NIGHTFOLL_DEBUG_SHOTS") {
            let _ = std::fs::write(format!("{dir}/like_a.png"), &shot.bytes);
            eprintln!(
                "like before: size {w}x{h} point {:.0},{:.0} side {side} {ink_a:?}",
                p.x, p.y
            );
        }
        match (before(ink_a), want_on) {
            (Before::NoIcon, _) => {
                return "What I found does not look like a button, so I did not tap.".into()
            }
            (Before::Liked, true) => return "It is already liked, so I left it.".into(),
            (Before::LikelyLiked, true) => return "It looks already liked, so I left it.".into(),
            (Before::Unknown, false) => {
                return "I cannot tell from the screen whether it is liked, so I left it.".into()
            }
            _ => {}
        }
        let (x, y) = shot.to_screen(p);
        let click = ToolCall::new("ui_click", json!({ "x": x, "y": y }));
        let steps = self
            .authorize_and_run(vec![click], "like", false, trace, cancel, rep, started)
            .await;
        if !steps.iter().all(|s| s.outcome.ok) {
            return Self::stale_note(&steps)
                .unwrap_or_else(|| "I could not tap the like button.".into());
        }
        // The animation takes a moment and the video keeps playing under it: look, and when the
        // icon has not settled yet look once more (never a second tap).
        let mut verdict = After::Unchanged;
        for look in 0..2 {
            let wait = if look == 0 { 700 } else { 1200 };
            if !Self::nap(Duration::from_millis(wait), cancel).await {
                return "Stopped.".into();
            }
            let shot_b = match self.capture_shot(trace, cancel).await {
                Ok(s) => s,
                Err(_) => {
                    return "Tapped the like button. I could not take a second look to confirm it."
                        .into()
                }
            };
            let frame_b = match Frame::decode(&shot_b.bytes) {
                Ok(f) if f.size() == (w, h) => f,
                _ => {
                    return "Tapped the like button. I could not take a second look to confirm it."
                        .into()
                }
            };
            let ink_b = frame_b.ink(p.x, p.y, side);
            // plain video away from the buttons, to tell a like from a cut or a scroll
            let cx = f64::from(w) * CONTROL_X;
            let control = Some((frame.ink(cx, p.y, side), frame_b.ink(cx, p.y, side)));
            if let Ok(dir) = std::env::var("NIGHTFOLL_DEBUG_SHOTS") {
                // developer aid: keep the frames and the readings for calibration
                let _ = std::fs::write(format!("{dir}/like_b{look}.png"), &shot_b.bytes);
                eprintln!("like look {look}: size {w}x{h} point {:.0},{:.0} side {side} a {ink_a:?} b {ink_b:?} control {control:?}", p.x, p.y);
            }
            verdict = after(ink_a, ink_b, control, want_on, min);
            if !matches!(verdict, After::Unchanged) || cancel.is_cancelled() {
                break;
            }
        }
        let facts = like::LikeFacts::from_icon(verdict);
        tracing::info!(target: "nf_like", status = facts.status(), evidence = facts.evidence, "like by icon");
        match verdict {
            After::Confirmed if want_on => "Liked.".into(),
            After::Confirmed => "Removed the like.".into(),
            After::Unchanged => {
                "Tapped the like button but the icon did not change, so I cannot say it registered."
                    .into()
            }
            After::Unreadable => {
                "Tapped the like button but the picture changed too much to tell, so I cannot say it registered."
                    .into()
            }
            After::Opposite => {
                "The icon changed the other way, so it may have been in that state already. I did not tap again."
                    .into()
            }
        }
    }
}
