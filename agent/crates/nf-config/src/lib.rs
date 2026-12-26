//! NightFoll configuration.
//!
//! The config is a single TOML file with platform defaults for everything, so
//! an empty file (or no file) is valid. Load order: defaults, then the file,
//! then `NIGHTFOLL_*` environment overrides, then [`Config::validate`].
//!
//! Default path: `~/.config/nightfoll/config.toml` on macOS and Linux,
//! `%APPDATA%\nightfoll\config.toml` on Windows. Override with `--config` or
//! `NIGHTFOLL_CONFIG`.

use nf_core_types::Platform;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

mod android_surfaces;
mod cursor;
mod devices;
pub use cursor::CursorConfig;
pub use devices::{DevicesConfig, PhoneConfig};

/// Failure while loading or validating the configuration.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The file exists but could not be read.
    #[error("cannot read config {path}: {source}")]
    Io {
        /// Path that failed.
        path: String,
        /// Underlying error.
        source: std::io::Error,
    },
    /// TOML syntax or type error.
    #[error("cannot parse config {path}: {message}")]
    Parse {
        /// Path that failed.
        path: String,
        /// Parser message.
        message: String,
    },
    /// One or more semantic problems (all listed).
    #[error("invalid config: {}", .0.join("; "))]
    Invalid(Vec<String>),
}

/// What to do with a `risk: confirm` tool call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfirmPolicy {
    /// Ask the user (spoken or clicked) before running.
    Ask,
    /// Refuse every confirm-risk call.
    Deny,
    /// Run without asking. Intended for tests only.
    Allow,
}

/// OpenAI-compatible model host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelHost {
    /// Base URL up to and including `/v1`, for example `http://192.168.1.20:8080/v1`.
    pub base_url: String,
    /// Model id sent in requests (llama.cpp ignores it, vLLM requires it).
    pub model: String,
    /// Name of the environment variable holding a bearer token, if any.
    pub api_key_env: Option<String>,
    /// Per-request timeout in milliseconds (whole request, including the
    /// streamed reply).
    pub timeout_ms: u64,
    /// TCP connect timeout in milliseconds. Short, so a powered-off LAN host
    /// fails fast instead of eating the request budget.
    pub connect_timeout_ms: u64,
    /// Extra attempts after a connect failure, HTTP 429 or HTTP 5xx. Timeouts
    /// are not retried (they already spent the whole budget).
    pub retries: u32,
    /// First retry delay in milliseconds; doubles per attempt, capped at 2 s.
    pub retry_backoff_ms: u64,
    /// Timeout of the `GET /models` health probe in milliseconds.
    pub health_timeout_ms: u64,
    /// First attempt of a planner request gives up after this many milliseconds and is sent once
    /// more with the rest of `timeout_ms`. A host that stalled on one request (demo v3: 18 s,
    /// then 0.7 s for the next) answers the retry at once. 0 turns it off.
    #[serde(default = "default_soft_timeout_ms")]
    pub soft_timeout_ms: u64,
}

fn default_soft_timeout_ms() -> u64 {
    8_000
}

impl Default for ModelHost {
    fn default() -> Self {
        Self {
            base_url: "http://127.0.0.1:8080/v1".into(),
            model: "qwen3.5-4b".into(),
            api_key_env: None,
            timeout_ms: 20_000,
            connect_timeout_ms: 3_000,
            retries: 2,
            retry_backoff_ms: 250,
            health_timeout_ms: 3_000,
            soft_timeout_ms: default_soft_timeout_ms(),
        }
    }
}

impl ModelHost {
    /// The URL requests are built from: `base_url` without a trailing slash,
    /// and with `/v1` appended when the configured URL has no path. This lets
    /// the plain `http://192.168.1.20:8080` the model host publishes work
    /// as is.
    pub fn api_base(&self) -> String {
        let url = self.base_url.trim().trim_end_matches('/');
        let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
        if after_scheme.contains('/') {
            url.to_string()
        } else {
            format!("{url}/v1")
        }
    }
}

/// Planner settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlannerConfig {
    /// Host and model of the planner LLM.
    #[serde(flatten)]
    pub host: ModelHost,
    /// Send `chat_template_kwargs: {"enable_thinking": false}` when false.
    pub thinking: bool,
    /// Sampling temperature (0 for deterministic routing).
    pub temperature: f32,
    /// Cap on generated tokens.
    pub max_tokens: u32,
    /// Stream tokens (lets the agent measure time to first token).
    pub stream: bool,
    /// Bounded retries when the model returns invalid tool calls.
    pub repair_retries: u32,
    /// Offer the UI fallback tools (`ui_*`, `screen_capture`) to the planner.
    pub include_ui_tools: bool,
    /// Tools never offered to the planner.
    pub exclude_tools: Vec<String>,
    /// Max recent actions kept in the compact context.
    pub recent_actions: usize,
    /// System prompt version (2 to 6; the default is 6, `NIGHTFOLL_PROMPT6=off` or 3 gives the old
    /// prompt). 3 adds the web-search convention, the
    /// ask-do-not-act rule and the `now:` line rule; 4 adds a paragraph about
    /// the machine lines of the context block; 2 is kept to repeat runs.
    pub prompt_version: u32,
    /// Add the OS terms section (Dock, Trash, Start, shortcuts, in the user's everyday words)
    /// for the current platform to the system prompt, and per-request lookups of rarer
    /// terms to the context. See `spec/os_terms/` and the project notes.
    pub os_knowledge: bool,
    /// Prompt v6 only: where the sections of the user message go. `"A"` puts what matters most
    /// nearest the request (os terms, apps, screen, focus, conversation); `"B"` (the default
    /// order, chosen by the eval) is the user's literal order (conversation, screen, focus, apps, os
    /// terms).
    pub prompt6_order: String,
}

impl Default for PlannerConfig {
    fn default() -> Self {
        Self {
            host: ModelHost::default(),
            thinking: false,
            temperature: 0.0,
            max_tokens: 512,
            stream: true,
            repair_retries: 1,
            include_ui_tools: true,
            exclude_tools: Vec::new(),
            recent_actions: 5,
            prompt_version: 6,
            os_knowledge: true,
            prompt6_order: "B".into(),
        }
    }
}

/// Vision grounder host (used by later workstreams; carried here so one file
/// configures everything).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GrounderConfig {
    /// Host and model of the grounder VLM.
    #[serde(flatten)]
    pub host: ModelHost,
    /// Where the words of the request stand to the picture. Another place than `after` only once
    /// it is measured.
    pub words: WordsPlace,
    /// Test-time zoom (second pass on a crop around the first click).
    pub zoom: ZoomConfig,
}

/// Where the words of a pointing request stand to its picture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WordsPlace {
    /// Behind it, the order the model was trained with.
    #[default]
    After,
    /// Before it.
    Before,
    /// The same words on both sides.
    Both,
}

impl WordsPlace {
    /// `after`, `before` or `both`; nothing for any other word.
    pub fn named(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "after" => Some(Self::After),
            "before" => Some(Self::Before),
            "both" => Some(Self::Both),
            _ => None,
        }
    }
}

/// How the grounder uses its second, zoomed pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ZoomMode {
    /// One pass on the whole screenshot.
    Off,
    /// A zoom pass always runs and its point wins.
    Always,
    /// A zoom pass always runs; its point wins only when it moved the click by more than `gate`
    /// of the image diagonal (the passes disagree), otherwise the first point stands.
    Gated,
}

/// Test-time zoom settings for the grounder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ZoomConfig {
    /// Off by default; see docs/research/grounding-zoom.md for the measured gain and latency cost.
    pub mode: ZoomMode,
    /// Crop side as a fraction of the image side (0.5 is half the width and half the height).
    pub fraction: f32,
    /// The crop is never smaller than this many pixels per side (clamped to the image).
    pub min_crop_px: u32,
    /// Gated mode: minimum move of the click, as a fraction of the image diagonal, to accept the zoom point.
    pub gate: f32,
}

impl Default for ZoomConfig {
    fn default() -> Self {
        Self {
            mode: ZoomMode::Off,
            fraction: 0.5,
            min_crop_px: 256,
            gate: 0.03,
        }
    }
}

impl Default for GrounderConfig {
    fn default() -> Self {
        Self {
            host: ModelHost {
                base_url: "http://127.0.0.1:8081/v1".into(),
                model: "holo-3.1-4b".into(),
                timeout_ms: 30_000,
                ..ModelHost::default()
            },
            words: WordsPlace::After,
            zoom: ZoomConfig::default(),
        }
    }
}

/// Platform executor settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExecutorConfig {
    /// Path to the executor binary. Empty means "look next to the agent
    /// binary, then in `PATH`" using the platform's default file name.
    pub path: String,
    /// Extra arguments passed to the executor.
    pub args: Vec<String>,
    /// Timeout of the MCP `initialize` handshake.
    pub init_timeout_ms: u64,
    /// Default timeout of one `tools/call`.
    pub call_timeout_ms: u64,
    /// Restarts allowed inside `restart_window_s` before giving up.
    pub max_restarts: u32,
    /// Window for counting restarts.
    pub restart_window_s: u64,
    /// Fail startup when tools/list lacks tools the spec lists for this
    /// platform. Off by default while executors are still being built.
    pub strict_tool_list: bool,
    /// Near-miss click snapping in the executor: a coordinate click within this many pixels of an enabled
    /// control (up to 160 x 64) moves to the control's centre. 0 turns it off. Passed to the executor as
    /// `NIGHTFOLL_SNAP_PX`; each snap is logged (from, to, control role).
    pub snap_px: f64,
}

impl Default for ExecutorConfig {
    fn default() -> Self {
        Self {
            path: String::new(),
            args: Vec::new(),
            init_timeout_ms: 5_000,
            call_timeout_ms: 10_000,
            max_restarts: 3,
            restart_window_s: 60,
            strict_tool_list: false,
            snap_px: 4.0,
        }
    }
}

/// Global hotkey.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    /// Push-to-talk chord, for example `ctrl+option+space`.
    pub push_to_talk: String,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            push_to_talk: if Platform::current() == Platform::MacOs {
                "ctrl+option+space".into()
            } else {
                "ctrl+alt+space".into()
            },
        }
    }
}

/// Safety policy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SafetyConfig {
    /// Handling of `risk: confirm` tools.
    pub confirm_policy: ConfirmPolicy,
    /// Most tool calls one request may execute.
    pub max_calls_per_request: usize,
    /// Tools that are always refused.
    pub blocked_tools: Vec<String>,
    /// Seconds to wait for a confirmation answer.
    pub confirm_timeout_s: u64,
    /// Action-time safety floor (deterministic checks right before a pointer or typing action).
    pub floor: FloorConfig,
}

impl Default for SafetyConfig {
    fn default() -> Self {
        Self {
            confirm_policy: ConfirmPolicy::Ask,
            max_calls_per_request: 6,
            blocked_tools: Vec::new(),
            confirm_timeout_s: 15,
            floor: FloorConfig::default(),
        }
    }
}

/// Action-time safety floor. It only looks at the `ui_*` tools (pointer and typing) and never
/// adds a confirmation prompt unless a `proposals` switch is turned on by the user.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FloorConfig {
    /// Master switch.
    pub enabled: bool,
    /// Refuse typing into a password field unless the request asks to enter a password.
    pub secure_field: bool,
    /// Re-read the context and re-plan once when the front app or window changed between the
    /// decision and the action.
    pub target_drift: bool,
    /// Also compare window titles for the drift check (not for browsers, whose titles change).
    pub drift_window_title: bool,
    /// Minimum milliseconds between two synthetic clicks or drags (0 turns pacing off).
    pub click_pacing_ms: u64,
    /// Drop an identical click or non-repeatable hotkey issued twice in a row in one plan.
    pub dedup: bool,
    /// Pause while the user is using the mouse or keyboard.
    pub input_yield: InputYieldConfig,
    /// Emergency abort chord (double Escape).
    pub emergency_abort: EmergencyAbortConfig,
    /// Apps and panes where clicks and typing are refused unless the request names them.
    pub protected: ProtectedConfig,
    /// Extra confirmations the user may switch on. All off by default.
    pub proposals: ProposalsConfig,
}

impl Default for FloorConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            secure_field: true,
            target_drift: true,
            drift_window_title: true,
            click_pacing_ms: 120,
            dedup: true,
            input_yield: InputYieldConfig::default(),
            emergency_abort: EmergencyAbortConfig::default(),
            protected: ProtectedConfig::default(),
            proposals: ProposalsConfig::default(),
        }
    }
}

/// Physical-input yield: wait while the user touches the mouse or keyboard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputYieldConfig {
    /// Needs a real input source on the platform; off until the user trial has passed.
    pub enabled: bool,
    /// The user counts as active when the last real input is younger than this.
    pub quiet_ms: u64,
    /// Time between two re-checks while waiting.
    pub retry_ms: u64,
    /// Give up (stop the request) when one pause lasts this long: the user kept going.
    pub max_wait_ms: u64,
    /// Pauses a request may resume from. The next interruption after these stops it (the
    /// user's rule, 2026-12-20: wait, retry twice, then stop if interrupted again).
    pub max_resumes: u32,
}

impl Default for InputYieldConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            quiet_ms: 700,
            retry_ms: 150,
            max_wait_ms: 8000,
            max_resumes: 2,
        }
    }
}

/// Emergency abort: pressing Escape twice quickly stops the current request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmergencyAbortConfig {
    /// Needs a real key-state source on the platform; off until the user trial has passed.
    pub enabled: bool,
    /// Largest gap between the two presses.
    pub window_ms: u64,
}

impl Default for EmergencyAbortConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            window_ms: 600,
        }
    }
}

/// Protected surfaces. Names match case-insensitively on whole words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProtectedConfig {
    /// Switch for the whole list.
    pub enabled: bool,
    /// Front apps (password managers, terminals, authentication helpers).
    pub apps: Vec<String>,
    /// `"App: pane"` entries, refused when the front app matches `App` and the window title
    /// contains `pane`.
    pub panes: Vec<String>,
    /// Window titles of authentication prompts in any app.
    pub window_titles: Vec<String>,
    /// More entries added by the user, same syntax as `apps`.
    pub extra_apps: Vec<String>,
    /// Surfaces that ask before a tap, swipe or typing instead of refusing (empty on a computer).
    pub ask: AskConfig,
}

/// Surfaces where a tap, a swipe or typing needs a yes first (one yes covers the rest of the
/// request). The phone fills it in (see `ProtectedConfig::android`); the computer lists stay
/// empty. App entries match the front app whole word by whole word, so a package name such as
/// `com.phonepe.app` matches itself and a trailing `*` (`com.sbi.*`) matches every package that
/// starts with those words.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AskConfig {
    /// Apps that always ask: money, brokers, wallets, stores, settings, installers.
    pub apps: Vec<String>,
    /// Lowercase fragments of the focused screen's class name (letters and digits only) that
    /// ask in any app: factory reset, removing an account, device administrators.
    pub screens: Vec<String>,
    /// Messaging and mail apps: ask on a tap or Enter when the request says send, reply, post.
    pub send_apps: Vec<String>,
    /// Dialer and telephony apps: ask on a tap when the request says call or dial.
    pub call_apps: Vec<String>,
}

impl Default for ProtectedConfig {
    fn default() -> Self {
        let v = |xs: &[&str]| xs.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        Self {
            enabled: true,
            apps: v(&[
                // password managers and credential stores
                "1Password",
                "Bitwarden",
                "KeePass",
                "KeePassXC",
                "Dashlane",
                "LastPass",
                "Enpass",
                "NordPass",
                "Proton Pass",
                "Keeper",
                "Keychain Access",
                "Passwords",
                "Credential Manager",
                "Windows Security",
                // terminals are not listed (user decision 2026-12-19); sudo and admin prompts are
                // system authentication helpers (admin password, UAC)
                "SecurityAgent",
                "coreautha",
                "Consent UI",
                "CredentialUIBroker",
                "NightFoll",
            ]),
            panes: v(&[
                "System Settings: Privacy & Security",
                "System Settings: Touch ID & Password",
                "System Settings: Users & Groups",
                "System Preferences: Security & Privacy",
                "Settings: Privacy & security",
                "Settings: Accounts",
            ]),
            window_titles: v(&[
                "Authentication Required",
                "User Account Control",
                "Administrator Name and Password",
                "Enter your password",
                "Enter administrator",
            ]),
            extra_apps: Vec::new(),
            ask: AskConfig::default(),
        }
    }
}

/// Confirmation prompts the user may add. User decision 2026-12-19: emptying the Trash and
/// purchases ask, sending messages and payment fields stay off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProposalsConfig {
    /// Before emptying the Trash or Recycle Bin.
    pub confirm_empty_trash: bool,
    /// Before sending a message or an email.
    pub confirm_send_message: bool,
    /// Before a purchase or payment.
    pub confirm_purchase: bool,
    /// Before typing into a payment field of a web form.
    pub confirm_payment_fields: bool,
}

impl Default for ProposalsConfig {
    fn default() -> Self {
        Self {
            confirm_empty_trash: true,
            confirm_send_message: false,
            confirm_purchase: true,
            confirm_payment_fields: false,
        }
    }
}

/// Fast path settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FastPathConfig {
    /// Enable the deterministic matcher.
    pub enabled: bool,
    /// Volume and brightness step in percentage points when the user gives no
    /// amount ("volume up").
    pub default_step: u8,
    /// Read the Chrome and Edge bookmarks of this user, locally and read-only,
    /// to resolve site names ("open jira"). Never overrides an installed app.
    pub bookmarks: bool,
}

impl Default for FastPathConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            default_step: 10,
            bookmarks: true,
        }
    }
}

/// Live context settings (front app, window and tab, last target).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContextConfig {
    /// Read the front app, window title and browser tab for the fast path and
    /// the planner prompt. Uses only read-only executor getters.
    pub enabled: bool,
    /// Also read window title and browser tab (url, title). Costs one more
    /// executor call and may need Accessibility or browser automation
    /// permission; off keeps only the front app.
    pub rich: bool,
    /// How long the front app stays valid without a refresh, in milliseconds.
    pub max_age_ms: u64,
    /// How long window and tab details stay valid, in milliseconds.
    pub rich_max_age_ms: u64,
    /// Build the machine buckets (all open apps and windows, tabs, installed
    /// apps) and give the planner a short text block about them. Off until
    /// measured.
    pub machine: bool,
    /// Run a request whose reference ("close the other one") resolves to one
    /// thing without asking the planner. Needs `machine`.
    pub ref_fast: bool,
    /// Leave out the open-apps line when the request names an app that is not
    /// running, so the model does not read the list as proof the app is gone.
    /// Needs `machine`.
    pub hide_unlisted: bool,
    /// Resolve "his", "that one", "the second one", "again" on the host from the entity store
    /// and rewrite the request with the thing it names (see `nf_context::entities`).
    pub entity_refs: bool,
    /// Size limit of the text block, in characters (2000 is about 600 tokens).
    pub budget_chars: usize,
    /// Where the installed-app inventory is kept. Empty means
    /// `<data root>/context/inventory.json`.
    pub inventory_path: String,
    /// Also list the newest files of Downloads, Desktop and Documents (names
    /// only).
    pub recent_files: bool,
    /// Session memory.
    pub memory: ContextMemoryConfig,
}

impl Default for ContextConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            rich: true,
            max_age_ms: 3000,
            rich_max_age_ms: 20000,
            machine: false,
            ref_fast: false,
            hide_unlisted: false,
            entity_refs: true,
            budget_chars: 2000,
            inventory_path: String::new(),
            recent_files: false,
            memory: ContextMemoryConfig::default(),
        }
    }
}

/// Screen perception settings (see `docs/design/perception.md`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerceptionConfig {
    /// Master switch. Off: no `[screen]` block, no screen routing, no observe loop.
    pub enabled: bool,
    /// Poll the executor's change stream (`perception_poll`) when it offers one. Off: fixed
    /// short waits after actions and no events.
    pub stream: bool,
    /// Hard cap of the `[screen]` block, in tokens (planner window 16k, tool prompt about 6.1k).
    pub budget_tokens: usize,
    /// Longest element label shown, in characters.
    pub max_label_chars: usize,
    /// Rounds of the observe-act-verify loop, counting the first.
    pub max_rounds: usize,
    /// Wait for a change to start after a click or key, in milliseconds.
    pub start_wait_ms: u64,
    /// Wait for a change to start after `app_open` or `app_focus`.
    pub launch_wait_ms: u64,
    /// Quiet time that counts as settled.
    pub settle_ms: u64,
    /// Hard cap of one settle wait.
    pub settle_cap_ms: u64,
    /// Poll interval while waiting.
    pub poll_ms: u64,
    /// Visual changes below this significance (0 to 1) are ignored.
    pub min_significance: f64,
    /// Wall cap of the whole loop for one request.
    pub loop_cap_ms: u64,
    /// After a fast-path action, watch for a dialog or chooser window and, if one blocks, let
    /// the planner see it. Never delays the first action.
    pub verify_fast: bool,
    /// Click an accessibility ref directly when a request names one clear element on screen.
    pub direct_click: bool,
    /// Use the vision grounder when no accessibility element matches a screen request.
    pub vision_fallback: bool,
    /// A screen read is reused for this long while the change stream reports nothing new and no
    /// action ran since, in milliseconds. 0 (the default) reads the tree again for every request:
    /// a missed event must not leave an old tree in front of the planner.
    /// Without a change stream the short fixed reuse windows apply instead.
    pub tree_clean_ms: u64,
    /// A notification banner counts as recent for this long, in milliseconds.
    pub banner_ttl_ms: u64,
}

impl Default for PerceptionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            stream: true,
            budget_tokens: 1500,
            max_label_chars: 60,
            max_rounds: 4,
            start_wait_ms: 700,
            launch_wait_ms: 1500,
            settle_ms: 250,
            settle_cap_ms: 2500,
            poll_ms: 150,
            min_significance: 0.25,
            loop_cap_ms: 12_000,
            verify_fast: true,
            direct_click: true,
            vision_fallback: true,
            tree_clean_ms: 0,
            banner_ttl_ms: 10_000,
        }
    }
}

/// What the user is attending to (see `docs/design/attention.md`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AttentionConfig {
    /// Master switch for the attention routes (on-screen first, short-video swipes, social
    /// actions, reading the attended window). Needs the executor extra `attention_read`.
    pub enabled: bool,
    /// Put a compact `[attention]` summary into the planner context. Off by default: it changes
    /// the planner prompt, which the live regression has to clear first.
    pub planner_block: bool,
    /// Longest `[attention]` summary, in characters.
    pub summary_chars: usize,
    /// Windows whose elements are read per request.
    pub trees: usize,
    /// Elements read per window.
    pub max_nodes: usize,
    /// A read younger than this is reused, in milliseconds.
    pub reuse_ms: u64,
    /// "open X" with nothing visible and nothing known: ground X on the attended window.
    pub ground: bool,
    /// "swipe", "next video" in a Shorts, Reels or TikTok window move one item.
    pub short_video: bool,
    /// Like, comments, save, share on the item in view.
    pub social: bool,
}

impl Default for AttentionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            planner_block: false,
            summary_chars: 500,
            trees: 3,
            max_nodes: 400,
            reuse_ms: 1200,
            ground: true,
            short_video: true,
            social: true,
        }
    }
}

/// Pointer precision: what may become a click (see `docs/design/pointer-precision.md`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PointerConfig {
    /// A planner `ui_click`, `ui_move`, `ui_drag` or `ui_scroll` with raw `x`,`y` is a guess (the
    /// planner never sees frames). On: such a point is kept only when the user said the numbers or
    /// it lies in an element the planner was shown whose label fits the request; otherwise it
    /// becomes a description of the target taken from the request and is looked up on the screen.
    pub guard_planner_points: bool,
    /// Check a grounder point before clicking: an accessibility element under it that fits the
    /// description confirms it, otherwise a second pass (zoom) must agree with the first.
    /// Disagreement is a question, never a click.
    pub verify: bool,
    /// Largest distance between the two passes, as a fraction of the image diagonal.
    pub agree: f32,
    /// Smallest first-pass confidence (mean probability of the point's digits, from the grounder's
    /// log probabilities) at which a point no accessibility element confirms may be clicked;
    /// below it the agent asks. 0 turns the check off. Servers that send no log probabilities
    /// skip it. Calibrated live on the GUIrilla clean test split against the served laptop host
    /// (median confidence 0.71; below 0.62 is the least sure 29 percent of points), together
    /// with `agree`, by split halves; see `docs/design/pointer-precision.md`. Recalibrate from
    /// the records when the served model changes.
    pub min_conf: f32,
    /// A first pass at least this confident is clicked without the second pass (when no
    /// accessibility element confirmed it already). On the 426 clean GUIrilla rows served by the
    /// laptop host the second pass never vetoed a wrong point above 0.70 (190 rows, 3 wrong, 1
    /// veto of a right point), so skipping it there keeps precision at 0.964 and the false-click
    /// rate at 0.026 and takes the grounder calls per request from 1.73 to 1.28
    /// (`docs/design/pointer-precision.md`, section 2c). 0 always runs the second pass.
    pub skip_verify_conf: f32,
    /// Resolve a point that fails the checks above from what the machine holds (accessibility
    /// elements, on-screen text, the conversation, elimination, a vote of zoomed passes) before
    /// asking the user; the question that remains names the candidates. Off: ask at once.
    /// `docs/design/pointer-precision.md` section 2b.
    pub cascade: bool,
    /// Allow the cascade's model step: zoomed re-grounding passes at several scales whose
    /// majority resolves the point. Costs `len(vote_scales)` grounder calls per candidate point
    /// (about 2 s each on the laptop host), only on points the cheaper steps did not resolve.
    pub vote: bool,
    /// In place of the vote: one look at a part of the screen with all its pixels, which must agree
    /// with the first point and be sure of itself. Off
    /// until it is measured.
    pub sharp: bool,
    /// For a press, look at the window in front alone, with all its pixels, and not at the whole
    /// screen with one pixel a point. Off until it is measured.
    pub window: bool,
    /// Read the text of the front window off the screen beside the pointing model: a line that says
    /// just the name asked for is the target. Off until it is measured.
    pub read: bool,
    /// Crop sizes of the vote passes, as fractions of each image side.
    pub vote_scales: Vec<f32>,
    /// Fewest agreeing passes (the first and second pass count) that make a vote.
    pub vote_min: u32,
    /// Save one debug record per grounded click under `record_dir` (screenshot, target text,
    /// candidates, chosen point). Off by default; the demo launcher turns it on.
    pub record: bool,
    /// Directory of the records; empty means `~/nightfoll-data/pointing`.
    pub record_dir: String,
    /// Longest side of the saved screenshot, in pixels.
    pub record_max_side: u32,
}

impl Default for PointerConfig {
    fn default() -> Self {
        Self {
            guard_planner_points: true,
            verify: true,
            agree: 0.05,
            min_conf: 0.62,
            skip_verify_conf: 0.70,
            cascade: true,
            vote: true,
            sharp: false,
            window: false,
            read: false,
            vote_scales: vec![0.5, 0.33, 0.22],
            vote_min: 3,
            record: false,
            record_dir: String::new(),
            record_max_side: 960,
        }
    }
}

/// Generic app skills: typing into the message box or search box, sending, replying, reacting
/// (see `docs/design/compose-send.md`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ComposeConfig {
    /// Master switch. Off: these requests go to the planner as before.
    pub enabled: bool,
    /// Send a message the user explicitly told to send after a short cancellable countdown, when
    /// every check passed (text read back, right chat, nothing ambiguous). Off: always ask.
    pub auto_send: bool,
    /// The countdown before an automatic send, in milliseconds. "stop", double Escape or touching
    /// the mouse or keyboard cancels it.
    pub auto_send_ms: u64,
    /// A draft the agent typed can be sent by a later "send it" for this long, in seconds.
    pub draft_ttl_s: u64,
    /// Most moves of one skill.
    pub max_steps: u32,
}

impl Default for ComposeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_send: true,
            auto_send_ms: 2500,
            draft_ttl_s: 60,
            max_steps: 14,
        }
    }
}

/// Verified chains and search-then-select.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChainsConfig {
    /// Postcondition checks after each step of a chain (one extra screen read per step).
    pub verify: bool,
    /// Search-then-select for requests that describe their target ("the video of ...").
    pub search: bool,
    /// Wait after a step before reading the screen, in milliseconds.
    pub settle_ms: u64,
    /// A request of two or more steps runs as a task: a ledger, every step checked on screen, one
    /// replan, a stop and report where it fails. Single commands are not affected.
    pub tasks: bool,
}

impl Default for ChainsConfig {
    fn default() -> Self {
        Self {
            verify: false,
            search: false,
            settle_ms: 300,
            tasks: true,
        }
    }
}

/// A colour of the board or of the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BoardColor {
    /// Work it out from the screen.
    #[default]
    Auto,
    /// White.
    White,
    /// Black.
    Black,
}

/// How the board is found on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BoardLocate {
    /// The accessibility tree first, then the grounder.
    #[default]
    Auto,
    /// Only the accessibility tree.
    Ax,
    /// Only the grounder (two corner points).
    Grounder,
}

/// Dragging and board games (see `docs/design/board-games.md`): "drag X to Y" and chess moves
/// made as drags, and how the drag is paced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BoardConfig {
    /// "drag X to Y", "move X onto Y", "drop it on Y" are planned as `ui_drag` between two
    /// described points and checked with a before and after picture. Off: they go to the planner.
    pub drag: bool,
    /// Chess commands ("move the pawn forward", "castle", "play a random move", "undo") when a
    /// chess game is in front.
    pub chess: bool,
    /// How long a drag takes from press to release, in milliseconds. Games ignore a drag that
    /// teleports.
    pub drag_ms: u64,
    /// How long the button is held on the piece before the drag starts, in milliseconds.
    pub hold_ms: u64,
    /// Wait for the screen to settle after a move before looking at it, in milliseconds.
    pub settle_ms: u64,
    /// How long to wait for the opponent's reply after our move, in milliseconds; 0 does not wait.
    pub reply_wait_ms: u64,
    /// How often the screen is looked at while waiting for the reply, in milliseconds.
    pub reply_poll_ms: u64,
    /// A drag that moved nothing is retried once as a click on the piece and a click on the square.
    pub click_fallback: bool,
    /// Look at the picture before and after to say whether a drag or a move worked.
    pub verify: bool,
    /// Which colour is at the bottom of the screen. `auto` reads it from the starting position
    /// and otherwise takes white.
    pub orientation: BoardColor,
    /// Which colour the user plays. `auto` is the colour at the bottom of the screen.
    pub side: BoardColor,
    /// The side of one square in screen units, when known (0: measure it). A board whose
    /// squares are far from this is not accepted.
    pub square_px: u32,
    /// How the board is found.
    pub locate: BoardLocate,
}

impl Default for BoardConfig {
    fn default() -> Self {
        Self {
            drag: true,
            chess: true,
            drag_ms: 500,
            hold_ms: 120,
            settle_ms: 450,
            reply_wait_ms: 3500,
            reply_poll_ms: 450,
            click_fallback: true,
            verify: true,
            orientation: BoardColor::Auto,
            side: BoardColor::Auto,
            square_px: 0,
            locate: BoardLocate::Auto,
        }
    }
}

/// Session memory settings: earlier requests, what they touched and the
/// compacted history. Local only; never holds window contents or typed text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContextMemoryConfig {
    /// Master switch for the memory (the off switch).
    pub enabled: bool,
    /// Requests kept in full before they are folded into entities.
    pub keep_turns: usize,
    /// Minutes a request stays visible.
    pub turn_ttl_min: u64,
    /// Minutes a touched app, tab or file stays visible.
    pub entity_ttl_min: u64,
    /// Keep the compacted layer between runs.
    pub persist: bool,
    /// File of the compacted layer. Empty means `<data root>/context/memory.json`.
    pub path: String,
}

impl Default for ContextMemoryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            keep_turns: 4,
            turn_ttl_min: 30,
            entity_ttl_min: 120,
            persist: false,
            path: String::new(),
        }
    }
}

/// Long-horizon history: an on-device diary of app, window title, URL, file and request text
/// grouped into episodes, and the trail and baton blocks built from it. Off by default.
/// Never holds pixels or typed text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryConfig {
    /// Master switch. Off: nothing is recorded, nothing is read, no file is created.
    pub enabled: bool,
    /// SQLite file. Empty means `<data root>/context/history.db`.
    pub path: String,
    /// Days an episode (its goal, entities and resume state) is kept before it is deleted.
    pub retention_days: u32,
    /// Days the raw events of an episode are kept (the episode row outlives them).
    pub event_days: u32,
    /// Days a finished episode is kept.
    pub done_days: u32,
    /// Days an abandoned episode (suspended with nothing left open) is kept.
    pub abandoned_days: u32,
    /// Keep the URL path next to the host (never the query or fragment).
    pub store_url_paths: bool,
    /// Keep the text of the user's requests (secrets become `[hidden]` either way).
    pub store_requests: bool,
    /// Keep file paths reported by the platform adapter.
    pub store_paths: bool,
    /// Minutes of silence that end an episode.
    pub idle_gap_min: u32,
    /// Seconds: a short visit to another app that returns to the episode is folded back in.
    pub detour_secs: u32,
    /// Minutes of work after which a suspended episode counts as unfinished business.
    pub substantial_min: u32,
    /// Windows listed in the trail block.
    pub trail_windows: usize,
    /// Requests listed in the trail block.
    pub trail_requests: usize,
    /// Hard cap of the trail block, in estimated tokens.
    pub trail_budget_tokens: usize,
    /// Hard cap of the baton card, in estimated tokens.
    pub baton_budget_tokens: usize,
    /// Score a candidate episode needs to be offered (0 to 1).
    pub baton_threshold: f64,
    /// Lead over the second candidate below which the user is asked instead (0 to 1).
    pub baton_margin: f64,
    /// Local time zone offset from UTC in minutes, for "this morning". Empty: the agent asks
    /// the operating system.
    pub utc_offset_min: Option<i32>,
    /// Apps never recorded (password managers and the like), matched on the app name.
    pub deny_apps: Vec<String>,
}

impl Default for HistoryConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            path: String::new(),
            retention_days: 30,
            event_days: 7,
            done_days: 7,
            abandoned_days: 3,
            store_url_paths: true,
            store_requests: true,
            store_paths: true,
            idle_gap_min: 10,
            detour_secs: 180,
            substantial_min: 5,
            trail_windows: 3,
            trail_requests: 4,
            trail_budget_tokens: 600,
            baton_budget_tokens: 300,
            baton_threshold: 0.5,
            baton_margin: 0.12,
            utc_offset_min: None,
            deny_apps: [
                "1Password",
                "Bitwarden",
                "KeePassXC",
                "Dashlane",
                "LastPass",
                "Keychain Access",
                "Passwords",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
        }
    }
}

/// Telemetry sink settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TelemetryConfig {
    /// Write JSONL logs.
    pub enabled: bool,
    /// Log directory. Empty means `~/nightfoll-data/logs`.
    pub dir: String,
    /// Size of one log file before rotation, in MiB.
    pub max_file_mb: u64,
    /// Number of rotated files kept (plus the active one).
    pub max_files: usize,
    /// Level filter in `tracing` syntax, for example `info,nf_mcp=debug`.
    pub level: String,
}

impl Default for TelemetryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            dir: String::new(),
            max_file_mb: 16,
            max_files: 5,
            level: "info".into(),
        }
    }
}

/// Which speech recognizer runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SttEngine {
    /// Parakeet-TDT through sherpa-onnx, in process (fast, about 0.4 s, weaker on names).
    Parakeet,
}

impl SttEngine {
    /// Parse `parakeet` (any case). Parakeet is the only engine; the trait of `nf-voice` is the
    /// place another one comes back.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "parakeet" => Some(Self::Parakeet),
            _ => None,
        }
    }

    /// Lowercase name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Parakeet => "parakeet",
        }
    }
}

/// Speech recognition settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SttConfig {
    /// `"parakeet"`, the only engine. Override: `NIGHTFOLL_STT_ENGINE`.
    pub engine: SttEngine,
    /// Spoken language code. For a Latin-script language (the default `"en"`) a transcript that
    /// comes back in another script is transliterated (Cyrillic) or dropped with a "say again".
    pub language: String,
    /// How readily a transcript span is replaced by a vocabulary term: 0.0 off, 1.0 aggressive.
    /// Override: `NIGHTFOLL_STT_FUZZINESS`.
    pub fuzziness: f64,
    /// Added to a match score for a term read from the screen now.
    pub boost_visible: f64,
    /// Added for a running application.
    pub boost_running: f64,
    /// Added for a chat or contact name.
    pub boost_chat: f64,
    /// Added for a well-known site or section ("YouTube Shorts").
    pub boost_site: f64,
    /// Added for an installed application.
    pub boost_installed: f64,
    /// Added for the fixed command vocabulary.
    pub boost_lexicon: f64,
    /// Speech models directory (Parakeet folder, Silero VAD). Empty means
    /// `~/nightfoll-data/voice/models`.
    pub models_dir: String,
    /// Parakeet folder inside `models_dir`.
    pub parakeet_model: String,
    /// Milliseconds between vocabulary refreshes while `listen` runs (reads the app, window
    /// and tab lists; 0 builds the vocabulary from what is cached and reads nothing).
    pub vocab_refresh_ms: u64,
    /// Largest recognizer prompt (names for biasing), in tokens.
    pub prompt_tokens: usize,
    /// Store every utterance as a WAV under `~/nightfoll-data/voice/utterances/` (off by
    /// default) so a later session can compare bigger recognizers on real audio.
    pub save_audio: bool,
}

impl Default for SttConfig {
    fn default() -> Self {
        Self {
            engine: SttEngine::Parakeet,
            language: "en".into(),
            fuzziness: 0.6,
            boost_visible: 0.10,
            boost_running: 0.06,
            boost_chat: 0.04,
            boost_site: 0.04,
            boost_installed: 0.0,
            boost_lexicon: -0.02,
            models_dir: String::new(),
            parakeet_model: "parakeet-v3-int8".into(),
            vocab_refresh_ms: 2000,
            prompt_tokens: 200,
            save_audio: false,
        }
    }
}

impl SttConfig {
    /// The per-source score boosts, in the order visible, running, chat, site, installed, lexicon.
    pub fn corrector_values(&self) -> [f64; 6] {
        [
            self.boost_visible,
            self.boost_running,
            self.boost_chat,
            self.boost_site,
            self.boost_installed,
            self.boost_lexicon,
        ]
    }

    /// Speech models directory after applying the default.
    pub fn models_path(&self) -> PathBuf {
        if self.models_dir.is_empty() {
            Config::data_root().join("voice").join("models")
        } else {
            PathBuf::from(&self.models_dir)
        }
    }

    /// Directory of saved utterances.
    pub fn audio_dir(&self) -> PathBuf {
        Config::data_root().join("voice").join("utterances")
    }
}

/// The complete configuration.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Planner LLM.
    pub planner: PlannerConfig,
    /// Vision grounder.
    pub grounder: GrounderConfig,
    /// Platform executor.
    pub executor: ExecutorConfig,
    /// The separate NightFoll cursor on the Mac and how coordinate input reaches apps.
    pub cursor: CursorConfig,
    /// Global hotkey.
    pub hotkey: HotkeyConfig,
    /// Safety policy.
    pub safety: SafetyConfig,
    /// Fast path.
    pub fastpath: FastPathConfig,
    /// Live context.
    pub context: ContextConfig,
    /// Screen perception: the change stream, the `[screen]` block and the observe-act-verify loop.
    pub perception: PerceptionConfig,
    /// What the user attends to: ranked visible windows, on-screen first, short videos, social.
    pub attention: AttentionConfig,
    /// Pointer precision: planner coordinates, grounder checks, debug records.
    pub pointer: PointerConfig,
    /// Generic app skills: compose, send, reply, react, in-app search.
    pub compose: ComposeConfig,
    /// Dragging and board games.
    pub board: BoardConfig,
    /// Command gate, verified chains and search-then-select.
    pub chains: ChainsConfig,
    /// Long-horizon history (off by default).
    pub history: HistoryConfig,
    /// Telemetry.
    pub telemetry: TelemetryConfig,
    /// Speech recognition: engine, vocabulary correction, saved audio.
    pub stt: SttConfig,
    /// The phone as a second executor.
    pub devices: DevicesConfig,
    /// Optional path of a `tools.json` replacing the embedded catalogue.
    pub tools_spec: Option<String>,
}

impl Config {
    /// Default config file location for this OS, if a home directory exists.
    pub fn default_path() -> Option<PathBuf> {
        // dirs::config_dir() is ~/Library/Application Support on macOS, not the documented
        // ~/.config, so the file the docs point at was silently ignored there.
        if cfg!(windows) {
            dirs::config_dir().map(|d| d.join("nightfoll").join("config.toml"))
        } else {
            dirs::home_dir().map(|h| h.join(".config").join("nightfoll").join("config.toml"))
        }
    }

    /// Default data root, `~/nightfoll-data`.
    pub fn data_root() -> PathBuf {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("nightfoll-data")
    }

    /// Inventory file after applying the default.
    pub fn inventory_file(&self) -> PathBuf {
        if self.context.inventory_path.is_empty() {
            Self::data_root().join("context").join("inventory.json")
        } else {
            PathBuf::from(&self.context.inventory_path)
        }
    }

    /// Memory file after applying the default.
    pub fn memory_file(&self) -> PathBuf {
        if self.context.memory.path.is_empty() {
            Self::data_root().join("context").join("memory.json")
        } else {
            PathBuf::from(&self.context.memory.path)
        }
    }

    /// History database after applying the default.
    pub fn history_file(&self) -> PathBuf {
        if self.history.path.is_empty() {
            Self::data_root().join("context").join("history.db")
        } else {
            PathBuf::from(&self.history.path)
        }
    }

    /// Log directory after applying the default.
    pub fn log_dir(&self) -> PathBuf {
        if self.telemetry.dir.is_empty() {
            Self::data_root().join("logs")
        } else {
            PathBuf::from(&self.telemetry.dir)
        }
    }

    /// Parse TOML text (no environment overrides, no validation).
    pub fn from_toml(text: &str, origin: &str) -> Result<Self, ConfigError> {
        toml::from_str(text).map_err(|e| ConfigError::Parse {
            path: origin.into(),
            message: e.to_string(),
        })
    }

    /// Load from `path`, or from the default path when `None`. A missing
    /// default file yields defaults; a missing explicit file is an error.
    /// Environment overrides are applied and the result validated.
    pub fn load(path: Option<&Path>) -> Result<Self, ConfigError> {
        let env_path = std::env::var_os("NIGHTFOLL_CONFIG").map(PathBuf::from);
        let explicit = path.map(Path::to_path_buf).or(env_path);
        let mut cfg = match &explicit {
            Some(p) => Self::read_file(p)?,
            None => match Self::default_path() {
                Some(p) if p.exists() => Self::read_file(&p)?,
                _ => Config::default(),
            },
        };
        cfg.apply_env(|k| std::env::var(k).ok());
        cfg.validate()?;
        Ok(cfg)
    }

    fn read_file(p: &Path) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(p).map_err(|source| ConfigError::Io {
            path: p.display().to_string(),
            source,
        })?;
        Self::from_toml(&text, &p.display().to_string())
    }

    /// Apply `NIGHTFOLL_*` overrides read through `get` (injectable for tests).
    pub fn apply_env(&mut self, get: impl Fn(&str) -> Option<String>) {
        if let Some(v) = get("NIGHTFOLL_PLANNER_URL") {
            self.planner.host.base_url = v;
        }
        if let Some(v) = get("NIGHTFOLL_PLANNER_MODEL") {
            self.planner.host.model = v;
        }
        if let Some(v) = get("NIGHTFOLL_PHONE_EXECUTOR").filter(|v| !v.is_empty()) {
            self.devices.phone.executor = v;
        }
        if let Some(v) = get("NIGHTFOLL_PHONE_SERIAL").filter(|v| !v.is_empty()) {
            self.devices.phone.serial = v;
        }
        if let Some(v) = get("NIGHTFOLL_GROUNDER_URL") {
            self.grounder.host.base_url = v;
        }
        if let Some(v) = get("NIGHTFOLL_GROUNDER_MODEL") {
            self.grounder.host.model = v;
        }
        match get("NIGHTFOLL_GROUNDER_ZOOM").as_deref() {
            Some("off") => self.grounder.zoom.mode = ZoomMode::Off,
            Some("always") => self.grounder.zoom.mode = ZoomMode::Always,
            Some("gated") => self.grounder.zoom.mode = ZoomMode::Gated,
            _ => {}
        }
        if let Some(n) = get("NIGHTFOLL_PLANNER_TIMEOUT_MS").and_then(|v| v.parse().ok()) {
            self.planner.host.timeout_ms = n;
        }
        if let Some(n) = get("NIGHTFOLL_GROUNDER_TIMEOUT_MS").and_then(|v| v.parse().ok()) {
            self.grounder.host.timeout_ms = n;
        }
        if let Some(n) = get("NIGHTFOLL_MODEL_RETRIES").and_then(|v| v.parse().ok()) {
            self.planner.host.retries = n;
            self.grounder.host.retries = n;
        }
        if let Some(v) = get("NIGHTFOLL_SNAP_PX") {
            match v.trim().to_ascii_lowercase().as_str() {
                "off" | "false" | "no" => self.executor.snap_px = 0.0,
                n => {
                    if let Ok(n) = n.parse() {
                        self.executor.snap_px = n;
                    }
                }
            }
        }
        self.cursor.apply_env(&get);
        if let Some(v) = get("NIGHTFOLL_EXECUTOR") {
            self.executor.path = v;
        }
        if let Some(e) = get("NIGHTFOLL_STT_ENGINE").and_then(|v| SttEngine::parse(&v)) {
            self.stt.engine = e;
        }
        if let Some(f) = get("NIGHTFOLL_STT_FUZZINESS").and_then(|v| v.trim().parse().ok()) {
            self.stt.fuzziness = f;
        }
        if let Some(v) = get("NIGHTFOLL_LOG_DIR") {
            self.telemetry.dir = v;
        }
        if let Some(v) = get("NIGHTFOLL_CONFIRM_POLICY") {
            match v.as_str() {
                "ask" => self.safety.confirm_policy = ConfirmPolicy::Ask,
                "deny" => self.safety.confirm_policy = ConfirmPolicy::Deny,
                "allow" => self.safety.confirm_policy = ConfirmPolicy::Allow,
                _ => {}
            }
        }
    }

    /// Resolve the executor binary: configured path, else next to the running
    /// executable, else the bare file name for `PATH` lookup.
    pub fn executor_path(&self, platform: Platform) -> PathBuf {
        if !self.executor.path.is_empty() {
            return PathBuf::from(&self.executor.path);
        }
        let name = platform.executor_binary();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let candidate = dir.join(name);
                if candidate.exists() {
                    return candidate;
                }
            }
        }
        PathBuf::from(name)
    }

    /// Path of `nf-exec-android`: the configured one, else next to the running executable, else
    /// the bare name for `PATH` lookup.
    pub fn phone_executor_path(&self) -> PathBuf {
        if !self.devices.phone.executor.is_empty() {
            return PathBuf::from(&self.devices.phone.executor);
        }
        let name = Platform::Android.executor_binary();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let candidate = dir.join(name);
                if candidate.exists() {
                    return candidate;
                }
            }
        }
        PathBuf::from(name)
    }

    /// Check every field and report all problems at once.
    pub fn validate(&self) -> Result<(), ConfigError> {
        let mut errs = Vec::new();
        check_host("planner", &self.planner.host, &mut errs);
        check_host("grounder", &self.grounder.host, &mut errs);
        let z = &self.grounder.zoom;
        if !(0.1..=1.0).contains(&z.fraction) {
            errs.push("grounder.zoom.fraction must be within 0.1..=1.0".into());
        }
        if !(32..=4096).contains(&z.min_crop_px) {
            errs.push("grounder.zoom.min_crop_px must be within 32..=4096".into());
        }
        if !(0.0..=1.0).contains(&z.gate) {
            errs.push("grounder.zoom.gate must be within 0.0..=1.0".into());
        }
        if !(0.0..=2.0).contains(&self.planner.temperature) {
            errs.push("planner.temperature must be within 0.0..=2.0".into());
        }
        if self.planner.max_tokens == 0 || self.planner.max_tokens > 8192 {
            errs.push("planner.max_tokens must be within 1..=8192".into());
        }
        if self.planner.repair_retries > 3 {
            errs.push("planner.repair_retries must be at most 3".into());
        }
        if !(2..=6).contains(&self.planner.prompt_version) {
            errs.push("planner.prompt_version must be 2, 3, 4, 5 or 6".into());
        }
        if !(200..=6000).contains(&self.context.budget_chars) {
            errs.push("context.budget_chars must be within 200..=6000".into());
        }
        let m = &self.context.memory;
        if !(1..=10).contains(&m.keep_turns) {
            errs.push("context.memory.keep_turns must be within 1..=10".into());
        }
        if m.turn_ttl_min == 0 || m.entity_ttl_min == 0 {
            errs.push("context.memory time to live must be greater than 0".into());
        }
        if self.context.hide_unlisted && !self.context.machine {
            errs.push("context.hide_unlisted needs context.machine".into());
        }
        if self.context.ref_fast && !self.context.machine {
            errs.push("context.ref_fast needs context.machine".into());
        }
        let h = &self.history;
        if h.retention_days == 0 || h.event_days == 0 || h.done_days == 0 || h.abandoned_days == 0 {
            errs.push("history retention days must be greater than 0".into());
        }
        if !(1..=240).contains(&h.idle_gap_min) {
            errs.push("history.idle_gap_min must be within 1..=240".into());
        }
        if h.trail_windows > 10 || h.trail_requests > 10 {
            errs.push("history.trail_windows and trail_requests must be at most 10".into());
        }
        if !(50..=2000).contains(&h.trail_budget_tokens)
            || !(50..=1000).contains(&h.baton_budget_tokens)
        {
            errs.push(
                "history token budgets must be within 50..=2000 (trail), 50..=1000 (baton)".into(),
            );
        }
        if !(0.0..=1.0).contains(&h.baton_threshold) || !(0.0..=1.0).contains(&h.baton_margin) {
            errs.push("history.baton_threshold and baton_margin must be within 0.0..=1.0".into());
        }
        if h.utc_offset_min
            .is_some_and(|m| !(-14 * 60..=14 * 60).contains(&m))
        {
            errs.push("history.utc_offset_min must be within -840..=840".into());
        }
        if self.planner.recent_actions > 20 {
            errs.push("planner.recent_actions must be at most 20".into());
        }
        if self.executor.init_timeout_ms == 0 || self.executor.call_timeout_ms == 0 {
            errs.push("executor timeouts must be greater than 0".into());
        }
        if self.executor.call_timeout_ms > 120_000 {
            errs.push("executor.call_timeout_ms must be at most 120000".into());
        }
        if !(0.0..=64.0).contains(&self.executor.snap_px) {
            errs.push("executor.snap_px must be within 0..=64 (0 is off)".into());
        }
        errs.extend(self.cursor.problems());
        if self.executor.max_restarts > 10 {
            errs.push("executor.max_restarts must be at most 10".into());
        }
        if self.safety.max_calls_per_request == 0 || self.safety.max_calls_per_request > 50 {
            errs.push("safety.max_calls_per_request must be within 1..=50".into());
        }
        if self.safety.confirm_timeout_s == 0 || self.safety.confirm_timeout_s > 300 {
            errs.push("safety.confirm_timeout_s must be within 1..=300".into());
        }
        let f = &self.safety.floor;
        if f.click_pacing_ms > 5000 {
            errs.push("safety.floor.click_pacing_ms must be at most 5000".into());
        }
        if f.input_yield.quiet_ms == 0 || f.input_yield.quiet_ms > 10_000 {
            errs.push("safety.floor.input_yield.quiet_ms must be within 1..=10000".into());
        }
        if f.input_yield.retry_ms == 0 || f.input_yield.max_wait_ms > 30_000 {
            errs.push(
                "safety.floor.input_yield retry_ms must be above 0 and max_wait_ms at most 30000"
                    .into(),
            );
        }
        if f.input_yield.max_resumes > 10 {
            errs.push("safety.floor.input_yield.max_resumes must be at most 10".into());
        }
        if f.emergency_abort.window_ms == 0 || f.emergency_abort.window_ms > 5000 {
            errs.push("safety.floor.emergency_abort.window_ms must be within 1..=5000".into());
        }
        if self.fastpath.default_step == 0 || self.fastpath.default_step > 50 {
            errs.push("fastpath.default_step must be within 1..=50".into());
        }
        if self.telemetry.max_file_mb == 0 || self.telemetry.max_file_mb > 1024 {
            errs.push("telemetry.max_file_mb must be within 1..=1024".into());
        }
        if !(0.0..=1.0).contains(&self.stt.fuzziness) {
            errs.push("stt.fuzziness must be within 0.0..=1.0".into());
        }
        if !(16..=220).contains(&self.stt.prompt_tokens) {
            errs.push("stt.prompt_tokens must be within 16..=220".into());
        }
        if self.stt.language.trim().is_empty() {
            errs.push("stt.language must not be empty".into());
        }
        if self.telemetry.max_files > 100 {
            errs.push("telemetry.max_files must be at most 100".into());
        }
        if let Err(e) = validate_chord(&self.hotkey.push_to_talk) {
            errs.push(format!("hotkey.push_to_talk: {e}"));
        }
        errs.extend(self.devices.problems());
        if errs.is_empty() {
            Ok(())
        } else {
            Err(ConfigError::Invalid(errs))
        }
    }
}

fn check_host(name: &str, h: &ModelHost, errs: &mut Vec<String>) {
    if !(h.base_url.starts_with("http://") || h.base_url.starts_with("https://")) {
        errs.push(format!(
            "{name}.base_url must start with http:// or https://"
        ));
    }
    if h.base_url.ends_with("/chat/completions") {
        errs.push(format!(
            "{name}.base_url must stop at /v1, not include /chat/completions"
        ));
    }
    if h.model.trim().is_empty() {
        errs.push(format!("{name}.model must not be empty"));
    }
    if h.timeout_ms == 0 || h.timeout_ms > 300_000 {
        errs.push(format!("{name}.timeout_ms must be within 1..=300000"));
    }
    if h.connect_timeout_ms == 0 || h.connect_timeout_ms > 60_000 {
        errs.push(format!(
            "{name}.connect_timeout_ms must be within 1..=60000"
        ));
    }
    if h.health_timeout_ms == 0 || h.health_timeout_ms > 60_000 {
        errs.push(format!("{name}.health_timeout_ms must be within 1..=60000"));
    }
    if h.retries > 5 {
        errs.push(format!("{name}.retries must be at most 5"));
    }
    if h.retry_backoff_ms > 10_000 {
        errs.push(format!("{name}.retry_backoff_ms must be at most 10000"));
    }
}

/// Check a hotkey chord such as `ctrl+option+space`: at least one key and
/// non-empty parts separated by `+`.
pub fn validate_chord(chord: &str) -> Result<(), String> {
    if chord.trim().is_empty() {
        return Err("must not be empty".into());
    }
    let parts: Vec<&str> = chord.split('+').map(str::trim).collect();
    if parts.iter().any(|p| p.is_empty()) {
        return Err("empty key name in chord".into());
    }
    if parts.len() < 2 {
        return Err("needs at least one modifier and a key".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_v6_order_b_is_the_default() {
        let c = Config::default();
        assert_eq!(c.planner.prompt_version, 6);
        assert_eq!(c.planner.prompt6_order, "B");
        assert!(c.validate().is_ok());
        let mut old = Config::default();
        old.planner.prompt_version = 3;
        assert!(old.validate().is_ok());
    }

    #[test]
    fn stt_defaults_parse_and_override() {
        let c = Config::default();
        assert_eq!(c.stt.engine, SttEngine::Parakeet);
        assert!(!c.stt.save_audio);
        // The default is the knee of the curve in evals/stt/fuzziness.md.
        assert!((c.stt.fuzziness - 0.6).abs() < 1e-9);
        let c = Config::from_toml(
            "[stt]\nengine = \"parakeet\"\nfuzziness = 0.3\nsave_audio = true\n",
            "t",
        )
        .unwrap();
        assert_eq!(c.stt.engine, SttEngine::Parakeet);
        assert!((c.stt.fuzziness - 0.3).abs() < 1e-9);
        assert!(c.stt.save_audio);
        let mut c = Config::default();
        c.apply_env(|k| match k {
            "NIGHTFOLL_STT_ENGINE" => Some("Parakeet".into()),
            "NIGHTFOLL_STT_FUZZINESS" => Some("0.9".into()),
            _ => None,
        });
        assert_eq!(c.stt.engine, SttEngine::Parakeet);
        assert!((c.stt.fuzziness - 0.9).abs() < 1e-9);
        c.stt.fuzziness = 1.5;
        assert!(c.validate().is_err());
        assert!(Config::from_toml("[stt]\nengine = \"vosk\"\n", "t").is_err());
        // the engines that were removed are unknown now
        for gone in ["bark", "whisper"] {
            assert!(
                Config::from_toml(&format!("[stt]\nengine = \"{gone}\"\n"), "t").is_err(),
                "{gone}"
            );
        }
        assert_eq!(Config::default().stt.language, "en");
        assert!(Config::from_toml("[stt]\nlanguage = \"\"\n", "t")
            .unwrap()
            .validate()
            .is_err());
    }

    #[test]
    fn devices_section_parses_and_validates() {
        let c = Config::from_toml(
            "[devices]\ndefault = \"phone\"\n[devices.phone]\nserial = \"RZ8T\"\nargs = [\"--mock\"]\n",
            "t",
        )
        .unwrap();
        assert_eq!(c.devices.default, "phone");
        assert_eq!(c.devices.phone.serial, "RZ8T");
        c.validate().unwrap();
        let bad = Config::from_toml("[devices]\ndefault = \"x\"\n", "t").unwrap();
        assert!(bad.validate().is_err());
        assert!(c.phone_executor_path().ends_with("nf-exec-android"));
    }

    #[test]
    fn defaults_validate() {
        Config::default().validate().unwrap();
    }

    #[test]
    fn os_knowledge_is_on_by_default_and_can_be_turned_off() {
        assert!(Config::default().planner.os_knowledge);
        let c = Config::from_toml("[planner]\nos_knowledge = false\n", "t").unwrap();
        assert!(!c.planner.os_knowledge);
    }

    #[test]
    fn empty_toml_is_defaults() {
        assert_eq!(Config::from_toml("", "t").unwrap(), Config::default());
    }

    #[test]
    fn partial_toml_overrides_only_given_fields() {
        let c = Config::from_toml(
            r#"
            [planner]
            base_url = "http://192.168.1.20:8080/v1"
            model = "qwen3.5-9b"
            thinking = true
            [safety]
            confirm_policy = "deny"
            "#,
            "t",
        )
        .unwrap();
        assert_eq!(c.planner.host.base_url, "http://192.168.1.20:8080/v1");
        assert!(c.planner.thinking);
        assert_eq!(c.planner.max_tokens, PlannerConfig::default().max_tokens);
        assert_eq!(c.safety.confirm_policy, ConfirmPolicy::Deny);
        c.validate().unwrap();
    }

    #[test]
    fn floor_defaults_confirm_trash_and_purchase_only_and_keep_real_input_off() {
        let f = Config::default().safety.floor;
        assert!(f.enabled && f.secure_field && f.target_drift && f.dedup);
        assert_eq!(f.click_pacing_ms, 120);
        // user decision 2026-12-19: empty Trash and purchases ask; messages and payment fields do not
        assert!(f.proposals.confirm_empty_trash);
        assert!(f.proposals.confirm_purchase);
        assert!(!f.proposals.confirm_send_message);
        assert!(!f.proposals.confirm_payment_fields);
        // OS input counters stay off until the user trial
        assert!(!f.input_yield.enabled);
        assert!(!f.emergency_abort.enabled);
        assert!(f.protected.apps.iter().any(|a| a == "Keychain Access"));
        assert!(!f
            .protected
            .apps
            .iter()
            .any(|a| a.to_lowercase().contains("term")));
        assert!(f.protected.apps.iter().any(|a| a == "SecurityAgent"));
        assert!(f
            .protected
            .panes
            .iter()
            .any(|p| p.contains("Privacy & Security")));
    }

    #[test]
    fn floor_toml_overrides_and_validates() {
        let c = Config::from_toml(
            r#"
            [safety.floor]
            click_pacing_ms = 300
            [safety.floor.input_yield]
            enabled = true
            [safety.floor.proposals]
            confirm_send_message = true
            "#,
            "t",
        )
        .unwrap();
        assert_eq!(c.safety.floor.click_pacing_ms, 300);
        assert!(c.safety.floor.input_yield.enabled);
        assert_eq!(c.safety.floor.input_yield.quiet_ms, 700);
        assert!(c.safety.floor.proposals.confirm_send_message);
        assert!(
            c.safety.floor.proposals.confirm_purchase,
            "unset switches keep their defaults"
        );
        c.validate().unwrap();
        let mut bad = c.clone();
        bad.safety.floor.click_pacing_ms = 60_000;
        assert!(bad.validate().is_err());
    }

    #[test]
    fn history_is_off_by_default_and_validated() {
        let c = Config::default();
        assert!(!c.history.enabled);
        assert!(c.history_file().ends_with("context/history.db"));
        let mut bad = c.clone();
        bad.history.baton_threshold = 2.0;
        bad.history.idle_gap_min = 0;
        let err = bad.validate().unwrap_err().to_string();
        assert!(
            err.contains("baton_threshold") && err.contains("idle_gap_min"),
            "{err}"
        );
        let on = Config::from_toml("[history]\nenabled = true\nutc_offset_min = 330", "t").unwrap();
        assert!(on.history.enabled && on.history.utc_offset_min == Some(330));
        on.validate().unwrap();
    }

    #[test]
    fn unknown_keys_are_rejected() {
        assert!(Config::from_toml("bogus = 1", "t").is_err());
    }

    #[test]
    fn validation_reports_all_problems() {
        let mut c = Config::default();
        c.planner.host.base_url = "ftp://x".into();
        c.planner.temperature = 9.0;
        c.hotkey.push_to_talk = "space".into();
        c.safety.max_calls_per_request = 0;
        let err = c.validate().unwrap_err().to_string();
        assert!(err.contains("planner.base_url"));
        assert!(err.contains("temperature"));
        assert!(err.contains("push_to_talk"));
        assert!(err.contains("max_calls_per_request"));
    }

    #[test]
    fn base_url_must_stop_at_v1() {
        let mut c = Config::default();
        c.planner.host.base_url = "http://x/v1/chat/completions".into();
        assert!(c.validate().is_err());
    }

    #[test]
    fn env_overrides_apply() {
        let mut c = Config::default();
        c.apply_env(|k| match k {
            "NIGHTFOLL_PLANNER_URL" => Some("http://h:1/v1".into()),
            "NIGHTFOLL_MODEL_RETRIES" => Some("4".into()),
            "NIGHTFOLL_GROUNDER_TIMEOUT_MS" => Some("1234".into()),
            "NIGHTFOLL_CONFIRM_POLICY" => Some("allow".into()),
            _ => None,
        });
        assert_eq!(c.planner.host.base_url, "http://h:1/v1");
        assert_eq!(c.planner.host.retries, 4);
        assert_eq!(c.grounder.host.timeout_ms, 1234);
        assert_eq!(c.safety.confirm_policy, ConfirmPolicy::Allow);
    }

    #[test]
    fn zoom_defaults_off_and_is_configurable() {
        let c = Config::default();
        assert_eq!(c.grounder.zoom.mode, ZoomMode::Off);
        let c =
            Config::from_toml("[grounder.zoom]\nmode = \"gated\"\nfraction = 0.25\n", "t").unwrap();
        assert_eq!(c.grounder.zoom.mode, ZoomMode::Gated);
        assert_eq!(c.grounder.zoom.fraction, 0.25);
        c.validate().unwrap();
        let mut c = Config::default();
        c.apply_env(|k| (k == "NIGHTFOLL_GROUNDER_ZOOM").then(|| "always".into()));
        assert_eq!(c.grounder.zoom.mode, ZoomMode::Always);
        c.grounder.zoom.fraction = 3.0;
        assert!(c
            .validate()
            .unwrap_err()
            .to_string()
            .contains("grounder.zoom.fraction"));
    }

    #[test]
    fn snap_is_on_by_default_with_an_off_switch_and_env_override() {
        let c = Config::default();
        assert_eq!(c.executor.snap_px, 4.0);
        let c = Config::from_toml("[executor]\nsnap_px = 0\n", "t").unwrap();
        assert_eq!(c.executor.snap_px, 0.0);
        c.validate().unwrap();
        let mut c = Config::default();
        c.apply_env(|k| (k == "NIGHTFOLL_SNAP_PX").then(|| "off".into()));
        assert_eq!(c.executor.snap_px, 0.0);
        c.apply_env(|k| (k == "NIGHTFOLL_SNAP_PX").then(|| "6".into()));
        assert_eq!(c.executor.snap_px, 6.0);
        c.executor.snap_px = 99.0;
        assert!(c.validate().unwrap_err().to_string().contains("snap_px"));
    }

    #[test]
    fn api_base_appends_v1_only_when_there_is_no_path() {
        let host = |u: &str| ModelHost {
            base_url: u.into(),
            ..ModelHost::default()
        };
        assert_eq!(
            host("http://192.168.1.20:8080").api_base(),
            "http://192.168.1.20:8080/v1"
        );
        assert_eq!(
            host("http://192.168.1.20:8080/").api_base(),
            "http://192.168.1.20:8080/v1"
        );
        assert_eq!(host("http://h:1/v1/").api_base(), "http://h:1/v1");
        assert_eq!(
            host("https://h/openai/v1").api_base(),
            "https://h/openai/v1"
        );
    }

    #[test]
    fn host_limits_are_validated() {
        let mut c = Config::default();
        c.grounder.host.retries = 9;
        c.grounder.host.connect_timeout_ms = 0;
        let err = c.validate().unwrap_err().to_string();
        assert!(err.contains("grounder.retries"));
        assert!(err.contains("grounder.connect_timeout_ms"));
    }

    #[test]
    fn lan_example_config_parses_and_validates() {
        let c = Config::from_toml(include_str!("../../../config.example.toml"), "example").unwrap();
        c.validate().unwrap();
        assert_eq!(c.planner.host.api_base(), "http://192.168.1.20:8080/v1");
        assert_eq!(c.grounder.host.api_base(), "http://192.168.1.20:8081/v1");
        assert_eq!(c.grounder.host.model, "holo");
    }

    #[test]
    fn executor_path_prefers_config() {
        let mut c = Config::default();
        c.executor.path = "/opt/nf-exec".into();
        assert_eq!(
            c.executor_path(Platform::MacOs),
            PathBuf::from("/opt/nf-exec")
        );
        c.executor.path.clear();
        let p = c.executor_path(Platform::Windows);
        assert!(p.ends_with("nf-exec-win.exe"));
    }

    #[test]
    fn chord_validation() {
        assert!(validate_chord("ctrl+option+space").is_ok());
        assert!(validate_chord("ctrl++space").is_err());
        assert!(validate_chord("").is_err());
    }

    #[test]
    fn log_dir_defaults_under_data_root() {
        let c = Config::default();
        assert!(c.log_dir().ends_with("nightfoll-data/logs"));
    }

    #[test]
    fn config_roundtrips_through_toml() {
        let c = Config::default();
        let text = toml::to_string(&c).unwrap();
        assert_eq!(Config::from_toml(&text, "t").unwrap(), c);
    }
}

#[cfg(test)]
mod compose_tests {
    use super::*;

    #[test]
    fn compose_defaults_and_overrides() {
        let c = Config::default();
        assert!(c.compose.enabled && c.compose.auto_send);
        assert_eq!(c.compose.auto_send_ms, 2500);
        assert_eq!(c.compose.draft_ttl_s, 60);
        let c = Config::from_toml("[compose]\nauto_send = false\n", "t").unwrap();
        assert!(!c.compose.auto_send && c.compose.enabled);
    }
}

#[cfg(test)]
mod pointer_tests {
    use super::*;

    #[test]
    fn pointer_precision_is_on_and_recording_is_opt_in() {
        let c = Config::default();
        assert!(c.pointer.guard_planner_points && c.pointer.verify && !c.pointer.record);
        let c = Config::from_toml("[pointer]\nrecord = true\nagree = 0.05\n", "t").unwrap();
        assert!(c.pointer.record && c.pointer.verify);
        assert!((c.pointer.agree - 0.05).abs() < 1e-6);
    }
}

#[cfg(test)]
mod attention_tests {
    use super::*;

    #[test]
    fn attention_is_on_and_leaves_the_planner_prompt_alone_by_default() {
        let c = Config::default();
        assert!(c.attention.enabled && !c.attention.planner_block);
        let c = Config::from_toml("[attention]\nplanner_block = true\ntrees = 3\n", "t").unwrap();
        assert!(c.attention.planner_block && c.attention.enabled);
        assert_eq!(c.attention.trees, 3);
    }
}

#[cfg(test)]
mod perception_tests {
    use super::*;

    #[test]
    fn perception_defaults_and_overrides() {
        let c = Config::default();
        assert!(c.perception.enabled && c.perception.stream);
        assert_eq!(c.perception.budget_tokens, 1500);
        assert_eq!(c.perception.max_rounds, 4);
        let c = Config::from_toml("[perception]\nenabled = false\nmax_rounds = 2\n", "t").unwrap();
        assert!(!c.perception.enabled);
        assert_eq!(c.perception.max_rounds, 2);
        assert_eq!(c.perception.settle_ms, 250);
    }
}

#[cfg(test)]
mod chains_tests {
    use super::*;

    #[test]
    fn chains_defaults_and_overrides() {
        let c = Config::from_toml("", "t").unwrap();
        assert!(!c.chains.verify && !c.chains.search);
        let c = Config::from_toml("[chains]\nverify = true\nsearch = true\n", "t").unwrap();
        assert!(c.chains.verify && c.chains.search);
    }
}

#[cfg(test)]
mod board_tests {
    use super::*;

    #[test]
    fn board_defaults_and_overrides() {
        let c = Config::default();
        assert!(c.board.drag && c.board.chess && c.board.verify && c.board.click_fallback);
        assert_eq!((c.board.drag_ms, c.board.hold_ms), (500, 120));
        let c = Config::from_toml("[board]\ndrag = false\nreply_wait_ms = 0\n", "t").unwrap();
        assert!(!c.board.drag && c.board.chess);
        assert_eq!(c.board.reply_wait_ms, 0);
    }

    #[test]
    fn board_orientation_side_and_locate_are_words() {
        let c = Config::default();
        assert_eq!(c.board.orientation, BoardColor::Auto);
        assert_eq!((c.board.square_px, c.board.locate), (0, BoardLocate::Auto));
        let t = "[board]\norientation = \"black\"\nside = \"white\"\nsquare_px = 64\nlocate = \"grounder\"\n";
        let c = Config::from_toml(t, "t").unwrap();
        assert_eq!(c.board.orientation, BoardColor::Black);
        assert_eq!(c.board.side, BoardColor::White);
        assert_eq!(
            (c.board.square_px, c.board.locate),
            (64, BoardLocate::Grounder)
        );
        assert!(Config::from_toml("[board]\norientation = \"green\"\n", "t").is_err());
    }
}
