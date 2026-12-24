//! What the user is attending to, wired into the request pipeline: the per-request `Attention`
//! view (the executor's `attention_read`), the on-screen-first ladder for "open X", short-video
//! swipes and social actions on the item in view. Logic lives in `nf-attention`; this file reads
//! the screen, runs each move through the safety gate and checks the result. Design:
//! `docs/design/attention.md`. Window titles and labels stay in memory; the report carries counts.

use super::skills::Moved;
use super::*;
use crate::report::AttentionInfo;
use nf_attention::{
    feed_of, parse_ask, parse_social, parse_step, plan_open, plan_social, step_calls, verified,
    Attention, Fast, Inputs, OpenPlan, Snapshot, Social, SocialStep, Verify, WindowView,
};
use serde_json::Value;
use std::sync::atomic::Ordering;

#[derive(Default)]
struct AttInner {
    att: Attention,
    at: Option<Instant>,
    /// The change counter of the executor view when `att` was read.
    epoch: u64,
    recent: Vec<String>,
}

/// Attention state of one agent.
pub(super) struct AttState {
    /// The executor offers `attention_read`.
    offered: bool,
    inner: Mutex<AttInner>,
}

impl AttState {
    pub(super) fn new(offered: bool) -> Self {
        Self {
            offered,
            inner: Mutex::new(AttInner::default()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, AttInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What the on-screen ladder decided.
pub(super) enum AttnOpen {
    /// Run this call (a click on a visible element, or a `screen:` ref to ground).
    Call(ToolCall),
    /// The report is complete (a question).
    Reply,
    /// Not for the ladder: the normal path.
    Continue,
}

fn info(rep: &mut RequestReport) -> &mut AttentionInfo {
    rep.attention.get_or_insert_with(AttentionInfo::default)
}

fn same_name(a: &str, b: &str) -> bool {
    let n = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_lowercase()
    };
    !a.is_empty() && n(a) == n(b)
}

/// Whether the request names the terminal or console the agent runs in.
fn names_the_host(request: &str, hosts: &[String]) -> bool {
    let hosts: Vec<String> = hosts.iter().map(|h| h.to_lowercase()).collect();
    request
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| matches!(w, "terminal" | "console" | "shell") || hosts.iter().any(|h| h == w))
}

impl Agent {
    /// Whether the attention routes are on and the executor can serve them.
    pub(super) fn att_on(&self) -> bool {
        self.cfg.attention.enabled && self.att.offered
    }

    /// The terminal the agent runs in prints the user's words, so it is not looked at unless a
    /// request names it.
    pub(super) async fn look_at_host(&self, request: &str) {
        let named = names_the_host(request, &self.host_list_all());
        self.host_named.store(named, Ordering::Relaxed);
        self.mcp.notify_host(named).await;
    }

    fn host_list(&self) -> Vec<String> {
        if self.host_named.load(Ordering::Relaxed) {
            return Vec::new();
        }
        self.host_list_all()
    }

    fn host_list_all(&self) -> Vec<String> {
        self.host_apps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Read the attention view now (or reuse a read younger than `reuse`). `None` when the
    /// executor has no `attention_read` or the call failed.
    pub(super) async fn att_read(
        &self,
        cancel: &CancelToken,
        rep: Option<&mut RequestReport>,
        reuse: Option<Duration>,
    ) -> Option<Attention> {
        if !self.att_on() {
            return None;
        }
        if self.px.has_stream() {
            self.px_poll(cancel, None).await;
        }
        let held = {
            let now_epoch = self.px.epoch();
            let g = self.att.lock();
            match g.at {
                Some(t)
                    if reuse.is_some_and(|max| t.elapsed() <= max)
                        && (!self.px.has_stream() || g.epoch == now_epoch) =>
                {
                    return Some(g.att.clone())
                }
                Some(_) => true,
                None => false,
            }
        };
        if held && self.px.has_stream() && self.cfg.perception.tree_clean_ms > 0 {
            self.px_poll(cancel, None).await;
            let now_epoch = self.px.epoch();
            let g = self.att.lock();
            if let Some(t) = g.at {
                if self.tree_current(t, g.epoch, now_epoch) {
                    return Some(g.att.clone());
                }
            }
        }
        let t = Instant::now();
        let epoch0 = self.px.epoch();
        if self
            .running_sig
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
        {
            self.refresh_front(cancel).await;
        }
        let hosts = self.host_list();
        let c = &self.cfg.attention;
        let o = self
            .mcp
            .call_tool(
                "attention_read",
                json!({"trees": c.trees, "max_nodes": c.max_nodes, "max_depth": 14, "skip_apps": hosts}),
                Self::call_opts(cancel, 3500),
            )
            .await
            .ok()?;
        if !o.ok {
            return None;
        }
        let snap = Snapshot::from_value(&Value::Object(o.data));
        let running = self
            .running_sig
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let recent = self.att.lock().recent.clone();
        let att = Attention::build(
            snap,
            Inputs {
                host_apps: hosts,
                recent,
                running,
                installed: self.installed.clone(),
            },
        );
        {
            let mut g = self.att.lock();
            g.att = att.clone();
            g.at = Some(Instant::now());
            g.epoch = epoch0;
        }
        if let Some(r) = rep {
            let i = info(r);
            i.reads += 1;
            i.ms += t.elapsed().as_secs_f64() * 1000.0;
            i.windows = att.windows().len();
            i.front_is_host = att.front_is_host();
            i.elements = att.attended().map_or(0, |w| w.elements.len());
        }
        Some(att)
    }

    /// The elements of the window the user attends to, for the routes that read "the screen in
    /// front": with the terminal in front these are the window behind it, not the terminal.
    pub(super) async fn attended_elements(
        &self,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        reuse: Option<Duration>,
    ) -> Option<Vec<nf_screen::Element>> {
        let att = self.att_read(cancel, Some(rep), reuse).await?;
        let w = att.attended()?;
        let els = att.attended_elements();
        if !els.is_empty() {
            return Some(els);
        }
        // The window in front could not be read. `ui_tree` reads the focused window of the app
        // in front, so it may stand in only when that is this window's app; anything else would
        // be the tree of a window behind it, and then the screenshot is all there is.
        (!nf_attention::same_app_name(&w.app, att.front_app())).then(Vec::new)
    }

    /// The app and title of the attended window as last read.
    pub(super) fn att_window(&self) -> Option<(String, String)> {
        let g = self.att.lock();
        g.att.attended().map(|w| (w.app.clone(), w.title.clone()))
    }

    /// The windows of the last read, and the app in front.
    pub(super) fn att_window_list(&self) -> Option<(Vec<nf_attention::WindowView>, String)> {
        let g = self.att.lock();
        let w = g.att.windows();
        (!w.is_empty()).then(|| (w.to_vec(), g.att.front_app().to_string()))
    }

    /// The bounds of the attended window as last read.
    pub(super) fn att_bounds(&self) -> Option<nf_attention::Rect> {
        self.att.lock().att.attended().map(|w| w.bounds)
    }

    /// The elements of the attended window as last read (no executor call).
    pub(super) fn att_elements(&self) -> Vec<nf_screen::Element> {
        self.att.lock().att.attended_elements()
    }

    /// Words worth biasing speech recognition towards: visible labels, window titles and running
    /// app names of the last read. Reads the cache only; never calls the executor.
    pub fn attention_vocabulary(&self) -> Vec<String> {
        self.att.lock().att.vocabulary()
    }

    /// The visible browser the user means by "the browser" (from the last read), if any. Can
    /// replace `frontmost_visible_browser()` of the browser tools.
    pub fn attended_browser(&self) -> Option<String> {
        self.att.lock().att.browser().map(|w| w.app.clone())
    }

    /// The `[attention]` block for the planner, when the flag is on and anything is known.
    pub(super) async fn att_block(
        &self,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<String> {
        if !self.cfg.attention.planner_block {
            return None;
        }
        let reuse = Some(Duration::from_millis(self.cfg.attention.reuse_ms));
        let att = self.att_read(cancel, Some(rep), reuse).await?;
        let s = att.summary(self.cfg.attention.summary_chars);
        (!s.is_empty()).then_some(s)
    }

    fn note_recent(&self, app: &str) {
        let mut g = self.att.lock();
        g.recent.retain(|a| !same_name(a, app));
        g.recent.insert(0, app.to_string());
        g.recent.truncate(6);
    }

    /// "open / click / go to / show / play X": what is on screen first. See `nf_attention::plan_open`.
    pub(super) async fn attention_open(
        &self,
        tr: &Transcript,
        fast: Fast,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> AttnOpen {
        if !self.att_on() {
            return AttnOpen::Continue;
        }
        if self.opens_app_in_front(&tr.text, cancel).await {
            return AttnOpen::Continue;
        }
        let Some(ask) = parse_ask(&tr.text) else {
            return AttnOpen::Continue;
        };
        // An exact running app with "open" is focused: no read needed.
        if let Fast::App(app) = &fast {
            // The running list is only read when the fast path needed context: make it current.
            self.refresh_front(cancel).await;
            let running = self
                .running_sig
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .any(|r| same_name(r, app));
            if running
                && same_name(app, &ask.name)
                && matches!(
                    ask.verb,
                    nf_attention::Verb::Open | nf_attention::Verb::GoTo
                )
            {
                return AttnOpen::Continue;
            }
        }
        let reuse = Some(Duration::from_millis(self.cfg.attention.reuse_ms));
        let Some(att) = self.att_read(cancel, Some(rep), reuse).await else {
            return AttnOpen::Continue;
        };
        match plan_open(&ask, &att, &fast) {
            OpenPlan::Click(h) => {
                let i = info(rep);
                i.decision = "click".into();
                i.score = Some(h.score);
                if let Some(w) = att.windows().get(h.window) {
                    self.note_recent(&w.app);
                }
                AttnOpen::Call(ToolCall::new("ui_click", json!({ "ref": h.r#ref })))
            }
            OpenPlan::Ambiguous(c) => {
                info(rep).decision = "ambiguous".into();
                let names: Vec<String> = c.iter().take(3).map(|h| h.label.clone()).collect();
                let q = format!("Which one: {}?", names.join(" or "));
                rep.route = Route::Reply;
                rep.message = q.clone();
                rep.reply = Some(q);
                AttnOpen::Reply
            }
            OpenPlan::Ground { description, app } => {
                // A request the screen route reads itself (a strong verb, a kind of thing) keeps
                // its own vision fallback; the ladder grounds the plain "open X".
                if !self.cfg.attention.ground
                    || nf_screen::is_screen_request(&tr.text, false)
                    || nf_screen::has_verb(&tr.text) && !tr.text.to_lowercase().contains("open")
                {
                    return AttnOpen::Continue;
                }
                info(rep).decision = "ground".into();
                let d = format!("the \"{description}\" link or button in the {app} window");
                AttnOpen::Call(ToolCall::new(
                    "ui_click",
                    json!({ "ref": format!("screen:{d}") }),
                ))
            }
            OpenPlan::Continue => {
                info(rep).decision = "continue".into();
                AttnOpen::Continue
            }
        }
    }

    /// Short-video swipes and social actions on the window the user is looking at, before the
    /// fast path (which would take "next video" as the media key). `true`: the report is complete.
    pub(super) async fn attention_actions(
        &self,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        if !self.att_on() {
            return false;
        }
        let cfg = &self.cfg.attention;
        let step = cfg.short_video.then(|| parse_step(&tr.text)).flatten();
        let social = cfg.social.then(|| parse_social(&tr.text)).flatten();
        if step.is_none() && social.is_none() {
            return false;
        }
        let reuse = Some(Duration::from_millis(cfg.reuse_ms));
        let Some(att) = self.att_read(cancel, Some(rep), reuse).await else {
            return false;
        };
        if let Some(step) = step {
            let Some(w) = att.visible().find(|w| feed_of(w).is_some()) else {
                return false;
            };
            let calls: Vec<ToolCall> = step_calls(w, step, w.front)
                .into_iter()
                .map(|(n, a)| ToolCall::new(&n, a))
                .collect();
            info(rep).decision = "short_video".into();
            rep.route = Route::Screen;
            rep.rules.push("short_video_step".into());
            let app = w.app.clone();
            self.note_recent(&app);
            let steps = self
                .authorize_and_run(calls, &tr.text, false, trace, cancel, rep, started)
                .await;
            if rep.route == Route::Cancelled || rep.route == Route::Refused {
                return true;
            }
            self.remember(&tr.text, &steps);
            self.finish_message(rep);
            if steps.iter().all(|s| s.outcome.ok) && !steps.is_empty() {
                rep.message = match step {
                    nf_attention::Step::Next => "Next video.".into(),
                    nf_attention::Step::Previous => "Previous video.".into(),
                };
            }
            return true;
        }
        let Some(s) = social else { return false };
        // The item in view: the attended window, or the first visible one showing a feed.
        let target = att
            .visible()
            .find(|w| feed_of(w).is_some())
            .or_else(|| att.attended())
            .cloned();
        let Some(w) = target else { return false };
        self.run_social(s, w, tr, trace, cancel, rep, started).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_social(
        &self,
        s: Social,
        mut w: WindowView,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        let (old_route, old_message) = (rep.route, rep.message.clone());
        rep.route = Route::Skill;
        rep.skill = Some(crate::report::SkillInfo {
            intent: social_name(s).into(),
            verb: social_name(s).into(),
            why: "attended_window".into(),
            steps: vec![social_name(s).into()],
            ..Default::default()
        });
        info(rep).decision = "social".into();
        self.note_recent(&w.app);
        // The button may be called something else once it was pressed: it still stands there.
        if s == (Social::Like { unlike: true }) && nf_attention::like_in_view(&w).is_none() {
            if let Some(r) = self.liked_spot(&w.elements) {
                let call = ToolCall::new("ui_click", json!({ "ref": r }));
                if !matches!(
                    self.skill_call(call, tr, trace, cancel, rep, started).await,
                    Moved::Stop
                ) {
                    rep.message = "Pressed the like button again to take the like back.".into();
                }
                return true;
            }
        }
        let plan = plan_social(s, &w);
        if let Some(msg) = plan.done {
            info(rep).decision = "done".into();
            rep.message = msg;
            return true;
        }
        let mut tried = 0;
        for step in &plan.steps {
            let call = match step {
                SocialStep::Click { r#ref, .. } => {
                    ToolCall::new("ui_click", json!({ "ref": r#ref }))
                }
                SocialStep::Key(k) => {
                    // A key goes to the app in front: only when that is the window in view.
                    if !w.front {
                        continue;
                    }
                    ToolCall::new("ui_key", json!({ "chord": k }))
                }
                SocialStep::Ground(d) => {
                    ToolCall::new("ui_click", json!({ "ref": format!("screen:{d}") }))
                }
            };
            tried += 1;
            if let Moved::Stop = self.skill_call(call, tr, trace, cancel, rep, started).await {
                // The grounder found nothing after a click that did not show: say what happened.
                if tried > 1 && rep.route == Route::Reply {
                    rep.route = Route::Skill;
                    rep.reply = None;
                    rep.message = format!("{} The page does not show it.", tried_message(s));
                }
                return true;
            }
            if let Some(i) = rep.skill.as_mut() {
                i.moves += 1;
            }
            if matches!(plan.verify, Verify::Nothing) {
                rep.message = done_message(s).into();
                return true;
            }
            // The page needs a moment to rebuild its tree after a click.
            Self::nap(Duration::from_millis(350), cancel).await;
            let after = self.att_read(cancel, Some(rep), None).await;
            let w2 = after.as_ref().and_then(|a| {
                a.windows()
                    .iter()
                    .find(|x| x.id == w.id || (x.app == w.app && x.title == w.title))
                    .cloned()
            });
            match w2.as_ref().and_then(|x| verified(plan.verify, x)) {
                Some(true) => {
                    rep.message = done_message(s).into();
                    return true;
                }
                Some(false) => {
                    // The page did not show it: the next way of doing it.
                    if let Some(x) = w2 {
                        w = x;
                    }
                }
                None => {
                    rep.message = format!(
                        "{} I could not read the page to confirm it.",
                        tried_message(s)
                    );
                    return true;
                }
            }
        }
        if tried == 0 {
            rep.route = old_route;
            rep.message = old_message;
            rep.skill = None;
            return false;
        }
        rep.message = format!("{} The page does not show it.", tried_message(s));
        true
    }
}

fn social_name(s: Social) -> &'static str {
    match s {
        Social::Like { unlike: false } => "like",
        Social::Like { unlike: true } => "unlike",
        Social::OpenComments => "open_comments",
        Social::CloseComments => "close_comments",
        Social::Save { undo: false } => "save",
        Social::Save { undo: true } => "unsave",
        Social::Share => "share",
    }
}

fn done_message(s: Social) -> &'static str {
    match s {
        Social::Like { unlike: false } => "Liked.",
        Social::Like { unlike: true } => "Removed the like.",
        Social::OpenComments => "Opened the comments.",
        Social::CloseComments => "Closed the comments.",
        Social::Save { undo: false } => "Saved.",
        Social::Save { undo: true } => "Removed it from saved.",
        Social::Share => "Opened the share sheet. Nothing was sent.",
    }
}

fn tried_message(s: Social) -> &'static str {
    match s {
        Social::Like { .. } => "I clicked the like button.",
        Social::OpenComments => "I clicked the comments button.",
        Social::CloseComments => "I tried to close the comments.",
        Social::Save { .. } => "I clicked the save button.",
        Social::Share => "I clicked share.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_compare_without_spacing_or_case() {
        assert!(same_name("Google Chrome", "google chrome"));
        assert!(same_name("VS Code", "vscode"));
        assert!(!same_name("", ""));
        assert!(!same_name("Chrome", "Safari"));
    }
}

#[cfg(test)]
mod host_tests {
    use super::names_the_host;

    #[test]
    fn only_a_request_that_names_the_terminal_looks_at_it() {
        let hosts = vec!["iTerm2".to_string()];
        for r in [
            "click on the Terminal",
            "scroll the console down",
            "minimize iTerm2",
        ] {
            assert!(names_the_host(r, &hosts), "{r}");
        }
        for r in [
            "click on the Apple logo",
            "open the chat",
            "search for thermals",
        ] {
            assert!(!names_the_host(r, &hosts), "{r}");
        }
    }
}
