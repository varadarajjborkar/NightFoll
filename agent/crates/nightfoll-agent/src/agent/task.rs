//! Multi-step tasks in the agent. A request that holds two or more steps runs as a task: a ledger
//! (`nf_chains::task`), each step planned on fresh screen state with the compact `task:` block in
//! the prompt, each step checked on screen, one replan on a failure, and a stop with a plain
//! report of where and why when it still fails. Speech heard while a task runs cancels it, amends
//! it or is queued behind it; two tasks never interleave.

use super::chains::McpRunner;
use super::*;
use async_trait::async_trait;
use nf_chains::task::during::{self, Heard};
use nf_chains::task::run::{End, StepCtx, StepDoer, StepDone, TaskCfg};
use nf_chains::task::{run_task, steps, Kind, Ledger};
use nf_core_types::DeviceTarget;
use std::sync::atomic::{AtomicBool, Ordering};

/// State of the task in hand.
#[derive(Default)]
pub(super) struct TaskState {
    /// The `task:` block the planner sees while a step is planned.
    block: Mutex<Option<String>>,
    /// The goal, for the "queued" line.
    goal: Mutex<String>,
    /// A task is running.
    active: AtomicBool,
    /// The user said stop.
    cancel: AtomicBool,
    /// Corrections heard, applied before the next step starts.
    amends: Mutex<Vec<String>>,
    /// Requests heard while the task ran: they run after it.
    queued: Mutex<Vec<String>>,
    /// The reports of the steps, merged.
    subs: Mutex<Option<RequestReport>>,
}

impl TaskState {
    fn begin(&self, goal: &str) {
        self.active.store(true, Ordering::SeqCst);
        self.cancel.store(false, Ordering::SeqCst);
        *self.goal.lock().unwrap_or_else(|e| e.into_inner()) = goal.to_string();
        *self.subs.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.amends
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    fn end(&self) {
        self.active.store(false, Ordering::SeqCst);
        *self.block.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

impl Agent {
    /// The `task:` block for the planner, while a task runs.
    pub(super) fn task_block(&self) -> Option<String> {
        self.task
            .block
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Show the look after a step the list of the task it belongs to. Off until it is measured.
    pub fn set_checklist(&mut self, on: bool) {
        self.checklist = on;
    }

    /// Whether a task is running now.
    pub fn task_active(&self) -> bool {
        self.task.active.load(Ordering::SeqCst)
    }

    /// Something was said while a task runs. `Some(line)` when the task took it (a stop, a
    /// correction or a request to queue): the line says what happens. `None` when no task runs.
    pub fn hear_during_task(&self, text: &str) -> Option<String> {
        if !self.task_active() {
            return None;
        }
        Some(match during::hear(text) {
            Heard::Cancel => {
                self.task.cancel.store(true, Ordering::SeqCst);
                self.hub.trigger();
                "Okay, stopping the task here.".to_string()
            }
            Heard::Amend(c) => {
                self.task
                    .amends
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(c.clone());
                format!("Okay, changing it: {c}.")
            }
            Heard::Queue(t) => {
                let goal = self
                    .task
                    .goal
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                let line = during::queued_line(&t, &goal);
                self.task
                    .queued
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(t);
                line
            }
        })
    }

    /// The requests that were queued while the task ran, oldest first.
    pub fn take_queued(&self) -> Vec<String> {
        std::mem::take(&mut *self.task.queued.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Whether this request is for this computer (a task drives the host's own screen).
    fn host_only(&self, text: &str) -> bool {
        if self.platform == Platform::Android {
            return false;
        }
        let pc = &self.cfg.devices.phone;
        if !pc.enabled {
            return true;
        }
        let default = DeviceTarget::parse(&self.cfg.devices.default).unwrap_or_default();
        let (spoken, _) = if pc.spoken {
            nf_fastpath::split_device(text)
        } else {
            (None, text.to_string())
        };
        spoken.unwrap_or(default) == DeviceTarget::Host
    }

    /// Whether a split request runs as a task.
    pub(super) fn runs_as_task(&self, text: &str) -> bool {
        self.cfg.chains.tasks && self.host_only(text)
    }

    pub(super) async fn handle_task(&self, tr: Transcript, steps: Vec<String>) -> RequestReport {
        let started = Instant::now();
        let ledger_goal = tr.text.clone();
        let mut ledger = Ledger::new(&ledger_goal, &steps);
        self.task.begin(&ledger_goal);
        let cancel = CancelToken::default();
        let runner = McpRunner {
            mcp: &self.mcp,
            cancel: &cancel,
        };
        let cfg = TaskCfg {
            settle_ms: self.cfg.chains.settle_ms,
            ..TaskCfg::default()
        };
        let doer = AgentDoer {
            agent: self,
            tr: &tr,
        };
        let task = &self.task;
        let mut hook = |l: &mut Ledger, _i: usize| {
            let amends: Vec<String> =
                std::mem::take(&mut *task.amends.lock().unwrap_or_else(|e| e.into_inner()));
            for c in amends {
                during::amend(l, &c, &[]);
            }
        };
        let report = run_task(
            &runner,
            &doer,
            &mut ledger,
            &cfg,
            &|| task.cancel.load(Ordering::SeqCst),
            &mut hook,
        )
        .await;
        self.task.end();
        let mut rep = self
            .task
            .subs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .unwrap_or_else(|| RequestReport::new(Trace::new().id().to_string(), tr.text.clone()));
        rep.transcript = tr.text.clone();
        rep.message = report.say.clone();
        rep.task = Some(report.log.clone());
        rep.rules.push("task".into());
        match &report.end {
            End::Completed => {
                if !matches!(
                    rep.route,
                    Route::Fast | Route::Planner | Route::Screen | Route::Skill
                ) {
                    rep.route = Route::Planner;
                }
            }
            End::Asked { question, .. } => {
                rep.route = Route::Reply;
                rep.reply = Some(question.clone());
            }
            End::Stopped { .. } | End::Cancelled { .. } => {
                rep.route = Route::Error;
            }
        }
        rep.total_ms = started.elapsed().as_secs_f64() * 1000.0;
        tracing::info!(task = %report.log, "task finished");
        rep
    }

    /// Fold the report of one step into the report of the task.
    fn task_absorb(&self, sub: RequestReport) {
        let mut g = self.task.subs.lock().unwrap_or_else(|e| e.into_inner());
        match g.as_mut() {
            None => *g = Some(sub),
            Some(m) => chain::absorb(m, sub),
        }
    }
}

/// Plans and runs one step through the agent's own pipeline.
struct AgentDoer<'a> {
    agent: &'a Agent,
    tr: &'a Transcript,
}

/// Every call the agent chose ran: nothing was refused or declined on the way.
fn ran_clean(rep: &RequestReport) -> bool {
    declined(rep).is_none()
        && !matches!(rep.route, Route::Refused | Route::Cancelled)
        && rep.calls.iter().all(|c| c.ok == Some(true))
}

/// What the user declined when asked before a destructive press, if they did.
fn declined(sub: &RequestReport) -> Option<&str> {
    sub.refusals
        .iter()
        .find(|r| r.ends_with("(risk.intent)"))
        .and_then(|r| r.rsplit_once(": "))
        .map(|(what, _)| what)
}

fn done_from(sub: &RequestReport, did: &str) -> StepDone {
    let calls: Vec<ToolCall> = sub
        .calls
        .iter()
        .filter(|c| c.ok == Some(true))
        .map(|c| ToolCall::new(c.tool.clone(), c.args.clone()))
        .collect();
    let said = sub.message.trim().to_string();
    let mut d = StepDone {
        calls,
        did: did.to_string(),
        irreversible: sub.calls.iter().any(|c| {
            c.ok == Some(true)
                && ((c.tool == "ui_key"
                    && matches!(
                        c.args
                            .get("chord")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_lowercase()
                            .as_str(),
                        "return" | "enter"
                    ))
                    || c.tool == "ui_click" && c.summary.to_lowercase().contains("send"))
        }),
        ..Default::default()
    };
    match sub.route {
        Route::Reply => {
            d.asked = Some(if said.is_empty() {
                sub.reply
                    .clone()
                    .unwrap_or_else(|| "I need a word from you.".into())
            } else {
                said
            })
        }
        Route::Error | Route::Refused | Route::Cancelled => {
            d.failed = Some(if said.is_empty() {
                "that did not run".to_string()
            } else {
                said
            })
        }
        Route::Ignored => d.failed = Some("there was nothing to do for it".into()),
        _ => {
            if let Some(bad) = sub.calls.iter().find(|c| c.ok != Some(true)) {
                d.failed = Some(format!("{} failed: {}", bad.tool, bad.summary));
            }
        }
    }
    // The user was asked before an irreversible press and did not say yes: the task stops here,
    // with no second approach, whatever else the step ran.
    if let Some(what) = declined(sub) {
        d.asked = None;
        d.failed = Some(format!("I did not {what}"));
        d.irreversible = true;
    }
    d
}

#[async_trait]
impl StepDoer for AgentDoer<'_> {
    fn aliases(&self, spoken: &str) -> Vec<String> {
        let apps = self.agent.fast.resolver().apps().clone();
        let t = spoken.trim();
        let mut out: Vec<String> = apps.resolve(t, false).map(|h| h.name).into_iter().collect();
        // "the Comet browser": the app named by any one word of it
        for w in t.split_whitespace() {
            if let Some(h) = apps.resolve(w, false) {
                out.push(h.name);
            }
        }
        out
    }

    async fn do_step(&self, ctx: &StepCtx<'_>) -> StepDone {
        let a = self.agent;
        if a.task.cancel.load(Ordering::SeqCst) {
            return StepDone {
                failed: Some("cancelled".into()),
                ..Default::default()
            };
        }
        let mut block = ctx.ledger.block();
        if let Some(f) = ctx.failure {
            block.push_str(&format!(
                "\nlast try failed: {f}. Use a different way; never repeat a send, a purchase or a delete."
            ));
        }
        if let Kind::Select(ask) = &ctx.step.kind {
            if let Some(h) = nf_chains::task::run::option_hint(ctx.before, ask) {
                block.push('\n');
                block.push_str(&h);
            }
        }
        *a.task.block.lock().unwrap_or_else(|e| e.into_inner()) = Some(block);
        // A search with a web page in front is that page's search, as for a single request.
        let on_a_page = matches!(ctx.step.kind, Kind::Search(_)) && {
            let cancel = a.hub.arm();
            let place = a.current_place(&cancel).await;
            place.host.is_some()
                && nf_screen::search_ask(&ctx.step.text).is_some_and(|ask| {
                    super::place::search_where(&ctx.step.text, &ask, &place)
                        == super::place::Where::Here
                })
        };
        match &ctx.step.kind {
            Kind::TypeValue(_) => self.type_value(ctx).await,
            // Typed words are the user's own, taken from the request, not from the planner's
            // argument: where to type is already settled (a field has focus, or the step names the
            // app), so the agent types them itself. Otherwise the planner finds the place.
            Kind::Type(t)
                if !t.trim().is_empty() && ctx.failure.is_none() && self.place_is_known(ctx) =>
            {
                self.write_text(ctx, t.trim(), &format!("typed \"{}\"", t.trim()))
                    .await
            }
            // "the second result" with a list of options on screen is a click on that option: the
            // agent reads the list itself, a planner or an ordinal rule could pick a tab button
            // A search is done where the step before left us: in the site's own search box, or by
            // the web search address in a browser, with the user's words as they are.
            // On a page, only its own box will do: the web search address leaves the site.
            Kind::Search(q)
                if ctx.failure.is_none()
                    && nf_chains::task::bind::search_calls(
                        ctx.before,
                        ctx.ledger.bound.as_ref(),
                        q,
                        &ctx.step.text,
                    )
                    .is_some_and(|c| {
                        !(on_a_page && c.iter().any(|c| c.name == "browser_open_url"))
                    }) =>
            {
                let mut calls = nf_chains::task::bind::search_calls(
                    ctx.before,
                    ctx.ledger.bound.as_ref(),
                    q,
                    &ctx.step.text,
                )
                .unwrap_or_default();
                // Words typed in a box are searched with return, unless the next step picks
                // from what the box suggests.
                let suggestion_next = ctx
                    .ledger
                    .steps
                    .iter()
                    .skip_while(|s| s.text != ctx.step.text)
                    .nth(1)
                    .is_some_and(|s| super::place::wants_suggestion(&s.text));
                if !suggestion_next && calls.iter().any(|c| c.name == "ui_type") {
                    calls.push(ToolCall::new("ui_key", json!({ "chord": "return" })));
                }
                self.run_direct(ctx, calls, &format!("searched for \"{}\"", q.trim()))
                    .await
            }
            // Save with a name or a folder, and a new document: the shortcut is pressed by the
            // agent and the sheet is left to the runner, which names the file, chooses the folder
            // or hands the sheet back. A planner would answer the sheet itself and guess.
            Kind::Save
                if ctx.failure.is_none() && steps::save_target(&ctx.step.text) != (None, None) =>
            {
                let chord = self.chord("s");
                self.run_direct(
                    ctx,
                    vec![ToolCall::new("ui_key", json!({ "chord": chord }))],
                    "opened the save sheet",
                )
                .await
            }
            Kind::NewDoc(_) if ctx.failure.is_none() => {
                let mut calls: Vec<ToolCall> = Vec::new();
                let apps = a.fast.resolver().apps().clone();
                if let Some(app) = steps::dest_phrase(&ctx.step.text)
                    .and_then(|d| apps.resolve(d.trim(), false).map(|h| h.name))
                {
                    let front = a.context_snapshot().frontmost_app;
                    if front.as_deref().map(str::to_lowercase) != Some(app.to_lowercase()) {
                        calls.push(ToolCall::new("app_open", json!({ "app": app })));
                    }
                }
                calls.push(ToolCall::new("ui_key", json!({ "chord": self.chord("n") })));
                self.run_direct(ctx, calls, "made a new document").await
            }
            Kind::Select(ask)
                if ctx.failure.is_none()
                    && nf_chains::task::run::option_pick(ctx.before, ask).is_some() =>
            {
                let (r, lead) =
                    nf_chains::task::run::option_pick(ctx.before, ask).unwrap_or_default();
                self.click_option(ctx, &r, &lead).await
            }
            _ => {
                let mut t = self.tr.clone();
                // "close it" and "close the note" mean the window in front; said that way the
                // planner cannot take "note" for an app of that name or "it" for the last app.
                t.text = match &ctx.step.kind {
                    Kind::Close(target) if target.is_empty() => "close the window".to_string(),
                    // inside a browser, a name that is not an app is a site ("open x" after
                    // "open Edge" is the site, not a search for the letter)
                    Kind::Open(target) => nf_chains::task::bind::open_site_text(
                        ctx.ledger.bound.as_ref(),
                        target,
                        a.fast
                            .resolver()
                            .apps()
                            .resolve(target.trim(), false)
                            .is_some(),
                    )
                    .unwrap_or_else(|| ctx.step.text.clone()),
                    // a typed text is said without the pointing word before it ("type this
                    // buy milk"), a search says the site the step before opened
                    kind => nf_chains::task::bind::planner_text(
                        kind,
                        &ctx.step.text,
                        ctx.ledger.bound.as_ref(),
                    ),
                };
                if ctx.index > 0 || ctx.failure.is_some() {
                    t.words.clear();
                    t.stt_latency_ms = None;
                }
                let sub = a.handle_one(t).await;
                let d = done_from(&sub, &ctx.step.text);
                a.task_absorb(sub);
                d
            }
        }
    }
}

impl AgentDoer<'_> {
    /// The shortcut for a command key on this platform ("s" is cmd+s or ctrl+s).
    fn chord(&self, key: &str) -> String {
        let m = if matches!(self.agent.platform, Platform::MacOs) {
            "cmd"
        } else {
            "ctrl"
        };
        format!("{m}+{key}")
    }

    /// Whether a typing step knows where its text goes: a text field other than the address bar
    /// has focus, or the step names the app it goes to.
    fn place_is_known(&self, ctx: &StepCtx<'_>) -> bool {
        let focused = ctx
            .before
            .focused_field()
            .is_some_and(|f| f.label != "Address and search bar" && f.label != "Search");
        let named = steps::dest_phrase(&ctx.step.text).is_some();
        focused || named
    }

    /// Click the option a select step asked for, by its ref from the screen just read.
    async fn click_option(&self, ctx: &StepCtx<'_>, r: &str, lead: &str) -> StepDone {
        let click = ToolCall::new("ui_click", json!({ "ref": r }));
        self.run_direct(ctx, vec![click], &format!("selected \"{}\"", lead))
            .await
    }

    /// Run calls the agent chose itself (from the screen and the user's words) through the same
    /// safety path as a planned step.
    async fn run_direct(&self, ctx: &StepCtx<'_>, calls: Vec<ToolCall>, did: &str) -> StepDone {
        let a = self.agent;
        let trace = Trace::new();
        let cancel = a.hub.arm();
        let mut rep = RequestReport::new(trace.id().to_string(), ctx.step.text.clone());
        let started = Instant::now();
        let _ = a
            .authorize_and_run(
                calls.clone(),
                &ctx.step.text,
                false,
                &trace,
                &cancel,
                &mut rep,
                started,
            )
            .await;
        a.hub.disarm();
        if !matches!(rep.route, Route::Refused | Route::Cancelled) {
            rep.route = Route::Planner;
        }
        let mut d = done_from(&rep, did);
        d.calls = calls;
        if ran_clean(&rep) {
            d.failed = None;
        }
        a.task_absorb(rep);
        d
    }

    /// Write a collected value: open the app the step names (when it is not in front) and type
    /// the value itself, never a paraphrase of it.
    async fn type_value(&self, ctx: &StepCtx<'_>) -> StepDone {
        let Some(v) = ctx.value else {
            return StepDone {
                failed: Some("there is nothing collected to write yet".into()),
                ..Default::default()
            };
        };
        self.write_text(ctx, &v.text, "wrote the collected text")
            .await
    }

    /// Type `text` exactly as given, after opening the app the step names when it is not in
    /// front. The words are the user's (or the collected value), never the planner's.
    async fn write_text(&self, ctx: &StepCtx<'_>, text: &str, did: &str) -> StepDone {
        let a = self.agent;
        let trace = Trace::new();
        let cancel = a.hub.arm();
        let mut rep = RequestReport::new(trace.id().to_string(), ctx.step.text.clone());
        let started = Instant::now();
        let apps = a.fast.resolver().apps().clone();
        let dest = steps::dest_phrase(&ctx.step.text).and_then(|d| {
            d.split(" or ")
                .filter_map(|alt| {
                    let alt = alt
                        .trim()
                        .trim_start_matches("my ")
                        .trim_start_matches("the ")
                        .trim();
                    apps.resolve(alt, false).map(|h| h.name)
                })
                .next()
        });
        let mut calls: Vec<ToolCall> = Vec::new();
        if let Some(app) = dest {
            let front = a.context_snapshot().frontmost_app;
            if front.as_deref().map(str::to_lowercase) != Some(app.to_lowercase()) {
                let open = ToolCall::new("app_open", json!({ "app": app }));
                let _ = a
                    .authorize_and_run(
                        vec![open.clone()],
                        &ctx.step.text,
                        false,
                        &trace,
                        &cancel,
                        &mut rep,
                        started,
                    )
                    .await;
                calls.push(open);
                Agent::nap(
                    Duration::from_millis(a.cfg.perception.launch_wait_ms),
                    &cancel,
                )
                .await;
            }
        }
        let type_call = ToolCall::new("ui_type", json!({ "text": text }));
        let _ = a
            .authorize_and_run(
                vec![type_call.clone()],
                &ctx.step.text,
                false,
                &trace,
                &cancel,
                &mut rep,
                started,
            )
            .await;
        a.hub.disarm();
        calls.push(type_call);
        if !matches!(rep.route, Route::Refused | Route::Cancelled) {
            rep.route = Route::Planner;
        }
        let mut d = done_from(&rep, did);
        d.calls = calls;
        if ran_clean(&rep) {
            d.failed = None;
        }
        a.task_absorb(rep);
        d
    }
}
