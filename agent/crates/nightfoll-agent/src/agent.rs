use crate::context::{self, ContextCache, Rich};
use crate::report::{ExecutedCall, FloorAction, FloorEvent, PlannerInfo, RequestReport, Route};
use anyhow::{anyhow, Context, Result};
use nf_config::Config;
use nf_core_types::ContextSnapshot;
use nf_core_types::{
    CancelHub, CancelToken, ErrorCode, Platform, ToolCall, ToolCatalog, Transcript,
    TranscriptSource,
};
use nf_fastpath::{
    scan_bookmarks, scan_installed, AppIndex, Bookmarks, Decision, DeferReason, FastPath,
};
use nf_mcp::{
    validate_tool_list, CallOptions, ClientOptions, Connector, McpClient, McpError,
    ProcessConnector,
};
use nf_planner::{
    ChatClient, PlanContext, PlanRequest, Planner, PriorStep, RecentAction, ToolSet, ToolSetOptions,
};
use nf_safety::{
    ActivityTracker, Answer, ConfirmPrompt, Confirmer, Decided, Facts, Floor, Needs, PlanGuard,
    Reason, SafetyGate, Verdict,
};
use nf_telemetry::Trace;
use serde_json::json;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Where the executor comes from.
pub enum ExecutorChoice {
    /// Spawn the platform executor binary from the config (or this path).
    Process {
        /// Executable.
        path: PathBuf,
        /// Arguments.
        args: Vec<String>,
    },
    /// Any connector (tests, embedding).
    Connector(Box<dyn Connector>),
    /// The in-process mock executor. Never touches the machine.
    #[cfg(feature = "mock")]
    Mock(nf_testkit::MockExecutor),
}

/// Construction options for [`Agent`].
pub struct AgentOptions {
    /// Platform the agent runs on.
    pub platform: Platform,
    /// Executor source.
    pub executor: ExecutorChoice,
    /// Asked before `risk: confirm` calls run.
    pub confirmer: Arc<dyn Confirmer>,
}

/// `haystack` with every occurrence of `secret` replaced (whole words only for short secrets).
fn scrub(haystack: &str, secret: &str) -> String {
    if secret.is_empty() {
        return haystack.to_string();
    }
    if secret.chars().count() >= 4 {
        return haystack.replace(secret, "[redacted]");
    }
    haystack
        .split(' ')
        .map(|w| if w == secret { "[redacted]" } else { w })
        .collect::<Vec<_>>()
        .join(" ")
}

/// What the floor decided for one call.
enum Gate {
    Run,
    Skip,
    Cancelled,
    Replan(Reason),
    Refuse(Reason),
}

/// The request pipeline.
pub struct Agent {
    cfg: Config,
    platform: Platform,
    catalog: ToolCatalog,
    mcp: McpClient,
    fast: FastPath,
    planner: Planner,
    gate: SafetyGate,
    floor: Floor,
    tracker: Arc<ActivityTracker>,
    decided: Mutex<Decided>,
    confirmer: Arc<dyn Confirmer>,
    hub: CancelHub,
    context: Mutex<PlanContext>,
    ctx_cache: ContextCache,
    installed: Vec<String>,
    running_sig: Mutex<Vec<String>>,
    conformance: String,
}

#[cfg(feature = "mock")]
struct AbortOnDrop(tokio::task::JoinHandle<()>);

#[cfg(feature = "mock")]
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(feature = "mock")]
fn mock_connector(mock: nf_testkit::MockExecutor) -> Box<dyn Connector> {
    Box::new(nf_mcp::FnConnector(move || {
        let (r, w, task) = mock.spawn_duplex();
        Ok(nf_mcp::Connection {
            reader: Box::new(r),
            writer: Box::new(w),
            guard: Some(Box::new(AbortOnDrop(task))),
        })
    }))
}

impl Agent {
    /// Start the executor, check it against the spec and build every stage.
    /// Fails if the executor cannot be started or (with
    /// `executor.strict_tool_list`) does not match `spec/tools.json`.
    pub async fn new(cfg: Config, opts: AgentOptions) -> Result<Self> {
        cfg.validate().map_err(|e| anyhow!("{e}"))?;
        let catalog = match &cfg.tools_spec {
            Some(p) => ToolCatalog::from_path(std::path::Path::new(p))?,
            None => ToolCatalog::embedded(),
        };
        let connector: Box<dyn Connector> = match opts.executor {
            ExecutorChoice::Process { path, args } => Box::new(ProcessConnector::new(path, args)),
            ExecutorChoice::Connector(c) => c,
            #[cfg(feature = "mock")]
            ExecutorChoice::Mock(m) => mock_connector(m),
        };
        let mcp = McpClient::new(
            connector,
            ClientOptions {
                init_timeout: Duration::from_millis(cfg.executor.init_timeout_ms),
                call_timeout: Duration::from_millis(cfg.executor.call_timeout_ms),
                max_restarts: cfg.executor.max_restarts,
                restart_window: Duration::from_secs(cfg.executor.restart_window_s),
            },
        );
        let info = mcp
            .start()
            .await
            .context("starting the platform executor")?;
        tracing::info!(server = %info.name, version = %info.version, "executor started");
        let listed = mcp.tools().await?;
        let report = validate_tool_list(&listed, &catalog, opts.platform);
        let conformance = report.describe();
        if !report.is_conformant() {
            if cfg.executor.strict_tool_list {
                return Err(anyhow!(
                    "executor does not match spec/tools.json:\n{conformance}"
                ));
            }
            tracing::warn!("executor differs from the spec:\n{conformance}");
        }
        let listed_names: HashSet<String> = listed
            .iter()
            .filter(|t| catalog.get(&t.name).is_some())
            .filter(|t| !report.schema_mismatch.contains(&t.name))
            .map(|t| t.name.clone())
            .collect();
        let toolset = Arc::new(
            ToolSet::new(
                &catalog,
                &ToolSetOptions {
                    platform: opts.platform,
                    available: Some(listed_names.clone()),
                    include_ui_tools: cfg.planner.include_ui_tools,
                    exclude: cfg.planner.exclude_tools.clone(),
                },
            )
            .map_err(|e| anyhow!(e))?,
        );
        let planner = Planner::new(
            ChatClient::new(&cfg.planner)?,
            toolset,
            cfg.planner.repair_retries,
        )
        .with_prompt_version(cfg.planner.prompt_version);
        let installed = scan_installed();
        let fast = FastPath::new(&cfg.fastpath)
            .with_available_tools(listed_names)
            .with_platform(opts.platform)
            .with_apps(AppIndex::new(&installed))
            .with_bookmarks(if cfg.fastpath.bookmarks {
                scan_bookmarks()
            } else {
                Bookmarks::default()
            });
        Ok(Self {
            gate: SafetyGate::new(cfg.safety.clone()).with_catalog(&catalog),
            floor: Floor::new(cfg.safety.floor.clone()),
            tracker: Arc::new(ActivityTracker::new()),
            decided: Mutex::new(Decided::default()),
            context: Mutex::new(PlanContext::new(opts.platform)),
            ctx_cache: ContextCache::default(),
            installed,
            running_sig: Mutex::new(Vec::new()),
            cfg,
            platform: opts.platform,
            catalog,
            mcp,
            fast,
            planner,
            confirmer: opts.confirmer,
            hub: CancelHub::new(),
            conformance,
        })
    }

    /// Hand this to the physical-input monitor.
    pub fn cancel_hub(&self) -> CancelHub {
        self.hub.clone()
    }

    /// Where the physical-input source goes (and where the double-Escape watch reads from).
    pub fn input_tracker(&self) -> Arc<ActivityTracker> {
        self.tracker.clone()
    }

    /// The planner (health checks, tool list).
    pub fn planner(&self) -> &Planner {
        &self.planner
    }

    /// The executor client.
    pub fn mcp(&self) -> &McpClient {
        &self.mcp
    }

    /// The effective configuration.
    pub fn config(&self) -> &Config {
        &self.cfg
    }

    /// The tool catalogue in use.
    pub fn catalog(&self) -> &ToolCatalog {
        &self.catalog
    }

    /// Platform the agent was built for.
    pub fn platform(&self) -> Platform {
        self.platform
    }

    /// Differences between the executor and the spec (empty if identical).
    pub fn conformance_report(&self) -> &str {
        &self.conformance
    }

    /// Stop the executor.
    pub async fn shutdown(&self) {
        self.mcp.shutdown().await;
    }

    /// Handle utterances from `source` until it ends, calling `on_report`
    /// after each request.
    pub async fn run_source(
        &self,
        source: &mut dyn TranscriptSource,
        mut on_report: impl FnMut(&RequestReport),
    ) -> Result<()> {
        while let Some(t) = source.next_transcript().await? {
            let r = self.handle(t).await;
            on_report(&r);
        }
        Ok(())
    }

    #[cfg(test)]
    fn fetch_frontmost_from(o: &nf_core_types::ToolOutcome) -> Option<String> {
        context::front_from(o)
    }

    fn call_opts(cancel: &CancelToken, ms: u64) -> CallOptions {
        CallOptions {
            timeout: Some(Duration::from_millis(ms)),
            cancel: Some(cancel.clone()),
            retry_after_crash: true,
            meta: None,
        }
    }

    /// Read the front app now (one `app_list_running` call), cache it and let
    /// the fast path know which apps are running.
    async fn refresh_front(&self, cancel: &CancelToken) -> Option<String> {
        let out = self
            .mcp
            .call_tool("app_list_running", json!({}), Self::call_opts(cancel, 1500))
            .await;
        let o = match out {
            Ok(o) if o.ok => o,
            _ => return None,
        };
        let front = context::front_from(&o);
        self.ctx_cache.set_front(front.clone());
        let mut running = context::running_names(&o);
        running.sort();
        let changed = {
            let mut sig = self.running_sig.lock().unwrap_or_else(|e| e.into_inner());
            let changed = *sig != running;
            if changed {
                sig.clone_from(&running);
            }
            changed
        };
        if changed {
            let mut all = self.installed.clone();
            all.extend(running);
            self.fast.set_apps(AppIndex::new(&all));
        }
        front
    }

    /// Read window title and browser tab of the front app (read-only
    /// getters, short timeouts). Nothing is cached when a call fails.
    async fn refresh_rich(&self, cancel: &CancelToken, front: &str) {
        let mut rich = Rich::default();
        if context::browser(front) {
            if let Ok(o) = self
                .mcp
                .call_tool(
                    "browser_tab_list",
                    json!({"browser": front}),
                    Self::call_opts(cancel, 800),
                )
                .await
            {
                if o.ok {
                    if let Some((title, url)) = context::active_tab(&o) {
                        rich.tab_title = Some(title);
                        rich.browser_url = Some(url);
                    }
                }
            }
        }
        if let Ok(o) = self
            .mcp
            .call_tool(
                "window_list",
                json!({"app": front}),
                Self::call_opts(cancel, 600),
            )
            .await
        {
            if o.ok {
                rich.window_title = context::front_window_title(&o);
            }
        }
        self.ctx_cache.set_rich(rich);
    }

    /// Refresh the cached context. Hosts call this when the user starts to
    /// speak (push to talk, wake word) so the request finds it ready.
    pub async fn refresh_context(&self) {
        if !self.cfg.context.enabled {
            return;
        }
        let cancel = CancelToken::default();
        if let Some(front) = self.refresh_front(&cancel).await {
            if self.cfg.context.rich {
                self.refresh_rich(&cancel, &front).await;
            }
        }
    }

    /// The cached context: what is in front, what was done last. Reads the
    /// cache only; never calls the executor.
    pub fn context_snapshot(&self) -> ContextSnapshot {
        if !self.cfg.context.enabled {
            return ContextSnapshot::default();
        }
        self.ctx_cache.snapshot(
            Duration::from_millis(self.cfg.context.max_age_ms),
            Duration::from_millis(self.cfg.context.rich_max_age_ms),
        )
    }

    /// Run one request end to end.
    pub async fn handle(&self, tr: Transcript) -> RequestReport {
        let started = Instant::now();
        let trace = Trace::new();
        let cancel = self.hub.arm();
        let mut rep = RequestReport::new(trace.id().to_string(), tr.text.clone());
        if let Some(ms) = tr.stt_latency_ms {
            trace.record("stt", Duration::from_millis(ms));
        }
        self.pipeline(&tr, &trace, &cancel, &mut rep, started).await;
        self.hub.disarm();
        rep.stages = trace.stages();
        rep.total_ms = started.elapsed().as_secs_f64() * 1000.0;
        tracing::info!(
            trace_id = %rep.trace_id,
            route = ?rep.route,
            total_ms = rep.total_ms,
            "request finished"
        );
        rep
    }

    async fn pipeline(
        &self,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) {
        // 1. Fast path.
        let mut fctx = {
            let g = trace.stage("context_read");
            let c = self.context_snapshot();
            g.finish();
            c
        };
        let mut decision = {
            let g = trace.stage("fastpath");
            let d = self.fast.decide(&tr.text, &fctx);
            g.finish();
            d
        };
        if matches!(decision, Decision::Defer(DeferReason::NeedsContext)) {
            let g = trace.stage("context");
            self.refresh_front(cancel).await;
            fctx = self.context_snapshot();
            g.finish();
            let g = trace.stage("fastpath");
            decision = self.fast.decide(&tr.text, &fctx);
            g.finish();
        }
        self.set_decided(&fctx);
        let (calls, route) = match decision {
            Decision::Match(m) => {
                rep.rules = m.rules.iter().map(|r| r.to_string()).collect();
                rep.resolutions = m
                    .resolutions
                    .iter()
                    .map(|r| format!("{}: {} -> {}", r.tier, r.input, r.output))
                    .collect();
                rep.web_search = m.web_search.clone();
                (m.calls, Route::Fast)
            }
            Decision::Defer(why) => {
                tracing::debug!(?why, "fast path deferred");
                match self.plan(tr, trace, cancel, rep, &[]).await {
                    Ok(Some(calls)) => (calls, Route::Planner),
                    Ok(None) => return,
                    Err(msg) => {
                        rep.route = Route::Error;
                        rep.message = msg;
                        return;
                    }
                }
            }
        };
        rep.route = route;
        let steps = self
            .authorize_and_run(calls, &tr.text, true, trace, cancel, rep, started)
            .await;
        if rep.route == Route::Cancelled || rep.route == Route::Refused {
            return;
        }
        // 2. One bounded replan after a failure the planner could fix.
        let fixable = steps.iter().any(|s| {
            !s.outcome.ok
                && s.outcome.error.as_ref().is_some_and(|e| {
                    matches!(
                        e.code,
                        ErrorCode::NotFound | ErrorCode::Ambiguous | ErrorCode::Failed
                    )
                })
        });
        if fixable && !cancel.is_cancelled() {
            tracing::info!("a call failed, asking the planner for one retry");
            rep.replanned = true;
            match self.plan(tr, trace, cancel, rep, &steps).await {
                Ok(Some(calls)) => {
                    let retry = self
                        .authorize_and_run(calls, &tr.text, false, trace, cancel, rep, started)
                        .await;
                    self.remember(&retry);
                    self.finish_message(rep);
                    return;
                }
                Ok(None) => return,
                Err(msg) => {
                    tracing::warn!(%msg, "replan failed");
                }
            }
        }
        self.remember(&steps);
        self.finish_message(rep);
    }

    /// Ask the planner. `Ok(None)` means the report is already complete (text
    /// reply). `Err` carries a short user-facing failure.
    async fn plan(
        &self,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        prior: &[PriorStep],
    ) -> Result<Option<Vec<ToolCall>>, String> {
        let snap = {
            let g = trace.stage("context");
            let mut snap = self.context_snapshot();
            if self.cfg.context.enabled {
                let front = match snap.frontmost_app.clone() {
                    Some(f) => Some(f),
                    None => self.refresh_front(cancel).await,
                };
                if let Some(f) = front {
                    if self.cfg.context.rich
                        && snap.window_title.is_none()
                        && snap.tab_title.is_none()
                    {
                        self.refresh_rich(cancel, &f).await;
                    }
                }
                snap = self.context_snapshot();
            }
            g.finish();
            snap
        };
        self.set_decided(&snap);
        let ctx = {
            let mut c = self.context.lock().unwrap_or_else(|e| e.into_inner());
            c.frontmost_app = snap.frontmost_app.clone();
            c.snapshot_line = snap.compact_line();
            c.clone()
        };
        let g = trace.stage("planner");
        let res = self
            .planner
            .plan(PlanRequest {
                transcript: &tr.text,
                context: &ctx,
                prior,
            })
            .await;
        g.finish();
        match res {
            Ok(out) => {
                let info = rep.planner.get_or_insert_with(PlannerInfo::default);
                info.attempts += out.attempts;
                info.repaired |= out.repaired;
                info.ttft_ms = out.ttft_ms.or(info.ttft_ms);
                info.llm_ms += out.llm_ms;
                info.http_retries += out.http_retries;
                info.validate_us += out.validate_us;
                info.prompt_tokens += out.usage.prompt_tokens;
                info.completion_tokens += out.usage.completion_tokens;
                if out.calls.is_empty() {
                    let text = out.reply.unwrap_or_default();
                    rep.route = Route::Reply;
                    rep.message = if text.is_empty() {
                        "I did not understand that.".into()
                    } else {
                        text.clone()
                    };
                    rep.reply = Some(text);
                    return Ok(None);
                }
                Ok(Some(out.calls))
            }
            Err(e) => Err(format!("The planner failed: {e}")),
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn authorize_and_run(
        &self,
        calls: Vec<ToolCall>,
        request: &str,
        may_replan: bool,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Vec<PriorStep> {
        let risk_of = |n: &str| {
            self.planner.tools().risk(n).or_else(|| {
                // Fast-path tools may not be offered to the planner (for example
                // ui_key without UI tools); fall back to the spec.
                self.catalog
                    .get(n)
                    .filter(|t| t.supports(self.platform))
                    .map(|t| t.risk)
            })
        };
        let g = trace.stage("safety");
        let (run, refused) = self
            .gate
            .authorize(&calls, &risk_of, self.confirmer.as_ref(), cancel)
            .await;
        g.finish();
        for r in &refused {
            rep.refusals.push(format!(
                "{}: {}",
                nf_safety::describe_call(&r.call),
                r.reason
            ));
        }
        if run.is_empty() {
            rep.route = Route::Refused;
            rep.message = match refused.first() {
                Some(r) => format!("I did not do that: {}.", r.reason),
                None => "Nothing to do.".into(),
            };
            return Vec::new();
        }
        let g = trace.stage("executor");
        let mut steps = Vec::new();
        let decided = self
            .decided
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let mut guard = self.floor.plan(request, decided);
        for call in run {
            if cancel.is_cancelled() {
                rep.route = Route::Cancelled;
                break;
            }
            match self
                .floor_gate(&mut guard, &call, may_replan, cancel, rep)
                .await
            {
                Gate::Run => {}
                Gate::Skip => continue,
                Gate::Cancelled => {
                    rep.route = Route::Cancelled;
                    break;
                }
                Gate::Replan(why) => {
                    // Read the front app and window again so the planner sees what is there now.
                    self.refresh_context().await;
                    steps.push(PriorStep {
                        call: call.clone(),
                        outcome: nf_core_types::ToolOutcome::failure(
                            ErrorCode::Failed,
                            format!(
                                "not run, {} ({}); the screen context was read again",
                                why.message, why.code
                            ),
                        ),
                    });
                    break;
                }
                Gate::Refuse(why) => {
                    rep.refusals.push(format!(
                        "{}: {} ({})",
                        Self::describe_logged(&guard, &call),
                        why.message,
                        why.code
                    ));
                    if rep.calls.is_empty() {
                        rep.route = Route::Refused;
                        rep.message = format!("I did not do that: {} ({}).", why.message, why.code);
                    }
                    break;
                }
            }
            if rep.first_action_ms.is_none() {
                rep.first_action_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
            }
            let t = Instant::now();
            let idem = self.catalog.get(&call.name).is_some_and(|s| s.idempotent);
            let meta = matches!(call.name.as_str(), "ui_type" | "ui_key")
                .then(|| json!({"nightfoll/allow_secure": guard.allow_secure()}));
            self.tracker.begin_synthetic();
            let res = self
                .mcp
                .call_tool(
                    &call.name,
                    call.arguments.clone(),
                    CallOptions {
                        timeout: None,
                        cancel: Some(cancel.clone()),
                        retry_after_crash: idem,
                        meta,
                    },
                )
                .await;
            self.tracker.end_synthetic();
            guard.after_run(&call, Instant::now());
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            match res {
                Ok(outcome) => {
                    let mut secure_refused = false;
                    if !outcome.ok {
                        if let Some(why) = PlanGuard::executor_reason(&outcome.summary) {
                            guard.note_secure_hit();
                            secure_refused = true;
                            self.floor_event(rep, &why, FloorAction::Refused, &call.name);
                            rep.refusals.push(format!(
                                "{}: {} ({})",
                                Self::describe_logged(&guard, &call),
                                why.message,
                                why.code
                            ));
                        }
                    }
                    let logged = guard.loggable_args(&call);
                    if logged != call.arguments {
                        // a secret: it must not survive in the transcript either
                        if let Some(t) = call.arguments.get("text").and_then(|v| v.as_str()) {
                            rep.transcript = scrub(&rep.transcript, t);
                            rep.message = scrub(&rep.message, t);
                        }
                    }
                    rep.calls.push(ExecutedCall {
                        tool: call.name.clone(),
                        args: logged.clone(),
                        ok: Some(outcome.ok),
                        summary: outcome.summary.clone(),
                        error_code: outcome.error.as_ref().map(|e| format!("{:?}", e.code)),
                        dry_run: outcome.dry_run(),
                        ms,
                    });
                    let failed = !outcome.ok;
                    // What may be remembered or shown to the planner never carries a secret.
                    let kept = ToolCall {
                        arguments: logged,
                        ..call
                    };
                    steps.push(PriorStep {
                        call: kept,
                        outcome,
                    });
                    if secure_refused && steps.len() == 1 {
                        rep.route = Route::Refused;
                        rep.message = "I did not type that: the focused field is a password field (floor.secure_field).".into();
                    }
                    if failed {
                        break;
                    }
                }
                Err(e) => {
                    let cancelled = matches!(e, McpError::Cancelled);
                    rep.calls.push(ExecutedCall {
                        tool: call.name.clone(),
                        args: guard.loggable_args(&call),
                        ok: None,
                        summary: e.to_string(),
                        error_code: None,
                        dry_run: false,
                        ms,
                    });
                    rep.route = if cancelled {
                        Route::Cancelled
                    } else {
                        Route::Error
                    };
                    rep.message = if cancelled {
                        "Cancelled.".into()
                    } else {
                        format!("The executor failed: {e}")
                    };
                    break;
                }
            }
        }
        g.finish();
        steps
    }

    /// Remember what the context said when the plan was made (the drift baseline).
    fn set_decided(&self, snap: &ContextSnapshot) {
        *self.decided.lock().unwrap_or_else(|e| e.into_inner()) = Decided {
            front_app: snap.frontmost_app.clone(),
            window_title: snap.window_title.clone(),
        };
    }

    /// `describe_call` of the call as it may be logged (typed secrets removed).
    fn describe_logged(guard: &PlanGuard<'_>, call: &ToolCall) -> String {
        nf_safety::describe_call(&ToolCall {
            arguments: guard.loggable_args(call),
            ..call.clone()
        })
    }

    fn floor_event(&self, rep: &mut RequestReport, why: &Reason, action: FloorAction, tool: &str) {
        tracing::info!(code = why.code, ?action, tool, "safety floor");
        rep.floor.push(FloorEvent {
            code: why.code.to_string(),
            action,
            tool: tool.to_string(),
            detail: why.message.clone(),
        });
    }

    /// Facts the floor asked for, read right now. A missing fact is `None`, never an error.
    async fn floor_facts(&self, needs: Needs, cancel: &CancelToken) -> Facts {
        let mut f = Facts::default();
        if needs.front_app {
            if let Ok(o) = self
                .mcp
                .call_tool("app_list_running", json!({}), Self::call_opts(cancel, 800))
                .await
            {
                if o.ok {
                    f.front_app = context::front_from(&o);
                }
            }
            if needs.window_title {
                if let Some(app) = f.front_app.clone() {
                    if let Ok(o) = self
                        .mcp
                        .call_tool(
                            "window_list",
                            json!({"app": app}),
                            Self::call_opts(cancel, 600),
                        )
                        .await
                    {
                        if o.ok {
                            f.window_title = context::front_window_title(&o);
                        }
                    }
                }
            }
        }
        if needs.user_idle {
            f.user_idle = self.tracker.user_idle();
        }
        f
    }

    /// Run the floor over one call: pace, wait for the user, ask (proposals only), or stop.
    async fn floor_gate(
        &self,
        guard: &mut PlanGuard<'_>,
        call: &ToolCall,
        may_replan: bool,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Gate {
        let needs = guard.needs(call);
        let cfg = &self.cfg.safety.floor.input_yield;
        let mut waited = Duration::ZERO;
        let (mut said_wait, mut paced) = (false, false);
        loop {
            if cancel.is_cancelled() {
                return Gate::Cancelled;
            }
            let facts = self.floor_facts(needs, cancel).await;
            match guard.check(call, &facts, Instant::now(), waited) {
                Verdict::Allow => return Gate::Run,
                Verdict::Pace(d, why) => {
                    if paced {
                        return Gate::Run;
                    }
                    paced = true;
                    self.floor_event(rep, &why, FloorAction::Paced, &call.name);
                    if !Self::nap(d, cancel).await {
                        return Gate::Cancelled;
                    }
                }
                Verdict::WaitForUser(why) => {
                    if !said_wait {
                        said_wait = true;
                        self.floor_event(rep, &why, FloorAction::Waited, &call.name);
                    }
                    let step = Duration::from_millis(cfg.retry_ms);
                    if !Self::nap(step, cancel).await {
                        return Gate::Cancelled;
                    }
                    waited += step;
                }
                Verdict::Skip(why) => {
                    self.floor_event(rep, &why, FloorAction::Skipped, &call.name);
                    return Gate::Skip;
                }
                Verdict::Replan(why) => {
                    if may_replan {
                        self.floor_event(rep, &why, FloorAction::Replanned, &call.name);
                        return Gate::Replan(why);
                    }
                    self.floor_event(rep, &why, FloorAction::Refused, &call.name);
                    return Gate::Refuse(why);
                }
                Verdict::Refuse(why) => {
                    self.floor_event(rep, &why, FloorAction::Refused, &call.name);
                    return Gate::Refuse(why);
                }
                Verdict::Confirm(why) => {
                    use nf_config::ConfirmPolicy;
                    let yes = match self.cfg.safety.confirm_policy {
                        ConfirmPolicy::Allow => true,
                        ConfirmPolicy::Deny => false,
                        ConfirmPolicy::Ask => {
                            let prompt = ConfirmPrompt {
                                text: format!("{}. Should I go ahead?", why.message),
                                items: vec![why.message.clone()],
                            };
                            let a = self
                                .confirmer
                                .confirm(
                                    &prompt,
                                    Duration::from_secs(self.cfg.safety.confirm_timeout_s),
                                    cancel,
                                )
                                .await;
                            a == Answer::Yes
                        }
                    };
                    if yes {
                        self.floor_event(rep, &why, FloorAction::Approved, &call.name);
                        guard.approve(why.code);
                    } else {
                        self.floor_event(rep, &why, FloorAction::Refused, &call.name);
                        return Gate::Refuse(Reason {
                            code: why.code,
                            message: format!("{}, declined", why.message),
                        });
                    }
                }
            }
        }
    }

    /// Sleep unless the request is cancelled first. False when cancelled.
    async fn nap(d: Duration, cancel: &CancelToken) -> bool {
        tokio::select! {
            () = tokio::time::sleep(d) => true,
            () = cancel.cancelled() => false,
        }
    }

    fn remember(&self, steps: &[PriorStep]) {
        let keep = self.cfg.planner.recent_actions;
        let mut c = self.context.lock().unwrap_or_else(|e| e.into_inner());
        for s in steps {
            c.push_recent(RecentAction::from_run(&s.call, &s.outcome), keep);
            if s.outcome.ok {
                self.ctx_cache.record(&s.call);
            }
        }
    }

    fn finish_message(&self, rep: &mut RequestReport) {
        if rep.route == Route::Cancelled || rep.route == Route::Error && !rep.message.is_empty() {
            return;
        }
        if !rep.message.is_empty() && rep.route == Route::Refused {
            return;
        }
        let parts: Vec<String> = rep
            .calls
            .iter()
            .map(|c| match c.ok {
                Some(true) => c.summary.clone(),
                _ => format!("Failed: {}", c.summary),
            })
            .collect();
        rep.message = if parts.is_empty() {
            "Done.".into()
        } else {
            parts.join(" ")
        };
        if let Some(e) = rep
            .floor
            .iter()
            .rev()
            .find(|e| e.action == FloorAction::Refused)
        {
            rep.message = format!(
                "{} I stopped before {}: {} ({}).",
                rep.message, e.tool, e.detail, e.code
            );
        }
        if let Some(q) = &rep.web_search {
            rep.message = format!("Searching the web for {q}. {}", rep.message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_core_types::ToolOutcome;

    #[test]
    fn frontmost_parses_both_shapes() {
        let mut o = ToolOutcome::success("x");
        o.data.insert("frontmost".into(), json!("Safari"));
        assert_eq!(Agent::fetch_frontmost_from(&o).as_deref(), Some("Safari"));
        let mut o = ToolOutcome::success("x");
        o.data.insert(
            "apps".into(),
            json!([{"name": "A", "frontmost": false}, {"name": "B", "frontmost": true}]),
        );
        assert_eq!(Agent::fetch_frontmost_from(&o).as_deref(), Some("B"));
        let mut o = ToolOutcome::success("x");
        o.data.insert("frontmost".into(), json!("none"));
        assert_eq!(Agent::fetch_frontmost_from(&o), None);
    }
}
