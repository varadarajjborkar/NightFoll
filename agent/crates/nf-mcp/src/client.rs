use crate::connector::{Connection, Connector};
use crate::error::McpError;
use crate::validate::ListedTool;
use crate::wire;
use nf_core_types::{CancelToken, ErrorCode, ToolOutcome};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{oneshot, Mutex};
use tokio::task::JoinHandle;

type Reply = Result<Value, McpError>;
type Pending = Arc<StdMutex<HashMap<u64, oneshot::Sender<Reply>>>>;
type SharedWriter = Arc<Mutex<Box<dyn AsyncWrite + Send + Unpin>>>;

/// `params._meta` key of the one-line caption the Mac executor shows under the agent cursor.
pub const CAPTION_META: &str = "nightfoll/caption";

/// Notification method of a caption that has no tool call to ride on (a short reply).
pub const CAPTION_NOTIFICATION: &str = "notifications/nightfoll/caption";
/// The method of [`McpClient::notify_busy`].
const BUSY_NOTIFICATION: &str = "notifications/nightfoll/busy";
/// The method of [`McpClient::notify_host`].
const HOST_NOTIFICATION: &str = "notifications/nightfoll/host";

/// Writes the caption for a tool call from its name and arguments: pure, no I/O, `None` for a call
/// that shows nothing (an observation).
pub type Captioner = Arc<dyn Fn(&str, &Value) -> Option<String> + Send + Sync>;

/// Behaviour of the client.
#[derive(Debug, Clone)]
pub struct ClientOptions {
    /// Timeout of `initialize` and `tools/list`.
    pub init_timeout: Duration,
    /// Default timeout of `tools/call`.
    pub call_timeout: Duration,
    /// Restarts allowed inside `restart_window`.
    pub max_restarts: u32,
    /// Window for counting restarts.
    pub restart_window: Duration,
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            init_timeout: Duration::from_secs(5),
            call_timeout: Duration::from_secs(10),
            max_restarts: 3,
            restart_window: Duration::from_secs(60),
        }
    }
}

/// Per-call settings.
#[derive(Debug, Clone, Default)]
pub struct CallOptions {
    /// Override of the default call timeout.
    pub timeout: Option<Duration>,
    /// Aborts the call when triggered (physical input).
    pub cancel: Option<CancelToken>,
    /// Re-send once after a crash restart. Only set for idempotent tools: a
    /// non-idempotent call that died mid-flight may or may not have run.
    pub retry_after_crash: bool,
    /// Out-of-band request metadata sent as `params._meta` (not a tool argument, so it is
    /// invisible to the planner and to the tool schemas). `None` sends nothing.
    pub meta: Option<Value>,
}

/// What the server reported in `initialize`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ServerInfo {
    /// Server name.
    pub name: String,
    /// Server version.
    pub version: String,
    /// Negotiated protocol revision.
    pub protocol_version: String,
}

struct Live {
    writer: SharedWriter,
    pending: Pending,
    alive: Arc<AtomicBool>,
    next_id: AtomicU64,
    reader_task: JoinHandle<()>,
    _guard: Option<Box<dyn Send + Sync>>,
    info: ServerInfo,
    tools: Vec<ListedTool>,
}

impl Drop for Live {
    fn drop(&mut self) {
        self.reader_task.abort();
    }
}

impl Live {
    fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    async fn send_line(&self, line: String) -> Result<(), McpError> {
        let mut w = self.writer.lock().await;
        let res = async {
            w.write_all(line.as_bytes()).await?;
            w.write_all(b"\n").await?;
            w.flush().await
        }
        .await;
        res.map_err(|e| {
            self.alive.store(false, Ordering::SeqCst);
            McpError::Io(e.to_string())
        })
    }

    async fn rpc(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
        cancel: Option<&CancelToken>,
    ) -> Reply {
        if !self.is_alive() {
            return Err(McpError::Disconnected);
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        lock(&self.pending).insert(id, tx);
        if let Err(e) = self.send_line(wire::request(id, method, params)).await {
            lock(&self.pending).remove(&id);
            return Err(e);
        }
        let cancelled = async {
            match cancel {
                Some(c) => c.cancelled().await,
                None => std::future::pending().await,
            }
        };
        let outcome = tokio::select! {
            r = rx => match r {
                Ok(reply) => return reply,
                Err(_) => return Err(McpError::Disconnected),
            },
            _ = tokio::time::sleep(timeout) => McpError::Timeout {
                method: method.to_string(),
                ms: timeout.as_millis() as u64,
            },
            _ = cancelled => McpError::Cancelled,
        };
        lock(&self.pending).remove(&id);
        let reason = if matches!(outcome, McpError::Cancelled) {
            "user input"
        } else {
            "timeout"
        };
        let _ = self
            .send_line(wire::notification(
                "notifications/cancelled",
                json!({"requestId": id, "reason": reason}),
            ))
            .await;
        Err(outcome)
    }
}

fn lock<T>(m: &StdMutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Client for one MCP server with automatic restart.
///
/// Cheap to share behind an `Arc`; all methods take `&self`.
pub struct McpClient {
    connector: Box<dyn Connector>,
    opts: ClientOptions,
    live: Mutex<Option<Arc<Live>>>,
    starts: StdMutex<VecDeque<Instant>>,
    total_starts: AtomicU64,
    /// The `state_id` of the last observation this executor returned (spec 0.5.0).
    observed: StdMutex<Option<String>>,
    /// Adds the cursor caption to the `_meta` of each `tools/call` (see [`McpClient::set_captioner`]).
    captioner: StdMutex<Option<Captioner>>,
    /// Rewrites each tool outcome before anyone reads it (see [`McpClient::set_outcome_filter`]).
    filter: StdMutex<Option<OutcomeFilter>>,
}

/// A rewrite of a tool's outcome, given the tool's name.
pub type OutcomeFilter = Box<dyn Fn(&str, &mut ToolOutcome) + Send + Sync>;

impl McpClient {
    /// Create a client; nothing is spawned until [`McpClient::start`] or the
    /// first call.
    pub fn new(connector: Box<dyn Connector>, opts: ClientOptions) -> Self {
        Self {
            connector,
            opts,
            live: Mutex::new(None),
            starts: StdMutex::new(VecDeque::new()),
            total_starts: AtomicU64::new(0),
            observed: StdMutex::new(None),
            captioner: StdMutex::new(None),
            filter: StdMutex::new(None),
        }
    }

    /// Pass every outcome through `filter` before it is returned, so that all readers of the
    /// screen see the same thing.
    pub fn set_outcome_filter(&self, filter: OutcomeFilter) {
        *lock(&self.filter) = Some(filter);
    }

    /// Caption every later `tools/call` that the function names a caption for: the text rides in
    /// `params._meta` of the call the agent sends anyway, so a caption costs no message, no wait
    /// and no model call. A caption the caller put in `opts.meta` itself wins.
    pub fn set_captioner(&self, f: Captioner) {
        *lock(&self.captioner) = Some(f);
    }

    /// Fire-and-forget caption for a short reply that has no action to ride on: one notification
    /// line, no id, no answer awaited. Does nothing when the executor is not connected (it never
    /// starts one) or the text is empty. An executor that does not know the method ignores it.
    pub async fn notify_caption(&self, text: &str) {
        if text.is_empty() {
            return;
        }
        let live = self.live.lock().await.clone();
        if let Some(l) = live.filter(|l| l.is_alive()) {
            let _ = l
                .send_line(wire::notification(
                    CAPTION_NOTIFICATION,
                    json!({"text": text}),
                ))
                .await;
        }
    }

    /// Fire-and-forget: show or hide the "working" mark at the agent cursor. Like a caption it
    /// starts no executor and waits for nothing.
    pub async fn notify_busy(&self, on: bool) {
        let live = self.live.lock().await.clone();
        if let Some(l) = live.filter(|l| l.is_alive()) {
            let _ = l
                .send_line(wire::notification(BUSY_NOTIFICATION, json!({"on": on})))
                .await;
        }
    }

    /// Fire-and-forget: whether the executor looks at the terminal the agent runs in.
    pub async fn notify_host(&self, visible: bool) {
        let live = self.live.lock().await.clone();
        if let Some(l) = live.filter(|l| l.is_alive()) {
            let _ = l
                .send_line(wire::notification(
                    HOST_NOTIFICATION,
                    json!({"visible": visible}),
                ))
                .await;
        }
    }

    fn caption_for(&self, name: &str, args: &Value, meta: &Option<Value>) -> Option<String> {
        if meta.as_ref().is_some_and(|m| m.get(CAPTION_META).is_some()) {
            return None;
        }
        let f = lock(&self.captioner).clone()?;
        f(name, args)
    }

    /// Connect (if needed), run the handshake and cache `tools/list`.
    pub async fn start(&self) -> Result<ServerInfo, McpError> {
        Ok(self.ensure().await?.info.clone())
    }

    /// Tools the server listed at the last (re)connect.
    pub async fn tools(&self) -> Result<Vec<ListedTool>, McpError> {
        Ok(self.ensure().await?.tools.clone())
    }

    /// How many times the server was started (1 after the first connect).
    pub fn start_count(&self) -> u64 {
        self.total_starts.load(Ordering::SeqCst)
    }

    /// Drop the connection (kills the child process).
    pub async fn shutdown(&self) {
        *self.live.lock().await = None;
    }

    /// Call a tool and parse the spec-shaped result.
    ///
    /// Protocol-level problems come back as `Err`; a tool that ran and
    /// reported failure comes back as `Ok(ToolOutcome { ok: false, .. })`.
    pub async fn call_tool(
        &self,
        name: &str,
        arguments: Value,
        opts: CallOptions,
    ) -> Result<ToolOutcome, McpError> {
        let timeout = opts.timeout.unwrap_or(self.opts.call_timeout);
        let mut attempts_left = if opts.retry_after_crash { 2 } else { 1 };
        let caption = self.caption_for(name, &arguments, &opts.meta);
        loop {
            attempts_left -= 1;
            let live = self.ensure().await?;
            let bound = self.bind_state(&live, name, &arguments);
            let mut params =
                json!({"name": name, "arguments": bound.as_ref().unwrap_or(&arguments)});
            if let Some(m) = &opts.meta {
                params["_meta"] = m.clone();
            }
            if let Some(c) = &caption {
                params["_meta"][CAPTION_META] = Value::String(c.clone());
            }
            match live
                .rpc("tools/call", params, timeout, opts.cancel.as_ref())
                .await
            {
                Ok(v) => {
                    let mut outcome = parse_call_result(&v);
                    if let Some(f) = lock(&self.filter).as_ref() {
                        f(name, &mut outcome);
                    }
                    // an observation (ui_tree, screen_capture) is what later actions are bound to
                    if let Some(id) = outcome.state_id() {
                        *lock(&self.observed) = Some(id.to_string());
                    }
                    return Ok(outcome);
                }
                Err(e) if e.is_disconnect() && attempts_left > 0 => {
                    tracing::warn!(
                        tool = name,
                        "executor died mid-call, restarting and retrying"
                    );
                    self.discard(&live).await;
                }
                Err(e) => {
                    if e.is_disconnect() {
                        self.discard(&live).await;
                    }
                    return Err(e);
                }
            }
        }
    }

    /// The id of the last observation, when the executor gave one.
    pub fn observed_state(&self) -> Option<String> {
        lock(&self.observed).clone()
    }

    /// Forget the last observation (a new connection, or a test).
    pub fn forget_state(&self) {
        *lock(&self.observed) = None;
    }

    /// State-bound actions (spec 0.5.0): an action that targets a place on the screen carries
    /// the id of the observation it was planned on. The id is the last one the executor
    /// returned, kept even after an action made it stale: the executor then refuses the call
    /// with `stale_state` instead of letting it land on a screen nobody looked at. Only an
    /// executor that advertises `state_id` for the tool gets it, and a caller that set its own
    /// wins. `Some` is the arguments to send.
    fn bind_state(&self, live: &Live, name: &str, args: &Value) -> Option<Value> {
        let obj = args.as_object()?;
        if obj.contains_key("state_id") || !targets_a_place(name, obj) {
            return None;
        }
        let advertised = live
            .tools
            .iter()
            .any(|t| t.name == name && t.input_schema["properties"].get("state_id").is_some());
        if !advertised {
            return None;
        }
        let id = lock(&self.observed).clone()?;
        let mut bound = obj.clone();
        bound.insert("state_id".into(), Value::String(id));
        Some(Value::Object(bound))
    }

    async fn discard(&self, dead: &Arc<Live>) {
        let mut g = self.live.lock().await;
        if let Some(cur) = g.as_ref() {
            if Arc::ptr_eq(cur, dead) {
                *g = None;
            }
        }
    }

    async fn ensure(&self) -> Result<Arc<Live>, McpError> {
        let mut g = self.live.lock().await;
        if let Some(l) = g.as_ref() {
            if l.is_alive() {
                return Ok(l.clone());
            }
            tracing::warn!("executor connection is dead, restarting");
        }
        *g = None;
        self.check_budget()?;
        let live = Arc::new(self.connect_new().await?);
        *g = Some(live.clone());
        Ok(live)
    }

    fn check_budget(&self) -> Result<(), McpError> {
        let mut s = lock(&self.starts);
        let now = Instant::now();
        while s
            .front()
            .is_some_and(|t| now.duration_since(*t) > self.opts.restart_window)
        {
            s.pop_front();
        }
        // The first start is free; every later one is a restart.
        if s.len() as u32 > self.opts.max_restarts {
            return Err(McpError::RestartLimit(s.len() as u32));
        }
        s.push_back(now);
        Ok(())
    }

    async fn connect_new(&self) -> Result<Live, McpError> {
        let Connection {
            reader,
            writer,
            guard,
        } = self
            .connector
            .connect()
            .await
            .map_err(|e| McpError::Spawn(format!("{}: {e}", self.connector.describe())))?;
        self.total_starts.fetch_add(1, Ordering::SeqCst);
        let writer: SharedWriter = Arc::new(Mutex::new(writer));
        let pending: Pending = Arc::new(StdMutex::new(HashMap::new()));
        let alive = Arc::new(AtomicBool::new(true));
        let reader_task = tokio::spawn(read_loop(
            reader,
            pending.clone(),
            alive.clone(),
            writer.clone(),
        ));
        let mut live = Live {
            writer,
            pending,
            alive,
            next_id: AtomicU64::new(1),
            reader_task,
            _guard: guard,
            info: ServerInfo::default(),
            tools: Vec::new(),
        };
        let init = live
            .rpc(
                "initialize",
                json!({
                    "protocolVersion": wire::PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": {"name": "nightfoll-agent", "version": env!("CARGO_PKG_VERSION")},
                }),
                self.opts.init_timeout,
                None,
            )
            .await
            .map_err(|e| McpError::Init(e.to_string()))?;
        live.info = ServerInfo {
            name: str_at(&init, &["serverInfo", "name"]),
            version: str_at(&init, &["serverInfo", "version"]),
            protocol_version: str_at(&init, &["protocolVersion"]),
        };
        if live.info.protocol_version.is_empty() {
            return Err(McpError::Init(
                "server did not return protocolVersion".into(),
            ));
        }
        live.send_line(wire::notification("notifications/initialized", json!({})))
            .await?;
        live.tools = list_all(&live, self.opts.init_timeout).await?;
        tracing::info!(
            server = %live.info.name,
            protocol = %live.info.protocol_version,
            tools = live.tools.len(),
            "executor ready"
        );
        Ok(live)
    }
}

async fn list_all(live: &Live, timeout: Duration) -> Result<Vec<ListedTool>, McpError> {
    let mut tools = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..50 {
        let params = match &cursor {
            Some(c) => json!({"cursor": c}),
            None => json!({}),
        };
        let v = live.rpc("tools/list", params, timeout, None).await?;
        let arr = v
            .get("tools")
            .and_then(Value::as_array)
            .ok_or_else(|| McpError::Protocol("tools/list result has no tools array".into()))?;
        for t in arr {
            tools
                .push(ListedTool::from_value(t).ok_or_else(|| {
                    McpError::Protocol(format!("tool entry without a name: {t}"))
                })?);
        }
        cursor = v
            .get("nextCursor")
            .and_then(Value::as_str)
            .map(str::to_string);
        if cursor.is_none() {
            return Ok(tools);
        }
    }
    Err(McpError::Protocol(
        "tools/list pagination did not end".into(),
    ))
}

fn str_at(v: &Value, path: &[&str]) -> String {
    let mut cur = v;
    for p in path {
        match cur.get(p) {
            Some(n) => cur = n,
            None => return String::new(),
        }
    }
    cur.as_str().unwrap_or_default().to_string()
}

async fn read_loop(
    mut reader: Box<dyn tokio::io::AsyncBufRead + Send + Unpin>,
    pending: Pending,
    alive: Arc<AtomicBool>,
    writer: SharedWriter,
) {
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
            tracing::warn!(
                "executor sent a non-JSON line on stdout: {}",
                truncate(trimmed, 120)
            );
            continue;
        };
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(Value::as_str);
        match (id, method) {
            (Some(id), Some(method)) => {
                // Server-initiated request. Answer ping, refuse the rest.
                let reply = if method == "ping" {
                    wire::response(&id, json!({}))
                } else {
                    wire::error_response(&id, -32601, "method not found")
                };
                let mut w = writer.lock().await;
                let _ = w.write_all(reply.as_bytes()).await;
                let _ = w.write_all(b"\n").await;
                let _ = w.flush().await;
            }
            (Some(id), None) => {
                let Some(n) = id.as_u64() else { continue };
                let reply = match msg.get("error") {
                    Some(e) => Err(McpError::Rpc {
                        code: e.get("code").and_then(Value::as_i64).unwrap_or(-32000),
                        message: e
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown error")
                            .to_string(),
                    }),
                    None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
                };
                if let Some(tx) = lock(&pending).remove(&n) {
                    let _ = tx.send(reply);
                }
            }
            _ => {} // notification: ignored
        }
    }
    alive.store(false, Ordering::SeqCst);
    let drained: Vec<_> = lock(&pending).drain().collect();
    for (_, tx) in drained {
        let _ = tx.send(Err(McpError::Disconnected));
    }
}

fn truncate(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// Convert an MCP `tools/call` result into the spec outcome shape.
///
/// Order of preference: `structuredContent`, then the first text block parsed
/// as JSON, then plain text (wrapped), honouring `isError`. Image blocks are
/// kept under the `images` key as `{mime, data}` entries.
/// Whether a call acts on a place on the screen (a ref, a point, a drag end) or on a focused
/// field the call itself taps. Scrolls and swipes that name no place, key chords and text typed
/// into whatever has focus are not bound: they cannot land on another screen's control.
fn targets_a_place(name: &str, a: &Map<String, Value>) -> bool {
    let has = |k: &str| a.contains_key(k);
    match name {
        "ui_click" | "ui_move" | "ui_drag" => true,
        "ui_scroll" | "ui_swipe" => has("ref") || has("x") || has("y"),
        "ui_type" => has("ref"),
        _ => false,
    }
}

pub(crate) fn parse_call_result(v: &Value) -> ToolOutcome {
    let is_error = v.get("isError").and_then(Value::as_bool).unwrap_or(false);
    let images: Vec<Value> = v
        .get("content")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("image"))
                .map(|b| json!({"mime": b.get("mimeType"), "data": b.get("data")}))
                .collect()
        })
        .unwrap_or_default();
    let mut outcome = from_structured(v)
        .or_else(|| from_text_json(v))
        .unwrap_or_else(|| plain(v, is_error));
    if is_error && outcome.ok {
        outcome.ok = false;
        outcome.error.get_or_insert(nf_core_types::ToolError {
            code: ErrorCode::Failed,
            message: outcome.summary.clone(),
        });
    }
    if !images.is_empty() {
        outcome.data.insert("images".into(), Value::Array(images));
    }
    outcome
}

fn from_structured(v: &Value) -> Option<ToolOutcome> {
    ToolOutcome::from_value(v.get("structuredContent")?)
}

fn from_text_json(v: &Value) -> Option<ToolOutcome> {
    let text = first_text(v)?;
    let parsed: Value = serde_json::from_str(text).ok()?;
    ToolOutcome::from_value(&parsed)
}

fn first_text(v: &Value) -> Option<&str> {
    v.get("content")?
        .as_array()?
        .iter()
        .find(|b| b.get("type").and_then(Value::as_str) == Some("text"))?
        .get("text")?
        .as_str()
}

fn plain(v: &Value, is_error: bool) -> ToolOutcome {
    let text = first_text(v).unwrap_or("").trim();
    let summary: String = text.chars().take(200).collect();
    if is_error {
        ToolOutcome::failure(
            ErrorCode::Failed,
            if summary.is_empty() {
                "tool failed"
            } else {
                &summary
            },
        )
    } else {
        ToolOutcome {
            ok: true,
            summary: if summary.is_empty() {
                "done".into()
            } else {
                summary
            },
            error: None,
            data: Map::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structured_content_wins() {
        let v = json!({
            "content": [{"type": "text", "text": "ignored"}],
            "structuredContent": {"ok": true, "summary": "Volume 30", "volume": 30}
        });
        let o = parse_call_result(&v);
        assert!(o.ok);
        assert_eq!(o.data["volume"], 30);
    }

    #[test]
    fn json_in_text_block_is_parsed() {
        let v = json!({"content": [{"type": "text", "text": "{\"ok\":false,\"summary\":\"no\",\"error\":{\"code\":\"not_found\",\"message\":\"x\"}}"}]});
        let o = parse_call_result(&v);
        assert!(!o.ok);
        assert_eq!(o.error.unwrap().code, ErrorCode::NotFound);
    }

    #[test]
    fn plain_text_is_wrapped() {
        let v = json!({"content": [{"type": "text", "text": "Opened Safari"}]});
        let o = parse_call_result(&v);
        assert!(o.ok);
        assert_eq!(o.summary, "Opened Safari");
    }

    #[test]
    fn is_error_forces_failure() {
        let v = json!({"isError": true, "content": [{"type": "text", "text": "boom"}]});
        let o = parse_call_result(&v);
        assert!(!o.ok);
        assert_eq!(o.error.unwrap().message, "boom");
        let v2 = json!({"isError": true, "structuredContent": {"ok": true, "summary": "odd"}});
        assert!(!parse_call_result(&v2).ok);
    }

    #[test]
    fn images_are_kept() {
        let v = json!({"content": [
            {"type": "text", "text": "{\"ok\":true,\"summary\":\"shot\"}"},
            {"type": "image", "mimeType": "image/png", "data": "AAAA"}]});
        let o = parse_call_result(&v);
        assert_eq!(o.data["images"][0]["mime"], "image/png");
    }

    #[test]
    fn empty_result_is_success() {
        assert!(parse_call_result(&json!({})).ok);
    }
}
