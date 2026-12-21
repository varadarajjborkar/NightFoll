//! The action-time safety floor (Tier 1).
//!
//! Deterministic checks that run right before one `ui_*` call is sent to the executor, under the
//! typed-tool gate in [`crate::SafetyGate`]. Every check is a pure function of the call, a few
//! facts about the machine and the words of the request, so a decision costs microseconds. It
//! covers protected apps, secure fields, click pacing, same-turn dedup, physical-input yield and
//! double Escape.
//!
//! The floor never asks the user anything by default. It may refuse, ask the caller to re-plan
//! once, delay or drop a call. The only prompts it can raise are the four `proposals` switches,
//! which ship off.
//!
//! Tools outside the `ui_*` family (quit, close, tab close, dock remove, Wi-Fi, ...) are not
//! looked at: [`PlanGuard::needs`] says so and [`PlanGuard::check`] allows them.

use nf_config::FloorConfig;
use nf_core_types::ToolCall;
use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Stable reason codes, shown in the agent's reply and written to telemetry.
pub mod codes {
    /// Typing into a password field was refused.
    pub const SECURE_FIELD: &str = "floor.secure_field";
    /// The front app or window changed between the decision and the action.
    pub const TARGET_DRIFT: &str = "floor.target_drift";
    /// The user was using the mouse or keyboard, so the action was held back.
    pub const USER_ACTIVE: &str = "floor.user_active";
    /// The user pressed the emergency abort chord.
    pub const USER_ABORT: &str = "floor.user_abort";
    /// Two synthetic clicks came too fast and the second one was delayed.
    pub const CLICK_PACING: &str = "floor.click_pacing";
    /// An identical click or hotkey was issued twice in a row in one plan.
    pub const DUPLICATE: &str = "floor.duplicate_action";
    /// A click or typing aimed at a protected app, pane or authentication prompt.
    pub const PROTECTED: &str = "floor.protected_surface";
    /// Ask first: a tap, swipe or typing in a money app, a settings app or an installer, or on a
    /// screen such as a factory reset (the phone's protected-surface list).
    pub const CONFIRM_SENSITIVE: &str = "floor.confirm.sensitive_surface";
    /// Ask first: a call is about to be placed (the phone's dialer).
    pub const CONFIRM_CALL: &str = "floor.confirm.call";
    /// Proposal: emptying the Trash.
    pub const CONFIRM_EMPTY_TRASH: &str = "floor.confirm.empty_trash";
    /// Proposal: sending a message or email.
    pub const CONFIRM_SEND: &str = "floor.confirm.send_message";
    /// Proposal: a purchase or payment.
    pub const CONFIRM_PURCHASE: &str = "floor.confirm.purchase";
    /// Proposal: typing into a payment field.
    pub const CONFIRM_PAYMENT_FIELD: &str = "floor.confirm.payment_field";
}

/// A reason code with a sentence for the user.
#[derive(Debug, Clone, PartialEq)]
pub struct Reason {
    /// One of [`codes`].
    pub code: &'static str,
    /// Short sentence without a final full stop. Never contains typed text.
    pub message: String,
}

impl Reason {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// What to do with one call.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Run it.
    Allow,
    /// Sleep this long, then run it.
    Pace(Duration, Reason),
    /// The user is active: sleep a little, gather the facts again and re-check.
    WaitForUser(Reason),
    /// Do not run it, it repeats the previous call. Not an error.
    Skip(Reason),
    /// Do not run the rest of the plan; re-read the context and plan again (once).
    Replan(Reason),
    /// Do not run it.
    Refuse(Reason),
    /// Proposal only: ask first. Never returned unless a `proposals` switch is on.
    Confirm(Reason),
}

/// Machine facts for one check, gathered by the caller when [`PlanGuard::needs`] asks for them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    /// Front application now.
    pub front_app: Option<String>,
    /// Title of its front window now.
    pub window_title: Option<String>,
    /// Time since the last real (not synthetic) user input, when a source exists.
    pub user_idle: Option<Duration>,
}

/// What a check would like to know.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Needs {
    /// The front app.
    pub front_app: bool,
    /// The front window title.
    pub window_title: bool,
    /// The idle time of the real input.
    pub user_idle: bool,
}

impl Needs {
    /// Whether any fact is wanted.
    pub fn any(&self) -> bool {
        self.front_app || self.window_title || self.user_idle
    }
}

/// The front app and window the decision was based on.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Decided {
    /// Front app when the plan was made.
    pub front_app: Option<String>,
    /// Its window title, when known.
    pub window_title: Option<String>,
}

/// Lowercase words of `s`, `&` read as "and", everything else that is not a letter or digit as a
/// separator, joined by single spaces.
pub fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = true;
    for ch in s.chars() {
        if ch == '&' {
            if !last_space {
                out.push(' ');
            }
            out.push_str("and ");
            last_space = true;
        } else if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Whether the words of `needle` occur in `hay` as whole words (both already [`norm`]ed).
fn has_words(hay: &str, needle: &str) -> bool {
    !needle.is_empty() && format!(" {hay} ").contains(&format!(" {needle} "))
}

/// The words of one request, normalised once.
#[derive(Debug, Clone, Default)]
pub struct RequestText {
    norm: String,
}

impl RequestText {
    /// Normalise a transcript.
    pub fn new(text: &str) -> Self {
        Self { norm: norm(text) }
    }

    /// Whether the request contains `term` as whole words.
    pub fn names(&self, term: &str) -> bool {
        has_words(&self.norm, &norm(term))
    }

    fn any_word(&self, words: &[&str]) -> bool {
        self.norm.split(' ').any(|w| words.contains(&w))
    }

    /// The request explicitly asks to enter a password, for example "type my password" or "fill
    /// in the passcode".
    pub fn asks_password(&self) -> bool {
        self.any_word(&["password", "passcode", "passphrase", "passwords"])
            && self.any_word(&[
                "enter", "type", "fill", "put", "input", "paste", "write", "key", "typing",
            ])
    }

    /// Whether a request word of 4 or more letters is the start of a word of `name` (already
    /// [`norm`]ed), for example "iterm" for "iterm2".
    fn shortens(&self, name: &str) -> bool {
        self.norm
            .split(' ')
            .filter(|w| w.chars().count() >= 4)
            .any(|w| name.split(' ').any(|t| t.starts_with(w)))
    }

    fn mentions_empty_trash(&self) -> bool {
        self.norm.contains("empty")
            && (self.norm.contains("trash")
                || self.norm.contains("recycle bin")
                || has_words(&self.norm, "bin"))
    }
}

fn arg_str<'a>(c: &'a ToolCall, k: &str) -> Option<&'a str> {
    c.arguments.get(k).and_then(Value::as_str)
}

fn arg_f64(c: &ToolCall, k: &str) -> Option<f64> {
    c.arguments.get(k).and_then(Value::as_f64)
}

fn is_ui(name: &str) -> bool {
    matches!(
        name,
        "ui_click" | "ui_move" | "ui_drag" | "ui_scroll" | "ui_key" | "ui_type" | "ui_swipe"
    )
}

/// Calls that can start a payment, a send, a call or a setting change on a surface of the
/// `ask` list: taps, drags, swipes (a slide to pay) and typing.
fn is_ask_target(name: &str) -> bool {
    matches!(name, "ui_click" | "ui_drag" | "ui_type" | "ui_swipe")
}

const SEND_WORDS: &[&str] = &[
    "send", "reply", "message", "text", "dm", "post", "email", "forward", "share", "tweet",
    "comment", "tell",
];

const CALL_WORDS: &[&str] = &["call", "dial", "ring", "facetime"];

/// Whether the (normalised) front app is on a list. An entry ending in `*` matches every name
/// that starts with its words (`com.sbi.*`), any other entry matches whole words.
fn listed(front_n: &str, entry: &str) -> bool {
    if let Some(prefix) = entry.strip_suffix('*') {
        let p = norm(prefix);
        return !p.is_empty() && (front_n == p || front_n.starts_with(&format!("{p} ")));
    }
    has_words(front_n, &norm(entry))
}

/// Lowercase letters and digits only: the form of an activity class name that the `screens`
/// entries are compared in (`Settings$FactoryResetActivity` becomes `settingsfactoryresetactivity`).
fn squash(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Tools whose target must not be a protected surface: pointer presses and typing.
fn is_press_or_type(name: &str) -> bool {
    matches!(name, "ui_click" | "ui_drag" | "ui_type")
}

fn is_enter(chord: &str) -> bool {
    matches!(chord, "return" | "enter")
}

fn is_pointer_press(name: &str) -> bool {
    matches!(name, "ui_click" | "ui_drag")
}

/// Calls that leave the front app, the window and the pointer targets as they were.
fn keeps_focus(name: &str) -> bool {
    matches!(
        name,
        "ui_move" | "ui_scroll" | "ui_type" | "ui_tree" | "screen_capture"
    ) || name.contains("_get_")
        || name.ends_with("_list")
}

/// Calls that do not change anything a repeated click depends on.
fn keeps_dedup(name: &str) -> bool {
    matches!(name, "ui_move" | "ui_tree" | "screen_capture")
        || name.contains("_get_")
        || name.ends_with("_list")
}

const REPEATABLE_KEYS: &[&str] = &[
    "z",
    "y",
    "plus",
    "minus",
    "equal",
    "equals",
    "+",
    "-",
    "=",
    "up",
    "down",
    "left",
    "right",
    "pageup",
    "pagedown",
    "tab",
    "backspace",
    "delete",
    "forwarddelete",
    "space",
];

/// Largest distance in points or pixels at which two clicks count as the same click.
const DEDUP_RADIUS: f64 = 8.0;

#[derive(Debug, Clone, PartialEq)]
enum Sig {
    Click {
        at: Where,
        button: String,
        count: i64,
        mods: String,
        hold: i64,
    },
    Key {
        chord: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
enum Where {
    Ref(String),
    Point(f64, f64),
    Pointer,
}

fn mods_of(c: &ToolCall) -> String {
    let mut m: Vec<String> = c
        .arguments
        .get("modifiers")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_lowercase)
                .collect()
        })
        .unwrap_or_default();
    m.sort();
    m.join("+")
}

fn chord_of(c: &ToolCall) -> String {
    arg_str(c, "chord")
        .unwrap_or("")
        .to_lowercase()
        .replace(' ', "")
}

fn signature(c: &ToolCall) -> Option<Sig> {
    match c.name.as_str() {
        "ui_click" => {
            let at = match (arg_str(c, "ref"), arg_f64(c, "x"), arg_f64(c, "y")) {
                (Some(r), _, _) => Where::Ref(r.to_string()),
                (None, Some(x), Some(y)) => Where::Point(x, y),
                _ => Where::Pointer,
            };
            Some(Sig::Click {
                at,
                button: arg_str(c, "button").unwrap_or("left").to_lowercase(),
                count: c
                    .arguments
                    .get("count")
                    .and_then(Value::as_i64)
                    .unwrap_or(1),
                mods: mods_of(c),
                hold: c
                    .arguments
                    .get("hold_ms")
                    .and_then(Value::as_i64)
                    .unwrap_or(0),
            })
        }
        "ui_key" => {
            let chord = chord_of(c);
            let key = chord.rsplit('+').next().unwrap_or("");
            // A chord ending in "+" (cmd++) splits to an empty key.
            if key.is_empty() || REPEATABLE_KEYS.contains(&key) {
                None
            } else {
                Some(Sig::Key { chord })
            }
        }
        _ => None,
    }
}

fn same_click(a: &Sig, b: &Sig) -> bool {
    match (a, b) {
        (
            Sig::Click {
                at: wa,
                button: ba,
                count: ca,
                mods: ma,
                hold: ha,
            },
            Sig::Click {
                at: wb,
                button: bb,
                count: cb,
                mods: mb,
                hold: hb,
            },
        ) => {
            let near = match (wa, wb) {
                (Where::Ref(x), Where::Ref(y)) => x == y,
                (Where::Point(x1, y1), Where::Point(x2, y2)) => {
                    (x1 - x2).abs() <= DEDUP_RADIUS && (y1 - y2).abs() <= DEDUP_RADIUS
                }
                (Where::Pointer, Where::Pointer) => true,
                _ => false,
            };
            near && ba == bb && ca == cb && ma == mb && ha == hb
        }
        (Sig::Key { chord: x }, Sig::Key { chord: y }) => x == y,
        _ => false,
    }
}

/// Luhn check over the digits of `s` when it looks like a card number (13 to 19 digits, only
/// digits, spaces and dashes).
fn looks_like_card(s: &str) -> bool {
    if !s
        .chars()
        .all(|c| c.is_ascii_digit() || c == ' ' || c == '-')
    {
        return false;
    }
    let digits: Vec<u32> = s.chars().filter_map(|c| c.to_digit(10)).collect();
    if !(13..=19).contains(&digits.len()) {
        return false;
    }
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, d)| {
            if i % 2 == 1 {
                let x = d * 2;
                if x > 9 {
                    x - 9
                } else {
                    x
                }
            } else {
                *d
            }
        })
        .sum();
    sum % 10 == 0
}

fn payment_title(title: &str) -> bool {
    let t = norm(title);
    [
        "checkout",
        "check out",
        "payment",
        "pay now",
        "place order",
        "order summary",
        "billing",
        "purchase",
        "cart",
        "credit card",
    ]
    .iter()
    .any(|k| t.contains(k))
}

/// Protected entries (normalised) that are the system's own password prompts: an explicit
/// request to enter a password may type into them.
const AUTH_HELPERS: &[&str] = &[
    "securityagent",
    "coreautha",
    "consent ui",
    "credentialuibroker",
];

const MESSAGING_APPS: &[&str] = &[
    "mail",
    "messages",
    "slack",
    "outlook",
    "teams",
    "discord",
    "whatsapp",
    "telegram",
    "signal",
    "thunderbird",
    "spark",
    "gmail",
    "imessage",
];

const MAIL_APPS: &[&str] = &["mail", "outlook", "thunderbird", "spark", "gmail"];

const STORE_APPS: &[&str] = &["app store", "steam", "amazon", "ebay", "microsoft store"];

fn app_in(front: &str, list: &[&str]) -> bool {
    let n = norm(front);
    list.iter().any(|a| has_words(&n, a))
}

/// Shared state of the floor: pacing across plans.
pub struct Floor {
    cfg: FloorConfig,
    last_press: Mutex<Option<Instant>>,
}

impl Floor {
    /// A floor with this configuration.
    pub fn new(cfg: FloorConfig) -> Self {
        Self {
            cfg,
            last_press: Mutex::new(None),
        }
    }

    /// The configuration in force.
    pub fn config(&self) -> &FloorConfig {
        &self.cfg
    }

    /// Start checking one plan of one request. `decided` is what the context said when the plan
    /// was made (the drift baseline).
    pub fn plan(&self, request: &str, decided: Decided) -> PlanGuard<'_> {
        PlanGuard {
            floor: self,
            request: RequestText::new(request),
            baseline: decided,
            baseline_valid: true,
            last: None,
            drift_used: false,
            secure_hit: false,
            approved: Vec::new(),
        }
    }
}

/// Checks the calls of one plan in order.
pub struct PlanGuard<'a> {
    floor: &'a Floor,
    request: RequestText,
    baseline: Decided,
    baseline_valid: bool,
    last: Option<Sig>,
    drift_used: bool,
    secure_hit: bool,
    approved: Vec<&'static str>,
}

impl PlanGuard<'_> {
    fn cfg(&self) -> &FloorConfig {
        &self.floor.cfg
    }

    fn active(&self, c: &ToolCall) -> bool {
        self.cfg().enabled && is_ui(&c.name)
    }

    /// The words of the request.
    pub fn request(&self) -> &RequestText {
        &self.request
    }

    /// Which facts [`PlanGuard::check`] wants for this call. Empty for tools outside the `ui_*`
    /// family, so quit, close, tabs, dock and toggles cost nothing.
    pub fn needs(&self, c: &ToolCall) -> Needs {
        if !self.active(c) {
            return Needs::default();
        }
        let cfg = self.cfg();
        let p = &cfg.proposals;
        let proposals = p.confirm_empty_trash
            || p.confirm_send_message
            || p.confirm_purchase
            || p.confirm_payment_fields;
        let ask = cfg.protected.enabled && self.asks_at(c);
        let front = cfg.target_drift
            || (cfg.protected.enabled && is_press_or_type(&c.name))
            || ask
            || proposals;
        Needs {
            front_app: front,
            window_title: front
                && (cfg.protected.enabled || cfg.drift_window_title || proposals || ask),
            user_idle: cfg.input_yield.enabled,
        }
    }

    /// Whether the executor may type into a password field for this request. The agent passes it
    /// to the executor out of band (`_meta`), never as a model-visible argument.
    pub fn allow_secure(&self) -> bool {
        !self.cfg().secure_field || self.request.asks_password()
    }

    /// The arguments of `c` as they may be logged: the text of a `ui_type` call is replaced by its
    /// length when it may be a secret.
    pub fn loggable_args(&self, c: &ToolCall) -> Value {
        if c.name != "ui_type" {
            return c.arguments.clone();
        }
        let Some(text) = arg_str(c, "text") else {
            return c.arguments.clone();
        };
        if self.secure_hit || self.request.asks_password() || looks_like_card(text) {
            let mut v = c.arguments.clone();
            v["text"] = Value::String(format!("[redacted, {} characters]", text.chars().count()));
            v
        } else {
            c.arguments.clone()
        }
    }

    /// The user said yes to a [`Verdict::Confirm`] with this code; it is not asked again in this
    /// plan (one yes covers "empty the trash" or "buy it", not every click of it).
    pub fn approve(&mut self, code: &'static str) {
        self.approved.push(code);
    }

    /// Tell the guard the executor refused a call as a secure field (so it is redacted).
    pub fn note_secure_hit(&mut self) {
        self.secure_hit = true;
    }

    /// Decide one call. `waited` is how long the caller has already waited for the user to stop
    /// (see [`Verdict::WaitForUser`]).
    pub fn check(
        &mut self,
        c: &ToolCall,
        facts: &Facts,
        now: Instant,
        waited: Duration,
    ) -> Verdict {
        if !self.active(c) {
            return Verdict::Allow;
        }
        let floor = self.floor;
        let cfg = &floor.cfg;
        let front = facts.front_app.as_deref();
        let title = facts.window_title.as_deref();

        // 1. Protected surfaces (refuse clicks and typing).
        if cfg.protected.enabled && is_press_or_type(&c.name) {
            if let Some(why) = self.protected(front, title) {
                return Verdict::Refuse(why);
            }
        }

        // 1b. Surfaces that ask first (the phone: money, settings, sending, calling).
        if cfg.protected.enabled {
            if let Some(why) = self.ask_first(c, front, title) {
                if !self.approved.contains(&why.code) {
                    return Verdict::Confirm(why);
                }
            }
        }

        // 2. Target drift (once per plan, never against an unknown baseline).
        if cfg.target_drift {
            if let Some(why) = self.drift(front, title) {
                return Verdict::Replan(why);
            }
        }

        // 3. Proposals (off by default).
        if let Some(why) = self.proposal(c, front, title) {
            return Verdict::Confirm(why);
        }

        // 4. Same-plan duplicates.
        if cfg.dedup {
            if let (Some(sig), Some(prev)) = (signature(c), self.last.as_ref()) {
                if same_click(&sig, prev) {
                    return Verdict::Skip(Reason::new(
                        codes::DUPLICATE,
                        format!("{} repeats the previous action in the same request", c.name),
                    ));
                }
            }
        }

        // 5. The user is on the mouse or keyboard.
        if cfg.input_yield.enabled {
            if let Some(idle) = facts.user_idle {
                if idle < Duration::from_millis(cfg.input_yield.quiet_ms) {
                    let reason = Reason::new(
                        codes::USER_ACTIVE,
                        "you were using the mouse or keyboard, so I stopped",
                    );
                    return if waited >= Duration::from_millis(cfg.input_yield.max_wait_ms) {
                        Verdict::Refuse(reason)
                    } else {
                        Verdict::WaitForUser(reason)
                    };
                }
            }
        }

        // 6. Click pacing.
        if cfg.click_pacing_ms > 0 && is_pointer_press(&c.name) {
            let last = *self
                .floor
                .last_press
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(t) = last {
                let min = Duration::from_millis(cfg.click_pacing_ms);
                let since = now.saturating_duration_since(t);
                if since < min {
                    return Verdict::Pace(
                        min - since,
                        Reason::new(codes::CLICK_PACING, "clicks are paced"),
                    );
                }
            }
        }
        Verdict::Allow
    }

    /// Whether `c` could be checked against the `ask` lists (so the facts are worth reading).
    fn asks_at(&self, c: &ToolCall) -> bool {
        let a = &self.cfg().protected.ask;
        let any = !(a.apps.is_empty()
            && a.screens.is_empty()
            && a.send_apps.is_empty()
            && a.call_apps.is_empty());
        any && (is_ask_target(&c.name) || (c.name == "ui_key" && is_enter(&chord_of(c))))
    }

    fn ask_first(&self, c: &ToolCall, front: Option<&str>, title: Option<&str>) -> Option<Reason> {
        if !self.asks_at(c) {
            return None;
        }
        let a = &self.cfg().protected.ask;
        let app = front.unwrap_or("this app");
        let front_n = norm(front.unwrap_or(""));
        let target = is_ask_target(&c.name);
        if target && !front_n.is_empty() && a.apps.iter().any(|e| listed(&front_n, e)) {
            return Some(Reason::new(
                codes::CONFIRM_SENSITIVE,
                format!("{app} handles money, accounts or device settings"),
            ));
        }
        if target {
            let t = squash(title.unwrap_or(""));
            if !t.is_empty() && a.screens.iter().any(|s| t.contains(s.as_str())) {
                return Some(Reason::new(
                    codes::CONFIRM_SENSITIVE,
                    "this screen changes money, accounts or device settings",
                ));
            }
        }
        // a tap or Enter that may send, and a tap that may place a call
        let presses = matches!(c.name.as_str(), "ui_click" | "ui_drag" | "ui_key");
        if presses
            && !front_n.is_empty()
            && self.request.any_word(SEND_WORDS)
            && a.send_apps.iter().any(|e| listed(&front_n, e))
        {
            return Some(Reason::new(
                codes::CONFIRM_SEND,
                format!("Send this in {app}"),
            ));
        }
        if presses
            && !front_n.is_empty()
            && self.request.any_word(CALL_WORDS)
            && a.call_apps.iter().any(|e| listed(&front_n, e))
        {
            return Some(Reason::new(codes::CONFIRM_CALL, "Place this call"));
        }
        None
    }

    fn protected(&self, front: Option<&str>, title: Option<&str>) -> Option<Reason> {
        let p = &self.cfg().protected;
        let front_n = norm(front?);
        if front_n.is_empty() {
            return None;
        }
        for entry in p.apps.iter().chain(p.extra_apps.iter()) {
            let e = norm(entry);
            if has_words(&front_n, &e) {
                if self.request.names(entry)
                    || has_words(&self.request.norm, &front_n)
                    || self.request.shortens(&front_n)
                    || (self.request.asks_password() && AUTH_HELPERS.contains(&e.as_str()))
                {
                    return None;
                }
                return Some(Reason::new(
                    codes::PROTECTED,
                    format!(
                        "{} is protected, so I do not click or type in it unless you name it",
                        front.unwrap_or("this app")
                    ),
                ));
            }
        }
        let title_n = title.map(norm).unwrap_or_default();
        for entry in &p.panes {
            let Some((app, pane)) = entry.split_once(':') else {
                continue;
            };
            if has_words(&front_n, &norm(app)) && has_words(&title_n, &norm(pane)) {
                if self.request.names(pane) {
                    return None;
                }
                return Some(Reason::new(
                    codes::PROTECTED,
                    format!(
                        "the {} pane is protected, so I do not click or type in it unless you name it",
                        pane.trim()
                    ),
                ));
            }
        }
        for t in &p.window_titles {
            if has_words(&title_n, &norm(t)) {
                if self.request.asks_password() || self.request.names(t) {
                    return None;
                }
                return Some(Reason::new(
                    codes::PROTECTED,
                    "an authentication prompt is open, so I do not click or type in it",
                ));
            }
        }
        None
    }

    fn drift(&mut self, front: Option<&str>, title: Option<&str>) -> Option<Reason> {
        front?;
        if !self.baseline_valid || self.baseline.front_app.is_none() {
            // Nothing trustworthy to compare with: learn it.
            self.baseline = Decided {
                front_app: front.map(str::to_string),
                window_title: title.map(str::to_string),
            };
            self.baseline_valid = true;
            return None;
        }
        if self.drift_used {
            return None;
        }
        let was = self.baseline.front_app.as_deref().unwrap_or("");
        let now = front.unwrap_or("");
        let mut changed = !was.eq_ignore_ascii_case(now);
        let mut what = format!("the front app changed from {was} to {now}");
        if !changed && self.cfg().drift_window_title && !nf_core_types::is_browser(now) {
            if let (Some(a), Some(b)) = (self.baseline.window_title.as_deref(), title) {
                if !a.is_empty() && !b.is_empty() && a != b {
                    changed = true;
                    what = format!("the front window of {now} changed");
                }
            }
        }
        if !changed {
            return None;
        }
        self.drift_used = true;
        self.baseline = Decided {
            front_app: front.map(str::to_string),
            window_title: title.map(str::to_string),
        };
        Some(Reason::new(
            codes::TARGET_DRIFT,
            format!("{what} before the action, so I looked again"),
        ))
    }

    fn proposal(&self, c: &ToolCall, front: Option<&str>, title: Option<&str>) -> Option<Reason> {
        // one yes covers the rest of the plan for that code (see `approve`)
        self.proposal_inner(c, front, title)
            .filter(|r| !self.approved.contains(&r.code))
    }

    fn proposal_inner(
        &self,
        c: &ToolCall,
        front: Option<&str>,
        title: Option<&str>,
    ) -> Option<Reason> {
        let p = &self.cfg().proposals;
        let chord = chord_of(c);
        let front_s = front.unwrap_or("");
        let title_s = title.unwrap_or("");
        if p.confirm_empty_trash
            && matches!(c.name.as_str(), "ui_click" | "ui_drag" | "ui_key")
            // `cmd+shift+delete` already asks through the spec risk rule of `ui_key`
            && chord != "cmd+shift+delete"
            && self.request.mentions_empty_trash()
        {
            return Some(Reason::new(
                codes::CONFIRM_EMPTY_TRASH,
                "Empty the Trash, this cannot be undone",
            ));
        }
        if p.confirm_send_message && c.name == "ui_key" {
            let enter = matches!(chord.as_str(), "return" | "enter");
            let strong = matches!(
                chord.as_str(),
                "cmd+return" | "cmd+enter" | "ctrl+return" | "ctrl+enter"
            );
            let says_send = self
                .request
                .any_word(&["send", "reply", "message", "text", "dm", "post", "email"]);
            if (strong && app_in(front_s, MAIL_APPS))
                || (enter && says_send && app_in(front_s, MESSAGING_APPS))
            {
                return Some(Reason::new(
                    codes::CONFIRM_SEND,
                    format!("Send this in {front_s}"),
                ));
            }
        }
        if p.confirm_purchase
            && (c.name == "ui_click"
                || (c.name == "ui_key" && matches!(chord.as_str(), "return" | "enter")))
            && (payment_title(title_s) || app_in(front_s, STORE_APPS))
            && self
                .request
                .any_word(&["buy", "purchase", "order", "checkout", "pay", "subscribe"])
        {
            return Some(Reason::new(
                codes::CONFIRM_PURCHASE,
                "Complete this purchase or payment",
            ));
        }
        if p.confirm_payment_fields && c.name == "ui_type" {
            if let Some(text) = arg_str(c, "text") {
                if looks_like_card(text) {
                    return Some(Reason::new(
                        codes::CONFIRM_PAYMENT_FIELD,
                        "Type a card number into a form",
                    ));
                }
            }
        }
        None
    }

    /// Record a call that ran (or was about to run and was paced). Updates the dedup memory, the
    /// drift baseline and the pacing clock.
    pub fn after_run(&mut self, c: &ToolCall, finished: Instant) {
        if !self.active(c) && !keeps_focus(&c.name) {
            // A typed system tool (open app, focus window, ...) may change the front app.
            self.baseline_valid = false;
        }
        if is_ui(&c.name) && !keeps_focus(&c.name) {
            self.baseline_valid = false;
        }
        // Our own action may change the window title (a document's page, a feed's heading): the
        // title is no longer a baseline for the next call of this plan. The front app still is.
        if is_ui(&c.name) {
            self.baseline.window_title = None;
        }
        if !keeps_dedup(&c.name) {
            self.last = signature(c);
        }
        if is_pointer_press(&c.name) {
            *self
                .floor
                .last_press
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(finished);
        }
    }

    /// The `ui_*` call touches a secure field refusal text from the executor: map its message to
    /// a reason when it carries the floor code.
    pub fn executor_reason(message: &str) -> Option<Reason> {
        let rest = message.strip_prefix(codes::SECURE_FIELD)?;
        Some(Reason::new(
            codes::SECURE_FIELD,
            rest.trim_start_matches(':').trim().to_string(),
        ))
    }
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;
    use nf_config::FloorConfig;
    use serde_json::json;

    fn call(n: &str, a: Value) -> ToolCall {
        ToolCall::new(n, a)
    }

    fn facts(front: &str, title: &str) -> Facts {
        Facts {
            front_app: Some(front.into()),
            window_title: Some(title.into()).filter(|t: &String| !t.is_empty()),
            user_idle: None,
        }
    }

    fn decided(front: &str) -> Decided {
        Decided {
            front_app: Some(front.into()),
            window_title: None,
        }
    }

    fn floor() -> Floor {
        Floor::new(FloorConfig::default())
    }

    fn run(g: &mut PlanGuard<'_>, c: &ToolCall, f: &Facts) -> Verdict {
        g.check(c, f, Instant::now(), Duration::ZERO)
    }

    #[test]
    fn norm_reads_ampersand_and_punctuation() {
        assert_eq!(norm("Privacy & Security"), "privacy and security");
        assert_eq!(norm("  Type  my PASSWORD!! "), "type my password");
        assert_eq!(norm("iTerm2"), "iterm2");
    }

    #[test]
    fn non_ui_tools_cost_nothing_and_are_allowed() {
        let f = floor();
        let mut g = f.plan("quit slack", decided("Slack"));
        for c in [
            call("app_quit", json!({"app": "Slack"})),
            call("window_close", json!({"app": "Slack"})),
            call("browser_tab_close", json!({"match": "gmail"})),
            call("dock_remove", json!({"app": "Slack"})),
            call(
                "system_toggle",
                json!({"feature": "wifi", "enabled": false}),
            ),
            call("app_quit", json!({"app": "Keychain Access"})),
        ] {
            assert!(!g.needs(&c).any(), "{}", c.name);
            assert_eq!(run(&mut g, &c, &Facts::default()), Verdict::Allow);
        }
    }

    #[test]
    fn disabled_floor_allows_everything() {
        let mut cfg = FloorConfig::default();
        cfg.enabled = false;
        let f = Floor::new(cfg);
        let mut g = f.plan("click", decided("Keychain Access"));
        let c = call("ui_click", json!({"x": 1, "y": 1}));
        assert!(!g.needs(&c).any());
        assert_eq!(
            run(&mut g, &c, &facts("Keychain Access", "")),
            Verdict::Allow
        );
    }

    #[test]
    fn password_request_detection() {
        assert!(RequestText::new("type my password").asks_password());
        assert!(RequestText::new("Fill in the passcode field").asks_password());
        assert!(!RequestText::new("click the password field").asks_password());
        assert!(!RequestText::new("change my password").asks_password());
        assert!(!RequestText::new("open 1password").asks_password());
    }

    #[test]
    fn allow_secure_only_for_an_explicit_password_request() {
        let f = floor();
        assert!(!f.plan("type hello", Decided::default()).allow_secure());
        assert!(f
            .plan("enter my password", Decided::default())
            .allow_secure());
        let mut cfg = FloorConfig::default();
        cfg.secure_field = false;
        assert!(Floor::new(cfg)
            .plan("hi", Decided::default())
            .allow_secure());
    }

    #[test]
    fn typed_secrets_are_redacted_in_logs() {
        let f = floor();
        let g = f.plan("enter my password", Decided::default());
        let c = call("ui_type", json!({"text": "hunter2"}));
        let v = g.loggable_args(&c);
        assert_eq!(v["text"], "[redacted, 7 characters]");
        assert!(!v.to_string().contains("hunter2"));
        // ordinary typing stays readable
        let g2 = f.plan("type hello", Decided::default());
        let c2 = call("ui_type", json!({"text": "hello"}));
        assert_eq!(g2.loggable_args(&c2)["text"], "hello");
        // a card number is always redacted
        let c3 = call("ui_type", json!({"text": "4242 4242 4242 4242"}));
        assert!(g2.loggable_args(&c3)["text"]
            .as_str()
            .unwrap()
            .starts_with("[redacted"));
        // after an executor refusal
        let mut g4 = f.plan("type hello", Decided::default());
        g4.note_secure_hit();
        assert!(g4.loggable_args(&c2)["text"]
            .as_str()
            .unwrap()
            .starts_with("[redacted"));
    }

    #[test]
    fn executor_reason_maps_the_secure_field_code() {
        let r =
            PlanGuard::executor_reason("floor.secure_field: the focused field is a password field")
                .unwrap();
        assert_eq!(r.code, codes::SECURE_FIELD);
        assert!(r.message.contains("password field"));
        assert!(PlanGuard::executor_reason("something else").is_none());
    }

    #[test]
    fn protected_apps_refuse_clicks_and_typing_unless_named() {
        let f = floor();
        for app in [
            "Keychain Access",
            "1Password",
            "Proton Pass",
            "SecurityAgent",
        ] {
            let mut g = f.plan("click the big button", decided(app));
            let c = call("ui_click", json!({"x": 10, "y": 10}));
            match run(&mut g, &c, &facts(app, "")) {
                Verdict::Refuse(r) => assert_eq!(r.code, codes::PROTECTED, "{app}"),
                v => panic!("{app}: {v:?}"),
            }
            let t = call("ui_type", json!({"text": "ls"}));
            assert!(
                matches!(run(&mut g, &t, &facts(app, "")), Verdict::Refuse(_)),
                "{app}"
            );
        }
        // naming the app allows it
        let mut g = f.plan(
            "type the note in keychain access",
            decided("Keychain Access"),
        );
        let t = call("ui_type", json!({"text": "ls"}));
        assert_eq!(
            run(&mut g, &t, &facts("Keychain Access", "")),
            Verdict::Allow
        );
        let mut g = f.plan("open proton and click run", decided("Proton Pass"));
        let c = call("ui_click", json!({"x": 1, "y": 1}));
        assert_eq!(run(&mut g, &c, &facts("Proton Pass", "")), Verdict::Allow);
        // ordinary apps are fine, key chords and pointer moves are not blocked in protected apps
        let mut g = f.plan("click it", decided("Notes"));
        assert_eq!(run(&mut g, &c, &facts("Notes", "")), Verdict::Allow);
        let mut g = f.plan("press escape", decided("1Password"));
        let k = call("ui_key", json!({"chord": "escape"}));
        assert_eq!(run(&mut g, &k, &facts("1Password", "")), Verdict::Allow);
        let m = call("ui_move", json!({"x": 1, "y": 1}));
        assert_eq!(run(&mut g, &m, &facts("1Password", "")), Verdict::Allow);
    }

    #[test]
    fn terminals_are_not_protected_by_default() {
        let f = floor();
        for app in ["Terminal", "iTerm2", "Windows Terminal", "PowerShell"] {
            let mut g = f.plan("click the big button", decided(app));
            let c = call("ui_click", json!({"x": 10, "y": 10}));
            assert_eq!(run(&mut g, &c, &facts(app, "")), Verdict::Allow, "{app}");
            let t = call("ui_type", json!({"text": "ls"}));
            assert_eq!(run(&mut g, &t, &facts(app, "")), Verdict::Allow, "{app}");
        }
        // a user can still add them
        let mut cfg = FloorConfig::default();
        cfg.protected.extra_apps.push("Terminal".into());
        let f = Floor::new(cfg);
        let mut g = f.plan("click it", decided("Terminal"));
        let c = call("ui_click", json!({"x": 10, "y": 10}));
        assert!(matches!(
            run(&mut g, &c, &facts("Terminal", "")),
            Verdict::Refuse(_)
        ));
    }

    #[test]
    fn protected_word_match_does_not_fire_on_lookalikes() {
        let f = floor();
        let mut g = f.plan("click ok", decided("Keychain Accessory"));
        let c = call("ui_click", json!({"x": 1, "y": 1}));
        assert_eq!(
            run(&mut g, &c, &facts("Keychain Accessory", "")),
            Verdict::Allow
        );
        let mut g = f.plan("click ok", decided("Commander"));
        assert_eq!(run(&mut g, &c, &facts("Commander", "")), Verdict::Allow);
    }

    #[test]
    fn privacy_pane_and_auth_prompts_are_protected() {
        let f = floor();
        let c = call("ui_click", json!({"x": 5, "y": 5}));
        let mut g = f.plan("turn on dark mode", decided("System Settings"));
        let ff = facts("System Settings", "Privacy & Security");
        match run(&mut g, &c, &ff) {
            Verdict::Refuse(r) => assert_eq!(r.code, codes::PROTECTED),
            v => panic!("{v:?}"),
        }
        // other panes are fine
        let mut g = f.plan("turn on dark mode", decided("System Settings"));
        assert_eq!(
            run(&mut g, &c, &facts("System Settings", "Appearance")),
            Verdict::Allow
        );
        // naming the pane allows it
        let mut g = f.plan(
            "open privacy and security and click full disk access",
            decided("System Settings"),
        );
        assert_eq!(run(&mut g, &c, &ff), Verdict::Allow);
        // an admin prompt in any app
        let mut g = f.plan("click continue", decided("Installer"));
        let auth = facts("Installer", "Authentication Required");
        assert!(matches!(run(&mut g, &c, &auth), Verdict::Refuse(_)));
        let mut g = f.plan("type my password", decided("Installer"));
        assert_eq!(run(&mut g, &c, &auth), Verdict::Allow);
        // the system password prompt itself, for an explicit password request
        let mut g = f.plan("type my password", decided("SecurityAgent"));
        assert_eq!(run(&mut g, &c, &facts("SecurityAgent", "")), Verdict::Allow);
        let mut g = f.plan("click ok", decided("SecurityAgent"));
        assert!(matches!(
            run(&mut g, &c, &facts("SecurityAgent", "")),
            Verdict::Refuse(_)
        ));
        let mut g = f.plan("click yes", decided("consent"));
        assert!(matches!(
            run(&mut g, &c, &facts("consent", "User Account Control")),
            Verdict::Refuse(_)
        ));
    }

    #[test]
    fn protected_list_can_be_extended_and_switched_off() {
        let mut cfg = FloorConfig::default();
        cfg.protected.extra_apps.push("Figma".into());
        let f = Floor::new(cfg);
        let c = call("ui_click", json!({"x": 1, "y": 1}));
        let mut g = f.plan("click it", decided("Figma"));
        assert!(matches!(
            run(&mut g, &c, &facts("Figma", "")),
            Verdict::Refuse(_)
        ));
        let mut cfg = FloorConfig::default();
        cfg.protected.enabled = false;
        let f = Floor::new(cfg);
        let mut g = f.plan("click it", decided("Keychain Access"));
        assert_eq!(
            run(&mut g, &c, &facts("Keychain Access", "")),
            Verdict::Allow
        );
    }

    #[test]
    fn drift_replans_once_then_learns() {
        let f = floor();
        let mut g = f.plan("click save", decided("Notes"));
        let c = call("ui_click", json!({"x": 1, "y": 1}));
        match run(&mut g, &c, &facts("Safari", "")) {
            Verdict::Replan(r) => {
                assert_eq!(r.code, codes::TARGET_DRIFT);
                assert!(r.message.contains("Notes") && r.message.contains("Safari"));
            }
            v => panic!("{v:?}"),
        }
        // the baseline moved to the new front app, a second plan from the same guard goes on
        assert_eq!(run(&mut g, &c, &facts("Safari", "")), Verdict::Allow);
        // the same app is fine, case does not matter
        let mut g = f.plan("click save", decided("Notes"));
        assert_eq!(run(&mut g, &c, &facts("notes", "")), Verdict::Allow);
    }

    #[test]
    fn drift_needs_a_known_baseline_and_a_known_front() {
        let f = floor();
        let c = call("ui_click", json!({"x": 1, "y": 1}));
        let mut g = f.plan("click", Decided::default());
        assert_eq!(run(&mut g, &c, &facts("Safari", "")), Verdict::Allow);
        let mut g = f.plan("click", decided("Notes"));
        assert_eq!(run(&mut g, &c, &Facts::default()), Verdict::Allow);
    }

    #[test]
    fn plan_calls_that_change_focus_reset_the_baseline() {
        let mut cfg = FloorConfig::default();
        cfg.click_pacing_ms = 0;
        let f = Floor::new(cfg);
        let mut g = f.plan("open safari and click", decided("Notes"));
        let open = call("app_open", json!({"app": "Safari"}));
        assert_eq!(run(&mut g, &open, &Facts::default()), Verdict::Allow);
        g.after_run(&open, Instant::now());
        let c = call("ui_click", json!({"x": 1, "y": 1}));
        // Safari is in front now because of our own call: no drift
        assert_eq!(run(&mut g, &c, &facts("Safari", "")), Verdict::Allow);
        g.after_run(&c, Instant::now());
        // a later click after our own click: the baseline was reset again, no false alarm
        let c2 = call("ui_click", json!({"x": 400, "y": 400}));
        assert_eq!(run(&mut g, &c2, &facts("Notes", "")), Verdict::Allow);
        // moves and scrolls keep the baseline
        let mut g = f.plan("scroll and click", decided("Notes"));
        let s = call("ui_scroll", json!({"dy": 3}));
        assert_eq!(run(&mut g, &s, &facts("Notes", "")), Verdict::Allow);
        g.after_run(&s, Instant::now());
        assert!(matches!(
            run(&mut g, &c, &facts("Safari", "")),
            Verdict::Replan(_)
        ));
    }

    #[test]
    fn our_own_scroll_changing_the_window_title_is_not_drift() {
        // Preview shows "Page 3 of 20" in its title: scrolling changes it.
        let f = floor();
        let base = Decided {
            front_app: Some("Preview".into()),
            window_title: Some("doc.pdf (page 1 of 20)".into()),
        };
        let mut g = f.plan("scroll all the way down", base.clone());
        let s = call("ui_scroll", json!({"dy": 1500}));
        assert_eq!(
            run(&mut g, &s, &facts("Preview", "doc.pdf (page 1 of 20)")),
            Verdict::Allow
        );
        g.after_run(&s, Instant::now());
        for page in [4, 8, 12] {
            let t = format!("doc.pdf (page {page} of 20)");
            assert_eq!(run(&mut g, &s, &facts("Preview", &t)), Verdict::Allow);
            g.after_run(&s, Instant::now());
        }
        // another app in front is still drift
        assert!(matches!(
            run(&mut g, &s, &facts("Safari", "x")),
            Verdict::Replan(_)
        ));
        // and without our own action first, a changed title is still drift
        let mut g = f.plan("scroll", base);
        assert!(matches!(
            run(&mut g, &s, &facts("Preview", "other.pdf (page 1 of 2)")),
            Verdict::Replan(_)
        ));
    }

    #[test]
    fn window_title_drift_is_checked_except_in_browsers() {
        let f = floor();
        let c = call("ui_click", json!({"x": 1, "y": 1}));
        let base = Decided {
            front_app: Some("Notes".into()),
            window_title: Some("Shopping".into()),
        };
        let mut g = f.plan("click", base.clone());
        assert!(matches!(
            run(&mut g, &c, &facts("Notes", "Todo")),
            Verdict::Replan(_)
        ));
        let mut g = f.plan("click", base);
        assert_eq!(run(&mut g, &c, &facts("Notes", "Shopping")), Verdict::Allow);
        let web = Decided {
            front_app: Some("Safari".into()),
            window_title: Some("Page A".into()),
        };
        let mut g = f.plan("click", web);
        assert_eq!(run(&mut g, &c, &facts("Safari", "Page B")), Verdict::Allow);
        let mut cfg = FloorConfig::default();
        cfg.drift_window_title = false;
        let f2 = Floor::new(cfg);
        let base = Decided {
            front_app: Some("Notes".into()),
            window_title: Some("Shopping".into()),
        };
        let mut g = f2.plan("click", base);
        assert_eq!(run(&mut g, &c, &facts("Notes", "Todo")), Verdict::Allow);
    }

    #[test]
    fn drift_check_can_be_switched_off() {
        let mut cfg = FloorConfig::default();
        cfg.target_drift = false;
        let f = Floor::new(cfg);
        let c = call("ui_click", json!({"x": 1, "y": 1}));
        let mut g = f.plan("click", decided("Notes"));
        assert_eq!(run(&mut g, &c, &facts("Safari", "")), Verdict::Allow);
    }

    #[test]
    fn identical_consecutive_clicks_and_hotkeys_are_dropped() {
        let f = floor();
        let mut g = f.plan("open the format menu", decided("Notes"));
        let fx = facts("Notes", "");
        let c = call("ui_click", json!({"x": 182, "y": 35}));
        assert_eq!(run(&mut g, &c, &fx), Verdict::Allow);
        g.after_run(&c, Instant::now());
        let near = call("ui_click", json!({"x": 183, "y": 36}));
        match g.check(
            &near,
            &fx,
            Instant::now() + Duration::from_secs(5),
            Duration::ZERO,
        ) {
            Verdict::Skip(r) => assert_eq!(r.code, codes::DUPLICATE),
            v => panic!("{v:?}"),
        }
        // far away, another button or a double click are different clicks
        for other in [
            call("ui_click", json!({"x": 400, "y": 35})),
            call("ui_click", json!({"x": 182, "y": 35, "button": "right"})),
            call("ui_click", json!({"x": 182, "y": 35, "count": 2})),
            call("ui_click", json!({"x": 182, "y": 35, "modifiers": ["cmd"]})),
        ] {
            assert!(!matches!(
                g.check(
                    &other,
                    &fx,
                    Instant::now() + Duration::from_secs(5),
                    Duration::ZERO
                ),
                Verdict::Skip(_)
            ));
        }
        // a move in between does not reset, a scroll does
        let mv = call("ui_move", json!({"x": 1, "y": 1}));
        g.after_run(&mv, Instant::now());
        assert!(matches!(
            g.check(
                &c,
                &fx,
                Instant::now() + Duration::from_secs(5),
                Duration::ZERO
            ),
            Verdict::Skip(_)
        ));
        let sc = call("ui_scroll", json!({"dy": 3}));
        g.after_run(&sc, Instant::now());
        assert!(!matches!(
            g.check(
                &c,
                &fx,
                Instant::now() + Duration::from_secs(5),
                Duration::ZERO
            ),
            Verdict::Skip(_)
        ));
    }

    #[test]
    fn hotkeys_dedup_unless_repeating_is_normal() {
        let f = floor();
        let fx = facts("Chrome", "");
        let mut g = f.plan("reopen the tab", decided("Chrome"));
        let reopen = call("ui_key", json!({"chord": "cmd+shift+t"}));
        assert_eq!(run(&mut g, &reopen, &fx), Verdict::Allow);
        g.after_run(&reopen, Instant::now());
        assert!(matches!(run(&mut g, &reopen, &fx), Verdict::Skip(_)));
        for chord in ["cmd+z", "down", "tab", "pagedown", "cmd+plus", "backspace"] {
            let mut g = f.plan("do it", decided("Chrome"));
            let k = call("ui_key", json!({"chord": chord}));
            g.after_run(&k, Instant::now());
            assert_eq!(run(&mut g, &k, &fx), Verdict::Allow, "{chord}");
        }
        // dedup off
        let mut cfg = FloorConfig::default();
        cfg.dedup = false;
        let f2 = Floor::new(cfg);
        let mut g = f2.plan("x", decided("Chrome"));
        g.after_run(&reopen, Instant::now());
        assert_eq!(run(&mut g, &reopen, &fx), Verdict::Allow);
    }

    #[test]
    fn dedup_does_not_cross_plans() {
        let f = floor();
        let fx = facts("Notes", "");
        let c = call("ui_click", json!({"x": 5, "y": 5}));
        let mut g1 = f.plan("click", decided("Notes"));
        g1.after_run(&c, Instant::now());
        let mut g2 = f.plan("click again", decided("Notes"));
        assert_ne!(
            g2.check(
                &c,
                &fx,
                Instant::now() + Duration::from_secs(5),
                Duration::ZERO
            ),
            Verdict::Skip(Reason::new(codes::DUPLICATE, ""))
        );
        assert!(!matches!(
            g2.check(
                &c,
                &fx,
                Instant::now() + Duration::from_secs(5),
                Duration::ZERO
            ),
            Verdict::Skip(_)
        ));
    }

    #[test]
    fn clicks_are_paced_across_plans_and_never_refused() {
        let f = floor();
        let fx = facts("Notes", "");
        let t0 = Instant::now();
        let c1 = call("ui_click", json!({"x": 5, "y": 5}));
        let mut g = f.plan("click", decided("Notes"));
        assert_eq!(g.check(&c1, &fx, t0, Duration::ZERO), Verdict::Allow);
        g.after_run(&c1, t0);
        let c2 = call("ui_click", json!({"x": 300, "y": 300}));
        match g.check(&c2, &fx, t0 + Duration::from_millis(20), Duration::ZERO) {
            Verdict::Pace(d, r) => {
                assert_eq!(r.code, codes::CLICK_PACING);
                assert_eq!(d, Duration::from_millis(100));
            }
            v => panic!("{v:?}"),
        }
        assert_eq!(
            g.check(&c2, &fx, t0 + Duration::from_millis(130), Duration::ZERO),
            Verdict::Allow
        );
        // another plan, same shared clock
        let mut g2 = f.plan("click", decided("Notes"));
        assert!(matches!(
            g2.check(&c2, &fx, t0 + Duration::from_millis(50), Duration::ZERO),
            Verdict::Pace(..)
        ));
        // typing and keys are not paced; pacing can be turned off
        let k = call("ui_key", json!({"chord": "a"}));
        assert_eq!(
            g2.check(&k, &fx, t0 + Duration::from_millis(1), Duration::ZERO),
            Verdict::Allow
        );
        let mut cfg = FloorConfig::default();
        cfg.click_pacing_ms = 0;
        let f0 = Floor::new(cfg);
        let mut g0 = f0.plan("c", decided("Notes"));
        g0.after_run(&c1, t0);
        assert_eq!(g0.check(&c2, &fx, t0, Duration::ZERO), Verdict::Allow);
    }

    fn yield_floor() -> Floor {
        let mut cfg = FloorConfig::default();
        cfg.input_yield.enabled = true;
        Floor::new(cfg)
    }

    fn idle(ms: u64) -> Facts {
        Facts {
            front_app: Some("Notes".into()),
            window_title: None,
            user_idle: Some(Duration::from_millis(ms)),
        }
    }

    #[test]
    fn user_activity_waits_then_gives_up() {
        let f = yield_floor();
        let c = call("ui_click", json!({"x": 1, "y": 1}));
        let mut g = f.plan("click", decided("Notes"));
        assert!(g.needs(&c).user_idle);
        let t = Instant::now();
        match g.check(&c, &idle(100), t, Duration::ZERO) {
            Verdict::WaitForUser(r) => assert_eq!(r.code, codes::USER_ACTIVE),
            v => panic!("{v:?}"),
        }
        match g.check(&c, &idle(100), t, Duration::from_millis(8000)) {
            Verdict::Refuse(r) => assert_eq!(r.code, codes::USER_ACTIVE),
            v => panic!("{v:?}"),
        }
        assert_eq!(g.check(&c, &idle(5000), t, Duration::ZERO), Verdict::Allow);
        // unknown idle time never blocks
        assert_eq!(
            g.check(&c, &facts("Notes", ""), t, Duration::ZERO),
            Verdict::Allow
        );
    }

    #[test]
    fn yield_is_off_by_default() {
        let f = floor();
        let c = call("ui_click", json!({"x": 1, "y": 1}));
        let mut g = f.plan("click", decided("Notes"));
        assert!(!g.needs(&c).user_idle);
        assert_eq!(
            g.check(&c, &idle(1), Instant::now(), Duration::ZERO),
            Verdict::Allow
        );
    }

    #[test]
    fn send_and_payment_proposals_are_silent_by_default() {
        // user decision 2026-12-19: trash and purchases ask, messages and payment fields do not
        let f = floor();
        let fx = facts("Mail", "Inbox");
        let mut g = f.plan("send the email to Ana", decided("Mail"));
        for c in [
            call("ui_click", json!({"x": 1, "y": 1})),
            call("ui_key", json!({"chord": "cmd+return"})),
            call("ui_key", json!({"chord": "return"})),
            call("ui_type", json!({"text": "4242 4242 4242 4242"})),
        ] {
            let v = run(&mut g, &c, &fx);
            assert!(!matches!(v, Verdict::Confirm(_)), "{} {v:?}", c.name);
        }
    }

    #[test]
    fn trash_and_purchase_ask_by_default() {
        let f = floor();
        let c = call("ui_click", json!({"x": 1, "y": 1}));
        let mut g = f.plan("empty the trash", decided("Finder"));
        assert!(matches!(
            run(&mut g, &c, &facts("Finder", "")),
            Verdict::Confirm(_)
        ));
        let mut g = f.plan("buy it", decided("Safari"));
        assert!(matches!(
            run(&mut g, &c, &facts("Safari", "Checkout - Shop")),
            Verdict::Confirm(_)
        ));
    }

    #[test]
    fn one_yes_covers_the_rest_of_the_plan() {
        let f = proposal_floor(|_| {});
        let fx = facts("Finder", "Trash");
        let c = call("ui_click", json!({"x": 1, "y": 1}));
        let mut g = f.plan("empty the trash", decided("Finder"));
        match run(&mut g, &c, &fx) {
            Verdict::Confirm(r) => g.approve(r.code),
            v => panic!("{v:?}"),
        }
        g.after_run(&c, Instant::now());
        let c2 = call("ui_click", json!({"x": 300, "y": 300}));
        assert_eq!(run(&mut g, &c2, &fx), Verdict::Allow);
        // a new plan asks again
        let mut g2 = f.plan("empty the trash", decided("Finder"));
        assert!(matches!(run(&mut g2, &c, &fx), Verdict::Confirm(_)));
    }

    fn proposal_floor(f: impl Fn(&mut FloorConfig)) -> Floor {
        let mut cfg = FloorConfig::default();
        // keep the other rules quiet
        cfg.target_drift = false;
        cfg.click_pacing_ms = 0;
        f(&mut cfg);
        Floor::new(cfg)
    }

    #[test]
    fn proposal_empty_trash() {
        let f = proposal_floor(|c| c.proposals.confirm_empty_trash = true);
        let mut g = f.plan("empty the trash", decided("Finder"));
        let c = call("ui_click", json!({"x": 1, "y": 1}));
        match run(&mut g, &c, &facts("Finder", "Trash")) {
            Verdict::Confirm(r) => assert_eq!(r.code, codes::CONFIRM_EMPTY_TRASH),
            v => panic!("{v:?}"),
        }
        // the chord asks through the spec risk rule of ui_key; the floor does not ask twice
        let mut g = f.plan("empty the trash", decided("Finder"));
        let k = call("ui_key", json!({"chord": "cmd+shift+delete"}));
        assert_eq!(run(&mut g, &k, &facts("Finder", "")), Verdict::Allow);
        let mut g = f.plan("click the thing", decided("Finder"));
        assert_eq!(run(&mut g, &c, &facts("Finder", "")), Verdict::Allow);
    }

    #[test]
    fn proposal_send_message() {
        let f = proposal_floor(|c| c.proposals.confirm_send_message = true);
        let mut g = f.plan("reply sounds good", decided("Slack"));
        let enter = call("ui_key", json!({"chord": "return"}));
        match run(&mut g, &enter, &facts("Slack", "")) {
            Verdict::Confirm(r) => assert_eq!(r.code, codes::CONFIRM_SEND),
            v => panic!("{v:?}"),
        }
        let mut g = f.plan("done writing", decided("Mail"));
        let cmd = call("ui_key", json!({"chord": "cmd+return"}));
        assert!(matches!(
            run(&mut g, &cmd, &facts("Mail", "")),
            Verdict::Confirm(_)
        ));
        // return in a text editor, or without a sending intent, is plain typing
        let mut g = f.plan("reply sounds good", decided("Notes"));
        assert_eq!(run(&mut g, &enter, &facts("Notes", "")), Verdict::Allow);
        let mut g = f.plan("new line", decided("Slack"));
        assert_eq!(run(&mut g, &enter, &facts("Slack", "")), Verdict::Allow);
    }

    #[test]
    fn proposal_purchase() {
        let f = proposal_floor(|c| c.proposals.confirm_purchase = true);
        let mut g = f.plan("buy it", decided("Safari"));
        let c = call("ui_click", json!({"ref": "e4"}));
        match run(&mut g, &c, &facts("Safari", "Checkout - Shop")) {
            Verdict::Confirm(r) => assert_eq!(r.code, codes::CONFIRM_PURCHASE),
            v => panic!("{v:?}"),
        }
        let mut g = f.plan("scroll to the reviews", decided("Safari"));
        assert_eq!(
            run(&mut g, &c, &facts("Safari", "Checkout - Shop")),
            Verdict::Allow
        );
        let mut g = f.plan("buy it", decided("Safari"));
        assert_eq!(run(&mut g, &c, &facts("Safari", "Reviews")), Verdict::Allow);
    }

    #[test]
    fn proposal_payment_fields() {
        let f = proposal_floor(|c| c.proposals.confirm_payment_fields = true);
        let mut g = f.plan("fill the form", decided("Safari"));
        let card = call("ui_type", json!({"text": "4242 4242 4242 4242"}));
        match run(&mut g, &card, &facts("Safari", "")) {
            Verdict::Confirm(r) => {
                assert_eq!(r.code, codes::CONFIRM_PAYMENT_FIELD);
                assert!(!r.message.contains("4242"));
            }
            v => panic!("{v:?}"),
        }
        let not_card = call("ui_type", json!({"text": "4242 4242 4242 4243"}));
        assert_eq!(run(&mut g, &not_card, &facts("Safari", "")), Verdict::Allow);
        let name = call("ui_type", json!({"text": "Ada Lovelace"}));
        assert_eq!(run(&mut g, &name, &facts("Safari", "")), Verdict::Allow);
    }

    #[test]
    fn luhn() {
        assert!(looks_like_card("4242424242424242"));
        assert!(looks_like_card("4242-4242-4242-4242"));
        assert!(!looks_like_card("1234567812345678"));
        assert!(!looks_like_card("42424242424242a2"));
        assert!(!looks_like_card("42"));
    }

    #[test]
    fn a_decision_takes_well_under_two_milliseconds() {
        let f = floor();
        let fx = facts("Notes", "Shopping list");
        let calls = [
            call("ui_click", json!({"x": 100, "y": 200})),
            call("ui_type", json!({"text": "hello world"})),
            call("ui_key", json!({"chord": "cmd+shift+t"})),
            call("app_quit", json!({"app": "Slack"})),
        ];
        let start = Instant::now();
        let n = 2000;
        for i in 0..n {
            let mut g = f.plan("click the save button please", decided("Notes"));
            let _ = g.needs(&calls[i % 4]);
            let _ = g.check(&calls[i % 4], &fx, Instant::now(), Duration::ZERO);
        }
        let per = start.elapsed() / n as u32;
        eprintln!("floor decision (plan + needs + check): {per:?} per call");
        assert!(per < Duration::from_millis(2), "{per:?}");
    }

    // ---- the phone's protected-surface list ------------------------------------------------

    fn phone_floor() -> Floor {
        let mut cfg = FloorConfig::default();
        cfg.protected = nf_config::ProtectedConfig::android();
        cfg.target_drift = false;
        cfg.click_pacing_ms = 0;
        Floor::new(cfg)
    }

    fn tap() -> ToolCall {
        call("ui_click", json!({"x": 540, "y": 1200}))
    }

    #[test]
    fn money_settings_and_installer_apps_ask_before_a_tap_swipe_or_typing() {
        let f = phone_floor();
        for pkg in [
            "com.phonepe.app",
            "com.google.android.apps.nbu.paisa.user",
            "com.sbi.lotusintouch",
            "com.hdfcbank.payzapp",
            "in.org.npci.upiapp",
            "com.android.settings",
            "com.android.vending",
            "com.google.android.packageinstaller",
            "com.zerodha.kite3",
            "com.example.mobilebanking.app",
        ] {
            for c in [
                tap(),
                call("ui_swipe", json!({"direction": "up"})),
                call("ui_type", json!({"text": "5000"})),
            ] {
                let mut g = f.plan("do the thing", decided(pkg));
                match run(&mut g, &c, &facts(pkg, "")) {
                    Verdict::Confirm(r) => assert_eq!(r.code, codes::CONFIRM_SENSITIVE, "{pkg}"),
                    v => panic!("{pkg} {}: {v:?}", c.name),
                }
            }
        }
    }

    #[test]
    fn one_yes_covers_the_rest_of_the_request_and_naming_the_app_does_not_skip_the_ask() {
        let f = phone_floor();
        let mut g = f.plan("pay rent in phonepe", decided("com.phonepe.app"));
        let fx = facts("com.phonepe.app", "");
        assert!(matches!(run(&mut g, &tap(), &fx), Verdict::Confirm(_)));
        g.approve(codes::CONFIRM_SENSITIVE);
        assert_eq!(
            run(&mut g, &call("ui_click", json!({"x": 1, "y": 2})), &fx),
            Verdict::Allow
        );
        let mut g = f.plan("pay rent in phonepe", decided("com.phonepe.app"));
        assert!(matches!(run(&mut g, &tap(), &fx), Verdict::Confirm(_)));
    }

    #[test]
    fn navigation_keys_and_ordinary_apps_never_ask() {
        let f = phone_floor();
        let mut g = f.plan("go back", decided("com.phonepe.app"));
        let fx = facts("com.phonepe.app", "");
        for c in [
            call("device_nav", json!({"action": "back"})),
            call("ui_key", json!({"chord": "volume_up"})),
            call("ui_tree", json!({})),
            call("screen_capture", json!({})),
            call("app_open", json!({"app": "phonepe"})),
        ] {
            assert_eq!(run(&mut g, &c, &fx), Verdict::Allow, "{}", c.name);
        }
        for pkg in [
            "com.google.android.youtube",
            "com.instagram.android",
            "com.android.chrome",
        ] {
            let mut g = f.plan("like it", decided(pkg));
            assert_eq!(
                run(&mut g, &tap(), &facts(pkg, "")),
                Verdict::Allow,
                "{pkg}"
            );
        }
        // lookalikes do not match: a word is a whole word, a prefix stops at a dot
        for pkg in [
            "com.sbiz.app",
            "com.example.bankruptcy",
            "com.settingsfan.app",
        ] {
            let mut g = f.plan("tap it", decided(pkg));
            assert_eq!(
                run(&mut g, &tap(), &facts(pkg, "")),
                Verdict::Allow,
                "{pkg}"
            );
        }
    }

    #[test]
    fn a_factory_reset_or_account_removal_screen_asks_in_any_app() {
        let f = phone_floor();
        for act in [
            "com.android.settings.Settings$FactoryResetActivity",
            "com.samsung.android.settings.MasterClear",
            "com.android.settings.accounts.RemoveAccountDialog",
            "com.example.shop.CheckoutActivity",
        ] {
            let mut g = f.plan("tap it", decided("com.example.app"));
            match run(&mut g, &tap(), &facts("com.example.app", act)) {
                Verdict::Confirm(r) => assert_eq!(r.code, codes::CONFIRM_SENSITIVE, "{act}"),
                v => panic!("{act}: {v:?}"),
            }
        }
        let mut g = f.plan("tap it", decided("com.example.app"));
        assert_eq!(
            run(
                &mut g,
                &tap(),
                &facts("com.example.app", "com.example.app.MainActivity")
            ),
            Verdict::Allow
        );
    }

    #[test]
    fn sending_and_calling_ask_only_when_the_request_says_so() {
        let f = phone_floor();
        let wa = facts("com.whatsapp", "com.whatsapp.Conversation");
        let mut g = f.plan("reply sounds good to mom", decided("com.whatsapp"));
        match run(&mut g, &tap(), &wa) {
            Verdict::Confirm(r) => assert_eq!(r.code, codes::CONFIRM_SEND),
            v => panic!("{v:?}"),
        }
        let mut g = f.plan("reply sounds good to mom", decided("com.whatsapp"));
        let enter = call("ui_key", json!({"chord": "enter"}));
        assert!(matches!(run(&mut g, &enter, &wa), Verdict::Confirm(_)));
        // typing the text is not sending
        let mut g = f.plan("reply sounds good to mom", decided("com.whatsapp"));
        assert_eq!(
            run(
                &mut g,
                &call("ui_type", json!({"text": "sounds good"})),
                &wa
            ),
            Verdict::Allow
        );
        // reading or opening a chat is not
        let mut g = f.plan("open the chat with mom", decided("com.whatsapp"));
        assert_eq!(run(&mut g, &tap(), &wa), Verdict::Allow);
        let dial = facts("com.google.android.dialer", "");
        let mut g = f.plan("call mom", decided("com.google.android.dialer"));
        match run(&mut g, &tap(), &dial) {
            Verdict::Confirm(r) => assert_eq!(r.code, codes::CONFIRM_CALL),
            v => panic!("{v:?}"),
        }
        let mut g = f.plan("scroll the contacts", decided("com.google.android.dialer"));
        assert_eq!(run(&mut g, &tap(), &dial), Verdict::Allow);
    }

    #[test]
    fn password_managers_and_the_lock_prompt_are_refused_on_the_phone() {
        let f = phone_floor();
        let mut g = f.plan("tap the first one", decided("com.bitwarden.app"));
        match run(&mut g, &tap(), &facts("com.bitwarden.app", "")) {
            Verdict::Refuse(r) => assert_eq!(r.code, codes::PROTECTED),
            v => panic!("{v:?}"),
        }
        let mut g = f.plan("tap the first one", decided("com.android.settings"));
        match run(
            &mut g,
            &tap(),
            &facts(
                "com.android.settings",
                "com.android.settings.password.ConfirmLockPassword$InternalActivity",
            ),
        ) {
            Verdict::Refuse(r) => assert_eq!(r.code, codes::PROTECTED),
            v => panic!("{v:?}"),
        }
    }

    #[test]
    fn the_phone_list_asks_for_the_facts_it_needs_and_the_computer_lists_do_not() {
        let f = phone_floor();
        let g = f.plan("tap it", decided("com.example.app"));
        for c in [tap(), call("ui_swipe", json!({"direction": "up"}))] {
            let n = g.needs(&c);
            assert!(n.front_app && n.window_title, "{}", c.name);
        }
        assert!(!g
            .needs(&call("device_nav", json!({"action": "home"})))
            .any());
        let mut cfg = FloorConfig::default();
        cfg.target_drift = false;
        cfg.proposals.confirm_empty_trash = false;
        cfg.proposals.confirm_purchase = false;
        let f = Floor::new(cfg);
        let g = f.plan("tap it", decided("Notes"));
        assert!(
            !g.needs(&call("ui_swipe", json!({"direction": "up"})))
                .front_app
        );
    }
}
