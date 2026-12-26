use nf_core_types::{ErrorCode, Platform, ToolCall, ToolCatalog, ToolOutcome};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::task::JoinHandle;

/// One fake window.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct MockWindow {
    /// Owning application.
    pub app: String,
    /// Window title.
    pub title: String,
    /// Display index (0-based).
    pub display: u32,
    /// Minimised.
    pub minimized: bool,
    /// The focused window of the front app.
    pub focused: bool,
}

/// What the executor extra `places_look` says of the mock machine. The refs stay the same from one
/// read to the next: the place times a thousand, and the position in it.
fn places(s: &MockState, args: &Value) -> Value {
    let asked: Vec<&str> = args["places"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let installed = s.installed.clone().unwrap_or_default();
    let windows: Vec<String> = s.windows.iter().map(|w| w.title.clone()).collect();
    let all: [(&str, &str, &[String]); 8] = [
        ("dock", "app", &s.dock),
        ("menu_bar", "status icon", &s.menu_icons),
        ("desktop", "file", &s.desktop),
        ("windows", "window", &windows),
        ("tabs", "tab", &s.tabs),
        ("notifications", "notification", &s.notifications),
        ("downloads", "file", &s.downloads),
        ("apps", "app", &installed),
    ];
    let mut items = Vec::new();
    for (n, (place, kind, names)) in all.iter().enumerate() {
        if !asked.contains(place) {
            continue;
        }
        for (i, name) in names.iter().enumerate() {
            if name.is_empty() {
                continue;
            }
            let mut v = json!({"ref": format!("p{}", (n + 1) * 1000 + i), "name": name, "kind": kind, "place": place});
            if let (true, Some(b)) = (*place == "dock", s.badges.get(name)) {
                v["badge"] = json!(b);
            }
            items.push(v);
        }
    }
    if asked.contains(&"here") {
        if let Some(n) = &s.pointed {
            items.push(json!({"ref": "p9000", "name": n, "kind": "button", "place": "here", "moved_ago": 1.0}));
        }
        if let Some(t) = &s.selected {
            items
                .push(json!({"ref": "p9001", "name": t, "kind": "selected text", "place": "here"}));
        }
    }
    json!({"ok": true, "summary": format!("{} items.", items.len()), "items": items})
}

/// Fake operating system state mutated by the mock tools. Deserialisable
/// (every field optional) so a test row can describe its own machine.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct MockState {
    /// Output volume 0 to 100.
    pub volume: i64,
    /// Mute flag.
    pub muted: bool,
    /// Brightness 0 to 100.
    pub brightness: i64,
    /// Dark mode.
    pub dark_mode: bool,
    /// Night light.
    pub night_light: bool,
    /// Running apps; the first is frontmost.
    pub running: Vec<String>,
    /// Apps pinned to the dock or taskbar.
    pub dock: Vec<String>,
    /// Names of the files on the desktop, in Downloads (the newest first) and of the
    /// notifications, and of the icons at the right of the menu bar.
    pub desktop: Vec<String>,
    /// See `desktop`.
    pub downloads: Vec<String>,
    /// See `desktop`.
    pub notifications: Vec<String>,
    /// See `desktop`.
    pub menu_icons: Vec<String>,
    /// What the user's pointer rests on, moved there a second ago.
    pub pointed: Option<String>,
    /// The text the user has selected.
    pub selected: Option<String>,
    /// Badges of Dock icons by app name.
    pub badges: HashMap<String, String>,
    /// Browser tab titles.
    pub tabs: Vec<String>,
    /// Addresses of the tabs, same order (missing entries are empty).
    pub tab_urls: Vec<String>,
    /// Open windows, front first; empty means the mock lists none.
    pub windows: Vec<MockWindow>,
    /// Installed apps. `None`: any app opens. `Some`: opening an app that is
    /// neither listed nor running fails with `not_found`.
    pub installed: Option<Vec<String>>,
    /// Instances per app name when more than one process runs.
    pub instances: HashMap<String, u32>,
    /// Index (0-based) of the current tab.
    pub current_tab: usize,
    /// System toggles by feature name.
    pub toggles: HashMap<String, bool>,
    /// Last settings pane opened.
    pub settings_pane: Option<String>,
    /// Whether the screen was locked.
    pub locked: bool,
    /// Whether media is playing.
    pub playing: bool,
    /// Where the last pointer tool left the pointer, as `(x, y)`.
    pub pointer: Option<(i64, i64)>,
    /// One line per pointer gesture, for example `drag left e1 -> 40,50 mods=cmd`.
    pub gestures: Vec<String>,
    /// Title of the front window, reported by `window_list` when set.
    pub front_window_title: Option<String>,
    /// The focused element is a password field (`AXSecureTextField` or `IsPassword`).
    pub focused_secure: bool,
    /// Every text typed by `ui_type`, in order.
    pub typed: Vec<String>,
    /// Element lines `ui_tree` returns for the focused window (`e1 Button "OK" @0,0,10,10`);
    /// `None` makes `ui_tree` answer that the app has no open window.
    pub ui_tree: Option<String>,
    /// Element refs have expired: the next call that names one fails as not found, then refs work
    /// again, like the real executor after the window changed.
    pub stale_refs: bool,
    /// A scripted perception stream. `Some` makes the mock list and serve the executor extras
    /// `perception_poll` and `perception_status` (outside the spec, like the real executor).
    pub perception: Option<MockPerception>,
    /// What `attention_read` returns (the executor extra): `front`, `windows` and `trees` exactly
    /// as the real executor sends them. `Some` makes the mock list and serve the extra.
    pub attention: Option<Value>,
    /// Base64 of an image `screen_capture` serves instead of the configured one (same size and
    /// placement), so a test can change what the screen shows between two captures.
    pub screen_image: Option<String>,
    /// Extra `data` fields merged into the successful outcome of a tool (tool name to an object),
    /// for example `{"ui_click": {"click_took_effect": false}}`: what the real executor reports
    /// from its read-back.
    pub outcome_data: HashMap<String, Value>,
}

impl Default for MockState {
    fn default() -> Self {
        Self {
            volume: 50,
            muted: false,
            brightness: 60,
            dark_mode: false,
            night_light: false,
            running: vec!["Finder".into(), "Safari".into(), "Slack".into()],
            dock: vec![
                "Finder".into(),
                "Safari".into(),
                "Slack".into(),
                "Notes".into(),
            ],
            desktop: Vec::new(),
            downloads: Vec::new(),
            notifications: Vec::new(),
            menu_icons: Vec::new(),
            pointed: None,
            selected: None,
            badges: HashMap::new(),
            tabs: vec!["Inbox".into(), "Docs".into(), "News".into()],
            tab_urls: Vec::new(),
            windows: Vec::new(),
            installed: None,
            instances: HashMap::new(),
            current_tab: 0,
            toggles: HashMap::new(),
            settings_pane: None,
            locked: false,
            playing: false,
            pointer: None,
            gestures: Vec::new(),
            front_window_title: None,
            focused_secure: false,
            typed: Vec::new(),
            ui_tree: None,
            stale_refs: false,
            perception: None,
            attention: None,
            screen_image: None,
            outcome_data: HashMap::new(),
        }
    }
}

/// A scripted change-event stream for the mock executor. Tests push events (from a call hook,
/// "between" calls) and the mock serves them through `perception_poll`.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct MockPerception {
    /// Events so far (the JSON the executor sends).
    pub events: Vec<Value>,
    /// Monotonic clock of the fake stream, in milliseconds.
    pub clock_ms: u64,
    /// Polls that still report "not settled" after the last event.
    pub settle_polls: u32,
    /// How many polls report "not settled" after each new event.
    pub settle_after: u32,
    /// Times `perception_poll` was called.
    pub polls: u32,
    /// Make every poll report an unsettled screen (a stream that never settles).
    pub never_settles: bool,
}

impl MockPerception {
    /// Add an event. `bbox` is optional; `significance` 0 to 1.
    pub fn push(&mut self, kind: &str, app: &str, title: &str, significance: f64) {
        self.clock_ms += 50;
        let seq = self.events.len() as u64 + 1;
        self.events.push(json!({
            "seq": seq, "t_ms": self.clock_ms, "kind": kind, "app": app, "title": title,
            "area": significance / 2.0, "significance": significance,
        }));
        self.settle_polls = self.settle_after.max(1);
    }
}

/// Behaviour switches for the mock executor.
#[derive(Debug, Clone)]
pub struct MockConfig {
    /// Platform whose spec tools are listed.
    pub platform: Platform,
    /// Tools left out of `tools/list` (and refused when called).
    pub hide_tools: Vec<String>,
    /// Artificial per-tool latency.
    pub delays: HashMap<String, Duration>,
    /// Crash (close the pipes without answering) on the Nth `tools/call`
    /// received across all connections, counted from 1.
    pub crash_on_call: Option<usize>,
    /// Drop the executor's `annotations` from `tools/list`.
    pub omit_annotations: bool,
    /// Return outcomes only as text content, not `structuredContent`.
    pub text_only_results: bool,
    /// Dry-run mode (spec 0.2.0): state-changing tools change nothing and
    /// every result carries `dry_run: true`.
    pub dry_run: bool,
    /// What `screen_capture` returns (an image block plus the placement fields); `None` makes the
    /// tool fail with `unavailable`.
    pub screen: Option<MockScreen>,
    /// Also report the captured `region` (x, y, width, height in screen units) as the real
    /// executor does; off by default so older tests keep their trees anywhere on the screen.
    pub report_region: bool,
    /// What `screen_capture` returns for `target: "window"` (the front window, possibly on another
    /// display); `None` serves `screen` for both targets.
    pub window_screen: Option<MockScreen>,
    /// What the extra `screen_sharp` returns, whatever part is asked for; `None` leaves it unknown.
    pub sharp_screen: Option<MockScreen>,
    /// The lines the extra `screen_text` reads off the front window, with their frames (left, top,
    /// width, height); `None` leaves it unknown.
    pub seen_text: Option<Vec<(String, [i64; 4])>>,
    /// Play a state-binding executor (spec 0.5.0): `ui_tree` and `screen_capture` return a
    /// `state_id`, every `ui_*` action advances an epoch, and an action that carries a state_id
    /// from before the last action is refused with `outcome.status = stale_state`. Off by default.
    pub state_binding: bool,
}

/// The mock's state-binding book (only used when `MockConfig::state_binding` is on).
#[derive(Debug, Default)]
struct Binding {
    seq: u64,
    live: Vec<String>,
    /// When set, every `ui_*` action is refused as stale with this reason (`screen_off`).
    refuse: Option<String>,
    /// Number of calls refused as stale.
    refused: u64,
}

/// A fake screenshot for `screen_capture`.
#[derive(Debug, Clone)]
pub struct MockScreen {
    /// Base64 of a PNG or JPEG.
    pub image_b64: String,
    /// MIME type of the image.
    pub mime: String,
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// Screen x of the image's left edge.
    pub origin_x: f64,
    /// Screen y of the image's top edge.
    pub origin_y: f64,
    /// Screen points per image pixel.
    pub screen_per_pixel: f64,
}

impl Default for MockConfig {
    fn default() -> Self {
        Self {
            platform: crate::test_platform(),
            hide_tools: Vec::new(),
            delays: HashMap::new(),
            crash_on_call: None,
            omit_annotations: false,
            text_only_results: false,
            dry_run: false,
            screen: None,
            report_region: false,
            window_screen: None,
            sharp_screen: None,
            seen_text: None,
            state_binding: false,
        }
    }
}

/// An in-memory MCP server for tests and demos. Clone shares state.
#[derive(Clone)]
pub struct MockExecutor {
    catalog: Arc<ToolCatalog>,
    cfg: Arc<MockConfig>,
    state: Arc<Mutex<MockState>>,
    calls: Arc<Mutex<Vec<ToolCall>>>,
    metas: Arc<Mutex<Vec<Value>>>,
    hook: Arc<Mutex<Option<CallHook>>>,
    args_hook: Arc<Mutex<Option<ArgsHook>>>,
    delegate: Arc<Mutex<Option<Delegate>>>,
    call_counter: Arc<AtomicUsize>,
    binding: Arc<Mutex<Binding>>,
}

/// Like [`CallHook`] but also sees the call's arguments, so a test can play an app: a click on
/// a ref opens a menu, typing fills a box.
pub type ArgsHook = Arc<dyn Fn(&str, &Value, &mut MockState) + Send + Sync>;

/// Answers a tool call itself (a stateful world behind the mock): `Some(outcome)` takes the call,
/// `None` leaves it to the mock's own state.
pub type Delegate = Arc<dyn Fn(&str, &Value) -> Option<ToolOutcome> + Send + Sync>;

/// Runs at the start of every tool call with the tool name, how many calls of that name came
/// before it, and the mutable fake state. Tests use it to change the world "between" calls.
pub type CallHook = Arc<dyn Fn(&str, usize, &mut MockState) + Send + Sync>;

impl Default for MockExecutor {
    fn default() -> Self {
        Self::new()
    }
}

impl MockExecutor {
    /// Executor with default state and config.
    pub fn new() -> Self {
        Self::with_config(MockConfig::default())
    }

    /// Executor with a custom config.
    pub fn with_config(cfg: MockConfig) -> Self {
        Self {
            catalog: Arc::new(ToolCatalog::embedded()),
            cfg: Arc::new(cfg),
            state: Arc::new(Mutex::new(MockState::default())),
            calls: Arc::new(Mutex::new(Vec::new())),
            metas: Arc::new(Mutex::new(Vec::new())),
            hook: Arc::new(Mutex::new(None)),
            args_hook: Arc::new(Mutex::new(None)),
            delegate: Arc::new(Mutex::new(None)),
            call_counter: Arc::new(AtomicUsize::new(0)),
            binding: Arc::new(Mutex::new(Binding::default())),
        }
    }

    /// Executor starting from this fake state.
    pub fn from_state(state: MockState) -> Self {
        let m = Self::new();
        *m.state.lock().unwrap_or_else(|e| e.into_inner()) = state;
        m
    }

    /// Snapshot of the fake OS state.
    pub fn state(&self) -> MockState {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Change the fake state directly (a test setting the stage).
    pub fn with_state(&self, f: impl FnOnce(&mut MockState)) {
        f(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()));
    }

    /// Let a stateful world answer the tool calls it knows (see [`Delegate`]).
    pub fn set_delegate(&self, d: Delegate) {
        *self.delegate.lock().unwrap_or_else(|e| e.into_inner()) = Some(d);
    }

    /// Install a hook that sees the arguments of every tool call (see [`ArgsHook`]).
    pub fn set_args_hook(&self, hook: ArgsHook) {
        *self.args_hook.lock().unwrap_or_else(|e| e.into_inner()) = Some(hook);
    }

    /// Install a hook that runs at the start of every tool call.
    pub fn set_hook(&self, hook: CallHook) {
        *self.hook.lock().unwrap_or_else(|e| e.into_inner()) = Some(hook);
    }

    /// The `params._meta` of every call that reached a tool (`Null` when none was sent), in the
    /// same order as [`MockExecutor::calls`].
    pub fn metas(&self) -> Vec<Value> {
        self.metas.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Every `tools/call` received that reached a tool, in order.
    pub fn calls(&self) -> Vec<ToolCall> {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Start an in-memory server and return the client-side pipes and the
    /// server task.
    pub fn spawn_duplex(
        &self,
    ) -> (
        BufReader<tokio::io::DuplexStream>,
        tokio::io::DuplexStream,
        JoinHandle<()>,
    ) {
        let (client_w, server_r) = tokio::io::duplex(1 << 20);
        let (server_w, client_r) = tokio::io::duplex(1 << 20);
        let me = self.clone();
        let task = tokio::spawn(async move {
            me.serve(BufReader::new(server_r), server_w).await;
        });
        (BufReader::new(client_r), client_w, task)
    }

    /// Serve MCP over this process's stdin and stdout until EOF.
    pub async fn serve_stdio(&self) {
        self.serve(BufReader::new(tokio::io::stdin()), tokio::io::stdout())
            .await;
    }

    /// Serve MCP over the given pipes until EOF or a configured crash.
    pub async fn serve<R, W>(&self, mut reader: R, mut writer: W)
    where
        R: AsyncBufRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line).await {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            let Ok(msg) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            let Some(method) = msg.get("method").and_then(Value::as_str) else {
                continue;
            };
            let Some(id) = msg.get("id").cloned() else {
                continue;
            };
            let params = msg.get("params").cloned().unwrap_or(Value::Null);
            let result = match method {
                "initialize" => Ok(json!({
                    "protocolVersion": "2025-06-18",
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "nf-mock-exec", "version": "0.1.0"},
                })),
                "tools/list" => Ok(json!({"tools": self.list_tools()})),
                // Reading a place is no act: a crash is set for the n-th call that is one.
                "tools/call" if params["name"] == "places_look" => self.handle_call(&params).await,
                "tools/call" => {
                    let n = self.call_counter.fetch_add(1, Ordering::SeqCst) + 1;
                    if self.cfg.crash_on_call == Some(n) {
                        return;
                    }
                    self.handle_call(&params).await
                }
                "ping" => Ok(json!({})),
                _ => Err((-32601, format!("method not found: {method}"))),
            };
            let reply = match result {
                Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
                Err((code, message)) => {
                    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
                }
            };
            let mut s = reply.to_string();
            s.push('\n');
            if writer.write_all(s.as_bytes()).await.is_err() || writer.flush().await.is_err() {
                return;
            }
        }
    }

    fn list_tools(&self) -> Vec<Value> {
        self.catalog
            .for_platform(self.cfg.platform)
            .filter(|t| !self.cfg.hide_tools.contains(&t.name))
            .map(|t| {
                let mut v = json!({
                    "name": t.name,
                    "description": t.description,
                    "inputSchema": t.input_schema,
                });
                if !self.cfg.omit_annotations {
                    v["annotations"] = json!({
                        "risk": match t.risk {
                            nf_core_types::Risk::Safe => "safe",
                            nf_core_types::Risk::Confirm => "confirm",
                        },
                        "idempotent": t.idempotent,
                        "platforms": t.platforms,
                    });
                }
                v
            })
            .chain(self.extra_tools())
            .collect()
    }

    /// Executor extras outside the spec: only when a perception stream is scripted.
    fn extra_tools(&self) -> Vec<Value> {
        let st = self.state();
        let mut names: Vec<&str> = Vec::new();
        if st.perception.is_some() {
            names.extend(["perception_poll", "perception_status"]);
        }
        if st.attention.is_some() {
            names.push("attention_read");
        }
        names
            .iter()
            .map(|n| {
                json!({
                    "name": n,
                    "description": "executor extra: screen change events",
                    "inputSchema": {"type": "object", "properties": {}, "additionalProperties": true},
                })
            })
            .collect()
    }

    async fn handle_call(&self, params: &Value) -> Result<Value, (i64, String)> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        // Reading a place changes nothing and is no step of a request: it is not recorded.
        if name == "places_look" && !self.cfg.hide_tools.contains(&name) {
            let v = places(&self.state(), &args);
            return Ok(
                json!({"content": [{"type": "text", "text": v.to_string()}], "structuredContent": v}),
            );
        }
        let extra = (name.starts_with("perception_") && self.state().perception.is_some())
            || (name == "attention_read" && self.state().attention.is_some())
            || (name == "screen_sharp" && self.cfg.sharp_screen.is_some())
            || (name == "screen_text" && self.cfg.seen_text.is_some());
        if self.cfg.hide_tools.contains(&name) || (self.catalog.get(&name).is_none() && !extra) {
            return Err((-32602, format!("unknown tool: {name}")));
        }
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(ToolCall {
                id: String::new(),
                name: name.clone(),
                arguments: args.clone(),
            });
        let meta = params.get("_meta").cloned().unwrap_or(Value::Null);
        self.metas
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(meta.clone());
        let before = self
            .calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|c| c.name == name)
            .count()
            - 1;
        if let Some(h) = self.hook.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            h(
                &name,
                before,
                &mut self.state.lock().unwrap_or_else(|e| e.into_inner()),
            );
        }
        if let Some(h) = self
            .args_hook
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            h(
                &name,
                &args,
                &mut self.state.lock().unwrap_or_else(|e| e.into_inner()),
            );
        }
        if let Some(d) = self.cfg.delays.get(&name) {
            tokio::time::sleep(*d).await;
        }
        let refusal = if self.cfg.state_binding {
            self.state_refusal(&name, &args)
        } else {
            None
        };
        let delegated = self
            .delegate
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .and_then(|d| d(&name, &args));
        let mut outcome = if let Some(r) = refusal.clone() {
            r
        } else if let Some(o) = delegated {
            o
        } else if self.cfg.dry_run && !self.is_read_only(&name) {
            ToolOutcome::success(format!("Dry run: would run {name}"))
        } else {
            self.run_tool(&name, &args, &meta)
        };
        if self.cfg.dry_run {
            outcome.data.insert("dry_run".into(), json!(true));
        }
        if outcome.ok && refusal.is_none() {
            let extra = self
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .outcome_data
                .get(&name)
                .cloned();
            if let Some(Value::Object(m)) = extra {
                outcome.data.extend(m);
            }
        }
        if self.cfg.state_binding && refusal.is_none() {
            self.bind_after(&name, &mut outcome);
        }
        let v = outcome.to_value();
        let mut result = json!({
            "content": [{"type": "text", "text": v.to_string()}],
            "isError": !outcome.ok,
        });
        if name == "screen_capture" && outcome.ok {
            if let Some(sc) = &self.cfg.screen {
                let over = self
                    .state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .screen_image
                    .clone();
                let data = over.unwrap_or_else(|| sc.image_b64.clone());
                result["content"]
                    .as_array_mut()
                    .expect("content is an array")
                    .push(json!({"type": "image", "data": data, "mimeType": sc.mime}));
            }
        }
        if let (true, Some(sc)) = (name == "screen_sharp", &self.cfg.sharp_screen) {
            result["content"]
                .as_array_mut()
                .expect("content is an array")
                .push(json!({"type": "image", "data": sc.image_b64, "mimeType": sc.mime}));
        }
        if !self.cfg.text_only_results {
            result["structuredContent"] = v;
        }
        Ok(result)
    }

    /// Make every later `ui_*` action fail as stale with this reason (`"screen_off"`), or `None`
    /// to let them run again. Needs `MockConfig::state_binding`.
    pub fn refuse_actions(&self, reason: Option<&str>) {
        self.binding
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .refuse = reason.map(str::to_string);
    }

    /// How many calls were refused as stale so far.
    pub fn stale_refusals(&self) -> u64 {
        self.binding
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .refused
    }

    fn acts_on_screen(name: &str) -> bool {
        name.starts_with("ui_") && name != "ui_tree"
    }

    fn state_refusal(&self, name: &str, a: &Value) -> Option<ToolOutcome> {
        if !Self::acts_on_screen(name) {
            return None;
        }
        let mut b = self.binding.lock().unwrap_or_else(|e| e.into_inner());
        let why = if let Some(r) = b.refuse.clone() {
            Some((r, "the screen is not usable".to_string()))
        } else {
            a.get("state_id").and_then(Value::as_str).and_then(|id| {
                (!b.live.iter().any(|l| l == id)).then(|| {
                    (
                        "epoch".to_string(),
                        "an action ran after this observation".to_string(),
                    )
                })
            })
        };
        let (reason, msg) = why?;
        b.refused += 1;
        let mut o = ToolOutcome::failure(
            ErrorCode::Failed,
            format!("Not run: {msg} (stale_state: {reason}); observe again."),
        );
        o.data.insert(
            "outcome".into(),
            json!({"status": "stale_state", "admitted": false, "dispatched": false,
                   "verified": false, "reason": reason, "observe_again": true}),
        );
        Some(o)
    }

    fn bind_after(&self, name: &str, outcome: &mut ToolOutcome) {
        if outcome.ok {
            let extra = self
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .outcome_data
                .get(name)
                .cloned();
            if let Some(Value::Object(m)) = extra {
                outcome.data.extend(m);
            }
        }
        let mut b = self.binding.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(name, "ui_tree" | "screen_capture") {
            if outcome.ok {
                b.seq += 1;
                let id = format!("mock-{}", b.seq);
                b.live.push(id.clone());
                outcome.data.insert("state_id".into(), json!(id));
            }
        } else if Self::acts_on_screen(name) {
            b.live.clear();
        }
    }

    fn is_read_only(&self, name: &str) -> bool {
        name.contains("_get_")
            || name.ends_with("_list")
            || name == "app_list_running"
            || name == "ui_tree"
            || name.starts_with("perception_")
    }

    fn run_tool(&self, name: &str, a: &Value, meta: &Value) -> ToolOutcome {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let int = |k: &str| a.get(k).and_then(Value::as_i64);
        let string = |k: &str| a.get(k).and_then(Value::as_str).map(str::to_string);
        let flag = |k: &str| a.get(k).and_then(Value::as_bool);
        let data = |mut o: ToolOutcome, k: &str, v: Value| {
            o.data.insert(k.into(), v);
            o
        };
        match name {
            "audio_get_volume" => data(
                data(
                    ToolOutcome::success(format!("Volume is {}", s.volume)),
                    "volume",
                    json!(s.volume),
                ),
                "muted",
                json!(s.muted),
            ),
            "audio_set_volume" => match int("percent") {
                Some(p) => {
                    s.volume = p.clamp(0, 100);
                    data(
                        ToolOutcome::success(format!("Volume set to {}", s.volume)),
                        "volume",
                        json!(s.volume),
                    )
                }
                None => bad("percent required"),
            },
            "audio_change_volume" => match int("delta") {
                Some(d) => {
                    s.volume = (s.volume + d).clamp(0, 100);
                    data(
                        ToolOutcome::success(format!("Volume now {}", s.volume)),
                        "volume",
                        json!(s.volume),
                    )
                }
                None => bad("delta required"),
            },
            "audio_mute" => match flag("muted") {
                Some(m) => {
                    s.muted = m;
                    ToolOutcome::success(if m { "Muted" } else { "Unmuted" })
                }
                None => bad("muted required"),
            },
            "display_set_brightness" => match int("percent") {
                Some(p) => {
                    s.brightness = p.clamp(0, 100);
                    ToolOutcome::success(format!("Brightness set to {}", s.brightness))
                }
                None => bad("percent required"),
            },
            "display_change_brightness" => match int("delta") {
                Some(d) => {
                    s.brightness = (s.brightness + d).clamp(0, 100);
                    ToolOutcome::success(format!("Brightness now {}", s.brightness))
                }
                None => bad("delta required"),
            },
            "display_set_dark_mode" => match flag("enabled") {
                Some(e) => {
                    s.dark_mode = e;
                    ToolOutcome::success(if e { "Dark mode on" } else { "Dark mode off" })
                }
                None => bad("enabled required"),
            },
            "display_set_night_light" => match flag("enabled") {
                Some(e) => {
                    s.night_light = e;
                    ToolOutcome::success("Night light updated")
                }
                None => bad("enabled required"),
            },
            "system_toggle" => match (string("feature"), flag("enabled")) {
                (Some(f), Some(e)) => {
                    s.toggles.insert(f.clone(), e);
                    ToolOutcome::success(format!("{f} {}", if e { "on" } else { "off" }))
                }
                _ => bad("feature and enabled required"),
            },
            "system_lock" => {
                s.locked = true;
                ToolOutcome::success("Screen locked")
            }
            "settings_open" => {
                // spec 0.2.0: the pane defaults to "general"
                let p = string("pane").unwrap_or_else(|| "general".into());
                s.settings_pane = Some(p.clone());
                ToolOutcome::success(format!("Opened {p} settings"))
            }
            "display_get_brightness" => data(
                ToolOutcome::success(format!("Brightness is {}", s.brightness)),
                "brightness",
                json!(s.brightness),
            ),
            "display_get_dark_mode" => data(
                ToolOutcome::success(if s.dark_mode {
                    "Dark mode is on"
                } else {
                    "Dark mode is off"
                }),
                "dark_mode",
                json!(s.dark_mode),
            ),
            "system_get_toggle" => {
                const FEATURES: [&str; 4] =
                    ["wifi", "bluetooth", "do_not_disturb", "airplane_mode"];
                let state = |f: &str| s.toggles.get(f).copied().unwrap_or(false);
                match string("feature") {
                    Some(f) => {
                        let on = state(&f);
                        data(
                            data(
                                ToolOutcome::success(format!(
                                    "{f} is {}",
                                    if on { "on" } else { "off" }
                                )),
                                "enabled",
                                json!(on),
                            ),
                            "toggles",
                            json!({ f: on }),
                        )
                    }
                    None => {
                        let all: serde_json::Map<String, Value> = FEATURES
                            .iter()
                            .map(|f| (f.to_string(), json!(state(f))))
                            .collect();
                        data(
                            ToolOutcome::success("Toggle states read"),
                            "toggles",
                            Value::Object(all),
                        )
                    }
                }
            }
            "app_open" | "app_focus" => match string("app") {
                Some(app) => {
                    let known = s.running.iter().any(|r| r.eq_ignore_ascii_case(&app))
                        || s.installed
                            .as_ref()
                            .is_none_or(|i| i.iter().any(|n| n.eq_ignore_ascii_case(&app)));
                    if !known {
                        return ToolOutcome::failure(
                            ErrorCode::NotFound,
                            format!("{app} is not installed"),
                        );
                    }
                    s.running.retain(|r| !r.eq_ignore_ascii_case(&app));
                    s.running.insert(0, app.clone());
                    ToolOutcome::success(format!("Opened {app}"))
                }
                None => bad("app required"),
            },
            "app_quit" => match string("app") {
                // The real executor: the Finder is always running and refuses to quit.
                Some(app) if app.eq_ignore_ascii_case("finder") => {
                    ToolOutcome::failure(ErrorCode::Failed, "Finder cannot be quit")
                }
                Some(app) => {
                    let before = s.running.len();
                    s.running.retain(|r| !r.eq_ignore_ascii_case(&app));
                    if s.running.len() == before {
                        ToolOutcome::failure(ErrorCode::NotFound, format!("{app} is not running"))
                    } else {
                        ToolOutcome::success(format!("Quit {app}"))
                    }
                }
                None => bad("app required"),
            },
            "app_list_running" => {
                let mut apps: Vec<Value> = Vec::new();
                for (i, n) in s.running.iter().enumerate() {
                    let k = s.instances.get(n).copied().unwrap_or(1).max(1);
                    for c in 0..k {
                        apps.push(json!({"name": n, "frontmost": i == 0 && c == 0}));
                    }
                }
                let front = s.running.first().cloned().unwrap_or_else(|| "none".into());
                data(
                    data(
                        ToolOutcome::success(format!(
                            "{} apps running; {front} is in front.",
                            s.running.len()
                        )),
                        "apps",
                        json!(apps),
                    ),
                    "frontmost",
                    json!(front),
                )
            }
            "dock_list" => data(ToolOutcome::success("Dock listed"), "apps", json!(s.dock)),
            "dock_remove" => match string("app") {
                Some(app) => {
                    let before = s.dock.len();
                    s.dock.retain(|r| !r.eq_ignore_ascii_case(&app));
                    if s.dock.len() == before {
                        ToolOutcome::failure(
                            ErrorCode::NotFound,
                            format!("{app} is not in the dock"),
                        )
                    } else {
                        ToolOutcome::success(format!("Removed {app} from the dock"))
                    }
                }
                None => bad("app required"),
            },
            "dock_add" => match string("app") {
                Some(app) => {
                    s.dock.push(app.clone());
                    ToolOutcome::success(format!("Added {app} to the dock"))
                }
                None => bad("app required"),
            },
            "browser_tab_list" => {
                let tabs: Vec<Value> = s
                    .tabs
                    .iter()
                    .enumerate()
                    .map(|(i, t)| {
                        json!({
                            "index": i + 1,
                            "title": t,
                            "url": s.tab_urls.get(i).cloned().unwrap_or_default(),
                            "active": i == s.current_tab,
                        })
                    })
                    .collect();
                data(
                    ToolOutcome::success(format!("{} tabs", tabs.len())),
                    "tabs",
                    json!(tabs),
                )
            }
            "window_list" if s.windows.is_empty() => {
                // No windows described: one front window title, when a test set it.
                let title = s.front_window_title.clone();
                let app = string("app").unwrap_or_default();
                let front = s.running.first().cloned().unwrap_or_default();
                let windows: Vec<Value> = match title {
                    Some(t) if app.eq_ignore_ascii_case(&front) => {
                        vec![json!({"title": t, "focused": true})]
                    }
                    _ => Vec::new(),
                };
                data(
                    ToolOutcome::success(format!("{} windows", windows.len())),
                    "windows",
                    json!(windows),
                )
            }
            "window_list" => {
                let only = string("app");
                let ws: Vec<Value> = s
                    .windows
                    .iter()
                    .filter(|w| only.as_ref().is_none_or(|a| w.app.eq_ignore_ascii_case(a)))
                    .map(|w| {
                        json!({
                            "app": w.app,
                            "title": w.title,
                            "display": w.display,
                            "minimized": w.minimized,
                            "focused": w.focused,
                        })
                    })
                    .collect();
                data(
                    ToolOutcome::success(format!("{} windows", ws.len())),
                    "windows",
                    json!(ws),
                )
            }
            "window_focus" | "window_close" | "window_minimize" => {
                window_tool(&mut s, name, string("app"), string("title"))
            }
            "browser_tab_switch" => {
                let n = s.tabs.len() as i64;
                if let Some(rel) = string("relative") {
                    if n == 0 {
                        return ToolOutcome::failure(ErrorCode::NotFound, "no tabs");
                    }
                    let cur = s.current_tab as i64;
                    let idx = match rel.as_str() {
                        "next" => (cur + 1) % n,
                        "previous" => (cur + n - 1) % n,
                        _ => return bad("relative must be next or previous"),
                    };
                    s.current_tab = idx as usize;
                    return ToolOutcome::success(format!("Switched to tab {}", idx + 1));
                }
                if let Some(i) = int("index") {
                    let idx = if i > 0 { i - 1 } else { n + i };
                    if (0..n).contains(&idx) {
                        s.current_tab = idx as usize;
                        return ToolOutcome::success(format!("Switched to tab {}", idx + 1));
                    }
                    return ToolOutcome::failure(ErrorCode::NotFound, "no such tab");
                }
                match string("match") {
                    Some(m) => match s
                        .tabs
                        .iter()
                        .position(|t| t.to_lowercase().contains(&m.to_lowercase()))
                    {
                        Some(i) => {
                            s.current_tab = i;
                            ToolOutcome::success(format!("Switched to tab {}", i + 1))
                        }
                        None => ToolOutcome::failure(ErrorCode::NotFound, "no matching tab"),
                    },
                    None => bad("index or match required"),
                }
            }
            "browser_tab_close" => {
                if s.tabs.is_empty() {
                    return ToolOutcome::failure(ErrorCode::NotFound, "no tabs");
                }
                let idx = match int("index") {
                    Some(i) if i > 0 => (i - 1) as usize,
                    _ => s.current_tab,
                };
                if idx >= s.tabs.len() {
                    return ToolOutcome::failure(ErrorCode::NotFound, "no such tab");
                }
                s.tabs.remove(idx);
                if idx < s.tab_urls.len() {
                    s.tab_urls.remove(idx);
                }
                s.current_tab = s.current_tab.min(s.tabs.len().saturating_sub(1));
                ToolOutcome::success("Closed tab")
            }
            "browser_tab_new" => {
                s.tabs
                    .push(string("url").unwrap_or_else(|| "New Tab".into()));
                s.current_tab = s.tabs.len() - 1;
                ToolOutcome::success("Opened new tab")
            }
            "media_play_pause" => {
                s.playing = !s.playing;
                ToolOutcome::success(if s.playing { "Playing" } else { "Paused" })
            }
            "ui_type" => {
                // The executor guard: a password field refuses typing unless the agent said, out
                // of band, that this request asked for it.
                let allowed = meta
                    .get("nightfoll/allow_secure")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if s.focused_secure && !allowed {
                    return data(
                        ToolOutcome::failure(
                            ErrorCode::PermissionDenied,
                            "floor.secure_field: the focused field is a password field",
                        ),
                        "reason_code",
                        json!("floor.secure_field"),
                    );
                }
                match string("text") {
                    Some(t) => {
                        let n = t.chars().count();
                        s.typed.push(t);
                        ToolOutcome::success(format!("Typed {n} characters"))
                    }
                    None => bad("text required"),
                }
            }
            "ui_click" | "ui_move" | "ui_drag" | "ui_scroll" | "ui_key" => {
                pointer_tool(&mut s, name, a)
            }
            "ui_tree" => match s.ui_tree.clone() {
                Some(t) => {
                    let n = t.lines().filter(|l| !l.trim().is_empty()).count();
                    let front = s.running.first().cloned().unwrap_or_default();
                    let mut o = ToolOutcome::success(format!("{n} elements in {front}."));
                    o.data.insert("app".into(), json!(front));
                    o.data.insert("nodes".into(), json!(n));
                    o.data.insert("truncated".into(), json!(false));
                    o.data.insert("tree".into(), json!(t));
                    o
                }
                None => {
                    ToolOutcome::failure(ErrorCode::NotFound, "the front app has no open window")
                }
            },
            "perception_poll" => {
                let since = int("since").unwrap_or(0).max(0) as u64;
                let front = s.running.first().cloned().unwrap_or_default();
                let title = s
                    .windows
                    .iter()
                    .find(|w| w.focused)
                    .map(|w| w.title.clone())
                    .unwrap_or_default();
                let Some(p) = s.perception.as_mut() else {
                    return ToolOutcome::failure(ErrorCode::Unsupported, "no perception");
                };
                p.polls += 1;
                let events: Vec<Value> = p
                    .events
                    .iter()
                    .filter(|e| e["seq"].as_u64().unwrap_or(0) > since)
                    .cloned()
                    .collect();
                let unsettled = p.never_settles || p.settle_polls > 0;
                if p.settle_polls > 0 {
                    p.settle_polls -= 1;
                }
                let mut o = ToolOutcome::success(format!("{} events", events.len()));
                o.data.insert("seq".into(), json!(p.events.len()));
                o.data.insert("events".into(), json!(events));
                o.data.insert(
                    "state".into(),
                    json!({
                        "front_app": front, "window_title": title,
                        "quiet_ms": if unsettled { 40 } else { 600 },
                        "settled": !unsettled, "masked_cells": 0, "streaming": true,
                    }),
                );
                o
            }
            "attention_read" => match s.attention.clone() {
                Some(v) => {
                    let mut o = ToolOutcome::success("windows read");
                    for k in ["front", "windows", "trees"] {
                        o.data
                            .insert(k.into(), v.get(k).cloned().unwrap_or(json!([])));
                    }
                    o
                }
                None => ToolOutcome::failure(ErrorCode::Unsupported, "no attention"),
            },
            "perception_status" => {
                let mut o = ToolOutcome::success("perception ready");
                o.data.insert("streaming".into(), json!(true));
                o.data.insert("accessibility".into(), json!(true));
                o.data.insert("screen_recording".into(), json!(true));
                o
            }
            "screen_capture" | "screen_sharp" => {
                match if name == "screen_sharp" {
                    self.cfg.sharp_screen.as_ref()
                } else if a.get("target").and_then(Value::as_str) == Some("window") {
                    self.cfg.window_screen.as_ref().or(self.cfg.screen.as_ref())
                } else {
                    self.cfg.screen.as_ref()
                } {
                    Some(sc) => {
                        let mut o = ToolOutcome::success(format!(
                            "Captured the screen ({}x{} px).",
                            sc.width, sc.height
                        ));
                        for (k, v) in [
                            ("image_width", json!(sc.width)),
                            ("image_height", json!(sc.height)),
                            ("origin_x", json!(sc.origin_x)),
                            ("origin_y", json!(sc.origin_y)),
                            ("screen_per_pixel", json!(sc.screen_per_pixel)),
                        ] {
                            o.data.insert(k.into(), v);
                        }
                        if self.cfg.report_region || name == "screen_sharp" {
                            o.data.insert(
                                "region".into(),
                                json!({"x": sc.origin_x, "y": sc.origin_y,
                                   "width": f64::from(sc.width) * sc.screen_per_pixel,
                                   "height": f64::from(sc.height) * sc.screen_per_pixel}),
                            );
                        }
                        o
                    }
                    None => ToolOutcome::failure(ErrorCode::Unsupported, "no screen in the mock"),
                }
            }
            "screen_text" => {
                let mut o = ToolOutcome::success("read");
                let lines: Vec<Value> = self
                    .cfg
                    .seen_text
                    .iter()
                    .flatten()
                    .map(|(t, [x, y, w, h])| json!({"text": t, "x": x, "y": y, "w": w, "h": h}))
                    .collect();
                o.data.insert("lines".into(), json!(lines));
                o
            }
            _ => ToolOutcome::success(format!("{name} done")),
        }
    }
}

/// `window_focus`, `window_close` and `window_minimize` on the fake windows.
/// With no windows described the call just succeeds, as before.
fn window_tool(
    s: &mut MockState,
    name: &str,
    app: Option<String>,
    title: Option<String>,
) -> ToolOutcome {
    if s.windows.is_empty() {
        return ToolOutcome::success(format!("{name} done"));
    }
    let app = app.or_else(|| s.running.first().cloned());
    let title_l = title.as_ref().map(|t| t.to_lowercase());
    let hits: Vec<usize> = s
        .windows
        .iter()
        .enumerate()
        .filter(|(_, w)| app.as_ref().is_none_or(|a| w.app.eq_ignore_ascii_case(a)))
        .filter(|(_, w)| {
            title_l
                .as_ref()
                .is_none_or(|t| w.title.to_lowercase().contains(t))
        })
        .map(|(i, _)| i)
        .collect();
    let Some(&first) = hits.first() else {
        return ToolOutcome::failure(ErrorCode::NotFound, "no such window");
    };
    if hits.len() > 1 && title_l.is_some() && name != "window_focus" {
        return ToolOutcome::failure(ErrorCode::Ambiguous, "several windows match");
    }
    match name {
        "window_close" => {
            s.windows.remove(first);
            ToolOutcome::success("Closed the window")
        }
        "window_minimize" => {
            s.windows[first].minimized = true;
            ToolOutcome::success("Minimised the window")
        }
        _ => {
            for w in &mut s.windows {
                w.focused = false;
            }
            s.windows[first].focused = true;
            s.windows[first].minimized = false;
            let a = s.windows[first].app.clone();
            s.running.retain(|r| !r.eq_ignore_ascii_case(&a));
            s.running.insert(0, a);
            ToolOutcome::success("Focused the window")
        }
    }
}

/// Pointer and key tools of spec 0.3.0. Nothing is pressed for real; the mock records the gesture
/// and checks what an executor would reject.
fn pointer_tool(s: &mut MockState, name: &str, a: &Value) -> ToolOutcome {
    if s.stale_refs {
        // One failure, then the refs are fresh again (the agent read the screen in between).
        if let Some(r) = ["ref", "from_ref", "to_ref"]
            .iter()
            .find_map(|k| a.get(k).and_then(Value::as_str))
        {
            s.stale_refs = false;
            return ToolOutcome::failure(
                ErrorCode::NotFound,
                format!(
                    "unknown element ref '{r}'; call ui_tree again, refs expire on each ui_tree"
                ),
            );
        }
    }
    let num = |k: &str| a.get(k).and_then(Value::as_f64);
    let text = |k: &str| a.get(k).and_then(Value::as_str);
    for k in ["hold_ms", "duration_ms"] {
        if let Some(ms) = a.get(k).and_then(Value::as_i64) {
            if !(0..=10_000).contains(&ms) {
                return bad(&format!("{k} must be between 0 and 10000 ms"));
            }
        }
    }
    let point = |r: &str, x: &str, y: &str| -> Result<Option<(i64, i64)>, ToolOutcome> {
        if text(r).is_some() {
            return Ok(Some((100, 100)));
        }
        match (num(x), num(y)) {
            (Some(px), Some(py)) => Ok(Some((px.round() as i64, py.round() as i64))),
            (None, None) => Ok(None),
            _ => Err(bad(&format!("needs both {x} and {y}"))),
        }
    };
    let mods = a
        .get("modifiers")
        .and_then(Value::as_array)
        .map(|m| {
            m.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("+")
        })
        .unwrap_or_default();
    match name {
        "ui_move" => match point("ref", "x", "y") {
            Ok(Some(p)) => {
                s.pointer = Some(p);
                s.gestures.push(format!("move {},{} mods={mods}", p.0, p.1));
                ToolOutcome::success(format!("Moved the pointer to {},{}", p.0, p.1))
            }
            Ok(None) => bad("ui_move needs a ref or both x and y"),
            Err(e) => e,
        },
        "ui_drag" => {
            let from = match point("from_ref", "from_x", "from_y") {
                Ok(Some(p)) => p,
                Ok(None) => return bad("ui_drag needs a start"),
                Err(e) => return e,
            };
            let to = match point("to_ref", "to_x", "to_y") {
                Ok(Some(p)) => p,
                Ok(None) => return bad("ui_drag needs an end"),
                Err(e) => return e,
            };
            s.pointer = Some(to);
            s.gestures.push(format!(
                "drag {} {},{} -> {},{} via={} mods={mods}",
                text("button").unwrap_or("left"),
                from.0,
                from.1,
                to.0,
                to.1,
                a.get("path").and_then(Value::as_array).map_or(0, Vec::len)
            ));
            ToolOutcome::success(format!("Dragged to {},{}", to.0, to.1))
        }
        "ui_click" => {
            let hold = a.get("hold_ms").and_then(Value::as_i64).unwrap_or(0);
            if hold > 0 && a.get("count").and_then(Value::as_i64).unwrap_or(1) > 1 {
                return bad("hold_ms needs count 1");
            }
            match point("ref", "x", "y") {
                Ok(Some(p)) => {
                    s.pointer = Some(p);
                    s.gestures
                        .push(format!("click {},{} mods={mods} hold={hold}", p.0, p.1));
                    ToolOutcome::success("Clicked")
                }
                Ok(None) => bad("ui_click needs a ref or both x and y"),
                Err(e) => e,
            }
        }
        "ui_scroll" => match point("ref", "x", "y") {
            Ok(at) => {
                if let Some(p) = at {
                    s.pointer = Some(p);
                }
                s.gestures.push(format!("scroll at={at:?}"));
                ToolOutcome::success("Scrolled")
            }
            Err(e) => e,
        },
        _ => {
            s.gestures.push(format!(
                "key {} hold={}",
                text("chord").unwrap_or(""),
                a.get("hold_ms").and_then(Value::as_i64).unwrap_or(0)
            ));
            ToolOutcome::success(format!("Pressed {}", text("chord").unwrap_or("")))
        }
    }
}

fn bad(msg: &str) -> ToolOutcome {
    ToolOutcome::failure(ErrorCode::Failed, msg)
}
