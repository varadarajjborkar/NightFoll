use nf_core_types::{ErrorCode, Platform, ToolCall, ToolCatalog, ToolOutcome};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::task::JoinHandle;

/// Fake operating system state mutated by the mock tools.
#[derive(Debug, Clone, PartialEq)]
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
    /// Browser tab titles.
    pub tabs: Vec<String>,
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
            tabs: vec!["Inbox".into(), "Docs".into(), "News".into()],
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
        }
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
    call_counter: Arc<AtomicUsize>,
}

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
            call_counter: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Snapshot of the fake OS state.
    pub fn state(&self) -> MockState {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Change the fake state directly (a test setting the stage).
    pub fn with_state(&self, f: impl FnOnce(&mut MockState)) {
        f(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()));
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
        if self.cfg.hide_tools.contains(&name) || self.catalog.get(&name).is_none() {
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
        if let Some(d) = self.cfg.delays.get(&name) {
            tokio::time::sleep(*d).await;
        }
        let mut outcome = if self.cfg.dry_run && !self.is_read_only(&name) {
            ToolOutcome::success(format!("Dry run: would run {name}"))
        } else {
            self.run_tool(&name, &args, &meta)
        };
        if self.cfg.dry_run {
            outcome.data.insert("dry_run".into(), json!(true));
        }
        let v = outcome.to_value();
        let mut result = json!({
            "content": [{"type": "text", "text": v.to_string()}],
            "isError": !outcome.ok,
        });
        if !self.cfg.text_only_results {
            result["structuredContent"] = v;
        }
        Ok(result)
    }

    fn is_read_only(&self, name: &str) -> bool {
        name.contains("_get_") || name.ends_with("_list") || name == "app_list_running"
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
                    s.running.retain(|r| !r.eq_ignore_ascii_case(&app));
                    s.running.insert(0, app.clone());
                    ToolOutcome::success(format!("Opened {app}"))
                }
                None => bad("app required"),
            },
            "app_quit" => match string("app") {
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
                let apps: Vec<Value> = s
                    .running
                    .iter()
                    .enumerate()
                    .map(|(i, n)| json!({"name": n, "frontmost": i == 0}))
                    .collect();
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
            "browser_tab_list" => data(
                ToolOutcome::success(format!("{} tabs", s.tabs.len())),
                "tabs",
                json!(s.tabs),
            ),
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
            "window_list" => {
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
            _ => ToolOutcome::success(format!("{name} done")),
        }
    }
}

/// Pointer and key tools of spec 0.3.0. Nothing is pressed for real; the mock records the gesture
/// and checks what an executor would reject.
fn pointer_tool(s: &mut MockState, name: &str, a: &Value) -> ToolOutcome {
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
