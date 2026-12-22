use serde_json::{json, Value};
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// A scripted reply of the mock model host.
#[derive(Debug, Clone)]
pub enum MockReply {
    /// An assistant message with these tool calls (name, arguments).
    ToolCalls(Vec<(String, Value)>),
    /// An assistant text message.
    Text(String),
    /// A tool call whose arguments string is sent verbatim (to test broken
    /// JSON from the model).
    RawToolCall(String, String),
    /// An HTTP error status with a body.
    Status(u16, String),
    /// A complete response body sent as is.
    Json(Value),
}

type Fallback = Box<dyn Fn(&Value) -> MockReply + Send>;

struct Shared {
    script: Mutex<VecDeque<MockReply>>,
    requests: Mutex<Vec<Value>>,
    fallback: Mutex<Option<Fallback>>,
    delay_ms: AtomicU64,
}

/// Mock OpenAI-compatible server on a random local port.
///
/// Replies come from a queue (`push`), then from a fallback closure, then a
/// plain "ok" text message. Both streaming (`"stream": true`, SSE) and plain
/// JSON replies are supported. Dropping the value stops the server.
pub struct MockOpenAi {
    addr: SocketAddr,
    shared: Arc<Shared>,
    task: JoinHandle<()>,
}

impl Drop for MockOpenAi {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl MockOpenAi {
    /// Bind to `127.0.0.1:0` and start serving.
    pub async fn start() -> Self {
        Self::start_at("127.0.0.1:0").await
    }

    /// Bind to `addr` and start serving: a host that comes back where it was.
    pub async fn start_at(addr: &str) -> Self {
        let listener = TcpListener::bind(addr).await.expect("bind mock server");
        let addr = listener.local_addr().expect("local addr");
        let shared = Arc::new(Shared {
            script: Mutex::new(VecDeque::new()),
            requests: Mutex::new(Vec::new()),
            fallback: Mutex::new(None),
            delay_ms: AtomicU64::new(0),
        });
        let sh = shared.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = listener.accept().await else {
                    return;
                };
                let sh = sh.clone();
                tokio::spawn(async move {
                    let _ = handle(sock, sh).await;
                });
            }
        });
        Self { addr, shared, task }
    }

    /// Base URL to put in the planner config, ending in `/v1`.
    pub fn base_url(&self) -> String {
        format!("http://{}/v1", self.addr)
    }

    /// Queue a reply for the next chat completion request.
    pub fn push(&self, reply: MockReply) {
        self.shared
            .script
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(reply);
    }

    /// Reply used when the queue is empty.
    pub fn set_fallback(&self, f: impl Fn(&Value) -> MockReply + Send + 'static) {
        *self
            .shared
            .fallback
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
    }

    /// Delay every reply by this long.
    pub fn set_delay(&self, d: Duration) {
        self.shared
            .delay_ms
            .store(d.as_millis() as u64, Ordering::SeqCst);
    }

    /// Request bodies received so far, in order.
    pub fn requests(&self) -> Vec<Value> {
        self.shared
            .requests
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

async fn read_request(sock: &mut TcpStream) -> std::io::Result<(String, String, Vec<u8>)> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p;
        }
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            return Err(std::io::Error::other("eof in headers"));
        }
        buf.extend_from_slice(&tmp[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    let len = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = buf[header_end + 4..].to_vec();
    while body.len() < len {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    Ok((method, path, body))
}

async fn write_json(sock: &mut TcpStream, status: u16, body: &str) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    sock.write_all(head.as_bytes()).await?;
    sock.write_all(body.as_bytes()).await?;
    sock.flush().await
}

async fn handle(mut sock: TcpStream, sh: Arc<Shared>) -> std::io::Result<()> {
    let (method, path, body) = read_request(&mut sock).await?;
    if method == "GET" && path.ends_with("/models") {
        return write_json(&mut sock, 200, r#"{"data":[{"id":"mock"}]}"#).await;
    }
    if method != "POST" || !path.ends_with("/chat/completions") {
        return write_json(&mut sock, 404, r#"{"error":"not found"}"#).await;
    }
    let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    sh.requests
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(req.clone());
    let delay = sh.delay_ms.load(Ordering::SeqCst);
    if delay > 0 {
        tokio::time::sleep(Duration::from_millis(delay)).await;
    }
    let queued = sh
        .script
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .pop_front();
    let reply = match queued {
        Some(r) => r,
        None => match sh
            .fallback
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            Some(f) => f(&req),
            None => MockReply::Text("ok".into()),
        },
    };
    let stream = req.get("stream").and_then(Value::as_bool).unwrap_or(false);
    match reply {
        MockReply::Status(code, text) => write_json(&mut sock, code, &text).await,
        MockReply::Json(v) => write_json(&mut sock, 200, &v.to_string()).await,
        other => {
            let (content, calls) = message_parts(&other);
            if stream {
                write_sse(&mut sock, &content, &calls).await
            } else {
                write_json(&mut sock, 200, &full_response(&content, &calls).to_string()).await
            }
        }
    }
}

/// Split a reply into text content and (id, name, raw arguments string).
fn message_parts(r: &MockReply) -> (String, Vec<(String, String, String)>) {
    match r {
        MockReply::Text(t) => (t.clone(), Vec::new()),
        MockReply::ToolCalls(list) => (
            String::new(),
            list.iter()
                .enumerate()
                .map(|(i, (n, a))| (format!("call_{i}"), n.clone(), a.to_string()))
                .collect(),
        ),
        MockReply::RawToolCall(n, raw) => (
            String::new(),
            vec![("call_0".into(), n.clone(), raw.clone())],
        ),
        _ => (String::new(), Vec::new()),
    }
}

fn full_response(content: &str, calls: &[(String, String, String)]) -> Value {
    let mut msg = json!({"role": "assistant", "content": if content.is_empty() { Value::Null } else { json!(content) }});
    if !calls.is_empty() {
        msg["tool_calls"] = calls
            .iter()
            .map(|(id, n, a)| json!({"id": id, "type": "function", "function": {"name": n, "arguments": a}}))
            .collect();
    }
    json!({
        "id": "chatcmpl-mock", "object": "chat.completion", "model": "mock",
        "choices": [{"index": 0, "message": msg,
            "finish_reason": if calls.is_empty() { "stop" } else { "tool_calls" }}],
        "usage": {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15},
    })
}

async fn write_sse(
    sock: &mut TcpStream,
    content: &str,
    calls: &[(String, String, String)],
) -> std::io::Result<()> {
    sock.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
    )
    .await?;
    let chunk = |delta: Value, finish: Value| {
        let v = json!({"id": "chatcmpl-mock", "object": "chat.completion.chunk", "model": "mock",
            "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]});
        format!("data: {v}\n\n")
    };
    sock.write_all(chunk(json!({"role": "assistant"}), Value::Null).as_bytes())
        .await?;
    for piece in split_chars(content, 6) {
        sock.write_all(chunk(json!({"content": piece}), Value::Null).as_bytes())
            .await?;
    }
    for (i, (id, name, args)) in calls.iter().enumerate() {
        let head = json!({"tool_calls": [{"index": i, "id": id, "type": "function",
            "function": {"name": name, "arguments": ""}}]});
        sock.write_all(chunk(head, Value::Null).as_bytes()).await?;
        for piece in split_chars(args, 7) {
            let d = json!({"tool_calls": [{"index": i, "function": {"arguments": piece}}]});
            sock.write_all(chunk(d, Value::Null).as_bytes()).await?;
        }
    }
    let finish = if calls.is_empty() {
        "stop"
    } else {
        "tool_calls"
    };
    sock.write_all(chunk(json!({}), json!(finish)).as_bytes())
        .await?;
    sock.write_all(b"data: [DONE]\n\n").await?;
    sock.flush().await
}

fn split_chars(s: &str, n: usize) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    chars.chunks(n).map(|c| c.iter().collect()).collect()
}
