//! Screen perception wired into the request pipeline: the live `ScreenState`, the `[screen]`
//! block, the screen-target route and the observe-act-verify loop. See
//! `docs/design/perception.md`. Window text and labels stay in memory; the report carries counts.

use super::*;
use crate::report::PerceptionInfo;
use nf_screen::{
    has_verb, is_screen_request, match_target, parse_target, parse_tree, render_block, BlockOpts,
    Element, Pick, Poll, ScreenState, SettleCfg, SettleResult, Settler, Step,
};
use serde_json::Value;

/// What the screen route decided.
pub(super) enum ScreenRoute {
    /// Run these calls (an accessibility click).
    Calls(Vec<ToolCall>),
    /// The vision click ran and the report is complete.
    Handled,
    /// Let the planner see the screen.
    Planner,
}

#[derive(Default)]
struct PxInner {
    state: ScreenState,
    known: HashSet<String>,
    elements: Vec<Element>,
    /// Frames of the elements left out of `elements` for repeating the request.
    echo: Vec<(i64, i64, i64, i64)>,
    elements_at: Option<Instant>,
    /// Counts what can change the screen: an event of the change stream, an action that ran.
    epoch: u64,
    /// The epoch when `elements` was read.
    elements_epoch: u64,
    /// The request (trace id) that made the read in `elements`.
    read_trace: String,
    /// The elements the planner saw in the last `[screen]` block (refs and labels; the frames
    /// stay here). Raw coordinates of a planner call are checked against these.
    shown: Vec<Element>,
}

/// Perception state of one agent.
pub(super) struct Px {
    /// The executor offers `perception_poll` and the config allows it.
    pub(super) stream: bool,
    inner: Mutex<PxInner>,
}

impl Px {
    pub(super) fn new(stream: bool) -> Self {
        Self {
            stream,
            inner: Mutex::new(PxInner::default()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, PxInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Front app and window title as the change stream last reported them.
    pub(super) fn front(&self) -> (String, String) {
        let g = self.lock();
        (
            g.state.front_app().unwrap_or("").to_string(),
            g.state.window_title().unwrap_or("").to_string(),
        )
    }

    /// The elements of the newest read when it is still the screen: younger than `max_age`, or
    /// (with the change stream on) older but with nothing reported and no action run since, up to
    /// `stream_max_age`.
    pub(super) fn current_elements(
        &self,
        max_age: Duration,
        stream_max_age: Duration,
    ) -> Vec<Element> {
        let g = self.lock();
        let Some(t) = g.elements_at else {
            return Vec::new();
        };
        let age = t.elapsed();
        let clean = self.stream && g.elements_epoch == g.epoch;
        if age <= max_age || (clean && age <= stream_max_age) {
            g.elements.clone()
        } else {
            Vec::new()
        }
    }

    /// The elements the last `[screen]` block showed the planner.
    pub(super) fn last_elements(&self) -> Vec<Element> {
        self.lock().elements.clone()
    }

    /// Nothing of the screen was shown to the planner (a request whose first step changes it).
    pub(super) fn clear_shown(&self) {
        self.lock().shown.clear();
    }

    pub(super) fn shown(&self) -> Vec<Element> {
        self.lock().shown.clone()
    }

    /// Whether the executor has a change stream.
    pub(super) fn has_stream(&self) -> bool {
        self.stream
    }

    /// The screen may have changed (an action ran): reads made before are stale.
    pub(super) fn bump(&self) {
        self.lock().epoch += 1;
    }

    /// The change counter. A read made at this value is still current when the stream is on.
    pub(super) fn epoch(&self) -> u64 {
        self.lock().epoch
    }

    /// The request was answered: what is new is no longer new.
    pub(super) fn mark_request(&self) {
        self.lock().state.mark_request();
    }
}

/// Tools that only read: lists, getters, a tree or a capture. Nothing else runs for a question.
pub(super) fn is_read_tool(name: &str) -> bool {
    name.contains("_list")
        || name.contains("_get")
        || matches!(
            name,
            "ui_tree"
                | "screen_capture"
                | "file_search"
                | "device_info"
                | "perception_poll"
                | "attention_read"
        )
}

/// Tools whose success can change what is on screen.
fn changes_screen(name: &str) -> bool {
    (name.starts_with("ui_") && !matches!(name, "ui_tree" | "ui_move"))
        || matches!(
            name,
            "app_open"
                | "app_focus"
                | "window_focus"
                | "window_close"
                | "window_minimize"
                | "window_maximize"
                | "browser_tab_switch"
                | "browser_tab_new"
                | "browser_tab_close"
                | "browser_open_url"
                | "browser_reload"
                | "file_open"
                | "settings_open"
        )
}

fn launches(name: &str) -> bool {
    matches!(
        name,
        "app_open" | "app_focus" | "browser_open_url" | "file_open"
    )
}

/// Words that name no visible thing, so a vision click on them would be a guess.
const NOT_A_THING: &[&str] = &[
    "all",
    "everything",
    "text",
    "it",
    "selection",
    "copy",
    "paste",
    "cut",
    "undo",
    "redo",
    "line",
    "lines",
    "word",
    "words",
    "nothing",
    "yes",
    "no",
    "ok",
    "okay",
    "sure",
    "cancel",
];

fn asks_about_screen(request: &str) -> bool {
    let r = request.to_lowercase();
    [
        "on the screen",
        "on screen",
        "what do you see",
        "what does it say",
        "what is on my screen",
    ]
    .iter()
    .any(|p| r.contains(p))
}

/// The summary that may go to reports and logs: a screen read names the window, so only its
/// size is kept. A failure keeps its text: it says why the read failed ("needs Accessibility
/// permission", "has no open window") and carries no screen content. Hiding it made the
/// 2026-12-20 demo report only "Failed: ui_tree read" when Terminal lacked Accessibility.
pub(super) fn logged_summary(tool: &str, summary: &str, ok: bool) -> String {
    if !ok {
        return summary.to_string();
    }
    match tool {
        "ui_tree" => {
            let n: String = summary.chars().take_while(|c| c.is_ascii_digit()).collect();
            if n.is_empty() {
                "ui_tree read".into()
            } else {
                format!("{n} elements read")
            }
        }
        "screen_capture" => "screen captured".into(),
        _ => summary.to_string(),
    }
}

/// The ui_tree outcome with the raw tree replaced: the planner gets the ranked `[screen]` block
/// instead, whose refs come from the newest ui_tree.
/// Look-ups whose result is a list the planner picks from. Value getters (volume, brightness)
/// answer the request in their summary and need no second round.
fn is_list_getter(tool: &str) -> bool {
    matches!(
        tool,
        "dock_list" | "window_list" | "browser_tab_list" | "app_list_running" | "file_search"
    )
}

fn compact_prior(steps: &[PriorStep]) -> Vec<PriorStep> {
    steps
        .iter()
        .map(|s| {
            let mut s = s.clone();
            if s.call.name == "ui_tree" && s.outcome.ok {
                s.outcome.data.insert(
                    "tree".into(),
                    Value::String(
                        "(the elements are listed in the [screen] block of the request)".into(),
                    ),
                );
            }
            s
        })
        .collect()
}

impl Agent {
    /// A read made at `at` when the change counter was `read_epoch` is still the screen: the
    /// change stream is on, nothing was reported and no action ran since, and it is not old.
    /// Event driven: the tree is read again when something changed or the request needs it, not
    /// on a timer.
    pub(super) fn tree_current(&self, at: Instant, read_epoch: u64, epoch: u64) -> bool {
        let max = self.cfg.perception.tree_clean_ms;
        max > 0
            && self.px.stream
            && read_epoch == epoch
            && at.elapsed() <= Duration::from_millis(max)
    }

    /// Whether the elements last read are still current, and not older than `max`.
    pub(super) fn elements_current(&self, max: Duration) -> bool {
        let g = self.px.lock();
        g.elements_at
            .is_some_and(|t| t.elapsed() <= max && g.elements_epoch == g.epoch)
    }

    /// Keep what the calls just did: a successful call that can change the screen makes earlier
    /// reads stale; a `ui_tree` the planner asked for is the newest read of the screen.
    pub(super) fn note_acted(&self, steps: &[PriorStep]) {
        for s in steps.iter().filter(|s| s.outcome.ok) {
            if changes_screen(&s.call.name) {
                self.px.bump();
            } else if s.call.name == "ui_tree" {
                if let Some(t) = s.outcome.data.get("tree").and_then(Value::as_str) {
                    let els = parse_tree(t);
                    let mut g = self.px.lock();
                    g.elements = els;
                    g.elements_at = Some(Instant::now());
                    g.elements_epoch = g.epoch;
                }
            }
        }
    }

    fn px_cfg(&self) -> SettleCfg {
        let c = &self.cfg.perception;
        SettleCfg {
            start_wait_ms: c.start_wait_ms,
            settle_ms: c.settle_ms,
            cap_ms: c.settle_cap_ms,
            poll_ms: c.poll_ms.max(1),
            min_significance: c.min_significance,
        }
    }

    pub(super) fn px_info(rep: &mut RequestReport) -> &mut PerceptionInfo {
        rep.perception.get_or_insert_with(PerceptionInfo::default)
    }

    /// First poll at start-up: starts the executor's stream and sets the baseline.
    pub(super) async fn px_warm(&self) {
        if self.px.stream {
            self.px_poll(&CancelToken::default(), None).await;
            self.px.mark_request();
        }
    }

    /// One `perception_poll`; folds the events into the state. `None` when there is no stream or
    /// the call failed.
    pub(super) async fn px_poll(
        &self,
        cancel: &CancelToken,
        rep: Option<&mut RequestReport>,
    ) -> Option<Poll> {
        if !self.cfg.perception.enabled || !self.px.stream {
            return None;
        }
        let since = self.px.lock().state.cursor();
        let o = self
            .mcp
            .call_tool(
                "perception_poll",
                json!({"since": since, "wait_ms": 0, "max": 64}),
                Self::call_opts(cancel, 800),
            )
            .await
            .ok()?;
        if let Some(r) = rep {
            Self::px_info(r).reads += 1;
        }
        if !o.ok {
            return None;
        }
        let poll = Poll::from_value(&Value::Object(o.data))?;
        let mut g = self.px.lock();
        let events = g.state.apply(&poll);
        if !events.is_empty() {
            g.epoch += 1;
        }
        drop(g);
        Some(poll)
    }

    /// Wait for the screen to react to an action and settle (or for the cap).
    pub(super) async fn px_settle(
        &self,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        start_wait_ms: u64,
    ) -> SettleResult {
        let t0 = Instant::now();
        let quiet = SettleResult {
            changed: false,
            settled: true,
            events: 0,
        };
        let mut s = Settler::new(self.px_cfg(), Some(start_wait_ms));
        let res = loop {
            let Some(poll) = self.px_poll(cancel, Some(rep)).await else {
                break quiet;
            };
            match s.next(t0.elapsed().as_millis() as u64, &poll) {
                Step::Done(r) => break r,
                Step::Wait(ms) => {
                    if !Self::nap(Duration::from_millis(ms), cancel).await {
                        break quiet;
                    }
                }
            }
        };
        let info = Self::px_info(rep);
        info.events += res.events as u32;
        if res.changed && res.settled {
            info.settled += 1;
        } else {
            info.unsettled += 1;
        }
        info.ms += t0.elapsed().as_secs_f64() * 1000.0;
        res
    }

    /// Read the elements of the focused window with `ui_tree`. A read younger than `reuse` is
    /// returned as is.
    pub(super) async fn px_elements(
        &self,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        reuse: Option<Duration>,
    ) -> Option<Vec<Element>> {
        // What the screen did since the last read is asked first: a read is never trusted for
        // its age alone, and one of an earlier request only where the config allows it.
        if self.px.stream {
            self.px_poll(cancel, None).await;
        }
        let across = self.cfg.perception.tree_clean_ms > 0;
        let held = {
            let g = self.px.lock();
            match g.elements_at {
                Some(t)
                    if reuse.is_some_and(|max| t.elapsed() <= max)
                        && g.elements_epoch == g.epoch
                        && (across || g.read_trace == rep.trace_id) =>
                {
                    return Some(g.elements.clone())
                }
                Some(_) => true,
                None => false,
            }
        };
        // An older read is still the screen when the stream has reported nothing since: ask the
        // stream (one cheap call) instead of walking the tree.
        if held && self.px.stream && self.cfg.perception.tree_clean_ms > 0 {
            self.px_poll(cancel, None).await;
            let g = self.px.lock();
            if let Some(t) = g.elements_at {
                if self.tree_current(t, g.elements_epoch, g.epoch) {
                    return Some(g.elements.clone());
                }
            }
        }
        // The window the user attends to, not the host terminal in front of it.
        let epoch0 = self.px.epoch();
        if let Some(mut els) = self.attended_elements(cancel, rep, reuse).await {
            self.drop_echoes(&mut els, &rep.transcript);
            let mut g = self.px.lock();
            g.elements.clone_from(&els);
            g.elements_at = Some(Instant::now());
            g.elements_epoch = epoch0;
            g.read_trace.clone_from(&rep.trace_id);
            drop(g);
            self.note_list(&els, epoch0);
            return Some(els);
        }
        let t = Instant::now();
        let epoch0 = self.px.epoch();
        let o = self
            .mcp
            .call_tool(
                "ui_tree",
                json!({"max_nodes": 400, "max_depth": 14}),
                Self::call_opts(cancel, 2500),
            )
            .await
            .ok()?;
        let info = Self::px_info(rep);
        info.reads += 1;
        info.ms += t.elapsed().as_secs_f64() * 1000.0;
        if !o.ok {
            self.px.lock().elements_at = None;
            return None;
        }
        let mut els = parse_tree(o.data.get("tree").and_then(Value::as_str).unwrap_or(""));
        if let Some(b) = self.att_bounds() {
            els.retain(|e| nf_attention::within(&b, e));
        }
        self.drop_echoes(&mut els, &rep.transcript);
        let mut g = self.px.lock();
        g.elements.clone_from(&els);
        g.elements_at = Some(Instant::now());
        g.elements_epoch = epoch0;
        g.read_trace.clone_from(&rep.trace_id);
        drop(g);
        self.note_list(&els, epoch0);
        Some(els)
    }

    /// Text that quotes the request (a log or terminal printing it) is neither matched nor
    /// clicked; where it is, is kept so a grounder point on it is refused too.
    fn drop_echoes(&self, els: &mut Vec<Element>, said: &str) {
        let said = [said.to_string()];
        let mut at = Vec::new();
        els.retain(|e| {
            let echo = [&e.label, &e.value]
                .iter()
                .any(|t| nf_screen::is_echo(&e.role, t, &said));
            if echo {
                at.extend(e.frame);
            }
            !echo
        });
        self.px.lock().echo = at;
    }

    /// Whether the point lies on text that quotes the request.
    pub(super) fn on_echo(&self, x: f64, y: f64) -> bool {
        self.px.lock().echo.iter().any(|&(l, t, w, h)| {
            let (x, y) = (x.round() as i64, y.round() as i64);
            x >= l && x <= l + w && y >= t && y <= t + h
        })
    }

    /// The elements for a step of this request: the read this request already made when nothing
    /// changed since (the gate, then the screen route, then a skill read the same tree), else a
    /// read as `px_elements` does with `reuse`. With `[perception] tree_clean_ms = 0` the gate
    /// still reads once per request, never from an earlier one.
    pub(super) async fn px_elements_req(
        &self,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        reuse: Option<Duration>,
    ) -> Option<Vec<Element>> {
        {
            let g = self.px.lock();
            if g.elements_at.is_some()
                && g.read_trace == rep.trace_id
                && g.elements_epoch == g.epoch
            {
                return Some(g.elements.clone());
            }
        }
        self.px_elements(cancel, rep, reuse).await
    }

    /// How old a read of an earlier request may be to serve the precedence gate: the stream's
    /// reuse window, or none when it is switched off (`tree_clean_ms = 0`).
    /// A read made under `from` while nothing has changed since is the read of `to` too.
    pub(super) fn hand_on_read(&self, from: &str, to: &str) {
        let mut g = self.px.lock();
        if g.read_trace == from && g.elements_epoch == g.epoch && g.elements_at.is_some() {
            g.read_trace = to.to_string();
        }
    }

    pub(super) fn gate_reuse(&self) -> Option<Duration> {
        (self.cfg.perception.tree_clean_ms > 0).then_some(Duration::from_millis(1500))
    }

    /// "open <name>" when a control with exactly that name is on the screen in front: the click
    /// that opens it, instead of launching an app of that name.
    pub(super) async fn open_on_screen_call(
        &self,
        tr: &Transcript,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<ToolCall> {
        let cfg = &self.cfg.perception;
        if !cfg.enabled
            || !cfg.direct_click
            || !tr.text.to_lowercase().contains("open")
            || self.opens_app_in_front(&tr.text, cancel).await
        {
            return None;
        }
        let els = self
            .px_elements(cancel, rep, Some(Duration::from_millis(1500)))
            .await?;
        let r = nf_screen::open_on_screen(&tr.text, &els)?;
        Self::px_info(rep).target = Some("ref".into());
        Some(ToolCall::new("ui_click", json!({ "ref": r })))
    }

    pub(super) fn screen_wanted(&self, request: &str) -> bool {
        let blocking = self.px.lock().state.blocking_surface().is_some();
        is_screen_request(request, blocking)
            || (blocking && request.split_whitespace().count() <= 6)
            || asks_about_screen(request)
    }

    /// The `[screen]` block for the planner, or `None` when it is not relevant. `forced` is set
    /// in follow-up rounds of the loop.
    pub(super) async fn px_block(
        &self,
        request: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        forced: bool,
    ) -> Option<String> {
        self.px.lock().shown.clear();
        if !self.cfg.perception.enabled || (!forced && !self.screen_wanted(request)) {
            return None;
        }
        self.px_poll(cancel, Some(rep)).await;
        let window = Duration::from_millis(1500);
        // A read is reused when nothing ran since (context reads do not change the screen).
        let reuse = (rep.calls.is_empty() || self.elements_current(window)).then_some(window);
        let els = self
            .px_elements(cancel, rep, reuse)
            .await
            .unwrap_or_default();
        let opts = BlockOpts {
            budget_tokens: self.cfg.perception.budget_tokens,
            max_label: self.cfg.perception.max_label_chars,
            ..BlockOpts::default()
        };
        let mut g = self.px.lock();
        let known = g.known.clone();
        let r = render_block(&g.state, &els, request, &opts, &known);
        g.known = r.keys.iter().cloned().collect();
        g.shown = els
            .iter()
            .filter(|e| {
                r.keys
                    .contains(&format!("{}|{}", e.role, e.label.to_lowercase()))
            })
            .cloned()
            .collect();
        drop(g);
        let info = Self::px_info(rep);
        info.block_tokens = r.tokens;
        info.shown = r.shown;
        info.hidden = r.hidden;
        (!r.text.is_empty()).then_some(r.text)
    }

    /// "open <name>" where the name is neither an installed app nor a known site: a candidate for
    /// a row of the list in front (checked against the tree by the caller).
    fn names_a_contact(&self, request: &str) -> bool {
        let Some(t) = parse_target(request, false) else {
            return false;
        };
        let strong = nf_screen::has_verb(request);
        if !strong || t.noun.is_some() || t.quant.is_some() || t.name.is_empty() || t.name.len() > 4
        {
            return false;
        }
        let joined = t.name.join(" ");
        let apps = self.fast.resolver().apps().clone();
        apps.resolve(&joined, false).is_none()
            && apps.resolve(&joined, true).is_none()
            && nf_fastpath::lookup_site(&joined, true).is_none()
    }

    /// "Click, select or open <thing on screen>": an accessibility ref when one element clearly
    /// fits, else the vision grounder, else the planner.
    pub(super) async fn screen_route(
        &self,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> ScreenRoute {
        let cfg = &self.cfg.perception;
        if !cfg.enabled || !cfg.direct_click {
            return ScreenRoute::Planner;
        }
        let blocking = self.px.lock().state.blocking_surface().is_some();
        // "Open Aryan Morkar": a name that is no app, asked while a list of people is in front,
        // is a row of that list, not an app to launch.
        let mut contact = false;
        if self.opens_app_in_front(&tr.text, cancel).await {
            return ScreenRoute::Planner;
        }
        // "It had to click here somewhere": told, not asked.
        if self.finish_requests
            && tr.text.split_whitespace().count() > 14
            && !evidence::clearly_asks(&tr.text)
        {
            return ScreenRoute::Planner;
        }
        if !is_screen_request(&tr.text, blocking) {
            if !self.names_a_contact(&tr.text) {
                return ScreenRoute::Planner;
            }
            contact = true;
        }
        let Some(mut target) = parse_target(&tr.text, blocking) else {
            return ScreenRoute::Planner;
        };
        // "the first video": a kind of content, not a name to look for in labels.
        let content = nf_screen::content_kind(&tr.text);
        if let Some(kind) = content {
            if target.quant.is_some() && target.name == [kind] {
                target.name.clear();
                target.noun = Some("result".into());
            }
        }
        let g = trace.stage("screen");
        self.px_poll(cancel, Some(rep)).await;
        let mut els = self.px_elements_req(cancel, rep, None).await;
        // A page that shows nothing of the kind asked for may still be loading: read it once
        // more before pointing at the screenshot.
        if content.is_some()
            && els.as_deref().is_some_and(|e| {
                match_target(&target, &nf_screen::content_elements(e)) == Pick::None
            })
        {
            tokio::time::sleep(Duration::from_millis(1200)).await;
            els = self.px_elements_req(cancel, rep, None).await;
        }
        g.finish();
        if contact && !els.as_deref().is_some_and(nf_screen::looks_like_list) {
            return ScreenRoute::Planner;
        }
        if contact {
            rep.rules.push("contact_row".into());
        }
        // Content is never looked for in the bars, so there is no second try on the whole window.
        if content.is_some() {
            els = els.map(|e| nf_screen::content_elements(&e));
        }
        let mut pick = match &els {
            Some(e) => match nf_screen::page_first(&tr.text, e) {
                Some(page) => match match_target(&target, &page) {
                    Pick::None => match_target(&target, e),
                    found => found,
                },
                None => match_target(&target, e),
            },
            None => Pick::None,
        };
        // "the chat at the top": a kind and a place, or two equal matches told apart by place.
        if let (Some(place), Some(e)) = (nf_screen::place_of(&tr.text), &els) {
            match &pick {
                Pick::None if target.name.is_empty() => {
                    pick = nf_screen::match_placed(&target, e, place);
                }
                Pick::Ambiguous(c) => {
                    let refs: Vec<String> = c.iter().map(|(r, _)| r.clone()).collect();
                    if let Some(r) = nf_screen::by_place(e, &refs, place) {
                        let label = c
                            .iter()
                            .find(|(x, _)| *x == r)
                            .map(|(_, l)| l.clone())
                            .unwrap_or_default();
                        pick = Pick::Ref { r#ref: r, label };
                    }
                }
                _ => {}
            }
        }
        match pick {
            Pick::Ref { r#ref, .. } => {
                // Two things with this name: a question, never a pick.
                let els_ref = els.as_deref().unwrap_or(&[]);
                let same = nf_screen::same_name(els_ref, &r#ref);
                if !same.is_empty() {
                    Self::px_info(rep).target = Some("duplicate".into());
                    self.ask_which(rep, same, self.px.epoch());
                    return ScreenRoute::Handled;
                }
                self.note_chosen(els_ref, &r#ref, target.noun.as_deref());
                Self::px_info(rep).target = Some("ref".into());
                ScreenRoute::Calls(vec![ToolCall::new("ui_click", json!({ "ref": r#ref }))])
            }
            Pick::Ambiguous(c) => {
                Self::px_info(rep).target = Some("ambiguous".into());
                let refs: Vec<String> = c.iter().map(|(r, _)| r.clone()).collect();
                let choices = nf_screen::choices_of(els.as_deref().unwrap_or(&[]), &refs);
                if choices.len() < 2 {
                    return ScreenRoute::Planner;
                }
                self.ask_which(rep, choices, self.px.epoch());
                ScreenRoute::Handled
            }
            Pick::None => {
                // A name that is not in the visible list: search for it before guessing with
                // the grounder (a wrong click on a person is worse than a question).
                if let Some(plan) = self.compose_plan(tr) {
                    if matches!(plan.steps.as_slice(), [nf_screen::Skill::OpenItem { .. }])
                        && self.run_plan(plan, tr, trace, cancel, rep, started).await
                    {
                        return ScreenRoute::Handled;
                    }
                }
                let vague = target.name.is_empty()
                    || target
                        .name
                        .iter()
                        .all(|w| NOT_A_THING.contains(&w.as_str()));
                let may = cfg.vision_fallback
                    && !contact
                    && has_verb(&tr.text)
                    && !(vague && target.quant.is_none());
                if !may {
                    Self::px_info(rep).target = Some("none".into());
                    return ScreenRoute::Planner;
                }
                let (route, message) = (rep.route, rep.message.clone());
                let before = rep.calls.len();
                let grounded = self
                    .vision_click(&tr.text, trace, cancel, rep, started)
                    .await;
                if grounded.is_none() && rep.route == Route::Reply && rep.reply.is_some() {
                    // The grounder was not sure: that is the answer, a question, not a planner round.
                    Self::px_info(rep).target = Some("unsure".into());
                    ScreenRoute::Handled
                } else if grounded.is_some() && rep.calls.len() > before {
                    rep.route = Route::Screen;
                    Self::px_info(rep).target = Some("vision".into());
                    ScreenRoute::Handled
                } else {
                    // The grounder or the capture was not available: ask the planner instead.
                    rep.route = route;
                    rep.message = message;
                    Self::px_info(rep).target = Some("none".into());
                    ScreenRoute::Planner
                }
            }
        }
    }

    /// After the first round of actions: wait for the screen, and take further rounds when the
    /// planner asked for a getter or a dialog or chooser appeared. Bounded by `max_rounds`, the
    /// wall cap and the cancel token. Returns every step taken.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn observe_loop(
        &self,
        tr: &Transcript,
        route: Route,
        first: Vec<PriorStep>,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Vec<PriorStep> {
        let cfg = &self.cfg.perception;
        if !cfg.enabled {
            return first;
        }
        // The nth app of the Dock was counted and opened: that is all of the request, and the
        // number means nothing on the screen that comes up.
        if first.iter().all(|s| s.outcome.ok) && rep.rules.iter().any(|r| super::sense::is_whole(r))
        {
            return first;
        }
        let t0 = Instant::now();
        let mut all = first.clone();
        let mut last = first;
        let mut rounds = 1u32;
        let mut asked_blocking = false;
        loop {
            if cancel.is_cancelled()
                || rounds as usize >= cfg.max_rounds
                || t0.elapsed() > Duration::from_millis(cfg.loop_cap_ms)
                || matches!(rep.route, Route::Cancelled | Route::Refused | Route::Error)
                || last.is_empty()
                || last.iter().any(|s| !s.outcome.ok)
            {
                break;
            }
            let acted = last.iter().any(|s| changes_screen(&s.call.name));
            // A screen read, or a plan made only of look-ups ("there is an app in my Dock named
            // bin" gave dock_list and then stopped at "13 apps pinned"): the planner sees the
            // result and finishes the request.
            let getter = last
                .iter()
                .any(|s| matches!(s.call.name.as_str(), "ui_tree" | "screen_capture"))
                || last.iter().all(|s| is_list_getter(&s.call.name));
            if !acted && !getter {
                break;
            }
            if acted {
                let launch = last.iter().any(|s| launches(&s.call.name));
                // The fast path is only watched after a launch, and only with a stream.
                if route == Route::Fast && !(cfg.verify_fast && launch && self.px.stream) {
                    break;
                }
                let wait = if launch {
                    cfg.launch_wait_ms
                } else {
                    cfg.start_wait_ms
                };
                let g = trace.stage("settle");
                if self.px.stream {
                    self.px_settle(cancel, rep, wait).await;
                } else {
                    // No stream: a short fixed wait before re-reading the tree.
                    Self::nap(Duration::from_millis(cfg.settle_ms), cancel).await;
                }
                g.finish();
            } else {
                self.px_poll(cancel, Some(rep)).await;
            }
            let blocking = !asked_blocking && self.px.lock().state.new_blocking_surface().is_some();
            if !getter && !blocking {
                break;
            }
            asked_blocking |= blocking;
            let prior = compact_prior(&all);
            match self.plan(tr, trace, cancel, rep, &prior, true).await {
                Ok(Some(calls))
                    if calls.iter().all(|c| c.name == "ui_tree")
                        && self.elements_current(Duration::from_secs(5)) =>
                {
                    // The planner asks for the screen it has just been given (demo 22:14: four
                    // identical reads of 28 elements for one like): another read cannot help.
                    tracing::info!("repeated ui_tree skipped, the screen block is current");
                    break;
                }
                Ok(Some(calls)) => {
                    rounds += 1;
                    let steps = self
                        .authorize_and_run(calls, &tr.text, false, trace, cancel, rep, started)
                        .await;
                    all.extend(steps.iter().cloned());
                    last = steps;
                }
                Ok(None) => break,
                Err(msg) => {
                    tracing::warn!(%msg, "planner failed in the observe loop");
                    break;
                }
            }
        }
        if rounds > 1 || rep.perception.is_some() {
            Self::px_info(rep).rounds = rounds;
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_read_is_logged_by_size_only() {
        assert_eq!(
            logged_summary(
                "ui_tree",
                "12 elements in Google Chrome: Who's using Chrome?.",
                true
            ),
            "12 elements read"
        );
        assert_eq!(logged_summary("ui_tree", "no window", true), "ui_tree read");
        // A failure says why, so a missing permission is visible in the report.
        assert_eq!(
            logged_summary(
                "ui_tree",
                "reading the accessibility tree needs Accessibility permission",
                false
            ),
            "reading the accessibility tree needs Accessibility permission"
        );
        assert_eq!(
            logged_summary("screen_capture", "Captured the screen (1x1 px).", true),
            "screen captured"
        );
        assert_eq!(
            logged_summary("ui_click", "Clicked e4.", true),
            "Clicked e4."
        );
    }

    #[test]
    fn only_screen_changing_tools_wait_for_the_screen() {
        for n in [
            "app_open",
            "ui_click",
            "ui_key",
            "browser_open_url",
            "ui_scroll",
        ] {
            assert!(changes_screen(n), "{n}");
        }
        for n in [
            "audio_change_volume",
            "ui_tree",
            "ui_move",
            "window_list",
            "screen_capture",
        ] {
            assert!(!changes_screen(n), "{n}");
        }
    }
}
