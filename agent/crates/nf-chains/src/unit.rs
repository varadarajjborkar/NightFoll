//! One unit action: run it, check it, recover once from a modal, retry at most twice.
//!
//! A unit action is one tool call with the postconditions that prove it did what it was for.
//! It never reports success on a screen that did not change, and never on a screen it could not
//! read ([`Outcome::Unknown`]). Recovery is bounded: one allow-listed dismissal of an unpredicted
//! dialog, at most [`MAX_RETRIES`] retries, and only when the action left no trace (the screen is
//! unchanged) or is idempotent.

use crate::observe::{Modal, Observation, Probe, ToolRunner, Want};
use crate::post::{check, combine, dismiss_button, Check, Post, Verdict};
use async_trait::async_trait;
use nf_core_types::{ToolCall, ToolOutcome};
use serde_json::{json, Value};

/// Most retries of one unit.
pub const MAX_RETRIES: u8 = 2;

/// The kind of a unit action, for reporting and for retry rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnitKind {
    /// Open an app.
    OpenApp,
    /// Bring an app forward.
    FocusApp,
    /// Quit an app.
    QuitApp,
    /// Bring a window forward.
    FocusWindow,
    /// Close, minimise or maximise a window.
    WindowOp,
    /// Click an element.
    Click,
    /// Type text.
    TypeText,
    /// Press a key chord.
    PressKey,
    /// Scroll.
    Scroll,
    /// Open a web address.
    OpenUrl,
    /// Open, switch or close a browser tab.
    TabOp,
    /// Send a message (press send in a chat).
    SendMessage,
    /// Like or unlike.
    Like,
    /// Media key, volume, brightness, toggles: no screen fact to read.
    SystemSetting,
}

impl UnitKind {
    /// Stable name for tables.
    pub fn name(self) -> &'static str {
        match self {
            UnitKind::OpenApp => "open_app",
            UnitKind::FocusApp => "focus_app",
            UnitKind::QuitApp => "quit_app",
            UnitKind::FocusWindow => "focus_window",
            UnitKind::WindowOp => "window_op",
            UnitKind::Click => "click",
            UnitKind::TypeText => "type_text",
            UnitKind::PressKey => "press_key",
            UnitKind::Scroll => "scroll",
            UnitKind::OpenUrl => "open_url",
            UnitKind::TabOp => "tab_op",
            UnitKind::SendMessage => "send_message",
            UnitKind::Like => "like",
            UnitKind::SystemSetting => "system_setting",
        }
    }

    /// Every kind, in table order.
    pub const ALL: [UnitKind; 14] = [
        UnitKind::OpenApp,
        UnitKind::FocusApp,
        UnitKind::QuitApp,
        UnitKind::FocusWindow,
        UnitKind::WindowOp,
        UnitKind::Click,
        UnitKind::TypeText,
        UnitKind::PressKey,
        UnitKind::Scroll,
        UnitKind::OpenUrl,
        UnitKind::TabOp,
        UnitKind::SendMessage,
        UnitKind::Like,
        UnitKind::SystemSetting,
    ];

    /// Parse a table name.
    pub fn parse(s: &str) -> Option<UnitKind> {
        UnitKind::ALL.into_iter().find(|k| k.name() == s)
    }

    /// Running it twice leaves the same state as running it once.
    pub fn idempotent(self) -> bool {
        matches!(
            self,
            UnitKind::OpenApp | UnitKind::FocusApp | UnitKind::FocusWindow
        )
    }

    /// Kinds that never retry: a second run could double a message or a toggle.
    pub fn never_retry(self) -> bool {
        matches!(
            self,
            UnitKind::SendMessage | UnitKind::Like | UnitKind::TypeText
        )
    }

    /// The kind of a tool call.
    pub fn of(call: &ToolCall) -> UnitKind {
        match call.name.as_str() {
            "app_open" => UnitKind::OpenApp,
            "app_focus" => UnitKind::FocusApp,
            "app_quit" => UnitKind::QuitApp,
            "window_focus" => UnitKind::FocusWindow,
            "window_close" | "window_minimize" | "window_maximize" => UnitKind::WindowOp,
            "ui_click" => UnitKind::Click,
            "ui_type" => UnitKind::TypeText,
            "ui_key" => UnitKind::PressKey,
            "ui_scroll" => UnitKind::Scroll,
            "browser_open_url" => UnitKind::OpenUrl,
            "browser_tab_new" | "browser_tab_close" | "browser_tab_switch" => UnitKind::TabOp,
            _ => UnitKind::SystemSetting,
        }
    }
}

/// One verified action.
#[derive(Debug, Clone)]
pub struct UnitAction {
    /// Its kind.
    pub kind: UnitKind,
    /// The calls, run in order (almost always one).
    pub calls: Vec<ToolCall>,
    /// What must hold afterwards. Empty with `trust_tool`: the tool's own report is the evidence.
    pub posts: Vec<Post>,
    /// The action must change the screen; an unchanged screen is a failure.
    pub expects_change: bool,
    /// The tool's own report is enough (no screen fact exists), marked as `Reported`.
    pub trust_tool: bool,
    /// Visible label of the control a click presses, for the risk table.
    pub label: Option<String>,
    /// What to read before and after.
    pub want: Want,
    /// Read-only getters to call before and after (settings with a getter).
    pub reads: Vec<ToolCall>,
    /// Short phrase for status lines ("open Safari").
    pub say: String,
}

/// The words of a search-engine jump ("https://duckduckgo.com/?q=%5Canthropic", the backslash
/// goes to the first result): the site that is meant, as said.
pub fn jump_target(url: &str) -> Option<String> {
    let (host, query) = url.split_once("://").map_or(url, |x| x.1).split_once('?')?;
    if !host.contains("duckduckgo.") {
        return None;
    }
    let q = query.split('&').find_map(|p| p.strip_prefix("q="))?;
    let rest = q
        .strip_prefix("%5C")
        .or_else(|| q.strip_prefix("%5c"))
        .or_else(|| q.strip_prefix('\\'))?;
    Some(rest.replace('+', " "))
}

fn host_of(url: &str) -> String {
    let u = url.trim();
    let u = u.split("://").nth(1).unwrap_or(u);
    let host_path = u.trim_start_matches("www.");
    let end = host_path.find(['?', '#']).unwrap_or(host_path.len());
    host_path[..end].trim_end_matches('/').to_string()
}

/// The getter and the postcondition that prove a settings tool did what it was asked, for the
/// settings that have a getter. `None` for the rest (media keys): only the tool's report exists.
fn setting_check(tool: &str, a: &Value) -> Option<(ToolCall, Post)> {
    let reading = |getter: &str, args: Value, key: &str, want: Value, tol: f64| {
        (
            ToolCall::new(getter, args),
            Post::Reading {
                tool: getter.into(),
                key: key.into(),
                want,
                tol,
            },
        )
    };
    let moved = |getter: &str, key: &str, delta: i64| {
        (
            ToolCall::new(getter, json!({})),
            Post::ReadingMoved {
                tool: getter.into(),
                key: key.into(),
                up: delta > 0,
            },
        )
    };
    match tool {
        "audio_set_volume" => Some(reading(
            "audio_get_volume",
            json!({}),
            "volume",
            json!(a.get("percent")?.as_i64()?),
            2.0,
        )),
        "audio_mute" => Some(reading(
            "audio_get_volume",
            json!({}),
            "muted",
            json!(a.get("muted")?.as_bool()?),
            0.0,
        )),
        "audio_change_volume" => {
            let d = a.get("delta")?.as_i64().filter(|d| *d != 0)?;
            Some(moved("audio_get_volume", "volume", d))
        }
        "display_set_brightness" => Some(reading(
            "display_get_brightness",
            json!({}),
            "brightness",
            json!(a.get("percent")?.as_i64()?),
            3.0,
        )),
        "display_change_brightness" => {
            let d = a.get("delta")?.as_i64().filter(|d| *d != 0)?;
            Some(moved("display_get_brightness", "brightness", d))
        }
        "display_set_dark_mode" => Some(reading(
            "display_get_dark_mode",
            json!({}),
            "dark_mode",
            json!(a.get("enabled")?.as_bool()?),
            0.0,
        )),
        "system_toggle" => Some(reading(
            "system_get_toggle",
            json!({ "feature": a.get("feature")?.as_str()? }),
            "enabled",
            json!(a.get("enabled")?.as_bool()?),
            0.0,
        )),
        _ => None,
    }
}

impl UnitAction {
    /// The unit for one tool call, with the postconditions its kind implies.
    pub fn from_call(call: ToolCall) -> UnitAction {
        let kind = UnitKind::of(&call);
        let s = |k: &str| {
            call.arguments
                .get(k)
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        let mut posts: Vec<Post> = Vec::new();
        let mut expects_change = false;
        let mut trust_tool = false;
        let mut reads: Vec<ToolCall> = Vec::new();
        let mut want = Want {
            tree: false,
            tabs: false,
        };
        let say;
        match call.name.as_str() {
            "app_open" | "app_focus" => {
                let app = s("app").unwrap_or_default();
                say = format!(
                    "{} {app}",
                    if call.name == "app_open" {
                        "open"
                    } else {
                        "switch to"
                    }
                );
                posts.push(Post::FrontIs(app));
            }
            "app_quit" => {
                let app = s("app").unwrap_or_default();
                say = format!("quit {app}");
                posts.push(Post::AppGone(app));
            }
            "window_focus" => {
                let app = s("app").unwrap_or_default();
                say = format!("bring up a window of {app}");
                posts.push(Post::FrontIs(app));
                if let Some(t) = s("title").filter(|t| !t.is_empty()) {
                    posts.push(Post::WindowTitleHas(t));
                }
            }
            "window_close" | "window_minimize" | "window_maximize" => {
                say = call.name.replace("window_", "").replace('_', " ") + " the window";
                if s("app").is_some_and(|a| !a.is_empty()) {
                    // A window of a named app may stand behind the one in front, and then nothing
                    // in front changes: the tool reads the window back itself.
                    trust_tool = true;
                } else {
                    want.tree = true;
                    expects_change = true;
                    // The window set or its frame changes; content that merely moved is no
                    // evidence.
                    posts.push(Post::StateChanged);
                }
            }
            "ui_click" => {
                say = "click".into();
                want.tree = true;
                expects_change = true;
                posts.push(Post::ClickEffect(s("ref")));
            }
            "ui_type" => {
                let text = s("text").unwrap_or_default();
                say = "type the text".into();
                want.tree = true;
                posts.push(Post::FieldHolds(text));
            }
            "ui_key" => {
                let chord = s("chord")
                    .unwrap_or_default()
                    .to_lowercase()
                    .replace(' ', "");
                say = format!("press {chord}");
                want.tree = true;
                want.tabs = true;
                match chord.as_str() {
                    "cmd+t" | "ctrl+t" => posts.push(Post::TabDelta(1)),
                    "cmd+w" | "ctrl+w" => {
                        posts.push(Post::AnyOf(vec![Post::TabDelta(-1), Post::StateChanged]));
                    }
                    _ => posts.push(Post::StateChanged),
                }
                expects_change = true;
            }
            "ui_scroll" => {
                say = "scroll".into();
                want.tree = true;
                expects_change = true;
                posts.push(Post::ContentScrolled);
            }
            "browser_open_url" => {
                let url = s("url").unwrap_or_default();
                want.tabs = true;
                if let Some(site) = jump_target(&url) {
                    // a "first result" jump lands on a site the address does not name: the
                    // page must have changed, and the step that asked judges where it landed
                    say = format!("open {site}");
                    posts.push(Post::ScreenChanged);
                    expects_change = true;
                } else {
                    say = format!("open {}", host_of(&url));
                    posts.push(Post::UrlOrNewTab(host_of(&url)));
                }
            }
            "browser_tab_new" => {
                say = "open a new tab".into();
                want.tabs = true;
                posts.push(Post::TabDelta(1));
            }
            "browser_tab_close" => {
                say = "close the tab".into();
                want.tabs = true;
                posts.push(Post::TabDelta(-1));
            }
            "browser_tab_switch" => {
                say = "switch tab".into();
                want.tabs = true;
                match call.arguments.get("index").and_then(Value::as_u64) {
                    Some(i) if i > 0 => posts.push(Post::ActiveTabIs(i as usize)),
                    _ => posts.push(Post::ActiveTabChanged),
                }
            }
            n => {
                say = n.replace('_', " ");
                match setting_check(n, &call.arguments) {
                    Some((getter, post)) => {
                        reads.push(getter);
                        posts.push(post);
                    }
                    None => trust_tool = true,
                }
            }
        }
        UnitAction {
            kind,
            calls: vec![call],
            posts,
            expects_change,
            trust_tool,
            label: None,
            want,
            reads,
            say,
        }
    }

    /// Add a postcondition.
    pub fn with(mut self, p: Post) -> Self {
        self.posts.push(p);
        self
    }

    /// Set the kind (a `ui_key` return in a chat is a send).
    pub fn of_kind(mut self, k: UnitKind) -> Self {
        self.kind = k;
        self
    }

    /// Set the control label for the risk table.
    pub fn labelled(mut self, l: impl Into<String>) -> Self {
        self.label = Some(l.into());
        self
    }

    /// A send: pressing the send control with the draft in the field. Passes when the field
    /// emptied and the text shows in the conversation.
    pub fn send(call: ToolCall, text: &str) -> UnitAction {
        let mut u = UnitAction::from_call(call).of_kind(UnitKind::SendMessage);
        u.posts = vec![Post::FieldEmpty, Post::ElementHas(text.to_string())];
        u.want.tree = true;
        u.expects_change = true;
        u.say = "send the message".into();
        u
    }

    /// A like: passes when the control shows the liked state.
    pub fn like(call: ToolCall, liked: bool) -> UnitAction {
        let mut u = UnitAction::from_call(call).of_kind(UnitKind::Like);
        u.posts = vec![Post::Liked(liked)];
        u.want.tree = true;
        u.expects_change = true;
        u.say = if liked {
            "like it".into()
        } else {
            "unlike it".into()
        };
        u
    }
}

/// How firm the evidence for a finished unit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Evidence {
    /// Read back from the screen.
    Observed,
    /// Only the tool said so (settings with no screen fact).
    Reported,
}

/// How a unit ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Done, with the evidence.
    Done(Evidence),
    /// The screen shows it did not work.
    Blocked(String),
    /// Could not be read, so nobody knows. Never counted as success.
    Unknown(String),
    /// An unexpected dialog the recovery may not touch.
    HandBack(String),
    /// The user said no to the confirmation.
    Declined,
}

impl Outcome {
    /// Whether the unit counts as done.
    pub fn is_done(&self) -> bool {
        matches!(self, Outcome::Done(_))
    }
}

/// The end state of one unit.
#[derive(Debug, Clone)]
pub struct UnitResult {
    /// How it ended.
    pub outcome: Outcome,
    /// Runs of the action (1 means no retry).
    pub attempts: u8,
    /// The dialog the recovery dismissed, if any.
    pub recovered: Option<String>,
    /// The checks of the last attempt.
    pub checks: Vec<Check>,
    /// Signature of the screen before the first attempt (for loop detection).
    pub sig: String,
}

/// Asks the user a yes or no question (the agent wires its confirmer in).
#[async_trait]
pub trait Asker: Send + Sync {
    /// Ask; `true` for yes.
    async fn ask(&self, question: &str) -> bool;
}

/// An asker that always answers the same (tests).
pub struct FixedAsker(pub bool);

#[async_trait]
impl Asker for FixedAsker {
    async fn ask(&self, _q: &str) -> bool {
        self.0
    }
}

/// Settings of one run.
#[derive(Debug, Clone)]
pub struct RunCfg {
    /// Wait after an action before reading, in ms.
    pub settle_ms: u64,
    /// What the user said, for the risk table's waiver.
    pub request: String,
}

impl Default for RunCfg {
    fn default() -> Self {
        Self {
            settle_ms: 250,
            request: String::new(),
        }
    }
}

async fn run_calls<R: ToolRunner + ?Sized>(
    r: &R,
    u: &UnitAction,
) -> Result<Vec<ToolOutcome>, String> {
    let mut outs = Vec::new();
    for c in &u.calls {
        let o = r.run(c).await;
        if !o.ok {
            return Err(o.error.map_or(o.summary, |e| e.message));
        }
        outs.push(o);
    }
    Ok(outs)
}

fn unpredicted(u: &UnitAction, before: &Observation, after: &Observation) -> Option<Modal> {
    if u.posts.iter().any(|p| matches!(p, Post::SheetAppeared)) {
        return None;
    }
    let (b, a) = (before.modals()?, after.modals()?);
    a.into_iter()
        .find(|m| !b.iter().any(|x| x.title == m.title && x.role == m.role))
}

/// Judge a step that already ran: the unit's postconditions against the state before and after
/// it. Used by hosts that run their own steps and only want the verdict.
pub fn judge(unit: &UnitAction, before: &Observation, after: &Observation) -> Verdict {
    if let Some(m) = unpredicted(unit, before, after) {
        return Verdict::Blocked(format!("a dialog came up: {}", m.title));
    }
    let mut checks: Vec<Check> = unit.posts.iter().map(|p| check(p, before, after)).collect();
    if unit.expects_change && before.same_as(after) == Some(true) {
        checks.push(Check::Fail("nothing on screen changed".into()));
    }
    if checks.is_empty() && unit.trust_tool {
        return Verdict::Verified(vec!["the tool reported success".into()]);
    }
    combine(checks)
}

/// Run one unit with checks, bounded recovery and bounded retries.
pub async fn run_unit<R: ToolRunner + ?Sized>(
    runner: &R,
    asker: &dyn Asker,
    unit: &UnitAction,
    cfg: &RunCfg,
) -> UnitResult {
    // The risk table first: a confirm-tier call asks, whatever the planner thought.
    for c in &unit.calls {
        if let Some(why) = crate::risk::needs_confirm(c, unit.label.as_deref(), &cfg.request) {
            let q = format!("{}. Should I {}?", why_to_question(&why), unit.say);
            if !asker.ask(&q).await {
                return UnitResult {
                    outcome: Outcome::Declined,
                    attempts: 0,
                    recovered: None,
                    checks: vec![],
                    sig: String::new(),
                };
            }
        }
    }
    let probe = Probe::new(runner);
    // The tree is always read: dialogs and "did anything change" both need it.
    let want = Want {
        tree: true,
        tabs: unit.want.tabs,
    };
    let max = if unit.kind.never_retry() {
        0
    } else {
        MAX_RETRIES
    };
    let mut attempts = 0u8;
    let mut recovered: Option<String> = None;
    let mut recovery_used = false;
    let mut sig = String::new();
    loop {
        let before = probe.observe_with(want, &unit.reads).await;
        if sig.is_empty() {
            sig = format!("{before:?}");
        }
        attempts += 1;
        if let Err(msg) = run_calls(runner, unit).await {
            return UnitResult {
                outcome: Outcome::Blocked(msg),
                attempts,
                recovered,
                checks: vec![],
                sig: sig.clone(),
            };
        }
        runner.settle(cfg.settle_ms).await;
        let mut after = probe
            .observe_with(
                Want {
                    tree: true,
                    tabs: want.tabs,
                },
                &unit.reads,
            )
            .await;
        // An unpredicted dialog: dismiss it once if that is safe, else hand back.
        if let Some(m) = unpredicted(unit, &before, &after) {
            if recovery_used {
                return UnitResult {
                    outcome: Outcome::HandBack(format!("a dialog came up: {}", m.title)),
                    attempts,
                    recovered,
                    checks: vec![],
                    sig: sig.clone(),
                };
            }
            match dismiss_button(&m) {
                Some(r) => {
                    recovery_used = true;
                    let _ = runner
                        .run(&ToolCall::new("ui_click", json!({ "ref": r })))
                        .await;
                    runner.settle(cfg.settle_ms).await;
                    recovered = Some(m.title.clone());
                    after = probe
                        .observe_with(
                            Want {
                                tree: true,
                                tabs: want.tabs,
                            },
                            &unit.reads,
                        )
                        .await;
                    if after
                        .modals()
                        .is_some_and(|v| v.iter().any(|x| x.title == m.title))
                    {
                        return UnitResult {
                            outcome: Outcome::HandBack(format!("a dialog stays open: {}", m.title)),
                            attempts,
                            recovered,
                            checks: vec![],
                            sig: sig.clone(),
                        };
                    }
                    if attempts <= max {
                        // The dismissed dialog may have swallowed the action: run it again.
                        continue;
                    }
                    return UnitResult {
                        outcome: Outcome::Blocked(format!("a dialog came up: {}", m.title)),
                        attempts,
                        recovered,
                        checks: vec![],
                        sig: sig.clone(),
                    };
                }
                None => {
                    return UnitResult {
                        outcome: Outcome::HandBack(format!("a dialog came up: {}", m.title)),
                        attempts,
                        recovered,
                        checks: vec![],
                        sig: sig.clone(),
                    };
                }
            }
        }
        let mut checks: Vec<Check> = unit
            .posts
            .iter()
            .map(|p| check(p, &before, &after))
            .collect();
        let unchanged = before.same_as(&after) == Some(true);
        if unit.expects_change && unchanged {
            checks.push(Check::Fail("nothing on screen changed".into()));
        }
        if unit.posts.is_empty() && unit.trust_tool {
            return UnitResult {
                outcome: Outcome::Done(Evidence::Reported),
                attempts,
                recovered,
                checks,
                sig: sig.clone(),
            };
        }
        match combine(checks.clone()) {
            Verdict::Verified(_) => {
                return UnitResult {
                    outcome: Outcome::Done(Evidence::Observed),
                    attempts,
                    recovered,
                    checks,
                    sig: sig.clone(),
                };
            }
            Verdict::Unknown(w) => {
                return UnitResult {
                    outcome: Outcome::Unknown(w),
                    attempts,
                    recovered,
                    checks,
                    sig: sig.clone(),
                };
            }
            Verdict::Blocked(w) => {
                let may = attempts <= max && (unchanged || unit.kind.idempotent());
                if may {
                    continue;
                }
                return UnitResult {
                    outcome: Outcome::Blocked(w),
                    attempts,
                    recovered,
                    checks,
                    sig: sig.clone(),
                };
            }
        }
    }
}

fn why_to_question(why: &str) -> String {
    let mut c = why.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{Behavior, Sim};

    fn go(sim: &Sim, u: &UnitAction) -> UnitResult {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        rt.block_on(run_unit(sim, &FixedAsker(true), u, &RunCfg::default()))
    }

    #[test]
    fn open_app_passes_only_when_it_is_in_front() {
        let sim = Sim::new(Behavior::Works);
        let u = UnitAction::from_call(ToolCall::new("app_open", json!({"app":"Notes"})));
        let r = go(&sim, &u);
        assert_eq!(r.outcome, Outcome::Done(Evidence::Observed));
        assert_eq!(r.attempts, 1);
    }

    #[test]
    fn a_no_op_is_blocked_after_two_retries() {
        let sim = Sim::new(Behavior::NoEffect);
        let u = UnitAction::from_call(ToolCall::new("app_focus", json!({"app":"Notes"})));
        let r = go(&sim, &u);
        assert!(matches!(r.outcome, Outcome::Blocked(_)), "{:?}", r.outcome);
        assert_eq!(r.attempts, 3);
    }

    #[test]
    fn unreadable_screen_is_unknown_never_done() {
        let sim = Sim::new(Behavior::Unreadable);
        let u = UnitAction::from_call(ToolCall::new("app_focus", json!({"app":"Notes"})));
        assert!(matches!(go(&sim, &u).outcome, Outcome::Unknown(_)));
    }

    #[test]
    fn a_safe_dialog_is_dismissed_once_then_the_action_reruns() {
        let sim = Sim::new(Behavior::ModalFirst {
            title: "Turn on notifications?".into(),
            buttons: vec!["Allow".into(), "Not Now".into()],
        });
        let u = UnitAction::from_call(ToolCall::new("app_focus", json!({"app":"Notes"})));
        let r = go(&sim, &u);
        assert_eq!(r.outcome, Outcome::Done(Evidence::Observed), "{:?}", r);
        assert_eq!(r.recovered.as_deref(), Some("Turn on notifications?"));
    }

    #[test]
    fn a_dialog_with_no_safe_button_is_handed_back() {
        let sim = Sim::new(Behavior::ModalFirst {
            title: "Replace the file?".into(),
            buttons: vec!["Replace".into(), "Stop".into()],
        });
        let u = UnitAction::from_call(ToolCall::new("app_focus", json!({"app":"Notes"})));
        assert!(matches!(go(&sim, &u).outcome, Outcome::HandBack(_)));
    }

    #[test]
    fn a_send_is_never_retried() {
        let sim = Sim::new(Behavior::NoEffect);
        let u = UnitAction::send(ToolCall::new("ui_key", json!({"chord":"return"})), "hi");
        let r = go(&sim, &u);
        assert_eq!(r.attempts, 1);
        assert!(!r.outcome.is_done());
    }

    #[test]
    fn a_declined_confirmation_runs_nothing() {
        let sim = Sim::new(Behavior::Works);
        let u = UnitAction::from_call(ToolCall::new("app_quit", json!({"app":"Notes"})));
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let r = rt.block_on(run_unit(&sim, &FixedAsker(false), &u, &RunCfg::default()));
        assert_eq!(r.outcome, Outcome::Declined);
        assert!(sim.log().is_empty() || !sim.log().iter().any(|c| c == "app_quit"));
    }
}
