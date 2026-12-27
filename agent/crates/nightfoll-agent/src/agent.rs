mod actionguard;
mod appfix;
mod arrange;
mod asked;
mod attention;
mod board;
mod caption;
mod carry;
mod casual;
mod chain;
mod chains;
mod closetop;
mod describe;
mod dictation;
mod digest;
mod elsewhere;
mod enough;
mod evidence;
mod finish;
mod followup;
mod guard;
mod history;
mod letter;
mod license;
mod macintents;
mod mended;
mod menus;
mod named;
mod nthplace;
mod owntabs;
mod parts;
mod perception;
mod phone;
mod place;
mod plain;
mod plainwords;
mod pointer;
mod pointrec;
mod pressing;
mod question;
mod repair;
mod reword;
mod runrec;
mod salience;
mod scrollfix;
mod sense;
mod skills;
mod stale;
mod tabfix;
mod task;
mod textedit;
mod tone;
mod vocab;
mod whichone;
use actionguard::Pre;
use attention::{AttState, AttnOpen};
use caption::{CaptionConfirmer, Captions};
use digest::DigestState;
use history::HistoryState;
pub use letter::{LetterMode, Letters};
use perception::{Px, ScreenRoute};
use phone::{PhoneHub, Routed};
use skills::Drafts;
pub use skills::StatusFn;

use crate::context::{self, ContextCache, Rich};
use crate::machine_ctx::{
    covers, is_forget, make_offer, missing_message, offer_answer, recent_files, title_case,
    unix_now, MachineState, OfferAnswer,
};
use crate::report::{
    ContextInfo, ExecutedCall, FloorAction, FloorEvent, InputRouteInfo, PlannerInfo, RequestReport,
    Route, SnapInfo,
};
use anyhow::{anyhow, Context, Result};
use base64::Engine;
use nf_config::Config;
use nf_context::{
    apps_from_running, resolve_refs, wants, ActionRec, Machine, RefCtx, RefHint, RenderOpts, Wants,
};
use nf_core_types::ContextSnapshot;
use nf_core_types::{
    CancelHub, CancelToken, ErrorCode, Platform, ToolCall, ToolCatalog, Transcript,
    TranscriptSource,
};
use nf_fastpath::{
    scan_bookmarks, scan_installed, AppIndex, Bookmarks, Decision, DeferReason, FastPath,
};
use nf_grounder::{Grounded, Grounder};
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
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Longest side of the screenshot the vision click asks the executor for. Larger than the grounder's
/// pixel budget on purpose: the zoom pass crops from this image, so the extra pixels are what it adds.
const CAPTURE_MAX_SIDE: u32 = 2048;

/// A decoded screen capture and where it sits on the screen: the screen point of a screenshot
/// pixel is `origin + pixel * per_pixel` (the `screen_capture` result fields).
struct Shot {
    bytes: Vec<u8>,
    origin_x: f64,
    origin_y: f64,
    per_pixel: f64,
    /// Size of the image in pixels and of the captured region in screen units. The two give the
    /// exact scale per axis (the executor rounds the image size, so `per_pixel` is off by up to
    /// half a pixel over the width); both are 0 when the executor did not say.
    px_w: f64,
    px_h: f64,
    region_w: f64,
    region_h: f64,
}

impl Shot {
    /// Screen units per image pixel on each axis, the executor's `screen_per_pixel` when the
    /// sizes are missing.
    fn scale(&self) -> (f64, f64) {
        if self.px_w > 0.0 && self.px_h > 0.0 && self.region_w > 0.0 && self.region_h > 0.0 {
            (self.region_w / self.px_w, self.region_h / self.px_h)
        } else {
            (self.per_pixel, self.per_pixel)
        }
    }

    /// Screen coordinates (whole numbers) of a point in the screenshot's pixels. Points on a
    /// Retina display are logical points, never backing pixels (`spec/tools.json` conventions).
    fn to_screen(&self, p: nf_grounder::Point) -> (f64, f64) {
        let (sx, sy) = self.scale();
        (
            (self.origin_x + p.x * sx).round(),
            (self.origin_y + p.y * sy).round(),
        )
    }

    /// The pixel of the screenshot under a screen point (the inverse of `to_screen`).
    fn to_px(&self, p: (f64, f64)) -> nf_grounder::Point {
        let (sx, sy) = self.scale();
        nf_grounder::Point {
            x: (p.0 - self.origin_x) / sx.max(f64::EPSILON),
            y: (p.1 - self.origin_y) / sy.max(f64::EPSILON),
        }
    }

    /// The captured region on the screen: `(x, y, width, height)`, when known.
    fn region(&self) -> Option<(f64, f64, f64, f64)> {
        (self.region_w > 0.0 && self.region_h > 0.0).then_some((
            self.origin_x,
            self.origin_y,
            self.region_w,
            self.region_h,
        ))
    }
}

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
    /// Installed apps to use instead of scanning the application folders
    /// (tests and trials with a mock machine).
    pub installed_override: Option<Vec<String>>,
    /// Installed apps at the previous scan, to make the inventory diff
    /// reproducible (tests and trials).
    pub previous_installed: Option<Vec<String>>,
}

/// The text block for one request, with what it was built from.
struct Block {
    text: String,
    hints: Vec<RefHint>,
    info: ContextInfo,
}

/// Pure disfluency tokens: the sounds a speaker makes while thinking. A transcript made only of
/// these has no word in it, so it is empty input, not a request. Every other word, "okay" and
/// "yeah" and "sorry" included, is a word the planner reads.
const DISFLUENCIES: &[&str] = &[
    "uh", "uhh", "uhm", "um", "umm", "er", "erm", "ah", "ahh", "mm", "mmm", "mhm", "hm", "hmm",
    "hmmm", "mmhmm", "mmhm", "mhmm",
];

/// Pauses before a request is put to an unreachable model again.
const MODEL_BACK_MS: [u64; 3] = [1000, 2000, 4000];

/// What the user hears when the model stayed away.
const MODEL_UNREACHABLE: &str =
    "I cannot reach my model right now, so I have not done that. Please check the connection and \
     say it again.";

fn unreachable_model(e: &nf_planner::PlannerError) -> bool {
    matches!(
        e,
        nf_planner::PlannerError::Connect { .. } | nf_planner::PlannerError::ConnectTimeout { .. }
    )
}

/// A person's name as the screen shows it: one to four words, each starting with a capital.
fn looks_like_name(s: &str) -> bool {
    let w: Vec<&str> = s.split_whitespace().collect();
    (1..=4).contains(&w.len())
        && w.iter().all(|x| {
            x.chars().next().is_some_and(|c| c.is_uppercase())
                && x.chars()
                    .all(|c| c.is_alphabetic() || c == '\'' || c == '.' || c == '-')
        })
}

/// True when `text` holds nothing but disfluency tokens and punctuation ("Uh.", "Um", "Mm-hmm").
fn is_disfluency_only(text: &str) -> bool {
    text.split(|c: char| c.is_whitespace() || c == '-')
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .all(|w| DISFLUENCIES.contains(&w.as_str()))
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

/// A read of the form in front: when, the epoch of the screen, the elements, the trace.
type FormSeen = (Instant, u64, Vec<nf_screen::Element>, String);

/// The request pipeline.
pub struct Agent {
    cfg: Config,
    platform: Platform,
    catalog: ToolCatalog,
    mcp: Arc<McpClient>,
    /// Writes the cursor captions; `None` with `cursor.caption` off or the agent cursor off.
    captions: Option<Arc<Captions>>,
    fast: FastPath,
    planner: Planner,
    grounder: Grounder,
    gate: SafetyGate,
    floor: Floor,
    tracker: Arc<ActivityTracker>,
    decided: Mutex<Decided>,
    confirmer: Arc<dyn Confirmer>,
    hub: CancelHub,
    context: Mutex<PlanContext>,
    ctx_cache: ContextCache,
    digest: DigestState,
    installed: Vec<String>,
    running_sig: Mutex<Vec<String>>,
    /// What the agent did itself, for "undo that".
    own: sense::OwnActs,
    conformance: String,
    mstate: Mutex<MachineState>,
    scan_real: bool,
    px: Px,
    att: AttState,
    history: HistoryState,
    drafts: Drafts,
    board: board::BoardState,
    host_apps: Mutex<Vec<String>>,
    /// Whether a planned action is checked against "was anything asked".
    ask_gate: bool,
    /// The last requests, whose printed echo is masked in screen reads.
    heard: evidence::Heard,
    /// The app in front before the first click of the request.
    clicked_in: Mutex<Option<String>>,
    /// Roundabout wording is restated by the model before anything else reads it.
    restate: bool,
    /// The app the last request opened, and when: it may still be on its way up.
    coming_up: Mutex<Option<(Instant, String)>>,
    /// The app and site the last request was in.
    place: Mutex<Option<place::Place>>,
    /// The last request that was a real one, for "try again".
    last_said: Mutex<Option<String>>,
    /// The turn before this one, for corrections and the license check.
    turns: followup::Turns,
    /// Where the last click landed (`ref` or `x`/`y`), for "it requires a double click".
    last_click: Mutex<Option<(Instant, Value)>>,
    /// What "his", "that one", "the second one" and "again" can mean (bounded).
    ents: Mutex<nf_context::entities::Store>,
    /// Where the last scroll of a named pane went.
    last_pane: Mutex<Option<(i64, i64)>>,
    /// The phone as a second executor (lazy), and the phone-side state.
    phone: PhoneHub,
    /// Chains layer: the standing "which one?" of a search.
    chains: chains::ChainState,
    /// The multi-step task in hand: its prompt block, stop, corrections and queued requests.
    task: task::TaskState,
    /// Prompt v6: ranker weights, switches and the last turns.
    sal: salience::SalState,
    /// The screen change counter at the last read of apps, windows and tabs.
    machine_epoch: std::sync::atomic::AtomicU64,
    /// The request in hand names the terminal the agent runs in.
    host_named: std::sync::atomic::AtomicBool,
    /// Per-action guards: already-set, loop, identity, read-back.
    guards: actionguard::GuardState,
    /// The tabs this agent opened, for "the previous tab".
    own_tabs: owntabs::OwnTabs,
    /// Questions are answered from what can be read, on a path that runs no action.
    answer_questions: bool,
    /// The one-letter questions (`agent/letter.rs`).
    letters: Letters,
    /// A control that can not be pressed is taken from the menu when it has the same command.
    by_the_menu: bool,
    /// The look after a step sees the list of the task it belongs to.
    checklist: bool,
    /// A long sentence over a form is one request with many parts (`agent/parts.rs`).
    parts: bool,
    /// The form a sentence was read over: when, the epoch of the screen, the elements and the
    /// trace the read was made under.
    form_seen: Mutex<Option<FormSeen>>,
    /// An answer that rests on a line written for a machine is looked for again without it.
    screen_is_data: bool,
    /// A request goes on until the screen shows it, not only through its first plan.
    finish_requests: bool,
    /// The page as it was before the last press on it.
    pressed_on: Mutex<Option<closetop::PressedOn>>,
    /// The part of the window that was counted last: "the last one in that list".
    counted_last: Mutex<Option<nf_screen::counted::Area>>,
    /// What was last asked for by its number ("video"), in which app: "the third one" is one more.
    kind_last: Mutex<Option<(String, String, Instant)>>,
    /// The button, the count or the held key this request asks for.
    press_how: Mutex<Option<pressing::How>>,
    last_pressed: Mutex<Option<pressing::Pressed>>,
    /// The request in hand as it was said, before anything was left out of it.
    said_whole: Mutex<String>,
    /// "Search for" that was asked back: what comes next may be only the name.
    unfinished: Mutex<Option<(Instant, &'static str)>>,
    /// The choices of the last "which one?", until something else is said.
    asked_which: Mutex<Option<(Instant, u64, Vec<nf_screen::Choice>)>>,
    /// The last commands and how each went are part of what the model reads.
    rolling_log: bool,
    /// Typing held back until the box it belongs in has been seen.
    held: Mutex<Vec<ToolCall>>,
    /// The last window layout made.
    arranged: Mutex<arrange::Last>,
    /// The menus of the app in front, as last read.
    menus: Mutex<menus::Menus>,
    /// The last answers given, for the follow-up question.
    answered: Mutex<Vec<(Instant, String, String)>>,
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

/// The one thing of the same name and kind that has a place on the screen. A page that is laid out
/// anew keeps the old one beside the new one for a moment, without a size.
fn the_same_one(was: &nf_screen::Element, els: &[nf_screen::Element]) -> Option<String> {
    let mut same = els.iter().filter(|e| {
        e.label == was.label
            && e.role == was.role
            && e.frame.is_none_or(|(_, _, w, h)| w > 2 && h > 2)
    });
    let it = same.next()?;
    same.next().is_none().then(|| it.r#ref.clone())
}

impl Agent {
    /// Start the executor, check it against the spec and build every stage.
    /// Fails if the executor cannot be started or (with
    /// `executor.strict_tool_list`) does not match `spec/tools.json`.
    pub async fn new(cfg: Config, opts: AgentOptions) -> Result<Self> {
        cfg.validate().map_err(|e| anyhow!("{e}"))?;
        let catalog = match &cfg.tools_spec {
            Some(p) => ToolCatalog::from_path(std::path::Path::new(p))?,
            None if opts.platform == Platform::Android => ToolCatalog::embedded_android(),
            None => ToolCatalog::embedded(),
        };
        // Only a real executor means a real machine: tests and mocks never look at the process tree.
        let host_apps = if matches!(opts.executor, ExecutorChoice::Process { .. })
            && opts.platform != Platform::Android
        {
            guard::detect_host_apps()
        } else {
            Vec::new()
        };
        let connector: Box<dyn Connector> = match opts.executor {
            ExecutorChoice::Process { path, args } => {
                let mut env = vec![(
                    "NIGHTFOLL_SNAP_PX".to_string(),
                    cfg.executor.snap_px.to_string(),
                )];
                env.extend(cfg.cursor.executor_env());
                Box::new(ProcessConnector::new(path, args).with_env(env))
            }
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
        // The cursor caption rides on the calls and the question the agent sends anyway.
        let captions = (cfg.cursor.agent_cursor && cfg.cursor.caption)
            .then(|| Arc::new(Captions::new(cfg.cursor.caption_chars as usize)));
        if let Some(c) = &captions {
            mcp.set_captioner(c.captioner());
        }
        let mcp = Arc::new(mcp);
        let heard = evidence::Heard::default();
        heard.watch(&mcp);
        let confirmer: Arc<dyn Confirmer> = match &captions {
            Some(c) => Arc::new(CaptionConfirmer {
                inner: opts.confirmer,
                mcp: mcp.clone(),
                caps: c.clone(),
            }),
            None => opts.confirmer,
        };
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
        let has_stream = cfg.perception.enabled
            && cfg.perception.stream
            && listed.iter().any(|t| t.name == "perception_poll");
        let has_att = cfg.attention.enabled && listed.iter().any(|t| t.name == "attention_read");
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
        let sal = salience::SalState::new(&cfg, opts.platform);
        let planner = Planner::new(
            ChatClient::new(&cfg.planner)?,
            toolset,
            cfg.planner.repair_retries,
        )
        .with_prompt_version(if sal.layout {
            6
        } else if cfg.planner.prompt_version == 6 {
            3
        } else {
            cfg.planner.prompt_version
        })
        .with_order6(sal.order);
        let planner = if actionguard::wants_logprobs() {
            planner.with_logprobs()
        } else {
            planner
        };
        let planner = if cfg.planner.os_knowledge {
            planner.with_os_knowledge(opts.platform)
        } else {
            planner
        }
        .with_platform_notes(opts.platform);
        let grounder = Grounder::new(&cfg.grounder).map_err(|e| anyhow!("{e}"))?;
        let scan_real = opts.installed_override.is_none() && opts.platform != Platform::Android;
        let installed = match (&opts.installed_override, opts.platform) {
            (Some(v), _) => v.clone(),
            (None, Platform::Android) => phone::installed_names(&mcp).await,
            (None, _) => elsewhere::installed(&mcp)
                .await
                .unwrap_or_else(scan_installed),
        };
        let mstate = MachineState::new(
            &cfg,
            installed.clone(),
            opts.previous_installed.clone(),
            cfg.context.machine && scan_real,
            unix_now(),
        );
        let fast = FastPath::new(&cfg.fastpath)
            .with_available_tools(listed_names)
            .with_platform(opts.platform)
            .with_apps(AppIndex::new(&installed))
            .with_bookmarks(if cfg.fastpath.bookmarks {
                scan_bookmarks()
            } else {
                Bookmarks::default()
            });
        let agent = Self {
            gate: SafetyGate::new(cfg.safety.clone()).with_catalog(&catalog),
            floor: Floor::new(cfg.safety.floor.clone()),
            tracker: Arc::new(ActivityTracker::new()),
            decided: Mutex::new(Decided::default()),
            context: Mutex::new(PlanContext::new(opts.platform)),
            ctx_cache: ContextCache::default(),
            digest: DigestState::default(),
            installed,
            running_sig: Mutex::new(Vec::new()),
            own: sense::OwnActs::default(),
            mstate: Mutex::new(mstate),
            scan_real,
            px: Px::new(has_stream),
            att: AttState::new(has_att),
            drafts: Drafts::default(),
            board: board::BoardState::default(),
            host_apps: Mutex::new(host_apps),
            heard,
            clicked_in: Mutex::new(None),
            restate: false,
            coming_up: Mutex::default(),
            ask_gate: false,
            answer_questions: false,
            letters: Letters::default(),
            by_the_menu: false,
            checklist: false,
            parts: false,
            form_seen: Mutex::new(None),
            screen_is_data: false,
            finish_requests: false,
            asked_which: Mutex::new(None),
            counted_last: Mutex::new(None),
            kind_last: Mutex::new(None),
            press_how: Mutex::new(None),
            last_pressed: Mutex::new(None),
            said_whole: Mutex::new(String::new()),
            unfinished: Mutex::new(None),
            pressed_on: Mutex::new(None),
            rolling_log: false,
            held: Mutex::default(),
            arranged: Mutex::default(),
            menus: Mutex::default(),
            answered: Mutex::default(),
            place: Mutex::new(None),
            last_said: Mutex::new(None),
            turns: followup::Turns::default(),
            last_click: Mutex::new(None),
            ents: Mutex::new(nf_context::entities::Store::default()),
            last_pane: Mutex::new(None),
            phone: PhoneHub::new(&cfg),
            chains: chains::ChainState::default(),
            guards: actionguard::GuardState::default(),
            own_tabs: owntabs::OwnTabs::default(),
            task: task::TaskState::default(),
            sal,
            host_named: std::sync::atomic::AtomicBool::new(false),
            machine_epoch: Default::default(),
            history: HistoryState::open(&cfg),
            cfg,
            platform: opts.platform,
            catalog,
            mcp,
            captions,
            fast,
            planner,
            grounder,
            confirmer,
            hub: CancelHub::new(),
            conformance,
        };
        // Start the executor's change stream now, so a window that opens during the first
        // request is seen as new. What it reports before the first request is not "new".
        agent.px_warm().await;
        Ok(agent)
    }

    /// Apps the agent runs inside (a terminal or an editor). Quitting one always asks first.
    /// Detected once from the process tree when a real executor is used.
    pub fn set_host_apps(&self, apps: Vec<String>) {
        *self.host_apps.lock().unwrap_or_else(|e| e.into_inner()) = apps;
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

    /// Vision click: capture the screen, ask the grounder for the point that matches `instruction`
    /// (with the configured test-time zoom, `[grounder.zoom]`), convert it to screen space and click.
    ///
    /// The click goes through the safety gate and the executor like any planner call, so the report
    /// lists it. The grounding itself is returned as well. Used when no direct tool or accessibility
    /// target fits; the zoom mode only changes how the point is found, never whether the click runs.
    pub async fn click_target(&self, instruction: &str) -> (RequestReport, Option<Grounded>) {
        let started = Instant::now();
        let trace = Trace::new();
        let cancel = self.hub.arm();
        let mut rep = RequestReport::new(trace.id().to_string(), instruction.to_string());
        let grounded = self
            .vision_click(instruction, &trace, &cancel, &mut rep, started)
            .await;
        self.hub.disarm();
        rep.stages = trace.stages();
        rep.total_ms = started.elapsed().as_secs_f64() * 1000.0;
        (rep, grounded)
    }

    /// One `screen_capture` of the whole screen, decoded, with the fields that place it on the
    /// screen. Shared by the vision click and the `screen:` ref resolver.
    async fn capture_shot(&self, trace: &Trace, cancel: &CancelToken) -> Result<Shot, String> {
        self.capture_target(trace, cancel, "screen").await
    }

    /// The capture to ground on when the attended window `els` is on another display than the
    /// main one `shot` shows: the front window itself (its region carries the display's origin, so
    /// the point mapping stays right). The shot unchanged when the window is on the captured
    /// display, when no window capture is possible, or when it still does not hold the elements
    /// (the locate step then asks).
    async fn shot_for_window(
        &self,
        shot: Shot,
        els: &[nf_screen::Element],
        trace: &Trace,
        cancel: &CancelToken,
    ) -> Shot {
        let off = shot
            .region()
            .is_some_and(|r| !els.is_empty() && nf_screen::off_capture(els, r));
        if !off {
            return shot;
        }
        match self.capture_target(trace, cancel, "window").await {
            Ok(w) if w.region().is_some_and(|r| !nf_screen::off_capture(els, r)) => w,
            _ => shot,
        }
    }

    async fn capture_target(
        &self,
        trace: &Trace,
        cancel: &CancelToken,
        target: &str,
    ) -> Result<Shot, String> {
        let g = trace.stage("capture");
        let shot = Self::capture_with(&self.mcp, cancel, target).await;
        g.finish();
        shot
    }

    /// The capture itself, for a caller that outlives the request (the record of a run).
    async fn capture_with(
        mcp: &McpClient,
        cancel: &CancelToken,
        target: &str,
    ) -> Result<Shot, String> {
        let shot = mcp
            .call_tool(
                "screen_capture",
                json!({"target": target, "max_side": CAPTURE_MAX_SIDE}),
                Self::call_opts(cancel, 5000),
            )
            .await;
        Self::shot_of(shot)
    }

    /// The picture of a capture and where it is on the screen.
    fn shot_of(shot: Result<nf_core_types::ToolOutcome, nf_mcp::McpError>) -> Result<Shot, String> {
        let shot = match shot {
            Ok(o) if o.ok => o,
            Ok(o) => return Err(format!("Could not capture the screen: {}", o.summary)),
            Err(e) => return Err(format!("Could not capture the screen: {e}")),
        };
        let Some(b64) = shot.data.get("images").and_then(|i| i[0]["data"].as_str()) else {
            return Err("The screen capture returned no image.".into());
        };
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| format!("The screen capture image is not base64: {e}"))?;
        let num = |k: &str, d: f64| shot.data.get(k).and_then(|v| v.as_f64()).unwrap_or(d);
        let region = |k: &str| {
            shot.data
                .get("region")
                .and_then(|r| r.get(k))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
        };
        Ok(Shot {
            bytes,
            origin_x: num("origin_x", 0.0),
            origin_y: num("origin_y", 0.0),
            per_pixel: num("screen_per_pixel", 1.0),
            px_w: num("image_width", 0.0),
            px_h: num("image_height", 0.0),
            region_w: region("width"),
            region_h: region("height"),
        })
    }

    /// Ask the grounder for `instruction` on `shot`. Returns the grounding and the pixel size of
    /// the image it saw.
    async fn ground_in(
        &self,
        shot: &Shot,
        trace: &Trace,
        instruction: &str,
    ) -> Result<(Grounded, u32, u32), String> {
        let g = trace.stage("grounder");
        let res = self.grounder.ground_encoded(&shot.bytes, instruction).await;
        g.finish();
        res.map_err(|e| format!("The grounder failed: {e}"))
    }

    async fn vision_click(
        &self,
        instruction: &str,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Option<Grounded> {
        let fail = |rep: &mut RequestReport, msg: String| {
            rep.route = Route::Error;
            rep.message = msg;
        };
        // The grounder is asked about the thing named, not about the whole spoken sentence with
        // its fillers and politeness.
        let Some(desc) = nf_screen::describe(instruction) else {
            fail(rep, "I could not tell what to click.".into());
            return None;
        };
        let shot = match self.capture_shot(trace, cancel).await {
            Ok(s) => s,
            Err(msg) => {
                fail(rep, msg);
                return None;
            }
        };
        let els = if self.cfg.perception.enabled {
            self.px_elements(cancel, rep, Some(Duration::from_millis(1500)))
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let shot = match self.window_alone(&els, instruction, trace, cancel).await {
            Some(w) => w,
            None => self.shot_for_window(shot, &els, trace, cancel).await,
        };
        // "chat at the top": the place goes to the grounder, not into the label.
        let placed = nf_screen::place_of(instruction)
            .map(|p| format!("{desc} {}", p.phrase()))
            .unwrap_or_else(|| desc.clone());
        let q = pointer::Query {
            request: instruction,
            tool: "ui_click",
            role: pointer::Role::Click,
            desc: &desc,
            instruction: &placed,
            cancel,
        };
        let t = Instant::now();
        // Its words may be plain to read while accessibility knows nothing of it: the reader and
        // the pointing model look at once, a line that says just that wins (as for `screen:` refs).
        let pointing = self.locate(&shot, trace, &q, &els);
        let located = if self.cfg.pointer.read {
            let reading = self.read_off(&desc, &els, cancel);
            tokio::pin!(reading, pointing);
            let read = tokio::select! {
                biased;
                r = &mut reading => Ok(r),
                p = &mut pointing => Err(p),
            };
            match read {
                Ok(Some(at)) => {
                    rep.rules.push("read_off_the_screen".into());
                    return self
                        .click_read(at, &desc, instruction, t, trace, cancel, rep, started)
                        .await;
                }
                Ok(None) => pointing.await,
                Err(p) => {
                    tracing::info!(target: "nf_pointer", step = "read", "the pointing model answered before the reader");
                    p
                }
            }
        } else {
            pointing.await
        };
        let located = match located {
            Ok(l) => l,
            // Stopped while it looked: no question about it either.
            Err(_) if cancel.is_cancelled() => {
                rep.route = Route::Cancelled;
                rep.message = "Cancelled.".into();
                return None;
            }
            Err(pointer::Miss::Unsure(question)) => {
                rep.route = Route::Reply;
                rep.message = question.clone();
                rep.reply = Some(question);
                return None;
            }
            Err(pointer::Miss::Failed(msg)) => {
                fail(rep, msg);
                return None;
            }
        };
        let (x, y) = located.screen;
        rep.pointer.push(crate::report::PointerResolution {
            tool: "ui_click".into(),
            reference: format!("screen:{desc}"),
            role: "click".into(),
            point: Some((x.round() as i64, y.round() as i64)),
            source: "grounder".into(),
            why: None,
            ms: t.elapsed().as_secs_f64() * 1000.0,
            check: Some(located.check.to_string()),
            distance: located.distance,
            verify_ms: located.verify_ms,
        });
        let grounded = located.grounded;
        let call = ToolCall {
            id: String::new(),
            name: "ui_click".into(),
            arguments: json!({ "x": x, "y": y }),
        };
        rep.route = Route::Planner;
        let steps = self
            .authorize_and_run(vec![call], instruction, false, trace, cancel, rep, started)
            .await;
        if rep.route != Route::Cancelled && rep.route != Route::Refused {
            self.remember(instruction, &steps);
            self.finish_message(rep);
        }
        Some(grounded)
    }

    /// A click on a line read off the picture of the window, logged as the reader's.
    #[allow(clippy::too_many_arguments)]
    async fn click_read(
        &self,
        (x, y): (f64, f64),
        desc: &str,
        instruction: &str,
        t: Instant,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Option<Grounded> {
        rep.pointer.push(crate::report::PointerResolution {
            tool: "ui_click".into(),
            reference: format!("screen:{desc}"),
            role: "click".into(),
            point: Some((x.round() as i64, y.round() as i64)),
            source: "text".into(),
            why: None,
            ms: t.elapsed().as_secs_f64() * 1000.0,
            check: None,
            distance: None,
            verify_ms: 0.0,
        });
        let call = ToolCall {
            id: String::new(),
            name: "ui_click".into(),
            arguments: json!({ "x": x, "y": y }),
        };
        rep.route = Route::Planner;
        let steps = self
            .authorize_and_run(vec![call], instruction, false, trace, cancel, rep, started)
            .await;
        if rep.route != Route::Cancelled && rep.route != Route::Refused {
            self.remember(instruction, &steps);
            self.finish_message(rep);
        }
        // No model was asked: no passes, and the point is the one on the screen.
        let at = nf_grounder::Point { x, y };
        Some(Grounded {
            point: at,
            first: at,
            window: None,
            passes: 0,
            zoom_used: false,
            elapsed: t.elapsed(),
            confidence: None,
        })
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

    fn mlock(&self) -> std::sync::MutexGuard<'_, MachineState> {
        self.mstate.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Read apps, windows and tabs for what `request` can use (`None`: the
    /// user started to speak, so read everything cheap). Returns `None`
    /// without any executor call when the request can use none of it.
    /// Reuses a read younger than `rich_max_age_ms` that covers the need.
    async fn read_machine(
        &self,
        cancel: &CancelToken,
        request: Option<&str>,
    ) -> Option<(Machine, u32)> {
        let max_age = Duration::from_millis(self.cfg.context.rich_max_age_ms);
        let now = unix_now();
        let need0 = match request {
            Some(r) => {
                let w = wants(r, &Machine::default());
                if !w.any() {
                    return None;
                }
                w
            }
            None => Wants {
                apps: true,
                tabs: true,
                ..Wants::default()
            },
        };
        // A change on the screen since the read (a tab, a window, an app) makes it old.
        if self.px.has_stream() {
            self.px_poll(cancel, None).await;
        }
        let epoch = self.px.epoch();
        {
            let g = self.mlock();
            if let Some((m, at, have)) = g.machine.as_ref().filter(|_| {
                !self.px.has_stream() || self.machine_epoch.load(Ordering::SeqCst) == epoch
            }) {
                let need = request.map_or(need0, |r| wants(r, m));
                if at.elapsed() <= max_age && covers(have, &need) {
                    return Some((m.clone(), 0));
                }
            }
        }
        let mut reads = 1;
        let o = self
            .mcp
            .call_tool("app_list_running", json!({}), Self::call_opts(cancel, 1500))
            .await;
        let mut m = Machine::default();
        if let Ok(o) = &o {
            if o.ok {
                m.apps = apps_from_running(o);
            }
        }
        let need = request.map_or(need0, |r| wants(r, &m));
        if need.apps {
            reads += 1;
            if let Ok(o) = self
                .mcp
                .call_tool("window_list", json!({}), Self::call_opts(cancel, 1000))
                .await
            {
                if o.ok {
                    m.apply_windows(&o);
                }
            }
        }
        if need.tabs {
            if let Some(f) = m
                .front()
                .map(|a| a.name.clone())
                .filter(|f| context::browser(f))
            {
                reads += 1;
                if let Ok(o) = self
                    .mcp
                    .call_tool(
                        "browser_tab_list",
                        json!({"browser": f}),
                        Self::call_opts(cancel, 1000),
                    )
                    .await
                {
                    if o.ok {
                        m.apply_tabs(&f, &o);
                    }
                }
            }
        }
        if need.files && self.cfg.context.recent_files {
            m.files = recent_files(now);
        }
        let mut g = self.mlock();
        m.inventory = Some(g.inventory.summary(&g.diff, now, 30));
        g.memory.observe(&m);
        g.machine = Some((m.clone(), Instant::now(), need));
        self.machine_epoch.store(epoch, Ordering::SeqCst);
        Some((m, reads))
    }

    /// The text block and resolved references for a request.
    async fn context_block(&self, cancel: &CancelToken, request: &str) -> Block {
        let t = Instant::now();
        let mut info = ContextInfo::default();
        let Some((m, reads)) = self.read_machine(cancel, Some(request)).await else {
            return Block {
                text: String::new(),
                hints: Vec::new(),
                info,
            };
        };
        let now = unix_now();
        let hide_apps = self.cfg.context.hide_unlisted
            && nf_context::names_unlisted_app(
                request,
                &self.fast.resolver().apps().named_apps(request),
                &m,
            );
        let opts = RenderOpts {
            budget_chars: self.cfg.context.budget_chars,
            hide_apps,
            // The screen digest lists the tabs (with the names the request mentions marked).
            tabs_max: if self.digest.in_prompt(self.platform) {
                0
            } else {
                RenderOpts::default().tabs_max
            },
            ..RenderOpts::default()
        };
        let g = self.mlock();
        let hints = resolve_refs(
            request,
            &RefCtx {
                machine: &m,
                memory: &g.memory,
                now,
            },
        );
        let r = nf_context::render(&m, &g.memory, &hints, request, now, &opts);
        drop(g);
        info.tokens = r.est_tokens;
        info.chars = r.text.chars().count();
        info.sections = r.sections.iter().map(|s| s.to_string()).collect();
        info.dropped = r.dropped.iter().map(|s| s.to_string()).collect();
        info.refs = hints.len();
        info.reads = reads;
        info.build_ms = t.elapsed().as_secs_f64() * 1000.0;
        Block {
            text: r.text,
            hints,
            info,
        }
    }

    /// Ask the planner, before a planned action runs, whether anything was asked at all. The
    /// binary turns it on; tests with a scripted model leave it off.
    pub fn set_ask_gate(&mut self, on: bool) {
        self.ask_gate = on;
    }

    /// Turn the screen digest and tool retrieval on for this agent (`digest`, `retrieval`, `both`;
    /// anything else turns them off). The same switch as `NIGHTFOLL_DIGEST`, for tests and evals.
    pub fn set_digest_mode(&mut self, mode: &str) {
        self.digest = DigestState::new(digest::DigestMode::parse(mode));
    }

    /// Build the block for `request` from a fresh read (the cache is cleared
    /// first) and report what it cost. For `nightfoll-agent bench`.
    pub async fn context_probe(&self, request: &str) -> ContextInfo {
        self.mlock().machine = None;
        let cancel = CancelToken::default();
        self.context_block(&cancel, request).await.info
    }

    /// A reference that names exactly one close, focus or minimise target:
    /// the call, ready to run without the planner.
    async fn try_ref_fast(
        &self,
        tr: &Transcript,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<ToolCall> {
        let b = self.context_block(cancel, &tr.text).await;
        rep.context = Some(b.info);
        match b.hints.as_slice() {
            [h] if !h.ambiguous => h.action.clone(),
            _ => None,
        }
    }

    /// Short answers to a standing offer, and "forget that". `Some(None)`:
    /// the request is complete; `Some(Some(calls))`: run these.
    fn pre_route(&self, tr: &Transcript, rep: &mut RequestReport) -> Option<Option<Vec<ToolCall>>> {
        if let Some(msg) = self.history.forget(&tr.text, unix_now() as i64) {
            rep.route = Route::Reply;
            rep.message = msg;
            rep.reply = Some(rep.message.clone());
            return Some(None);
        }
        if let Some(calls) = self.accepted_unsure(tr) {
            rep.rules.push("confidence_accept".into());
            return Some(Some(calls));
        }
        if let Some(text) = self.accepted_add(tr) {
            rep.rules.push("offer_add_accept".into());
            return Some(Some(vec![ToolCall::new(
                "ui_type",
                json!({ "text": text }),
            )]));
        }
        if !self.cfg.context.machine {
            return None;
        }
        let now = unix_now();
        if is_forget(&tr.text) {
            let mut g = self.mlock();
            g.memory.clear();
            g.machine = None;
            g.save_memory();
            rep.route = Route::Reply;
            rep.message = "Forgotten.".into();
            rep.reply = Some(rep.message.clone());
            return Some(None);
        }
        let ans = offer_answer(&tr.text)?;
        let offer = self.mlock().memory.take_offer(now)?;
        let url = match ans {
            OfferAnswer::Site => offer.site_url,
            OfferAnswer::Install => offer.install_url,
        };
        rep.rules.push("offer_accept".into());
        Some(Some(vec![ToolCall::new(
            "browser_open_url",
            json!({"url": url}),
        )]))
    }

    /// The app that a failed `app_open` or `app_focus` could not find.
    fn missing_app(steps: &[PriorStep]) -> Option<String> {
        steps.iter().find_map(|s| {
            let nf = s
                .outcome
                .error
                .as_ref()
                .is_some_and(|e| e.code == ErrorCode::NotFound);
            (!s.outcome.ok && nf && matches!(s.call.name.as_str(), "app_open" | "app_focus"))
                .then(|| s.call.arguments.get("app").and_then(|a| a.as_str()))
                .flatten()
                .map(str::to_string)
        })
    }

    /// Say the app is not there and offer the website or the download.
    fn recover_missing(&self, app: &str, rep: &mut RequestReport) {
        // A name asked while a list of people is in front is a person, not an app to download.
        if nf_screen::looks_like_list(&self.px.last_elements()) {
            rep.route = Route::Reply;
            rep.message = format!("I could not find {} in the list on the screen.", app.trim());
            rep.reply = Some(rep.message.clone());
            return;
        }
        let now = unix_now();
        let spoken = app;
        let app = &title_case(app);
        let site = nf_fastpath::lookup_site(spoken, true).map(|h| h.domain);
        let mut g = self.mlock();
        let gone = g.inventory.gone_since(spoken);
        g.memory.set_offer(make_offer(app, site.as_deref(), now));
        drop(g);
        rep.route = Route::Reply;
        rep.message = missing_message(app, gone);
        rep.reply = Some(rep.message.clone());
    }

    /// Keep a request that ended in a text reply.
    fn record_reply(&self, tr: &Transcript, rep: &RequestReport) {
        if !self.cfg.context.machine || rep.route == Route::Ignored {
            return;
        }
        let mut g = self.mlock();
        let text = rep.reply.clone().unwrap_or_default();
        g.memory
            .record(unix_now(), &tr.text, &[], &format!("replied: {text}"));
        g.save_memory();
    }

    /// Replace a reference word ("his chat", "the second one", "click it again") with the thing
    /// it names, from the entity store. `Some(call)` is a click on a ref of the list in view.
    fn resolve_entities(
        &self,
        tr: &mut Transcript,
        rep: &mut RequestReport,
    ) -> Option<(ToolCall, String)> {
        if !self.cfg.context.entity_refs {
            return None;
        }
        use nf_context::entities::Resolved;
        // On the phone a bare "again" right after a scroll, a swipe or a volume step repeats that
        // move, not the last click.
        if self.platform == Platform::Android && self.phone_repeat_pending(&tr.text) {
            return None;
        }
        let r = self.ents.lock().unwrap_or_else(|e| e.into_inner()).resolve(
            &tr.text,
            unix_now(),
            self.px.epoch(),
        );
        match r {
            Resolved::Rewrite { text, slot } => {
                tracing::info!(slot, "reference resolved from the entity store");
                rep.rules.push(format!("ref_store:{slot}"));
                tr.text = text;
                tr.words.clear();
                None
            }
            Resolved::Click { r#ref, label } => {
                rep.rules.push("ref_store:list".into());
                Some((ToolCall::new("ui_click", json!({ "ref": r#ref })), label))
            }
            Resolved::None => None,
        }
    }

    /// A pick from a list seen earlier, held against the screen as it is now: the user may have
    /// gone to another window since, where the same ref is something else.
    async fn still_that_item(
        &self,
        (call, label): (ToolCall, String),
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<ToolCall> {
        if !self.cfg.perception.enabled || label.trim().is_empty() {
            return Some(call);
        }
        let Some(els) = self.px_elements_req(cancel, rep, None).await else {
            return Some(call);
        };
        if els.is_empty() || Self::is_item_named(&call, &label, &els) {
            return Some(call);
        }
        rep.rules.retain(|r| r != "ref_store:list");
        rep.rules.push("ref_store_gone".into());
        None
    }

    /// Whether the ref of the call still carries the name it had in the list.
    fn is_item_named(call: &ToolCall, label: &str, els: &[nf_screen::Element]) -> bool {
        let at = call.arguments.get("ref").and_then(Value::as_str);
        let label = label.trim().to_lowercase();
        els.iter()
            .find(|e| Some(e.r#ref.as_str()) == at)
            .is_some_and(|e| {
                let own = format!("{} {}", e.label, e.value).to_lowercase();
                own.contains(&label)
            })
    }

    /// The ambiguity gate for the planner route: a send or destructive request whose target name
    /// is on the screen in two places is a question, never an action. One cheap read, and only for
    /// risky verbs.
    async fn risky_duplicate_gate(
        &self,
        tr: &Transcript,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> bool {
        if !self.cfg.perception.enabled || !nf_screen::is_risky(&tr.text) {
            return false;
        }
        // The read is kept out of the report so the planner's own screen block still reuses it.
        let mut scratch = RequestReport::new(rep.trace_id.clone(), tr.text.clone());
        let Some(els) = self
            .px_elements(cancel, &mut scratch, Some(Duration::from_millis(1500)))
            .await
        else {
            return false;
        };
        let choices = nf_screen::risky_duplicates(&tr.text, &els);
        if choices.len() < 2 {
            return false;
        }
        rep.rules.push("ambiguity_gate".into());
        self.ask_which(rep, choices, self.px.epoch());
        true
    }

    /// Entity store: remember what a finished request touched.
    fn note_entities(&self, steps: &[PriorStep]) {
        let now = unix_now();
        let mut g = self.ents.lock().unwrap_or_else(|e| e.into_inner());
        for s in steps.iter().filter(|s| s.outcome.ok) {
            let app = s.call.arguments.get("app").and_then(|a| a.as_str());
            match s.call.name.as_str() {
                "app_open" | "app_focus" => {
                    if let Some(a) = app {
                        g.note_app(now, a);
                    }
                }
                "browser_open_url" => {
                    if let Some(u) = s.call.arguments.get("url").and_then(|a| a.as_str()) {
                        g.note_app(now, u);
                    }
                }
                _ => {}
            }
        }
    }

    /// Entity store: an element of the screen was chosen to click (its label), and whether it
    /// names a person.
    pub(super) fn note_chosen(&self, els: &[nf_screen::Element], r: &str, noun: Option<&str>) {
        let Some(e) = els.iter().find(|e| e.r#ref == r) else {
            return;
        };
        let lead = e.lead().to_string();
        let now = unix_now();
        let mut g = self.ents.lock().unwrap_or_else(|x| x.into_inner());
        g.note_click(now, &lead);
        let listy = matches!(e.role.as_str(), "Row" | "ListItem" | "Cell")
            || matches!(noun, Some("chat" | "contact" | "profile" | "conversation"));
        if listy && looks_like_name(&lead) {
            g.note_person(now, &lead);
        }
    }

    /// Entity store: the list the user sees now.
    pub(super) fn note_list(&self, els: &[nf_screen::Element], epoch: u64) {
        let items: Vec<nf_context::entities::Item> = nf_screen::listing(els)
            .into_iter()
            .map(|c| nf_context::entities::Item {
                label: c.label.split(" | ").next().unwrap_or("").trim().to_string(),
                r#ref: Some(c.r#ref),
            })
            .collect();
        self.ents
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_view(unix_now(), epoch, items);
    }

    /// Several things fit: say the choices (a numbered list) and keep them for "the second one".
    pub(super) fn ask_which(
        &self,
        rep: &mut RequestReport,
        choices: Vec<nf_screen::Choice>,
        epoch: u64,
    ) {
        let q = nf_screen::ambiguity_question(&choices);
        rep.ask = Some(nf_screen::short_question(&choices, &self.known_elements()));
        *self.asked_which.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((Instant::now(), epoch, choices.clone()));
        let items = choices
            .iter()
            .map(|c| nf_context::entities::Item {
                label: c.label.split(" | ").next().unwrap_or("").trim().to_string(),
                r#ref: Some(c.r#ref.clone()),
            })
            .collect();
        self.ents
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_list(unix_now(), epoch, items);
        rep.route = Route::Reply;
        rep.message = q.clone();
        rep.reply = Some(q);
    }

    /// Refresh the cached context. Hosts call this when the user starts to
    /// speak (push to talk, wake word) so the request finds it ready.
    pub async fn refresh_context(&self) {
        if !self.cfg.context.enabled {
            return;
        }
        let cancel = CancelToken::default();
        self.planner.keep_warm();
        self.learn_browsers(&cancel).await;
        self.px_poll(&cancel, None).await;
        if let Some(front) = self.refresh_front(&cancel).await {
            if self.cfg.context.rich {
                self.refresh_rich(&cancel, &front).await;
            }
        }
        if self.cfg.context.machine {
            if self.scan_real {
                let names = match elsewhere::installed(&self.mcp).await {
                    Some(n) => Some(n),
                    None => tokio::task::spawn_blocking(scan_installed).await.ok(),
                };
                if let Some(names) = names {
                    self.mlock().rescan(names, unix_now());
                }
            }
            self.read_machine(&cancel, None).await;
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

    /// The request in plain words, and the rules that made it so. Odd wording is restated by the
    /// model, which is asked nothing else; what it says is taken only when it adds nothing. The
    /// rules do the rest, and all of it when the model gives no answer.
    async fn said_plainly(&self, tr: &mut Transcript) -> Vec<String> {
        if !self.finish_requests || self.platform == Platform::Android {
            return Vec::new();
        }
        if let Some(t) = reword::tidied(&tr.text) {
            tr.text = t;
        }
        let asked = if self.restate
            && !asked::tells_what_happened(&tr.text)
            && !asked::disowns_the_act(&tr.text)
            && reword::is_roundabout(&tr.text)
        {
            self.planner.plain_request(&tr.text).await
        } else {
            None
        };
        let mut rules = Vec::new();
        let plain = match asked {
            Some(p) if p.is_empty() => None,
            Some(p) if reword::stands_for(&tr.text, &p) => {
                rules.push("restated".to_string());
                Some(reword::as_heard(&p))
            }
            _ => reword::plainly(&tr.text),
        };
        let mut plain = plain;
        if let Some(p) = &plain {
            if self.restating_loses(&tr.text, p).await {
                (plain, rules) = (None, vec!["parts.said_as_it_was".to_string()]);
            }
        }
        if let Some(plain) = plain {
            rules.push("reworded".into());
            let kept: HashSet<String> = plain.split_whitespace().map(spoken_form).collect();
            tr.words.retain(|w| kept.contains(&spoken_form(&w.word)));
            tr.text = plain;
        }
        rules
    }

    /// Run one request (one step of a chain) end to end.
    async fn handle_one(&self, tr: Transcript) -> RequestReport {
        self.chains.question.store(false, Ordering::SeqCst);
        self.sal.set_scoped(&tr.text);
        self.heard.add(&tr.text);
        // "On my phone, ...", `--target phone`: the phone's own agent serves the request.
        let tr = match self.phone_route(tr).await {
            Routed::Host(tr) => tr,
            Routed::Done(rep) => return *rep,
        };
        let started = Instant::now();
        let trace = Trace::new();
        let cancel = self.hub.arm();
        let mut rep = RequestReport::new(trace.id().to_string(), tr.text.clone());
        self.adopt_form_read(&rep.trace_id);
        let mut tr = tr;
        self.take_how(&mut tr);
        self.wait_for_the_opened(&cancel).await;
        if let Some(ms) = tr.stt_latency_ms {
            trace.record("stt", Duration::from_millis(ms));
        }
        // A pick from the list in view is not one of a screen the request is about to open.
        let click = self
            .resolve_entities(&mut tr, &mut rep)
            .filter(|_| !self.screen_goes_stale(&tr.text));
        let click = match click {
            Some(c) if self.platform != Platform::Android => {
                self.still_that_item(c, &cancel, &mut rep).await
            }
            c => c.map(|(call, _)| call),
        };
        if click.is_none() && self.finish_requests && self.platform != Platform::Android {
            self.one_more_of_them(&mut tr, &mut rep);
        }
        if self.platform == Platform::Android {
            self.phone_pipeline(&tr, &trace, &cancel, &mut rep, started)
                .await;
        } else {
            self.pipeline(&tr, click, &trace, &cancel, &mut rep, started)
                .await;
            self.finish_request(&tr, &trace, &cancel, &mut rep, started)
                .await;
        }
        self.note_opened(&rep);
        self.say_plainly(&mut rep);
        self.tell_how(&mut rep);
        self.say_what_came_forward(&tr.text, &mut rep).await;
        self.history_record(&tr, &rep);
        self.sal_record(&tr, &rep);
        self.px.mark_request();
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
        click: Option<ToolCall>,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) {
        // The one thing never taken for a request: a transcript with no word in it (only "uh",
        // "um", "hmm"). Every other utterance, "okay" and "sorry?" included, is read.
        if is_disfluency_only(&tr.text) {
            rep.rules.push("empty_input".into());
            rep.route = Route::Ignored;
            return;
        }
        // The speaker narrates ("I'll just pause this") before a request: act on the request.
        let stripped;
        let tr = match tone::strip_narration(&tr.text) {
            tone::Narration::None => tr,
            tone::Narration::Rest(text) => {
                rep.rules.push("narration_dropped".into());
                stripped = Transcript { text, ..tr.clone() };
                &stripped
            }
        };
        // Stutters and a bare direction are read as meant; a request taken back or too vague to
        // act on goes no further.
        let meant;
        let tr = match asked::destutter(&tr.text) {
            Some(text) => {
                meant = Transcript {
                    text,
                    words: Vec::new(),
                    ..tr.clone()
                };
                &meant
            }
            None => tr,
        };
        // What was heard as something else, or said as a complaint about what was not done.
        let scrolled_last = self
            .context_snapshot()
            .last_call
            .filter(|c| c.call.name == "ui_scroll" && c.age_s < 60)
            .and_then(|c| c.call.arguments.get("dy").and_then(Value::as_f64));
        let wished;
        let tr = match self
            .finish_requests
            .then(|| {
                asked::heard_address(&tr.text)
                    .or_else(|| {
                        scrolled_last.and_then(|dy| {
                            asked::scroll_again(&tr.text, if dy < 0.0 { -1 } else { 1 })
                        })
                    })
                    .or_else(|| asked::scroll_repeated(&tr.text))
                    .or_else(|| asked::still_wanted(&tr.text))
            })
            .flatten()
        {
            Some(text) => {
                rep.rules.push("heard_as".into());
                wished = Transcript {
                    text,
                    words: Vec::new(),
                    ..tr.clone()
                };
                &wished
            }
            None => tr,
        };
        let alone;
        let tr = match asked::after_talk(&tr.text)
            .or_else(|| asked::scroll_it(&tr.text))
            .or_else(|| asked::two_acts(&tr.text).filter(|_| self.finish_requests))
            .or_else(|| asked::ends_with_act(&tr.text).filter(|_| self.finish_requests))
        {
            Some(text) => {
                alone = Transcript {
                    text,
                    words: Vec::new(),
                    ..tr.clone()
                };
                &alone
            }
            None => tr,
        };
        let scrolled;
        let tr = match asked::bare_direction(&tr.text) {
            Some(text) => {
                scrolled = Transcript {
                    text,
                    words: Vec::new(),
                    ..tr.clone()
                };
                &scrolled
            }
            None => tr,
        };
        if asked::taken_back(&tr.text) {
            rep.rules.push("taken_back".into());
            Self::refuse_plainly(rep, "Okay, I did nothing.");
            return;
        }
        if self.finish_requests && asked::musing(&tr.text) {
            rep.rules.push("musing".into());
            rep.route = Route::Ignored;
            return;
        }
        if self.finish_requests
            && (asked::passed_on(&tr.text) || asked::tells_what_happened(&tr.text))
        {
            rep.rules.push("passed_on".into());
            rep.route = Route::Ignored;
            return;
        }
        if asked::too_vague(&tr.text) {
            rep.rules.push("too_vague".into());
            let q = "What would you like to see?".to_string();
            rep.route = Route::Reply;
            rep.message = q.clone();
            rep.reply = Some(q);
            return;
        }
        // 0-. The answer to a standing "which one?" of a search.
        if self.continue_select(tr, cancel, rep).await {
            return;
        }
        // 0. Short answers to an offer, "forget that".
        let pre = match self.pre_route(tr, rep) {
            Some(None) => return,
            Some(Some(c)) => Some(c),
            None => None,
        };
        // "Scroll down until I say stop."
        if let Some(dir) = sense::scrolls_on(&tr.text).filter(|_| self.finish_requests) {
            self.scroll_on(dir, cancel, rep).await;
            return;
        }
        // "Read the CV, then fill in the application": carried from one part of the page to another.
        if pre.is_none()
            && click.is_none()
            && self.carry_into_form(tr, trace, cancel, rep, started).await
        {
            return;
        }
        // The dots of a window, keys said as words, a count of tabs, "undo what you did".
        let pre = match pre {
            None if click.is_none() => match match self.plain_sense(&tr.text, cancel, rep).await {
                // A thing of the Dock, the desktop, the menu bar and so on, named with its place.
                None => self.in_a_place(&tr.text, cancel, rep).await,
                s => s,
            } {
                Some(sense::Sense::Calls(c)) => Some(c),
                Some(sense::Sense::Say(t)) => {
                    rep.route = Route::Reply;
                    rep.message.clone_from(&t);
                    rep.reply = Some(t);
                    return;
                }
                Some(sense::Sense::Noise) => {
                    rep.route = Route::Ignored;
                    return;
                }
                None => None,
            },
            p => p,
        };
        // "All right." once offers and questions are answered asks for nothing: it is read, and
        // no action of any route runs for it.
        let ack = pre.is_none() && nf_chains::gate::is_acknowledgement(&tr.text);
        if ack {
            rep.rules.push("acknowledgement:no_action".into());
        }
        // A question is answered, or left to the person it was for. The fast path keeps the
        // ones it has a rule for.
        if pre.is_none()
            && !ack
            && !self.sal_pending()
            && self.answers(&tr.text)
            && !matches!(
                self.fast.decide(&tr.text, &self.context_snapshot()),
                Decision::Match(_)
            )
        {
            if self.answer_question(tr, trace, cancel, rep).await {
                return;
            }
            // No judgement from the model: a complaint still gets no action.
            if nf_chains::gate::is_complaint(&tr.text) {
                rep.rules.push("complaint:no_action".into());
                rep.route = Route::Reply;
                rep.message = "Okay.".into();
                rep.reply = Some(rep.message.clone());
                return;
            }
        }
        // A search goes to the place the user is in, or to the site they name.
        if pre.is_none() && !ack && self.place_search(tr, trace, cancel, rep, started).await {
            return;
        }
        // "The delete button for Paint budget": that button of that row, not the row.
        let pre = match pre {
            None if !ack => self.row_control(tr, cancel, rep).await.map(|c| vec![c]),
            p => p,
        };
        // "Close this", "close that popup": what is open on top, else the tab or window in front.
        let pre = match pre {
            None if !ack => self.close_on_top(tr, cancel, rep).await.map(Some),
            p => Some(p),
        }
        .flatten();
        // "And Daybook too", "do the same for this one": the last act on another app.
        let pre = match pre {
            None if !ack && click.is_none() => match self.turned_back(&tr.text, rep) {
                Some(c) => Some(c),
                None => self.same_again(tr, cancel, rep).await,
            },
            p => p,
        };
        // Two or more apps to be seen together.
        let pre = match pre {
            None if !ack && click.is_none() => self.arrange_said(tr, cancel, rep).await,
            p => p,
        };
        // "Save it", "show the sidebar": a command of the app in front, by its title.
        let pre = match pre {
            None if !ack && click.is_none() => self.menu_command(tr, cancel, rep).await,
            p => p,
        };
        if rep.rules.last().is_some_and(|r| r == menus::GREYED) {
            return;
        }
        // "The second one" of the list in view: the click on that ref.
        let pre = pre.or_else(|| click.map(|c| vec![c]));
        // "Go to Chrome", "switch to Comet" with that app installed or running: focus it. The
        // screen route would click wherever the word is on the page.
        let pre = match pre {
            Some(p) => Some(p),
            None if ack => None,
            None => match self.fast.bare_app_switch(&tr.text) {
                Some(app) => {
                    let calls = vec![ToolCall::new("app_focus", json!({ "app": app }))];
                    // "go to settings" with a Settings button in front: the button.
                    match self
                        .salience_gate(tr, Some(&calls), true, cancel, rep)
                        .await
                    {
                        salience::SalOut::Click(c) => Some(vec![c]),
                        salience::SalOut::Handled => return,
                        _ => Some(calls),
                    }
                }
                None => None,
            },
        };
        // "The openrouter link in the center", "the fourth picture": found by what was said of it.
        let pre = match pre {
            None if !ack => self.described(&tr.text, trace, cancel, rep).await,
            p => p,
        };
        if pre.as_ref().is_some_and(Vec::is_empty) {
            return;
        }
        // 0b2. Requests that sit inside long sentences or need the screen: scroll to the end, a tab by
        // name, "open X" with an X tab open, a row of a list, "close Wi-Fi" in System Settings.
        // The precedence gate first: "open bains" with three accounts on the page is a question,
        // not a switch to a tab.
        let pre = if pre.is_none() && !ack {
            match self.salience_gate(tr, None, true, cancel, rep).await {
                salience::SalOut::Click(c) => Some(vec![c]),
                salience::SalOut::Handled => return,
                _ => None,
            }
        } else {
            pre
        };
        if pre.is_none() && !ack && self.mac_intents(tr, trace, cancel, rep, started).await {
            return;
        }
        // 0c. Swipes and social actions on the video or post in view, before the fast path takes
        // "next video" for the media key.
        if pre.is_none()
            && !ack
            && self
                .attention_actions(tr, trace, cancel, rep, started)
                .await
        {
            return;
        }
        // 0c. "drag X to Y", chess commands ("move the horse", "play the first move"): before
        // the fast path, whose rules would take "play" for media and "move" for windows.
        if pre.is_none()
            && self.board_wanted(&tr.text)
            && self.run_board(tr, trace, cancel, rep, started).await
        {
            return;
        }
        // 1. Fast path.
        let (calls, route) = if ack {
            match self.plan(tr, trace, cancel, rep, &[], false).await {
                Ok(Some(calls)) => (calls, Route::Planner),
                Ok(None) => return,
                Err(msg) => {
                    rep.route = Route::Error;
                    rep.message = msg;
                    return;
                }
            }
        } else if let Some(c) = pre {
            (c, Route::Fast)
        } else {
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
            // A clarification of the turn before it ("as in the red one", "I meant ...") is read
            // with that turn, by the planner: a rule that matches its words alone would answer a
            // different question.
            if matches!(decision, Decision::Match(_)) && self.is_follow_up(&tr.text) {
                rep.rules.push("clarification_to_planner".into());
                decision = Decision::Defer(DeferReason::NoMatch);
            }
            self.set_decided(&fctx);
            match decision {
                Decision::Match(mut m) => {
                    rep.rules = m.rules.iter().map(|r| r.to_string()).collect();
                    // Precedence: a global name rule yields to a clear match in the front window.
                    match self
                        .salience_gate(tr, Some(&m.calls), true, cancel, rep)
                        .await
                    {
                        salience::SalOut::Click(c) => m.calls = vec![c],
                        salience::SalOut::Handled => return,
                        _ => {}
                    }
                    rep.resolutions = m
                        .resolutions
                        .iter()
                        .map(|r| format!("{}: {} -> {}", r.tier, r.input, r.output))
                        .collect();
                    rep.web_search = m.web_search.clone();
                    // "Go to People" with a People tab on the page: what is there comes before an
                    // address made of the word.
                    if m.resolutions
                        .iter()
                        .any(|r| matches!(r.tier, "site_exact" | "site_fuzzy"))
                    {
                        if let Some(c) = self.place_of_the_page(&m.calls, cancel, rep).await {
                            m.calls = vec![c];
                        }
                    }
                    // "open Messages" with a Messages link on the page in front: the link. With
                    // attention, what is visible comes first for sites and apps that are not
                    // running; an exact running app is focused.
                    let launches_app = matches!(m.calls.as_slice(), [c] if c.name == "app_open");
                    let fast_kind = match m.calls.as_slice() {
                        [c] if c.name == "app_open" => Some(nf_attention::Fast::App(
                            c.arguments
                                .get("app")
                                .and_then(|a| a.as_str())
                                .unwrap_or("")
                                .to_string(),
                        )),
                        [c] if c.name == "browser_open_url" => Some(nf_attention::Fast::Site),
                        _ => None,
                    };
                    // An explicit scope word ("the Music app", "the Mac's trash", "sound settings")
                    // names the global place: what is on the screen does not compete.
                    let scoped = self.sal.routing && self.sal.is_scoped(&tr.text);
                    let on_screen = if scoped
                        || (self.finish_requests
                            && launches_app
                            && self.files_in_front(cancel).await)
                    {
                        None
                    } else if self.att_on() {
                        match fast_kind {
                            Some(k) => match self.attention_open(tr, k, cancel, rep).await {
                                AttnOpen::Call(c) => Some(c),
                                AttnOpen::Reply => return,
                                AttnOpen::Continue => None,
                            },
                            None => None,
                        }
                    } else if launches_app {
                        self.open_on_screen_call(tr, cancel, rep).await
                    } else {
                        None
                    };
                    // "Open Notes" is the app, not a file called notes.txt.
                    let on_screen =
                        on_screen.filter(|c| !launches_app || !self.label_says_more(c, &tr.text));
                    match on_screen {
                        Some(c) => {
                            rep.rules.push("on_screen_open".into());
                            (vec![c], Route::Screen)
                        }
                        None => (m.calls, Route::Fast),
                    }
                }
                Decision::Defer(why) => {
                    tracing::debug!(?why, "fast path deferred");
                    // "Delete whatever is typed in there": a field is emptied, in any app.
                    if self.clear_field(tr, trace, cancel, rep, started).await {
                        return;
                    }
                    // "click the chat called me in WhatsApp" with the terminal in front.
                    self.focus_named_app(tr, trace, cancel, rep, started).await;
                    // A like of a post, video or reel is a click on the page's like button.
                    if self.cfg.compose.enabled {
                        if let Some(intent) = nf_screen::parse_like(&tr.text) {
                            if self.run_like(intent, tr, trace, cancel, rep, started).await {
                                return;
                            }
                        }
                    }
                    // Type, send, reply, react or search inside the app in front: the generic
                    // skills. An open-only plan runs inside the screen route, after the list.
                    if let Some(plan) = self.compose_plan(tr) {
                        if Self::plan_runs_first(&plan)
                            && self.run_plan(plan, tr, trace, cancel, rep, started).await
                        {
                            return;
                        }
                    }
                    // A short sentence right after typing: more of the message, so ask.
                    if self.compose_plan(tr).is_none() && self.offer_add_to_draft(tr, rep) {
                        return;
                    }
                    // A state question may read the screen, never change it. Nothing is dropped.
                    self.note_question(tr);
                    if self.search_open_ended(tr, cancel, rep).await {
                        return;
                    }
                    // Precedence: conversation, front window, then the rest. One clear match acts,
                    // two close ones are a question, two actions in one sentence go to the planner.
                    let (mut forced, mut skip_screen) = (None, false);
                    match self.salience_gate(tr, None, false, cancel, rep).await {
                        salience::SalOut::Click(c) => forced = Some(c),
                        salience::SalOut::Handled => return,
                        salience::SalOut::Compound => skip_screen = true,
                        salience::SalOut::Pass => {}
                    }
                    let on_screen = if forced.is_some() || skip_screen {
                        None
                    } else if self.att_on() {
                        match self
                            .attention_open(tr, nf_attention::Fast::Nothing, cancel, rep)
                            .await
                        {
                            AttnOpen::Call(c) => Some(c),
                            AttnOpen::Reply => return,
                            AttnOpen::Continue => None,
                        }
                    } else {
                        self.open_on_screen_call(tr, cancel, rep).await
                    };
                    // "Open pinwheel.garden" goes to that address, whatever the page shows.
                    let address = tr.text.split_whitespace().any(|w| {
                        appfix::is_address(w.trim_matches(|c: char| !c.is_alphanumeric()))
                    });
                    let on_screen = on_screen.filter(|_| !address);
                    let sr = if on_screen.is_some() || forced.is_some() || skip_screen {
                        ScreenRoute::Planner
                    } else {
                        self.screen_route(tr, trace, cancel, rep, started).await
                    };
                    if matches!(sr, ScreenRoute::Handled) {
                        return;
                    }
                    if let Some(c) = forced {
                        (vec![c], Route::Screen)
                    } else if let Some(c) = on_screen {
                        rep.rules.push("on_screen_open".into());
                        (vec![c], Route::Screen)
                    } else if let ScreenRoute::Calls(c) = sr {
                        rep.rules.push("screen_ref".into());
                        (c, Route::Screen)
                    } else {
                        // A send or a delete aimed at a name two places answer to: ask first.
                        if self.risky_duplicate_gate(tr, cancel, rep).await {
                            return;
                        }
                        let direct = if self.cfg.context.ref_fast {
                            self.try_ref_fast(tr, cancel, rep).await
                        } else {
                            None
                        };
                        if let Some(call) = direct {
                            rep.rules.push("ref_fast".into());
                            (vec![call], Route::Fast)
                        } else {
                            match self.plan_or_take_yes(tr, trace, cancel, rep).await {
                                Ok(Some(calls)) => (calls, Route::Planner),
                                Ok(None) => {
                                    self.record_reply(tr, rep);
                                    return;
                                }
                                Err(msg) => {
                                    rep.route = Route::Error;
                                    rep.message = msg;
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        };
        rep.route = route;
        // Let memory see the tab and app that are about to be left, so "the
        // tab I had before" works after a fast-path switch. A fresh read made
        // when speech started is reused at no cost.
        if self.cfg.context.machine
            && calls.iter().any(|c| {
                matches!(
                    c.name.as_str(),
                    "browser_tab_switch"
                        | "browser_tab_new"
                        | "browser_tab_close"
                        | "browser_open_url"
                        | "app_focus"
                        | "app_open"
                        | "window_focus"
                )
            })
        {
            self.read_machine(cancel, None).await;
        }
        let mut calls = calls;
        // An app brought up twice in a row, or one address opened twice, is one act.
        calls.dedup_by(|a, b| {
            a.name == b.name
                && a.arguments == b.arguments
                && matches!(
                    a.name.as_str(),
                    "app_focus" | "app_open" | "browser_open_url" | "settings_open" | "file_open"
                )
        });
        // Buttons that were named one by one are pressed as they were named.
        if !rep.rules.iter().any(|r| r == "own.buttons") {
            self.hold_blind_typing(&mut calls, &tr.text, cancel, rep)
                .await;
            self.values_first(&mut calls, &tr.text, cancel, rep).await;
        }
        if calls.is_empty()
            && rep.rules.iter().any(|r| {
                matches!(
                    r.as_str(),
                    "look_before_typing" | "look_first" | "parts.values_first"
                ) || r.starts_with("held.")
            })
        {
            return;
        }
        // A key pressed as often as was said, or as tabs were closed: each press is a step of its
        // own, since the floor takes the same key twice in one plan for a slip of the model.
        let counted = calls.len() > 1
            && (calls.iter().all(|c| c.name == "ui_key")
                && rep.rules.iter().any(|r| r.starts_with("own."))
                || rep.rules.iter().any(|r| r == "own.buttons"));
        let pause = if calls.iter().all(|c| c.name == "ui_click") {
            60
        } else {
            350
        };
        let steps = if counted {
            let mut all = Vec::new();
            for c in calls {
                let ran = self
                    .authorize_and_run(vec![c], &tr.text, false, trace, cancel, rep, started)
                    .await;
                let went = !ran.is_empty() && ran.iter().all(|s| s.outcome.ok);
                all.extend(ran);
                if !went || cancel.is_cancelled() {
                    break;
                }
                Self::nap(Duration::from_millis(pause), cancel).await;
            }
            all
        } else {
            self.authorize_and_run(calls, &tr.text, true, trace, cancel, rep, started)
                .await
        };
        if rep.route == Route::Cancelled || rep.route == Route::Refused {
            return;
        }
        if ack && steps.is_empty() {
            return;
        }
        if rep.route == Route::Reply && steps.is_empty() {
            // The guard turned the plan into a question.
            self.record_reply(tr, rep);
            return;
        }
        // Text this agent typed, by any route, is its own draft: "send it" can send it.
        self.note_typed(&steps);
        // The app is not there: say so and offer the site, no replan.
        if self.cfg.context.machine && !cancel.is_cancelled() {
            if let Some(app) = Self::missing_app(&steps) {
                self.recover_missing(&app, rep);
                self.remember(&tr.text, &steps);
                return;
            }
        }
        // 1b. Observe, act, verify: wait for the screen, let the planner see a getter result or a
        // dialog that appeared, up to a few rounds.
        let steps = self
            .observe_loop(tr, route, steps, trace, cancel, rep, started)
            .await;
        self.note_own_tab(&steps, cancel).await;
        if rep.route == Route::Cancelled || rep.route == Route::Refused {
            return;
        }
        if rep.route == Route::Reply {
            // The planner asked a question about what appeared.
            self.remember(&tr.text, &steps);
            return;
        }
        // A command that turned grey just now is said, too: the planner would make something else.
        if rep.rules.iter().any(|r| r == "menu_command")
            && steps.iter().any(menus::was_grey)
            && !cancel.is_cancelled()
        {
            self.menus_changed();
            self.app_menus(cancel).await;
            self.greyed_out(tr, cancel, rep).await;
            if rep.rules.last().is_some_and(|r| r == menus::GREYED) {
                self.remember(&tr.text, &steps);
                return;
            }
        }
        // The control could not be pressed, and the menu has the same command.
        if !cancel.is_cancelled() {
            if let Some(c) = self.same_by_the_menu(&steps, cancel, rep).await {
                let ran = self
                    .authorize_and_run(vec![c], &tr.text, false, trace, cancel, rep, started)
                    .await;
                if !ran.is_empty() && ran.iter().all(|s| s.outcome.ok) {
                    self.remember(&tr.text, &ran);
                    self.finish_message(rep);
                    return;
                }
            }
        }
        // 2. One bounded replan after a failure the planner could fix. A close, quit or hide that
        // named its target and failed is never retried at another target (see `plan`).
        let fixable = steps.iter().any(Self::replan_fixable);
        if fixable && !cancel.is_cancelled() {
            tracing::info!("a call failed, asking the planner for one retry");
            rep.replanned = true;
            // A ref that expired (the window changed since the planner read it): read the
            // screen again first, so the new plan names refs that exist.
            let mut seen = steps.clone();
            if seen.iter().any(Self::stale_ref) && !cancel.is_cancelled() {
                // What the dead refs stood for, before the tree is read again.
                let old = self.seen_refs(&steps);
                let tree = self
                    .authorize_and_run(
                        vec![ToolCall::new("ui_tree", json!({}))],
                        &tr.text,
                        false,
                        trace,
                        cancel,
                        rep,
                        started,
                    )
                    .await;
                seen.extend(tree);
                // The same thing in the new tree, by label and role: no planner round, and
                // never the old ref again.
                let fresh = self
                    .px_elements(cancel, rep, Some(Duration::from_secs(5)))
                    .await
                    .unwrap_or_default();
                if let Some(calls) = Self::calls_for_fresh_tree(&old, &fresh) {
                    rep.rules.push("stale_reresolved".into());
                    let retry = self
                        .authorize_and_run(calls, &tr.text, false, trace, cancel, rep, started)
                        .await;
                    self.remember(&tr.text, &retry);
                    self.finish_message(rep);
                    return;
                }
            }
            match self.plan(tr, trace, cancel, rep, &seen, false).await {
                Ok(Some(calls)) => {
                    let retry = self
                        .authorize_and_run(calls, &tr.text, false, trace, cancel, rep, started)
                        .await;
                    self.remember(&tr.text, &retry);
                    self.finish_message(rep);
                    return;
                }
                Ok(None) => return,
                Err(msg) => {
                    tracing::warn!(%msg, "replan failed");
                }
            }
        }
        self.remember(&tr.text, &steps);
        self.finish_message(rep);
    }

    /// A click that names no target ("it requires a double click", `ui_click {"count":2}`) goes
    /// where the last click went, when that was in the last minute.
    fn fill_click_target(&self, calls: &mut [ToolCall]) {
        let last = self
            .last_click
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .filter(|(t, _)| t.elapsed() < Duration::from_secs(60));
        let Some((_, target)) = last else { return };
        for c in calls.iter_mut().filter(|c| c.name == "ui_click") {
            let has = ["ref", "x", "y"]
                .iter()
                .any(|k| c.arguments.get(*k).is_some());
            if has {
                continue;
            }
            if let (Some(o), Some(t)) = (c.arguments.as_object_mut(), target.as_object()) {
                for (k, v) in t {
                    o.insert(k.clone(), v.clone());
                }
            }
        }
    }

    /// A click whose element has lost its place, on the one thing of the same name and kind that is
    /// there a moment later.
    async fn click_by_name_again(
        &self,
        call: &ToolCall,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<nf_core_types::ToolOutcome> {
        let r = call.arguments.get("ref").and_then(Value::as_str)?;
        let was = self
            .px
            .last_elements()
            .into_iter()
            .find(|e| e.r#ref == r && !e.label.trim().is_empty())?;
        for _ in 0..2 {
            Self::nap(Duration::from_millis(900), cancel).await;
            if cancel.is_cancelled() {
                return None;
            }
            self.px.bump();
            let els = self.fresh_screen(cancel, rep).await;
            let Some(r) = the_same_one(&was, &els) else {
                continue;
            };
            let mut args = call.arguments.clone();
            args["ref"] = json!(r);
            let o = self
                .mcp
                .call_tool("ui_click", args, Self::call_opts(cancel, 5000))
                .await
                .ok()?;
            if o.ok {
                return Some(o);
            }
        }
        None
    }

    /// Remember where a click landed, so a follow-up click can reuse it.
    fn note_click(&self, call: &ToolCall) {
        if call.name != "ui_click" {
            return;
        }
        let a = &call.arguments;
        let target = if let Some(r) = a.get("ref") {
            json!({ "ref": r })
        } else if let (Some(x), Some(y)) = (a.get("x"), a.get("y")) {
            json!({ "x": x, "y": y })
        } else {
            return;
        };
        *self.last_click.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), target));
    }

    /// A step that failed because its element ref is gone.
    fn stale_ref(s: &PriorStep) -> bool {
        !s.outcome.ok
            && (s.outcome.error.as_ref().is_some_and(|e| {
                e.code == ErrorCode::NotFound && e.message.contains("unknown element ref")
            }) || Self::refused_as_stale(s))
    }

    /// The executor refused the call because the screen is not the one it was planned on
    /// (spec 0.5.0): nothing was sent. Observing again can fix it, unless the screen is off or
    /// locked, which only the user can fix.
    fn refused_as_stale(s: &PriorStep) -> bool {
        !s.outcome.ok && s.outcome.stale_reason().is_some() && !s.outcome.needs_the_user()
    }

    /// A failure one replan can fix. A call that may have reached the device (`uncertain`) is
    /// never run again blind, and a screen that is off or locked needs the user.
    fn replan_fixable(s: &PriorStep) -> bool {
        // A window closed in place of the tab: another try would close one thing more.
        let window_gone = s
            .outcome
            .data
            .get("window_closed")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || s.outcome.summary.contains("a whole window closed");
        !s.outcome.ok
            && !window_gone
            && !s.outcome.is_uncertain()
            && !s.outcome.needs_the_user()
            && s.outcome.error.as_ref().is_some_and(|e| {
                matches!(
                    e.code,
                    ErrorCode::NotFound | ErrorCode::Ambiguous | ErrorCode::Failed
                )
            })
    }

    /// What to tell the user when a tap was refused as stale: nothing was tapped.
    pub(crate) fn stale_note(steps: &[PriorStep]) -> Option<String> {
        let s = steps.iter().find(|s| s.outcome.stale_reason().is_some())?;
        Some(if s.outcome.needs_the_user() {
            "The phone's screen is off or locked, so I did nothing. Unlock it and ask again."
                .to_string()
        } else {
            "The screen changed before I could tap, so I did not tap. Please ask again.".to_string()
        })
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
        force_screen: bool,
    ) -> Result<Option<Vec<ToolCall>>, String> {
        let snap = {
            let g = trace.stage("context");
            let mut snap = self.context_snapshot();
            if self.cfg.context.enabled {
                // Read for this request: a cached name may be of the app that was left.
                let front = self
                    .refresh_front(cancel)
                    .await
                    .or_else(|| snap.frontmost_app.clone());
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
        let block = if self.cfg.context.machine {
            let b = self.context_block(cancel, &tr.text).await;
            rep.context = Some(b.info.clone());
            (!b.text.is_empty()).then_some(b.text)
        } else {
            None
        };
        // Long-horizon history: only on the first plan of a request (a replan keeps what the
        // first one saw), and a question to the user replaces the planner call.
        let hist = if prior.is_empty() {
            self.history.observe(&snap, unix_now() as i64);
            self.history.block(&tr.text, unix_now() as i64)
        } else {
            None
        };
        if let Some(h) = hist.as_ref() {
            rep.history = Some(h.info.clone());
            if let Some(q) = &h.question {
                rep.route = Route::Reply;
                rep.message = q.clone();
                rep.reply = Some(q.clone());
                return Ok(None);
            }
        }
        let here = place::Place::from_parts(
            snap.frontmost_app.as_deref().unwrap_or(""),
            snap.browser_url.as_deref(),
            "",
        )
        .line()
        // "Open a new tab and search" names its own place: the page in front is not it.
        .filter(|_| !self.screen_goes_stale(&tr.text));
        let block = match (here, block) {
            (Some(a), Some(b)) => Some(format!("{a}\n{b}")),
            (a, b) => a.or(b),
        };
        let block = match (block, hist.and_then(|h| h.text)) {
            (Some(a), Some(b)) => Some(format!("{a}\n{b}")),
            (a, b) => a.or(b),
        };
        // "Open a new tab and search for X": the screen in front is gone after the first step, so
        // the planner is not shown it (its ids and its search field belong to the old page).
        let stale = prior.is_empty() && self.screen_goes_stale(&tr.text);
        let screen = if stale {
            self.px.clear_shown();
            None
        } else {
            self.px_block(&tr.text, cancel, rep, force_screen).await
        };
        // The digest replaces the `[screen]` block (same header, same elements, its own ids): with
        // both, the planner would read the screen twice. The read above still feeds the pointer
        // guard.
        let screen = if self.digest.in_prompt(self.platform) {
            None
        } else {
            screen
        };
        let block = match (block, screen) {
            (Some(a), Some(b)) => Some(format!("{a}\n{b}")),
            (a, b) => a.or(b),
        };
        let attn = self.att_block(cancel, rep).await;
        let block = match (block, attn) {
            (Some(a), Some(b)) => Some(format!("{a}\n{b}")),
            (a, b) => a.or(b),
        };
        // A correction says what should have happened; tell the planner so it plans that instead
        // of reading the last action's words as a new request.
        // A correction or a clarification carries the turn before it.
        let block = match self.previous_request_line(&tr.text) {
            Some(line) => Some(match block {
                Some(b) => format!("{b}\n{line}"),
                None => line,
            }),
            None => block,
        };
        let block = if nf_chains::gate::is_correction(&tr.text) {
            let note =
                "The user is correcting the last action. Plan what they say should have happened, on exactly the thing they name (a tab is not its app or its window).";
            Some(match block {
                Some(b) => format!("{b}\n{note}"),
                None => note.to_string(),
            })
        } else {
            block
        };
        // What is not on the screen may be a command in the app's menus.
        let block = match (
            block,
            self.menu_line(&self.with_before(&tr.text), cancel).await,
        ) {
            (Some(a), Some(b)) => Some(format!("{a}\n{b}")),
            (a, b) => a.or(b),
        };
        // What the request names in the Dock, the menu bar, other windows or among the apps.
        let block = match (block, self.elsewhere_line(&tr.text, cancel).await) {
            (Some(a), Some(b)) => Some(format!("{a}\n{b}")),
            (a, b) => a.or(b),
        };
        // Screen digest and tool retrieval (off unless NIGHTFOLL_DIGEST says otherwise).
        let dg = if stale {
            None
        } else {
            self.digest_plan(tr, cancel, rep, prior, &snap).await
        };
        let block = if stale {
            let note = "note: the first step changes what is on the screen (a new tab or window, another app), so nothing now on the screen can be used by the later steps: no ids or refs from before it. Use a direct tool (browser_open_url, keys, app tools) for them.";
            Some(match block {
                Some(b) => format!("{b}\n{note}"),
                None => note.to_string(),
            })
        } else {
            block
        };
        let block = match (block, dg.as_ref().and_then(|d| d.text.clone())) {
            (Some(a), Some(b)) => Some(format!("{a}\n{b}")),
            (a, b) => a.or(b),
        };
        self.set_decided(&snap);
        let (focus, screen_wins) = if prior.is_empty() && !stale {
            self.sal_focus(tr, dg.as_ref().map(|d| &d.digest), cancel, rep)
                .await
        } else {
            (None, false)
        };
        let ctx = {
            let mut c = self.context.lock().unwrap_or_else(|e| e.into_inner());
            c.frontmost_app = snap.frontmost_app.clone();
            c.snapshot_line = snap.compact_line();
            c.context_block = block;
            c.focus = focus;
            c.conversation = self.sal_conversation();
            c.task = self.task_block();
            c.hide_os = screen_wins;
            c.clone()
        };
        // The tools are dynamic too: with the target on the screen and no word naming the OS,
        // Settings is not offered.
        let tools: Option<Vec<String>> = if screen_wins {
            let base: Vec<String> = match dg.as_ref().and_then(|d| d.tools.clone()) {
                Some(t) => t,
                None => self
                    .planner
                    .tools()
                    .names()
                    .iter()
                    .map(|s| s.to_string())
                    .collect(),
            };
            Some(base.into_iter().filter(|n| n != "settings_open").collect())
        } else {
            dg.as_ref().and_then(|d| d.tools.clone())
        };
        let g = trace.stage("planner");
        // The network can drop for a moment: a request is tried again for a few seconds before
        // the user hears that it was not done. Talk that asks for nothing is not worth either.
        let asked = evidence::clearly_asks(&tr.text)
            || nf_chains::gate::has_request(&tr.text)
            || self.sal_pending();
        let mut waits = MODEL_BACK_MS.iter();
        let res = loop {
            let res = self
                .planner
                .plan_with_tools(
                    PlanRequest {
                        transcript: &tr.text,
                        context: &ctx,
                        prior,
                    },
                    tools.as_deref(),
                )
                .await;
            if !res.as_ref().is_err_and(unreachable_model) || !asked {
                break res;
            }
            let Some(ms) = waits.next() else { break res };
            if !Self::nap(Duration::from_millis(*ms), cancel).await {
                break res;
            }
        };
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
                let conf = nf_guard::confidence::tool_choice(&out.token_logprobs);
                if conf.is_some() {
                    info.tool_conf = conf;
                }
                // Talk that asks for nothing gets no action and no question back. An open
                // question is different: "yeah" answers it.
                let acts = out.calls.iter().any(|c| !perception::is_read_tool(&c.name))
                    || out
                        .reply
                        .as_deref()
                        .is_some_and(|r| r.trim_end().ends_with('?'));
                // Only where the words do not plainly ask, so a plain request is never blocked
                // and costs no second call.
                if self.ask_gate
                    && prior.is_empty()
                    && acts
                    && !self.sal_pending()
                    && !evidence::clearly_asks(&tr.text)
                    && !(self.finish_requests
                        && (evidence::names_option(&tr.text, &self.px.last_elements())
                            || evidence::fills_a_box(&tr.text, &self.px.last_elements())
                            || self.parts && {
                                let els = self.px.last_elements();
                                parts::fills_boxes(&tr.text, &els)
                                    || parts::names_the_thing(&tr.text, &els)
                            }))
                {
                    // While a task is under way the words are read as part of it, and either
                    // judge can let the action through.
                    let chain = self.under_way();
                    let moves_on = chain.is_some() && {
                        let labels = self.px.last_elements();
                        evidence::moves_on(&tr.text, labels.iter().map(|e| e.label.as_str()))
                    };
                    let before = chain.map(|c| match snap.compact_line() {
                        Some(front) => format!("{c}\nIn front now: {front}"),
                        None => c,
                    });
                    let asked = if moves_on {
                        None
                    } else {
                        self.planner.asks(&tr.text, before.as_deref()).await
                    };
                    if let Some((false, _)) = asked {
                        tracing::info!("planner action vetoed: nothing was asked");
                        rep.rules.push("evidence.nothing_asked".into());
                        rep.route = Route::Ignored;
                        return Ok(None);
                    }
                }
                if out.calls.is_empty() {
                    let raw = out.reply.unwrap_or_default();
                    let evidence = format!(
                        "{} {} {}",
                        ctx.snapshot_line.as_deref().unwrap_or(""),
                        ctx.context_block.as_deref().unwrap_or(""),
                        question::window_text(&self.px.last_elements())
                    );
                    // "Rent is getting ridiculous" got "I can't help with that": a refusal of
                    // something nobody asked for is not said.
                    if self.ask_gate
                        && prior.is_empty()
                        && !self.sal_pending()
                        && tone::is_refusal(&raw)
                        && !evidence::clearly_asks(&tr.text)
                    {
                        let chain = self.under_way();
                        let asked = self.planner.asks(&tr.text, chain.as_deref()).await;
                        if matches!(asked, Some((false, _))) {
                            rep.rules.push("reply_silent".into());
                            rep.route = Route::Ignored;
                            return Ok(None);
                        }
                    }
                    let text = match tone::judge(&raw, &tr.text, &evidence) {
                        tone::Verdict::Say(t) => t,
                        tone::Verdict::Silent => {
                            tracing::info!(
                                "planner reply dropped: no question put, or not grounded"
                            );
                            rep.rules.push("reply_silent".into());
                            rep.route = Route::Ignored;
                            return Ok(None);
                        }
                    };
                    if text != raw.trim() {
                        tracing::info!("reply replaced: refusal or denial of a capability");
                    }
                    // What was done is told from the record, never from the model.
                    let last = ctx.recent.iter().rev().find(|a| a.ok);
                    let text = match evidence::own_claim(&text, last.map(|a| a.summary.as_str())) {
                        Some(t) => {
                            rep.rules.push("evidence.claim".into());
                            t
                        }
                        None => text,
                    };
                    rep.route = Route::Reply;
                    rep.message = text.clone();
                    rep.reply = Some(text);
                    return Ok(None);
                }
                let mut calls = out.calls;
                if let Some(d) = &dg {
                    for c in calls.iter_mut() {
                        d.digest.rewrite_ref(&mut c.arguments);
                    }
                }
                // A retry never closes in place of a named target that failed.
                if guard::drop_retargeted(prior, &mut calls) > 0 {
                    rep.rules.push("no_fallback_target".into());
                    if calls.is_empty() {
                        let q = prior
                            .iter()
                            .find_map(|s| {
                                guard::failed_named_destructive(std::slice::from_ref(s))
                                    .map(guard::no_fallback_message)
                            })
                            .unwrap_or_else(|| "Which one do you mean?".into());
                        rep.route = Route::Reply;
                        rep.message = q.clone();
                        rep.reply = Some(q);
                        return Ok(None);
                    }
                }
                for c in calls.iter_mut().filter(|c| c.name.starts_with("browser_")) {
                    let fixed = c
                        .arguments
                        .get("url")
                        .and_then(|u| u.as_str())
                        .and_then(nf_screen::real_search_address);
                    if let Some(u) = fixed {
                        c.arguments["url"] = json!(u);
                        rep.rules.push("search_address".into());
                    }
                }
                let filled = repair::fill_browser(&tr.text, &mut calls);
                if filled > 0 {
                    tracing::info!(filled, "browser named in the request filled into the plan");
                    info.repaired = true;
                }
                if self.cfg.pointer.guard_planner_points {
                    let shown = self.px.shown();
                    match pointer::vet_planner_points(&mut calls, &tr.text, &shown, rep) {
                        Ok(n) if n > 0 => {
                            tracing::info!(n, "planner coordinates replaced by descriptions");
                            rep.planner
                                .get_or_insert_with(PlannerInfo::default)
                                .repaired = true;
                        }
                        Ok(_) => {}
                        Err(q) => {
                            rep.route = Route::Reply;
                            rep.message = q.clone();
                            rep.reply = Some(q);
                            return Ok(None);
                        }
                    }
                }
                // A tool choice the planner was not sure of, on the first plan of a request: the
                // sources it could read have been read (conversation, screen, OS terms are all in
                // its prompt), so the one thing left is a specific question.
                if prior.is_empty() {
                    if let Some(q) = self.unsure_question(&calls, conf, tr) {
                        rep.rules.push("low_confidence_asked".into());
                        rep.route = Route::Reply;
                        rep.message = q.clone();
                        rep.reply = Some(q);
                        return Ok(None);
                    }
                }
                Ok(Some(calls))
            }
            Err(e) if unreachable_model(&e) => {
                tracing::warn!(error = %e, "planner unreachable");
                rep.rules.push("model_unreachable".into());
                if !asked {
                    rep.route = Route::Ignored;
                    return Ok(None);
                }
                rep.reply = Some(MODEL_UNREACHABLE.into());
                Err(MODEL_UNREACHABLE.into())
            }
            Err(nf_planner::PlannerError::Timeout(_)) => {
                Err("The planner is slow right now. Please say it again.".into())
            }
            Err(e) => {
                tracing::warn!(error = %e, "planner failed");
                rep.rules.push(format!(
                    "planner_failed: {}",
                    e.to_string().chars().take(160).collect::<String>()
                ));
                Err("I could not work that out. Please say it again.".into())
            }
        }
    }

    /// Every plan of every route runs here. A call that points at an element read before the plan
    /// opened another app, window, tab or address is pointed at the new screen first.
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
        let mut calls = calls;
        // A search uses the box in front, whichever route planned it.
        self.search_the_box(request, &mut calls, cancel, rep).await;
        if self.platform == Platform::MacOs {
            stale::name_the_box(&mut calls, &self.known_elements());
        }
        let mut steps = Vec::new();
        loop {
            // The phone's executor checks its own refs.
            let cut =
                stale::first_after_opening(&calls).filter(|_| self.platform != Platform::Android);
            let Some(cut) = cut else {
                steps.extend(
                    self.run_calls(calls, request, may_replan, trace, cancel, rep, started)
                        .await,
                );
                return steps;
            };
            let mut rest = calls.split_off(cut);
            // What the old refs stood for, before the screen is read again.
            let seen = self.seen_in_plan(&rest);
            // The browser the plan opens, whether or not it is in front yet.
            let opens_browser = calls.iter().any(stale::opens_a_browser);
            let done = self
                .run_calls(calls, request, may_replan, trace, cancel, rep, started)
                .await;
            let failed = done.is_empty() || done.iter().any(|s| !s.outcome.ok);
            steps.extend(done);
            if failed
                || matches!(
                    rep.route,
                    Route::Cancelled | Route::Refused | Route::Reply | Route::Error
                )
            {
                return steps;
            }
            if !self
                .on_new_screen(&mut rest, &seen, request, opens_browser, cancel, rep)
                .await
            {
                return steps;
            }
            calls = rest;
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_calls(
        &self,
        calls: Vec<ToolCall>,
        request: &str,
        may_replan: bool,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Vec<PriorStep> {
        // `screen:` refs are resolved before the gate sees the plan; one that cannot be found
        // is a question, never a call.
        let mut calls = calls;
        // A pointer move nobody asked for (a clipped sentence) is not run.
        let before = calls.len();
        calls.retain(|c| !guard::is_unasked_move(request, c));
        if calls.is_empty() && before > 0 {
            let q = "I did not catch that. What should I do?".to_string();
            rep.route = Route::Reply;
            rep.message = q.clone();
            rep.reply = Some(q);
            return Vec::new();
        }
        // "Is this command center?" asks; it never opens Control Center. A state question may read
        // the screen and the machine, not change them.
        if self.is_question_only() {
            let before = calls.len();
            calls.retain(|c| perception::is_read_tool(&c.name));
            if calls.is_empty() && before > 0 {
                rep.rules.push("question_not_acted".into());
                let q = "That was a question, so I changed nothing.".to_string();
                rep.route = Route::Reply;
                rep.message = q.clone();
                rep.reply = Some(q);
                return Vec::new();
            }
        }
        // "Close the Wi-Fi you opened": the menu that is open, not the Wi-Fi itself.
        let opened: Vec<String> = self
            .context
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .recent
            .iter()
            .rev()
            .take(6)
            .map(|a| a.summary.clone())
            .collect();
        if repair::close_the_menu(request, &mut calls, &opened) {
            rep.rules.push("close_open_menu".into());
        }
        // Values that can be made up are traced to a source before anything else sees them.
        if !self.check_evidence(&mut calls, request, cancel, rep).await {
            return Vec::new();
        }
        // A scroll with no amount of its own goes about 80 percent of the visible height.
        self.fit_scrolls(request, &mut calls, cancel, rep).await;
        // A send, a submit or an enter nobody asked for in this utterance is not run, whatever
        // draft the context holds ("Anyways." after a cancelled message pressed enter).
        let before = calls.len();
        let last = self.context_snapshot().last_call;
        // "Louder" said twice, and the second one of "eleven": the same act is what is asked for.
        let named = rep.rules.iter().any(|r| {
            matches!(
                r.as_str(),
                "own.more_of_it"
                    | "own.buttons"
                    | "own.pointer"
                    | "own.same_key"
                    | "own.scroll_more"
                    | "own.close_too"
                    | "own.reopen"
            )
        });
        calls.retain(|c| {
            !guard::is_unasked_submit(request, c)
                && (named
                    || !guard::is_unasked_repeat(request, c, last.as_ref())
                    || self.is_another_button(c, rep))
                && !self.is_unasked_send_click(request, c)
                && !self.is_unasked_page_turn(request, c)
                && !self.is_unasked_ring(request, c)
                && !self.strays_from_closing(request, c)
        });
        if calls.is_empty() && before > 0 && !rep.calls.is_empty() {
            // What was asked for ran before this: the press that is left out needs no word.
            rep.rules.push("unasked_after_the_fact".into());
            return Vec::new();
        }
        if calls.is_empty() && before > 0 {
            rep.rules.push("unasked_submit_or_repeat".into());
            Self::refuse_plainly(
                rep,
                "I was not sure that you want that, so I left it. Tell me its name.",
            );
            return Vec::new();
        }
        // A planner call that changes system state or sends a key or a scroll runs only when the
        // utterance asks for that kind of effect (a remark about audio does not mute).
        if rep.route == Route::Planner {
            let before = calls.len();
            let previous = self.previous_text();
            self.drop_unasked_message(request, previous.as_deref(), &mut calls, rep);
            calls.retain(
                |c| match license::unlicensed(request, previous.as_deref(), c) {
                    Some(why) => {
                        rep.refusals.push(format!(
                            "{}: {why} (license.unlicensed)",
                            nf_safety::describe_call(c)
                        ));
                        false
                    }
                    None => true,
                },
            );
            if calls.is_empty() && before > 0 {
                rep.rules.push("unlicensed_action".into());
                let what = rep
                    .refusals
                    .last()
                    .and_then(|r| r.split(": ").next())
                    .unwrap_or("that")
                    .to_string();
                Self::refuse_plainly(
                    rep,
                    &format!("I did not do that ({what}): it was not what you asked for."),
                );
                return Vec::new();
            }
        }
        // Dictated text keeps all its words, not the first sentence the planner typed.
        if dictation::fix_calls(request, &mut calls) > 0 {
            rep.rules.push("dictation_kept".into());
        }
        self.fill_click_target(&mut calls);
        self.point_by_colour(request, &mut calls, trace, cancel, rep)
            .await;
        let notes = match self
            .resolve_screen_refs(&mut calls, request, trace, cancel, rep)
            .await
        {
            Ok(n) => n,
            Err(q) if q.is_empty() => {
                rep.route = Route::Cancelled;
                return Vec::new();
            }
            Err(q) => {
                rep.route = Route::Reply;
                rep.message = q.clone();
                rep.reply = Some(q);
                return Vec::new();
            }
        };
        // A click lands on what the user named, or nothing is clicked.
        if !self.check_named(request, &mut calls, cancel, rep).await {
            return Vec::new();
        }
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
        repair::clean_tab_match(&mut calls);
        // Closing one tab shifts those after it: several closes run from the right.
        tabfix::order_closes(&mut calls);
        repair::fill_browser(request, &mut calls);
        if appfix::fix_schemes(&mut calls) > 0 {
            rep.rules.push("scheme_fixed".into());
        }
        if self.platform != Platform::Android
            && appfix::opens_unknown(&calls, &self.fast.resolver().apps().clone())
        {
            self.open_unknown_as_sites(&mut calls, cancel, rep).await;
        }
        if appfix::needs(&calls) {
            if let Some(q) = self.fix_app_names(&mut calls, cancel, rep).await {
                rep.route = Route::Reply;
                rep.message = q.clone();
                rep.reply = Some(q);
                return Vec::new();
            }
        }
        // "The previous tab", "the one you opened": the agent's own tabs, or a question.
        let planned = rep.route == Route::Planner;
        if self.own_tabs.needs(&calls, request, planned) {
            let tabs = self.front_tabs(&calls, cancel).await.unwrap_or_default();
            if let Err(q) = self.own_tabs.resolve(&mut calls, request, &tabs) {
                rep.route = Route::Reply;
                rep.message = q.clone();
                rep.reply = Some(q);
                return Vec::new();
            }
        }
        // A tab named by the user is matched to the open tabs first: one clear match runs on its
        // index, anything else is a question. A name that matched nothing never closes another tab.
        if tabfix::needs(&calls) {
            if let Some(q) = self.fix_tab_targets(&mut calls, request, cancel, rep).await {
                rep.route = Route::Reply;
                rep.message = q.clone();
                rep.reply = Some(q);
                return Vec::new();
            }
        }
        let calls = match self.guard_calls(calls, request, cancel, rep).await {
            Some(c) => c,
            None => return Vec::new(),
        };
        let planned = calls.len();
        let calls = self.drop_system_already(calls, cancel, rep).await;
        if calls.is_empty() && planned > 0 {
            let said = rep.guards.join(" ");
            rep.route = Route::Reply;
            rep.message = said.clone();
            rep.reply = Some(said);
            return Vec::new();
        }
        let g = trace.stage("safety");
        let (run, refused) = self
            .gate
            .authorize(&calls, &risk_of, self.confirmer.as_ref(), cancel)
            .await;
        g.finish();
        for r in &refused {
            rep.refusals.push(format!(
                "{}: {}",
                pointer::said(&notes, &r.call).unwrap_or_else(|| nf_safety::describe_call(&r.call)),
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
        let mut run = run;
        if rep.rules.iter().any(|r| r == "acknowledgement:no_action") {
            run.retain(|c| perception::is_read_tool(&c.name));
            if run.is_empty() {
                rep.route = Route::Ignored;
                return Vec::new();
            }
        }
        let g = trace.stage("executor");
        let mut steps = Vec::new();
        let decided = self
            .decided
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let mut guard = self.floor.plan(request, decided);
        let rows = self.rows_before_search(request, &run, cancel, rep).await;
        for call in run {
            if cancel.is_cancelled() {
                rep.route = Route::Cancelled;
                break;
            }
            if let Some(before) = rows.as_deref().filter(|_| place::is_return(&call)) {
                if self.list_filtered(before, cancel, rep).await {
                    rep.rules.push("search_filters_live".into());
                    continue;
                }
            }
            let call = match self.guard_pre(call, request, cancel, rep).await {
                Pre::Run(c) => self.as_pressed(c),
                Pre::Skip => continue,
                Pre::Stop => break,
            };
            let floor_seen = rep.floor.len();
            match self
                .floor_gate(&mut guard, &call, may_replan, cancel, rep)
                .await
            {
                Gate::Run => {
                    let floor_asked = rep.floor[floor_seen..].iter().any(|e| {
                        e.action == FloorAction::Approved && e.code.starts_with("floor.confirm.")
                    });
                    if !self
                        .intent_ok(&call, request, floor_asked, cancel, rep)
                        .await
                    {
                        break;
                    }
                }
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
                        pointer::said(&notes, &call)
                            .unwrap_or_else(|| Self::describe_logged(&guard, &call)),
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
            if call.name == "ui_click" {
                self.note_front_before_click(cancel).await;
            }
            let on = (call.name == "ui_click")
                .then(|| Self::guard_target(&call, &self.known_elements()).map(|e| e.label.clone()))
                .flatten();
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
            if let Ok(o) = &res {
                self.guard_post(&call, o);
            }
            // What this request decided on is no longer the screen once our own action ran: the
            // next plan of the same request (a scroll, a pointer click) learns the screen anew.
            if res.as_ref().is_ok_and(|o| o.ok) && !perception::is_read_tool(&call.name) {
                *self.decided.lock().unwrap_or_else(|e| e.into_inner()) = Decided::default();
            }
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
                    let snap = SnapInfo::from_outcome(&outcome);
                    if let Some(sn) = &snap {
                        // One event per decision: the user trial counts moved clicks and the roles.
                        tracing::info!(
                            target: "nf_snap",
                            tool = %call.name,
                            reason = %sn.reason,
                            from = ?sn.from,
                            to = ?sn.to,
                            role = sn.role.as_deref().unwrap_or(""),
                            "click snap"
                        );
                    }
                    let mut outcome = Self::nothing_moved(&call, outcome);
                    // A page that is still loading, or a busy Mac, has nothing to scroll yet.
                    for wait in [900, 1500] {
                        if call.name != "ui_scroll"
                            || outcome.ok
                            || !self.finish_requests
                            || self.platform == Platform::Android
                            || cancel.is_cancelled()
                        {
                            break;
                        }
                        Self::nap(Duration::from_millis(wait), cancel).await;
                        let opts = Self::call_opts(cancel, 4000);
                        let args = call.arguments.clone();
                        if let Ok(o) = self.mcp.call_tool("ui_scroll", args, opts).await {
                            let o = Self::nothing_moved(&call, o);
                            if o.ok {
                                rep.rules.push("scrolled_later".into());
                                outcome = o;
                            }
                        }
                    }
                    // The page was laid out anew under the click: the same thing by its name.
                    if call.name == "ui_click"
                        && !outcome.ok
                        && self.finish_requests
                        && self.platform != Platform::Android
                        && outcome
                            .error
                            .as_ref()
                            .is_some_and(|e| e.message.contains("is not on screen"))
                        && !cancel.is_cancelled()
                    {
                        if let Some(o) = self.click_by_name_again(&call, cancel, rep).await {
                            rep.rules.push("clicked_later".into());
                            outcome = o;
                        }
                    }
                    // The icon is not in the menu bar: its page in the settings does the same.
                    let pane =
                        (call.name == "menubar_click" && !outcome.ok && self.finish_requests)
                            .then(|| call.arguments.get("item").and_then(Value::as_str))
                            .flatten()
                            .filter(|i| matches!(*i, "wifi" | "bluetooth" | "battery" | "sound"));
                    if let Some(pane) = pane {
                        let opts = Self::call_opts(cancel, 5000);
                        let args = json!({ "pane": pane });
                        if let Ok(o) = self.mcp.call_tool("settings_open", args, opts).await {
                            if o.ok {
                                rep.rules.push("menubar_settings".into());
                                outcome = o;
                            }
                        }
                    }
                    let input_route = InputRouteInfo::from_outcome(&outcome);
                    if let Some(r) = &input_route {
                        // One event per pointer action: which way it reached the app and why.
                        tracing::info!(
                            target: "nf_input_route",
                            tool = %call.name,
                            route = %r.route,
                            reason = r.reason.as_deref().unwrap_or(""),
                            app = r.app.as_deref().unwrap_or(""),
                            pointer_restored = r.pointer_restored,
                            "input route"
                        );
                    }
                    rep.calls.push(ExecutedCall {
                        snap,
                        input_route,
                        tool: call.name.clone(),
                        args: logged.clone(),
                        ok: Some(outcome.ok),
                        summary: self.guard_summary(
                            &call,
                            &outcome,
                            Self::typed_summary(&call, &outcome),
                        ),
                        error_code: outcome.error.as_ref().map(|e| format!("{:?}", e.code)),
                        dry_run: outcome.dry_run(),
                        ms,
                        on: on.clone(),
                    });
                    let failed = !outcome.ok;
                    if outcome.ok {
                        self.note_click(&call);
                    }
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
                        snap: None,
                        input_route: None,
                        tool: call.name.clone(),
                        args: guard.loggable_args(&call),
                        ok: None,
                        summary: e.to_string(),
                        error_code: None,
                        dry_run: false,
                        ms,
                        on: on.clone(),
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
        // Everything planned was already as asked: that is the answer.
        if steps.is_empty() && !rep.guards.is_empty() && rep.route != Route::Reply {
            let said = rep.guards.join(" ");
            rep.route = Route::Reply;
            rep.message = said.clone();
            rep.reply = Some(said);
        }
        // An app that cannot quit (the Finder): close its windows instead and say so.
        self.close_windows_of_unquittable(&mut steps, cancel, rep)
            .await;
        self.note_acted(&steps);
        for st in &steps {
            if st.call.name == "browser_tab_close" && st.outcome.ok {
                self.own_tabs.note_closed(&st.outcome.summary);
            }
        }
        steps
    }

    /// The tabs of the browser the calls act on.
    async fn front_tabs(
        &self,
        calls: &[ToolCall],
        cancel: &CancelToken,
    ) -> Option<Vec<nf_context::TabEntry>> {
        let browser = calls
            .iter()
            .find_map(tabfix::browser_of)
            .map(str::to_string)
            .or_else(|| {
                self.context_snapshot()
                    .frontmost_app
                    .filter(|f| context::browser(f))
            })
            .or_else(|| {
                self.mlock()
                    .machine
                    .as_ref()
                    .and_then(|(m, _, _)| m.tabs.as_ref().map(|t| t.browser.clone()))
            })
            .unwrap_or_default();
        self.tabs_of(&browser, cancel).await
    }

    /// Remember a tab this request opened, once the page has settled.
    async fn note_own_tab(&self, steps: &[PriorStep], cancel: &CancelToken) {
        let Some(s) = steps.iter().rev().find(|s| {
            s.outcome.ok && matches!(s.call.name.as_str(), "browser_open_url" | "browser_tab_new")
        }) else {
            return;
        };
        let url = s
            .call
            .arguments
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let tabs = self
            .front_tabs(std::slice::from_ref(&s.call), cancel)
            .await
            .unwrap_or_default();
        self.own_tabs
            .note_opened(tabs.iter().find(|t| t.active), &url);
    }

    /// A name that no app answers to, with a browser running, opens as a site in this one step.
    /// A list of people in front means the name is a person, so it stays an app call.
    async fn open_unknown_as_sites(
        &self,
        calls: &mut [ToolCall],
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) {
        if !appfix::opens_a_site(calls) && nf_screen::looks_like_list(&self.px.last_elements()) {
            return;
        }
        let Some(o) = self
            .mcp
            .call_tool("app_list_running", json!({}), Self::call_opts(cancel, 1500))
            .await
            .ok()
            .filter(|o| o.ok)
        else {
            return;
        };
        let running = context::running_names(&o);
        let apps = self.fast.resolver().apps().clone();
        if appfix::fix_open_names(calls, &running, &apps) > 0 {
            rep.rules.push("app_name_matched".into());
        }
        if appfix::open_as_sites(calls, &running, &apps) > 0 {
            rep.rules.push("open_as_site".into());
        }
    }

    /// Match the app names of app and window calls to the apps that run ("VS Xcode" is "Code").
    /// `Some` is the question to ask when two apps fit.
    async fn fix_app_names(
        &self,
        calls: &mut [ToolCall],
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<String> {
        let o = self
            .mcp
            .call_tool("app_list_running", json!({}), Self::call_opts(cancel, 1500))
            .await
            .ok()
            .filter(|o| o.ok)?;
        let running = context::running_names(&o);
        let apps = self.fast.resolver().apps().clone();
        let front = self.context_snapshot().frontmost_app;
        let browser = running.iter().any(|r| nf_core_types::is_browser(r));
        match appfix::fix_calls(calls, &running, &apps, browser, front.as_deref()) {
            Ok(n) => {
                if n > 0 {
                    rep.rules.push("app_name_fixed".into());
                }
                None
            }
            Err(q) => Some(q),
        }
    }

    /// Resolve the tab names of `calls` against the tabs of their browser. `Some`: the question
    /// to ask instead (two tabs fit, or none does).
    async fn fix_tab_targets(
        &self,
        calls: &mut Vec<ToolCall>,
        request: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<String> {
        let front = self.context_snapshot().frontmost_app;
        // With no browser named or in front (the terminal the agent runs in is), the browser whose
        // tabs the context step last read is the one the executor's default would act on.
        let known = {
            let g = self.mlock();
            g.machine
                .as_ref()
                .and_then(|(m, _, _)| m.tabs.as_ref().map(|t| t.browser.clone()))
        };
        // The count is spent by the first round: a later plan for the same words closes no more.
        if rep.rules.iter().any(|r| r == "tab_count_resolved") {
            calls.retain(|c| !(c.name == "browser_tab_close" && tabfix::names_a_tab(c)));
        }
        let mut at = 0;
        // Names already turned into their tabs: a second call for the same name adds nothing.
        let mut counted: Vec<String> = Vec::new();
        while at < calls.len() {
            let call = &mut calls[at];
            at += 1;
            if !tabfix::names_a_tab(call) {
                continue;
            }
            let Some(browser) = tabfix::browser_of(call)
                .map(str::to_string)
                .or_else(|| front.clone().filter(|f| context::browser(f)))
                .or_else(|| known.clone())
                // None named, none in front, none read before: the executor's front browser.
                .or_else(|| Some(String::new()))
            else {
                continue;
            };
            let Some(tabs) = self.tabs_of(&browser, cancel).await else {
                continue;
            };
            let name = call.arguments["match"]
                .as_str()
                .unwrap_or("")
                .to_lowercase();
            if counted.contains(&name) {
                calls.remove(at - 1);
                at -= 1;
                continue;
            }
            if let Some(many) = tabfix::counted(call, request, &tabs) {
                counted.push(name);
                rep.rules.push("tab_count_resolved".into());
                let n = many.len();
                calls.splice(at - 1..at, many);
                at += n - 1;
                continue;
            }
            match tabfix::resolve_call(call, &tabs) {
                Ok(true) => rep.rules.push("tab_name_resolved".into()),
                Ok(false) => {}
                // "Return to the shop" with no tab of that name: the page this one was opened from.
                Err(_)
                    if call.name == "browser_tab_switch"
                        && tabfix::returns_to(request)
                        && self.opened_from_a_page() =>
                {
                    *call = self.back_call();
                    rep.rules.push("own.back".into());
                }
                Err(q) => {
                    rep.refusals.push(format!(
                        "{}: no tab fits the name (tab.no_fallback)",
                        nf_safety::describe_call(call)
                    ));
                    return Some(q);
                }
            }
        }
        if !counted.is_empty() {
            let mut seen: Vec<Value> = Vec::new();
            calls.retain(|c| {
                let Some(i) = c
                    .arguments
                    .get("index")
                    .filter(|_| c.name == "browser_tab_close")
                else {
                    return true;
                };
                let new = !seen.contains(i);
                seen.push(i.clone());
                new
            });
        }
        tabfix::order_closes(calls);
        None
    }

    /// The destructive-action guard: quit, hide and close calls run only when the request says
    /// so, and quitting the app the agent runs inside asks first. `None`: nothing is left to
    /// run and the report holds the question.
    async fn guard_calls(
        &self,
        calls: Vec<ToolCall>,
        request: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Vec<ToolCall>> {
        if !calls.iter().any(guard::is_destructive) {
            return Some(calls);
        }
        let apps = self.fast.resolver().apps().clone();
        let hosts = self
            .host_apps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let mut keep = Vec::with_capacity(calls.len());
        let mut note: Option<String> = None;
        // "And Daybook too" asks for what the request before it asked for.
        let asked = if self.finish_requests && followup::carries_on(request) {
            self.with_before(request)
        } else {
            request.to_string()
        };
        for call in calls {
            if let guard::Guard::Drop(msg) = guard::check(&asked, &call, &apps) {
                rep.refusals.push(format!(
                    "{}: not asked for (guard.destructive)",
                    nf_safety::describe_call(&call)
                ));
                note.get_or_insert(msg);
                continue;
            }
            if let Some(host) = guard::hits_host(&call, &hosts, &apps) {
                use nf_config::ConfirmPolicy;
                let yes = match self.cfg.safety.confirm_policy {
                    ConfirmPolicy::Deny => false,
                    _ => {
                        let text = format!("{host} is the app NightFoll runs in. Quit it anyway?");
                        let prompt = ConfirmPrompt {
                            items: vec![text.clone()],
                            text,
                        };
                        self.confirmer
                            .confirm(
                                &prompt,
                                Duration::from_secs(self.cfg.safety.confirm_timeout_s),
                                cancel,
                            )
                            .await
                            == Answer::Yes
                    }
                };
                if !yes {
                    rep.refusals.push(format!(
                        "{}: host app (guard.host)",
                        nf_safety::describe_call(&call)
                    ));
                    note.get_or_insert(format!("I left {host} open."));
                    continue;
                }
            }
            keep.push(call);
        }
        if keep.is_empty() {
            let msg = note.unwrap_or_else(|| "Nothing to do.".into());
            rep.route = Route::Reply;
            rep.message = msg.clone();
            rep.reply = Some(msg);
            return None;
        }
        Some(keep)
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
                if o.ok && self.platform == Platform::Android {
                    // The phone lists are keyed by package and activity class name, both in
                    // this one reply (no `window_list` on the phone).
                    f.front_app = o
                        .data
                        .get("package")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .or_else(|| context::front_from(&o));
                    f.window_title = o
                        .data
                        .get("activity")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                } else if o.ok {
                    f.front_app = context::front_from(&o);
                    // The floor just looked at the real front app: a machine read
                    // that disagrees is stale, so the next block rereads.
                    let mut g = self.mlock();
                    let stale = g.machine.as_ref().is_some_and(|(m, _, _)| {
                        m.front().map(|a| a.name.as_str()) != f.front_app.as_deref()
                    });
                    if stale {
                        g.machine = None;
                    }
                }
            }
            if needs.window_title && self.platform != Platform::Android {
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
                        // Each pause of this request counts. After `max_resumes` pauses that
                        // ended in a resume, the next interruption means the user took over.
                        let pauses = rep
                            .floor
                            .iter()
                            .filter(|e| e.action == FloorAction::Waited && e.code == why.code)
                            .count();
                        if pauses >= cfg.max_resumes as usize {
                            let stop = nf_safety::Reason {
                                code: why.code,
                                message: format!(
                                    "you took over the mouse or keyboard {} times, so I stopped",
                                    pauses + 1
                                ),
                            };
                            self.floor_event(rep, &stop, FloorAction::Refused, &call.name);
                            return Gate::Refuse(stop);
                        }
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
                        self.mlock().machine = None;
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

    /// A refusal is said as one, never as "Done.": the route is Refused and the message says so.
    fn refuse_plainly(rep: &mut RequestReport, message: &str) {
        rep.route = Route::Refused;
        rep.message = message.to_string();
    }

    /// Sleep unless the request is cancelled first. False when cancelled.
    async fn nap(d: Duration, cancel: &CancelToken) -> bool {
        tokio::select! {
            () = tokio::time::sleep(d) => true,
            () = cancel.cancelled() => false,
        }
    }

    fn remember(&self, request: &str, steps: &[PriorStep]) {
        self.menus_changed();
        self.note_arranged(steps);
        self.note_entities(steps);
        if self.cfg.context.machine && !steps.is_empty() {
            let recs: Vec<ActionRec<'_>> = steps
                .iter()
                .map(|s| ActionRec {
                    call: &s.call,
                    ok: s.outcome.ok,
                })
                .collect();
            let outcome = steps
                .last()
                .map(|s| s.outcome.summary.clone())
                .unwrap_or_default();
            let mut g = self.mlock();
            g.memory.record(unix_now(), request, &recs, &outcome);
            if steps.iter().any(|s| s.outcome.ok) {
                g.machine = None;
            }
            g.save_memory();
        }
        let keep = self.cfg.planner.recent_actions;
        let mut c = self.context.lock().unwrap_or_else(|e| e.into_inner());
        for s in steps {
            c.push_recent(RecentAction::from_run(&s.call, &s.outcome), keep);
            if s.outcome.ok {
                self.ctx_cache.record(&s.call);
            }
        }
    }

    /// A scroll after which the executor saw the content where it was has not been done,
    /// unless it was already at the end.
    fn nothing_moved(
        call: &ToolCall,
        mut outcome: nf_core_types::ToolOutcome,
    ) -> nf_core_types::ToolOutcome {
        let flag = |k: &str| outcome.data.get(k).and_then(Value::as_bool);
        if outcome.ok
            && call.name == "ui_scroll"
            && flag("scroll_moved") == Some(false)
            && flag("scroll_at_edge") != Some(true)
        {
            outcome.ok = false;
            outcome.summary =
                "Nothing moved where I scrolled. Which part of the window, left or right?".into();
        }
        outcome
    }

    /// The summary of a call for the report. A `ui_type` the executor says changed nothing is
    /// reported as that: "Typed 16 characters" while the box stayed empty was the 13:32 demo.
    fn typed_summary(call: &ToolCall, outcome: &nf_core_types::ToolOutcome) -> String {
        let base = perception::logged_summary(&call.name, &outcome.summary, outcome.ok);
        let unchanged = outcome.ok
            && call.name == "ui_type"
            && outcome.data.get("value_changed").and_then(Value::as_bool) == Some(false);
        if unchanged {
            format!("{base} The text box did not change, so the text may not have gone in.")
        } else {
            base
        }
    }

    fn finish_message(&self, rep: &mut RequestReport) {
        if rep.route == Route::Cancelled || rep.route == Route::Error && !rep.message.is_empty() {
            return;
        }
        if !rep.message.is_empty() && matches!(rep.route, Route::Refused | Route::Reply) {
            return;
        }
        let only_reads = rep
            .calls
            .iter()
            .all(|c| matches!(c.tool.as_str(), "ui_tree" | "screen_capture"));
        // After a replan that worked, the failure it fixed is not news: say what finally ran.
        let fixed_from = if rep.replanned {
            rep.calls
                .iter()
                .rposition(|c| c.ok == Some(false))
                .filter(|i| rep.calls[i + 1..].iter().any(|c| c.ok == Some(true)))
        } else {
            None
        };
        let parts: Vec<String> = rep
            .calls
            .iter()
            .enumerate()
            .filter(|(i, _)| fixed_from.is_none_or(|f| *i > f))
            .map(|(_, c)| c)
            .filter(|c| only_reads || !matches!(c.tool.as_str(), "ui_tree" | "screen_capture"))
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
        // "Is the Wi-Fi on?" read a setting: what it says is the answer.
        if !rep.calls.is_empty()
            && rep
                .calls
                .iter()
                .all(|c| c.ok == Some(true) && c.tool.contains("_get_"))
        {
            rep.reply = Some(rep.message.clone());
        }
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
        if !rep.guards.is_empty() {
            rep.message = format!("{} {}", rep.message, rep.guards.join(" "));
        }
        // "Close the two tabs" with one closed is not done.
        let done = rep.calls.iter().filter(|c| c.ok == Some(true));
        let closed = evidence::closed_count(done.map(|c| (c.tool.as_str(), c.summary.as_str())));
        if let Some(short) = evidence::shortfall(&rep.transcript, closed) {
            rep.message = format!("{} {short}", rep.message);
        }
    }
}

/// A word without its marks, to find it again.
fn spoken_form(w: &str) -> String {
    w.trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_core_types::ToolOutcome;

    // A list of videos laid out anew keeps the old entry without a size beside the new one.
    #[test]
    fn the_same_thing_is_the_one_that_has_a_place() {
        let was = nf_screen::parse_tree("e9 Link \"Lighthouse\" @600,900,300,40\n").remove(0);
        let now = nf_screen::parse_tree(concat!(
            "e3 Link \"Lighthouse\" @0,900,0,0\n",
            "e4 Link \"Lighthouse\" @600,700,300,40\n",
            "e5 Button \"Lighthouse\" @600,760,300,40\n",
        ));
        assert_eq!(the_same_one(&was, &now).as_deref(), Some("e4"));
        assert_eq!(the_same_one(&was, &now[..1]), None);
        let twins = nf_screen::parse_tree(concat!(
            "e4 Link \"Lighthouse\" @600,700,300,40\n",
            "e6 Link \"Lighthouse\" @600,900,300,40\n",
        ));
        assert_eq!(the_same_one(&was, &twins), None);
    }

    fn shot(px: (f64, f64), region: (f64, f64), per_pixel: f64, origin: (f64, f64)) -> Shot {
        Shot {
            bytes: Vec::new(),
            origin_x: origin.0,
            origin_y: origin.1,
            per_pixel,
            px_w: px.0,
            px_h: px.1,
            region_w: region.0,
            region_h: region.1,
        }
    }

    #[test]
    fn image_pixels_map_to_screen_points_on_retina_and_offset_displays() {
        let p = |x: f64, y: f64| nf_grounder::Point { x, y };
        // A 1512x982 point display captured at 1x (scale capped at 1.0): pixels are points.
        let s = shot((1512.0, 982.0), (1512.0, 982.0), 1.0, (0.0, 0.0));
        assert_eq!(s.to_screen(p(756.0, 491.0)), (756.0, 491.0));
        // The same display captured at half size: the far corner still lands on the far corner.
        let s = shot((756.0, 491.0), (1512.0, 982.0), 2.0, (0.0, 0.0));
        assert_eq!(s.to_screen(p(756.0, 491.0)), (1512.0, 982.0));
        // The executor rounds the image height (490.5 -> 491): the per-axis scale keeps the edge exact
        // where `screen_per_pixel` alone would be off by a point.
        let s = shot((756.0, 491.0), (1512.0, 981.0), 2.0, (0.0, 0.0));
        assert_eq!(s.to_screen(p(0.0, 491.0)), (0.0, 981.0));
        // A display placed left of and above the main one has negative origins.
        let s = shot((1000.0, 800.0), (1000.0, 800.0), 1.0, (-1920.0, -200.0));
        assert_eq!(s.to_screen(p(960.0, 200.0)), (-960.0, 0.0));
        assert_eq!(s.region(), Some((-1920.0, -200.0, 1000.0, 800.0)));
        // Sizes missing: `screen_per_pixel` alone.
        let s = shot((0.0, 0.0), (0.0, 0.0), 0.5, (100.0, 50.0));
        assert_eq!(s.to_screen(p(500.0, 200.0)), (350.0, 150.0));
        assert_eq!(s.region(), None);
    }

    #[test]
    fn a_typed_text_the_box_did_not_take_is_reported_as_that() {
        let call = ToolCall::new("ui_type", json!({"text": "hello"}));
        let mut o = ToolOutcome::success("Typed 5 characters.");
        assert_eq!(Agent::typed_summary(&call, &o), "Typed 5 characters.");
        o.data.insert("value_changed".into(), json!(false));
        let s = Agent::typed_summary(&call, &o);
        assert!(
            s.starts_with("Typed 5 characters.") && s.contains("did not change"),
            "{s}"
        );
        o.data.insert("value_changed".into(), json!(true));
        assert_eq!(Agent::typed_summary(&call, &o), "Typed 5 characters.");
        // other tools are never annotated
        let key = ToolCall::new("ui_key", json!({"chord": "enter"}));
        let mut k = ToolOutcome::success("Pressed enter.");
        k.data.insert("value_changed".into(), json!(false));
        assert_eq!(Agent::typed_summary(&key, &k), "Pressed enter.");
    }

    #[test]
    fn only_a_transcript_with_no_word_in_it_is_empty_input() {
        for t in [
            "Uh", "Um", "Uh.", "Uhm", "Er...", "Ah", "Mm-hmm.", "Hmm", "uh, um", "Mmhmm", "", ".",
            "Hmm, uh.",
        ] {
            assert!(is_disfluency_only(t), "{t}");
        }
        // everything else has a word in it, and is read
        for t in [
            "Okay.",
            "Yeah",
            "Yes",
            "no",
            "sorry?",
            "You know.",
            "Anyways, um",
            "All right. Uh",
            "uh close this tab",
            "okay open chrome",
            "Hey Dad.",
            "right",
            "ah okay",
        ] {
            assert!(!is_disfluency_only(t), "{t}");
        }
    }

    #[test]
    fn a_scroll_that_moved_nothing_is_not_done() {
        let call = ToolCall::new("ui_scroll", json!({"dy": 500}));
        let mut o = nf_core_types::ToolOutcome::success("Scrolled by 0,500 pixels.");
        o.data.insert("scroll_moved".into(), json!(false));
        assert!(!Agent::nothing_moved(&call, o.clone()).ok);
        o.data.insert("scroll_at_edge".into(), json!(true));
        assert!(Agent::nothing_moved(&call, o).ok);
    }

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
