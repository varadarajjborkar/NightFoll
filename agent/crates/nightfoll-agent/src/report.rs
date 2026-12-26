use nf_telemetry::StageTiming;
use serde::Serialize;
use serde_json::Value;

/// How a request was handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    /// The fast path matched and its calls ran.
    Fast,
    /// The planner produced the calls.
    Planner,
    /// A named thing on the screen was clicked by accessibility ref or by the vision grounder.
    Screen,
    /// A generic app skill ran: type into the message or search box, send, reply, react.
    Skill,
    /// The planner answered with text (a question or "cannot do").
    Reply,
    /// Every call was refused by the safety gate.
    Refused,
    /// The user's physical input cancelled the request.
    Cancelled,
    /// Something failed before or during execution.
    Error,
    /// Only filler words ("uh", "um", "okay"): nothing to do, nothing said.
    Ignored,
}

/// One executed tool call.
#[derive(Debug, Clone, Serialize)]
pub struct ExecutedCall {
    /// Tool name.
    pub tool: String,
    /// Arguments sent.
    pub args: Value,
    /// Whether the tool reported success; `None` if the call did not complete.
    pub ok: Option<bool>,
    /// Executor summary, or the failure text.
    pub summary: String,
    /// Error code when the tool failed.
    pub error_code: Option<String>,
    /// The executor ran in dry-run mode: nothing was changed.
    pub dry_run: bool,
    /// Wall time of the call in milliseconds.
    pub ms: f64,
    /// What click snapping did, when the executor reported it.
    pub snap: Option<SnapInfo>,
    /// How a pointer action reached the app, when the Mac executor reported it.
    pub input_route: Option<InputRouteInfo>,
    /// The name of the element it acted on, read before it ran: afterwards its ref is another's.
    /// It may hold somebody's message, so it never goes into a report.
    #[serde(skip)]
    pub on: Option<String>,
}

/// How one pointer action was delivered (`input_route*` fields of a `ui_click`, `ui_move`, `ui_drag` or
/// `ui_scroll` result on the Mac): `ax`, `pid`, `hid` or `legacy`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InputRouteInfo {
    /// The route taken.
    pub route: String,
    /// Why (a short code such as `pid_ok`, `canvas_app`, `chromium_drops_pid_events`).
    pub reason: Option<String>,
    /// The app the action went to, when known.
    pub app: Option<String>,
    /// The user's pointer was moved by the action and put back (the `hid` route).
    pub pointer_restored: bool,
    /// The user was still moving the mouse when the action went ahead.
    pub user_was_moving: bool,
}

impl InputRouteInfo {
    /// Read the `input_route*` fields of a tool outcome; `None` for tools and executors without them.
    pub fn from_outcome(o: &nf_core_types::ToolOutcome) -> Option<Self> {
        let text = |k: &str| o.data.get(k).and_then(Value::as_str).map(str::to_string);
        Some(Self {
            route: text("input_route")?,
            reason: text("input_route_reason"),
            app: text("input_route_app"),
            pointer_restored: o.data.contains_key("pointer_restored_x"),
            user_was_moving: o
                .data
                .get("user_was_moving")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }

    /// `pid (pid_ok, Notes)`, `hid (canvas_app, Blender, pointer restored)`.
    pub fn describe(&self) -> String {
        let mut parts: Vec<&str> = Vec::new();
        if let Some(r) = &self.reason {
            parts.push(r);
        }
        if let Some(a) = &self.app {
            parts.push(a);
        }
        if self.pointer_restored {
            parts.push("pointer restored");
        }
        if self.user_was_moving {
            parts.push("user was moving the mouse");
        }
        if parts.is_empty() {
            self.route.clone()
        } else {
            format!("{} ({})", self.route, parts.join(", "))
        }
    }
}

/// One click-snapping decision reported by the executor (`snap*` fields of a `ui_click` result).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SnapInfo {
    /// Decision: `nearest`, `inside`, `ambiguous`, `tooFar`, `noCandidate`.
    pub reason: String,
    /// The point the planner or grounder asked for, when the click moved.
    pub from: Option<(i64, i64)>,
    /// The point clicked.
    pub to: Option<(i64, i64)>,
    /// Role of the control the click was moved onto, when it moved.
    pub role: Option<String>,
}

impl SnapInfo {
    /// Read the snap fields of a tool outcome; `None` when the executor reported none (snapping off,
    /// or a tool that does not snap).
    pub fn from_outcome(o: &nf_core_types::ToolOutcome) -> Option<Self> {
        let reason = o.data.get("snap")?.as_str()?.to_string();
        let int = |k: &str| {
            o.data
                .get(k)
                .and_then(Value::as_f64)
                .map(|v| v.round() as i64)
        };
        let moved = o.data.get("snap_role").is_some();
        Some(Self {
            reason,
            from: if moved {
                int("snap_from_x").zip(int("snap_from_y"))
            } else {
                None
            },
            to: int("x").zip(int("y")),
            role: o
                .data
                .get("snap_role")
                .and_then(Value::as_str)
                .map(str::to_string),
        })
    }
}

/// What the safety floor did to one call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FloorAction {
    /// The call was not run.
    Refused,
    /// The rest of the plan was dropped to plan again from fresh context.
    Replanned,
    /// The call was delayed (click pacing).
    Paced,
    /// The call was held back while the user was using the mouse or keyboard.
    Waited,
    /// The call repeated the previous one and was dropped.
    Skipped,
    /// The user was asked and said yes (proposal switched on).
    Approved,
}

/// One decision of the action-time safety floor, with its reason code.
#[derive(Debug, Clone, Serialize)]
pub struct FloorEvent {
    /// Reason code, for example `floor.protected_surface`.
    pub code: String,
    /// What happened.
    pub action: FloorAction,
    /// Tool the decision was about.
    pub tool: String,
    /// Short sentence. Never contains typed text.
    pub detail: String,
}

/// What the planner did for this request.
#[derive(Debug, Clone, Default, Serialize)]
pub struct PlannerInfo {
    /// Model requests made.
    pub attempts: u32,
    /// Whether a repair retry was needed.
    pub repaired: bool,
    /// Time to first token in milliseconds.
    pub ttft_ms: Option<f64>,
    /// Time in the model host in milliseconds.
    pub llm_ms: f64,
    /// Argument validation time in microseconds.
    pub validate_us: u64,
    /// HTTP-level retries against the model host.
    pub http_retries: u32,
    /// Prompt tokens.
    pub prompt_tokens: u64,
    /// Generated tokens.
    pub completion_tokens: u64,
    /// Probability of the first token of the tool name the planner chose, when logprobs are on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_conf: Option<f64>,
}

/// What the machine context added to one request.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ContextInfo {
    /// Estimated tokens of the text block (0 when nothing was added).
    pub tokens: usize,
    /// Characters of the text block.
    pub chars: usize,
    /// Sections present.
    pub sections: Vec<String>,
    /// Sections cut to fit the budget.
    pub dropped: Vec<String>,
    /// References resolved.
    pub refs: usize,
    /// Time reading the machine and building the block, milliseconds.
    pub build_ms: f64,
    /// Executor read calls made for it.
    pub reads: u32,
}

/// What the long-horizon history added to one request: counts and the decision, never titles
/// or request text.
#[derive(Debug, Clone, Default, Serialize)]
pub struct HistoryInfo {
    /// `nothing`, `inject` or `ask`.
    pub decision: String,
    /// Why nothing was added, when that was the decision.
    pub reason: String,
    /// Estimated tokens of the trail and baton added to the prompt.
    pub tokens: usize,
    /// Characters of the trail.
    pub trail_chars: usize,
    /// Characters of the baton card.
    pub card_chars: usize,
    /// Time spent, microseconds.
    pub micros: u64,
}

/// What screen perception did for one request. Counts, kinds and timings only: never window
/// titles, labels or pixels.
#[derive(Debug, Clone, Default, Serialize)]
pub struct PerceptionInfo {
    /// Estimated tokens of the `[screen]` block (0 when none was added).
    pub block_tokens: usize,
    /// Elements shown in the block.
    pub shown: usize,
    /// Actionable elements left out of the block.
    pub hidden: usize,
    /// Rounds of the observe-act-verify loop (1 when it did not continue).
    pub rounds: u32,
    /// Change events seen after actions.
    pub events: u32,
    /// Waits for the screen that ended with a settled screen.
    pub settled: u32,
    /// Waits that hit the cap or saw no reaction.
    pub unsettled: u32,
    /// How the target was found: `ref`, `ambiguous`, `vision` or `none`.
    pub target: Option<String>,
    /// Time spent on perception (reads, waits), milliseconds.
    pub ms: f64,
    /// `perception_poll` and `ui_tree` calls made.
    pub reads: u32,
}

/// How one `screen:` ref of a pointer call was resolved (see `docs/design/pointer-grounding.md`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PointerResolution {
    /// Tool the ref was on (`ui_drag`, `ui_scroll`, `ui_move`, `ui_click`).
    pub tool: String,
    /// The ref as the planner wrote it, `screen:` plus the description.
    #[serde(rename = "ref")]
    pub reference: String,
    /// What the point is for: `drag_start`, `drag_end`, `scroll_area`, `hover_target`, `click`.
    pub role: String,
    /// The screen point it resolved to, when it did.
    pub point: Option<(i64, i64)>,
    /// `grounder`, `ax` (an accessibility ref from the screen) or `unresolved`.
    pub source: String,
    /// Why it was not resolved, when it was not.
    pub why: Option<String>,
    /// Time spent on this ref (the grounder call or the element match), milliseconds.
    pub ms: f64,
    /// How the point was checked: `ax` (an element under it fits the description), `zoom` (a
    /// second pass agreed), `off`, or for planner coordinates `snap`, `describe`, `drop`, `ask`,
    /// `kept`.
    pub check: Option<String>,
    /// Distance between the two grounder passes as a share of the image diagonal.
    pub distance: Option<f64>,
    /// Time of the second pass, milliseconds (the latency the check adds).
    pub verify_ms: f64,
}

/// What the attention view decided for one request. Counts and decisions only: never a window
/// title or a label.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct AttentionInfo {
    /// Windows seen and elements read.
    pub windows: usize,
    /// Elements of the attended window.
    pub elements: usize,
    /// Whether the front app was the host (the terminal running NightFoll).
    pub front_is_host: bool,
    /// What it decided: `click`, `ambiguous`, `ground`, `continue`, `short_video`, `social`,
    /// `done`.
    pub decision: String,
    /// Match score of the visible element, when one was used.
    pub score: Option<u32>,
    /// `attention_read` calls made.
    pub reads: u32,
    /// Time spent reading, milliseconds.
    pub ms: f64,
}

/// What an app skill did for one request. Intent, rule, counts and timings only: never the text
/// that was typed, a name or a message.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SkillInfo {
    /// `send`, `type`, `send_draft`, `reply`, `react`, `search` or `open`.
    pub intent: String,
    /// The frame verb as said.
    pub verb: String,
    /// The rule that fixed the intent (`frame_verb`, `trailing_send_pause`, ...).
    pub why: String,
    /// Byte range of the content in the transcript.
    pub span: Option<(usize, usize)>,
    /// The skills of the plan, in order.
    pub steps: Vec<String>,
    /// Moves made (reads of the screen and actions).
    pub moves: u32,
    /// What happened at each send: `auto`, `asked_yes`, `asked_no`, `cancelled`, `denied`.
    pub sends: Vec<String>,
    /// Why a send was not automatic, when it was not.
    pub doubts: Vec<String>,
}

/// Everything about one handled request.
#[derive(Debug, Clone, Serialize)]
pub struct RequestReport {
    /// Trace id shared by every log line of this request.
    pub trace_id: String,
    /// The user's words.
    pub transcript: String,
    /// Route taken.
    pub route: Route,
    /// Fast-path rule names that matched.
    pub rules: Vec<String>,
    /// How the fast path resolved names, as `tier: input -> output`.
    pub resolutions: Vec<String>,
    /// Set when the request became a web search because no site matched; the
    /// UI shows "searching the web for ...".
    pub web_search: Option<String>,
    /// Executed calls in order.
    pub calls: Vec<ExecutedCall>,
    /// Calls the safety gate refused, with reasons.
    pub refusals: Vec<String>,
    /// Decisions of the action-time safety floor, in order.
    pub floor: Vec<FloorEvent>,
    /// Planner text reply, if any.
    pub reply: Option<String>,
    /// A question in as few words as answer it, for the pill at the cursor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
    /// Short message for the user.
    pub message: String,
    /// Per-stage timings.
    pub stages: Vec<StageTiming>,
    /// Total wall time in milliseconds.
    pub total_ms: f64,
    /// Time from request start to the first tool call being sent.
    pub first_action_ms: Option<f64>,
    /// Whether the planner was asked again after a failure.
    pub replanned: bool,
    /// Planner details when it was used.
    pub planner: Option<PlannerInfo>,
    /// Machine context details; `None` when `context.machine` is off.
    pub context: Option<ContextInfo>,
    /// Screen perception details; `None` when it did nothing for this request.
    pub perception: Option<PerceptionInfo>,
    /// Long-horizon history details; `None` when `history.enabled` is off.
    pub history: Option<HistoryInfo>,
    /// App skill details; `None` when no skill ran.
    pub skill: Option<SkillInfo>,
    /// Resolutions of `screen:` refs, one per ref, in call order.
    pub pointer: Vec<PointerResolution>,
    /// Attention view decisions; `None` when it did nothing for this request.
    pub attention: Option<AttentionInfo>,
    /// What the per-action guards decided in words ("Dark mode is already on, so I left it.").
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guards: Vec<String>,
    /// What each look after a step found: what is there, what is left, the next step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub looks: Vec<String>,
    /// The log block of a multi-step task: one line per step with its action, check and evidence.
    pub task: Option<String>,
}

impl RequestReport {
    pub(crate) fn new(trace_id: String, transcript: String) -> Self {
        Self {
            trace_id,
            transcript,
            route: Route::Error,
            rules: Vec::new(),
            resolutions: Vec::new(),
            web_search: None,
            calls: Vec::new(),
            refusals: Vec::new(),
            floor: Vec::new(),
            reply: None,
            ask: None,
            message: String::new(),
            stages: Vec::new(),
            total_ms: 0.0,
            first_action_ms: None,
            replanned: false,
            planner: None,
            context: None,
            perception: None,
            history: None,
            skill: None,
            pointer: Vec::new(),
            attention: None,
            guards: Vec::new(),
            looks: Vec::new(),
            task: None,
        }
    }

    /// Whether every executed call succeeded and nothing was refused.
    pub fn succeeded(&self) -> bool {
        matches!(
            self.route,
            Route::Fast | Route::Planner | Route::Screen | Route::Skill
        ) && self.refusals.is_empty()
            && self.calls.iter().all(|c| c.ok == Some(true))
    }

    /// Whether it went through in the end, also when a first try failed ("tab 9 does not exist" and
    /// then the right tab).
    pub fn went_through(&self) -> bool {
        matches!(
            self.route,
            Route::Fast | Route::Planner | Route::Screen | Route::Skill
        ) && self.refusals.is_empty()
            && self.calls.last().is_some_and(|c| c.ok == Some(true))
    }

    /// Human-readable multi-line rendering with the timing breakdown.
    pub fn render(&self) -> String {
        let mut out = String::new();
        let route = match self.route {
            Route::Fast => format!("fast path ({})", self.rules.join(", ")),
            Route::Planner => "planner".to_string(),
            Route::Screen => "screen target".to_string(),
            Route::Skill => "app skill".to_string(),
            Route::Reply => "planner reply".to_string(),
            Route::Ignored if self.rules.iter().any(|r| r.starts_with("cancelled")) => {
                "ignored (cancelled)".to_string()
            }
            Route::Ignored if self.rules.iter().any(|r| r == "empty_input") => {
                "ignored (empty input)".to_string()
            }
            Route::Ignored => "ignored (nothing to run)".to_string(),
            Route::Refused => "refused".to_string(),
            Route::Cancelled => "cancelled".to_string(),
            Route::Error => "error".to_string(),
        };
        out.push_str(&format!("route: {route}\n"));
        if let Some(t) = &self.task {
            for l in t.lines() {
                out.push_str(&format!("  {l}\n"));
            }
        }
        for c in &self.calls {
            let status = match c.ok {
                Some(true) => "ok",
                Some(false) => "failed",
                None => "no result",
            };
            out.push_str(&format!(
                "  {} {}  {}{}  {}  ({:.1} ms){}\n",
                c.tool,
                c.args,
                status,
                if c.dry_run { " (dry run)" } else { "" },
                c.summary,
                c.ms,
                c.input_route
                    .as_ref()
                    .map(|r| format!("  input_route={}", r.describe()))
                    .unwrap_or_default()
            ));
        }
        for p in &self.pointer {
            out.push_str(&format!(
                "  pointer {} {} {:?} via {} {:?}  ({:.1} ms){}{}{}\n",
                p.tool,
                p.role,
                p.point,
                p.source,
                p.reference,
                p.ms,
                p.check
                    .as_ref()
                    .map(|c| format!(" check={c}"))
                    .unwrap_or_default(),
                p.distance.map(|d| format!(" d={d:.3}")).unwrap_or_default(),
                if p.verify_ms > 0.0 {
                    format!(" verify={:.0}ms", p.verify_ms)
                } else {
                    String::new()
                }
            ));
        }
        for r in &self.refusals {
            out.push_str(&format!("  refused: {r}\n"));
        }
        for e in &self.floor {
            out.push_str(&format!(
                "  floor {:?} {} [{}] {}\n",
                e.action, e.tool, e.code, e.detail
            ));
        }
        if let Some(p) = &self.planner {
            out.push_str(&format!(
                "planner: {} request(s){}{}, ttft {}, model {:.0} ms, validation {} us, tokens {}+{}\n",
                p.attempts,
                if p.repaired { ", repaired" } else { "" },
                if p.http_retries > 0 {
                    format!(", {} http retr{}", p.http_retries, if p.http_retries == 1 { "y" } else { "ies" })
                } else {
                    String::new()
                },
                p.ttft_ms.map_or("n/a".to_string(), |t| format!("{t:.0} ms")),
                p.llm_ms,
                p.validate_us,
                p.prompt_tokens,
                p.completion_tokens
            ));
        }
        if let Some(c) = &self.context {
            out.push_str(&format!(
                "context: {} tokens, sections [{}], {} reference(s), {:.1} ms, {} read(s)\n",
                c.tokens,
                c.sections.join(", "),
                c.refs,
                c.build_ms,
                c.reads
            ));
        }
        out.push_str(&format!("{}\n", self.message));
        out.push_str(&format!("timing (trace {}):\n", self.trace_id));
        let width = self
            .stages
            .iter()
            .map(|s| s.stage.len())
            .max()
            .unwrap_or(5)
            .max(5);
        for s in &self.stages {
            out.push_str(&format!("  {:<width$}  {:>9.2} ms\n", s.stage, s.millis()));
        }
        if let Some(f) = self.first_action_ms {
            out.push_str(&format!("  {:<width$}  {:>9.2} ms\n", "first action", f));
        }
        out.push_str(&format!(
            "  {:<width$}  {:>9.2} ms\n",
            "total", self.total_ms
        ));
        out
    }
}

#[cfg(test)]
mod snap_tests {
    use super::*;
    use nf_core_types::ToolOutcome;
    use serde_json::json;

    fn outcome(fields: Value) -> ToolOutcome {
        let mut o = ToolOutcome::success("Clicked");
        for (k, v) in fields.as_object().unwrap() {
            o.data.insert(k.clone(), v.clone());
        }
        o
    }

    #[test]
    fn a_moved_click_reports_from_to_and_role() {
        let o = outcome(
            json!({"x": 150, "y": 120, "snap": "nearest", "snap_from_x": 97,
            "snap_from_y": 120, "snap_role": "AXButton", "snap_moved": 53.0}),
        );
        let s = SnapInfo::from_outcome(&o).unwrap();
        assert_eq!(s.reason, "nearest");
        assert_eq!((s.from, s.to), (Some((97, 120)), Some((150, 120))));
        assert_eq!(s.role.as_deref(), Some("AXButton"));
    }

    #[test]
    fn a_kept_click_reports_only_the_reason() {
        let o = outcome(json!({"x": 10, "y": 20, "snap": "tooFar"}));
        let s = SnapInfo::from_outcome(&o).unwrap();
        assert_eq!((s.reason.as_str(), s.from, s.role), ("tooFar", None, None));
        assert_eq!(s.to, Some((10, 20)));
    }

    #[test]
    fn no_snap_field_means_no_info() {
        assert!(SnapInfo::from_outcome(&outcome(json!({"x": 1, "y": 2}))).is_none());
    }
}

#[cfg(test)]
mod input_route_tests {
    use super::*;
    use nf_core_types::ToolOutcome;
    use serde_json::json;

    fn outcome(fields: Value) -> ToolOutcome {
        let mut o = ToolOutcome::success("Clicked");
        for (k, v) in fields.as_object().unwrap() {
            o.data.insert(k.clone(), v.clone());
        }
        o
    }

    #[test]
    fn reads_the_route_and_why() {
        let o = outcome(json!({"input_route": "pid", "input_route_reason": "pid_ok",
            "input_route_app": "Notes"}));
        let r = InputRouteInfo::from_outcome(&o).unwrap();
        assert_eq!(r.route, "pid");
        assert_eq!(r.describe(), "pid (pid_ok, Notes)");
        assert!(!r.pointer_restored);
    }

    #[test]
    fn a_hid_action_says_the_pointer_was_put_back() {
        let o = outcome(
            json!({"input_route": "hid", "input_route_reason": "canvas_app",
            "pointer_restored_x": 5, "pointer_restored_y": 6, "user_was_moving": true}),
        );
        let r = InputRouteInfo::from_outcome(&o).unwrap();
        assert_eq!(
            r.describe(),
            "hid (canvas_app, pointer restored, user was moving the mouse)"
        );
    }

    #[test]
    fn no_field_means_no_info_and_a_bare_route_prints_alone() {
        assert!(InputRouteInfo::from_outcome(&outcome(json!({"x": 1}))).is_none());
        let r = InputRouteInfo::from_outcome(&outcome(json!({"input_route": "ax"}))).unwrap();
        assert_eq!(r.describe(), "ax");
    }
}
