use crate::error::PlannerError;
use crate::sse::{SseDecoder, StreamAccumulator};
use futures_util::StreamExt;
use nf_config::{ModelHost, PlannerConfig};
use serde_json::{json, Value};
use std::sync::Once;
use std::time::Duration;

/// One tool call as the model produced it, before parsing and validation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RawToolCall {
    /// Call id from the server (may be empty).
    pub id: String,
    /// Function name.
    pub name: String,
    /// Arguments as a JSON string.
    pub arguments: String,
}

/// Token counts reported by the server.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage {
    /// Prompt tokens.
    pub prompt_tokens: u64,
    /// Generated tokens.
    pub completion_tokens: u64,
}

impl Usage {
    pub(crate) fn from_value(v: &Value) -> Self {
        Self {
            prompt_tokens: v.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(0),
            completion_tokens: v
                .get("completion_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        }
    }
}

/// A complete chat completion.
#[derive(Debug, Clone, Default)]
pub struct ChatResult {
    /// Assistant text.
    pub content: String,
    /// Tool calls the server parsed.
    pub tool_calls: Vec<RawToolCall>,
    /// `stop`, `tool_calls`, `length` and so on.
    pub finish_reason: Option<String>,
    /// Token usage when the server reports it.
    pub usage: Usage,
    /// Time to first generated token or tool-call fragment (streaming only).
    pub ttft: Option<Duration>,
    /// Total request time, including retries and their delays.
    pub elapsed: Duration,
    /// Retries that were needed (0 when the first attempt worked).
    pub retries: u32,
    /// Log probability of each generated token, when the client asked for them and the server
    /// sent them (llama.cpp sends them in streamed chunks too).
    pub token_logprobs: Vec<(String, f64)>,
    /// The likeliest tokens for the first place of the reply with their log probabilities, when
    /// they were asked for ([`ChatClient::one_token`]).
    pub top_logprobs: Vec<(String, f64)>,
}

impl ChatResult {
    /// Mean probability of the digit tokens of the reply: how sure the model was of the numbers
    /// it wrote. `None` without log probabilities or without digits.
    pub fn digit_confidence(&self) -> Option<f64> {
        let ds: Vec<f64> = self
            .token_logprobs
            .iter()
            .filter(|(t, _)| {
                let t = t.trim();
                !t.is_empty() && t.chars().all(|c| c.is_ascii_digit())
            })
            .map(|(_, l)| l.exp())
            .collect();
        (!ds.is_empty()).then(|| ds.iter().sum::<f64>() / ds.len() as f64)
    }
}

/// Outcome of a successful health probe.
#[derive(Debug, Clone, PartialEq)]
pub struct HostHealth {
    /// Round trip of `GET /models`.
    pub latency: Duration,
    /// Model ids the host lists (may be empty or contain an alias).
    pub models: Vec<String>,
}

static TLS_INIT: Once = Once::new();

/// Install the `ring` crypto provider for HTTPS once. Called automatically by
/// [`ChatClient::new`].
pub fn init_tls() {
    TLS_INIT.call_once(|| {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// HTTP client for one OpenAI-compatible model host.
#[derive(Debug, Clone)]
pub struct ChatClient {
    http: reqwest::Client,
    base_url: String,
    model: String,
    api_key: Option<String>,
    timeout: Duration,
    soft_timeout: Duration,
    connect_timeout: Duration,
    health_timeout: Duration,
    retries: u32,
    backoff: Duration,
    thinking: bool,
    temperature: f32,
    max_tokens: u32,
    stream: bool,
    logprobs: bool,
    top: u32,
    schema: Option<Value>,
}

impl ChatClient {
    /// Build from the planner config. The API key is read from the
    /// environment variable named in `api_key_env`.
    pub fn new(cfg: &PlannerConfig) -> Result<Self, PlannerError> {
        init_tls();
        let timeout = Duration::from_millis(cfg.host.timeout_ms);
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_millis(cfg.host.connect_timeout_ms))
            .pool_idle_timeout(Duration::from_secs(60))
            .tcp_nodelay(true)
            .build()
            .map_err(|e| PlannerError::Setup(e.to_string()))?;
        let api_key = cfg
            .host
            .api_key_env
            .as_deref()
            .and_then(|name| std::env::var(name).ok())
            .filter(|k| !k.is_empty());
        Ok(Self {
            http,
            base_url: cfg.host.api_base(),
            model: cfg.host.model.clone(),
            api_key,
            timeout,
            soft_timeout: Duration::from_millis(cfg.host.soft_timeout_ms),
            connect_timeout: Duration::from_millis(cfg.host.connect_timeout_ms),
            health_timeout: Duration::from_millis(cfg.host.health_timeout_ms),
            retries: cfg.host.retries,
            backoff: Duration::from_millis(cfg.host.retry_backoff_ms),
            thinking: cfg.thinking,
            temperature: cfg.temperature,
            max_tokens: cfg.max_tokens,
            stream: cfg.stream,
            logprobs: false,
            top: 0,
            schema: None,
        })
    }

    /// Ask the server for the log probability of every generated token (OpenAI `logprobs`),
    /// read back as [`ChatResult::token_logprobs`]. Ignored by servers that do not know it.
    pub fn with_logprobs(mut self) -> Self {
        self.logprobs = true;
        self
    }

    /// A copy of this client whose replies are JSON of `schema`, short and without sampling.
    pub fn with_schema(&self, schema: Value) -> Self {
        Self {
            schema: Some(schema),
            temperature: 0.0,
            max_tokens: 200,
            stream: false,
            logprobs: false,
            ..self.clone()
        }
    }

    /// The same with another limit on the length of a reply, in tokens.
    pub fn at_most(mut self, max_tokens: u32) -> Self {
        self.max_tokens = max_tokens;
        self
    }

    /// A copy of this client that writes one token and tells the `top` likeliest ones.
    pub fn one_token(&self, top: u32) -> Self {
        Self {
            schema: None,
            temperature: 0.0,
            max_tokens: 1,
            stream: false,
            logprobs: true,
            top,
            ..self.clone()
        }
    }

    /// Build a client that only probes a host (for example the grounder in
    /// `nightfoll-agent check`), with default sampling settings.
    pub fn for_host(host: &ModelHost) -> Result<Self, PlannerError> {
        Self::new(&PlannerConfig {
            host: host.clone(),
            ..PlannerConfig::default()
        })
    }

    /// The model id sent in requests.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The resolved API base URL (ends in `/v1` unless configured otherwise).
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Request body for a chat completion. Pure, so it is unit tested.
    pub fn build_request(&self, messages: &[Value], tools: &[Value]) -> Value {
        let mut body = json!({
            "model": self.model,
            "messages": messages,
            "temperature": self.temperature,
            "max_tokens": self.max_tokens,
            "stream": self.stream,
        });
        if !tools.is_empty() {
            body["tools"] = Value::Array(tools.to_vec());
            body["tool_choice"] = json!("auto");
            body["parallel_tool_calls"] = json!(true);
        }
        if !self.thinking {
            body["chat_template_kwargs"] = json!({"enable_thinking": false});
        }
        if self.stream {
            body["stream_options"] = json!({"include_usage": true});
        }
        if self.logprobs {
            body["logprobs"] = json!(true);
            if self.top > 0 {
                body["top_logprobs"] = json!(self.top);
            }
        }
        body
    }

    /// Post to a call of the server itself, beside the OpenAI ones (`/tokenize`). `None` on any fault.
    pub(crate) async fn post_root(&self, path: &str, body: &Value) -> Option<Value> {
        let root = self.base_url.trim_end_matches('/').trim_end_matches("/v1");
        let mut rb = self
            .http
            .post(format!("{root}/{path}"))
            .timeout(Duration::from_secs(5))
            .json(body);
        if let Some(k) = &self.api_key {
            rb = rb.bearer_auth(k);
        }
        let r = rb.send().await.ok()?;
        if !r.status().is_success() {
            return None;
        }
        r.json().await.ok()
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{}", self.base_url, path)
    }

    /// Probe `GET /models`. Reports the round trip and the listed model ids.
    /// Not retried: a health check should report the first failure.
    pub async fn health(&self) -> Result<HostHealth, PlannerError> {
        let started = std::time::Instant::now();
        let mut rb = self
            .http
            .get(self.url("models"))
            .timeout(self.health_timeout);
        if let Some(k) = &self.api_key {
            rb = rb.bearer_auth(k);
        }
        let resp = rb.send().await.map_err(|e| self.map_err(e, self.timeout))?;
        if !resp.status().is_success() {
            return Err(PlannerError::Http {
                status: resp.status().as_u16(),
                body: String::new(),
            });
        }
        let latency = started.elapsed();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        let models = v
            .get("data")
            .or_else(|| v.get("models"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|m| {
                        m.get("id")
                            .or_else(|| m.get("model"))
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(HostHealth { latency, models })
    }

    fn map_err(&self, e: reqwest::Error, limit: Duration) -> PlannerError {
        if e.is_timeout() && e.is_connect() {
            PlannerError::ConnectTimeout {
                url: self.base_url.clone(),
                after: self.connect_timeout,
            }
        } else if e.is_timeout() {
            PlannerError::Timeout(limit)
        } else {
            PlannerError::Connect {
                url: self.base_url.clone(),
                message: e.to_string(),
            }
        }
    }

    /// Send one chat completion and collect the full reply. Connect errors,
    /// HTTP 429 and HTTP 5xx are retried up to the configured count with
    /// exponential backoff; timeouts and other errors are returned at once.
    pub async fn complete(
        &self,
        messages: &[Value],
        tools: &[Value],
    ) -> Result<ChatResult, PlannerError> {
        let started = std::time::Instant::now();
        let mut attempt = 0u32;
        // The first attempt may be cut short; its timeout is retried once with what is left.
        let soft = !self.soft_timeout.is_zero() && self.soft_timeout < self.timeout;
        let mut limit = if soft {
            self.soft_timeout
        } else {
            self.timeout
        };
        let mut soft_left = soft;
        loop {
            match self.complete_once(messages, tools, limit).await {
                Ok(mut r) => {
                    r.retries = attempt;
                    r.elapsed = started.elapsed();
                    return Ok(r);
                }
                Err(PlannerError::Timeout(_)) if soft_left => {
                    soft_left = false;
                    limit = self
                        .timeout
                        .saturating_sub(started.elapsed())
                        .max(Duration::from_secs(2));
                    tracing::warn!(?limit, "model request timed out, sending it once more");
                    attempt += 1;
                }
                Err(e) if attempt < self.retries.min(max_retries(&e)) && is_retryable(&e) => {
                    let delay = self
                        .backoff
                        .saturating_mul(1 << attempt.min(6))
                        .min(Duration::from_secs(2));
                    tracing::warn!(error = %e, attempt = attempt + 1, ?delay, "model request failed, retrying");
                    tokio::time::sleep(delay).await;
                    attempt += 1;
                }
                Err(e) => return Err(e),
            }
        }
    }

    async fn complete_once(
        &self,
        messages: &[Value],
        tools: &[Value],
        limit: Duration,
    ) -> Result<ChatResult, PlannerError> {
        let started = std::time::Instant::now();
        let mut body = self.build_request(messages, tools);
        if let Some(s) = &self.schema {
            body["response_format"] = json!({"type": "json_schema",
                "json_schema": {"name": "reply", "schema": s, "strict": true}});
        }
        let mut rb = self
            .http
            .post(self.url("chat/completions"))
            .timeout(limit)
            .json(&body);
        if let Some(k) = &self.api_key {
            rb = rb.bearer_auth(k);
        }
        let resp = rb.send().await.map_err(|e| self.map_err(e, limit))?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(PlannerError::Http {
                status: status.as_u16(),
                body: text.chars().take(300).collect(),
            });
        }
        let is_sse = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("text/event-stream"));
        let mut result = if is_sse {
            let mut dec = SseDecoder::new();
            let mut acc = StreamAccumulator::new();
            let mut stream = resp.bytes_stream();
            'outer: while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|e| self.map_err(e, limit))?;
                for payload in dec.push(&chunk) {
                    acc.feed(&payload).map_err(PlannerError::BadReply)?;
                    if acc.is_done() {
                        break 'outer;
                    }
                }
            }
            acc.finish()
        } else {
            let text = resp.text().await.map_err(|e| self.map_err(e, limit))?;
            let v: Value = serde_json::from_str(&text)
                .map_err(|e| PlannerError::BadReply(format!("not JSON: {e}")))?;
            parse_full_response(&v)?
        };
        result.elapsed = started.elapsed();
        Ok(result)
    }
}

/// A host that did not accept the connection within its timeout gets one more try, not the
/// whole retry budget: the demo of 2026-12-21 lost 6 s to two silent connect timeouts.
fn max_retries(e: &PlannerError) -> u32 {
    match e {
        PlannerError::ConnectTimeout { .. } => 1,
        _ => u32::MAX,
    }
}

fn is_retryable(e: &PlannerError) -> bool {
    match e {
        PlannerError::Connect { .. } | PlannerError::ConnectTimeout { .. } => true,
        PlannerError::Http { status, .. } => *status == 429 || (500..600).contains(status),
        _ => false,
    }
}

/// Parse a non-streaming chat completion body.
pub(crate) fn parse_full_response(v: &Value) -> Result<ChatResult, PlannerError> {
    let choice = v
        .get("choices")
        .and_then(|c| c.get(0))
        .ok_or_else(|| PlannerError::BadReply("no choices in reply".into()))?;
    let msg = choice
        .get("message")
        .ok_or_else(|| PlannerError::BadReply("no message in first choice".into()))?;
    let content = msg
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut calls = Vec::new();
    if let Some(tcs) = msg.get("tool_calls").and_then(Value::as_array) {
        for tc in tcs {
            let f = tc.get("function").unwrap_or(&Value::Null);
            let arguments = match f.get("arguments") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Null) | None => String::new(),
                Some(other) => other.to_string(),
            };
            calls.push(RawToolCall {
                id: tc
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                name: f
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                arguments,
            });
        }
    }
    let pairs = |a: Option<&Value>| -> Vec<(String, f64)> {
        a.and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|t| {
                Some((
                    t.get("token")?.as_str()?.to_string(),
                    t.get("logprob")?.as_f64()?,
                ))
            })
            .collect()
    };
    let told = choice.get("logprobs").and_then(|l| l.get("content"));
    Ok(ChatResult {
        top_logprobs: pairs(told.and_then(|c| c.get(0)?.get("top_logprobs"))),
        content,
        tool_calls: calls,
        finish_reason: choice
            .get("finish_reason")
            .and_then(Value::as_str)
            .map(str::to_string),
        usage: v.get("usage").map(Usage::from_value).unwrap_or_default(),
        ttft: None,
        elapsed: Duration::ZERO,
        retries: 0,
        token_logprobs: pairs(told),
    })
}

#[cfg(test)]
mod connect_tests {
    use super::*;

    #[test]
    fn a_connect_timeout_is_named_and_gets_one_retry() {
        let e = PlannerError::ConnectTimeout {
            url: "http://192.168.1.20:8081/v1".into(),
            after: Duration::from_secs(3),
        };
        let m = e.to_string();
        assert!(
            m.contains("could not connect") && m.contains("8081") && m.contains("3s"),
            "{m}"
        );
        assert!(!m.contains("planner"), "{m}");
        assert_eq!(max_retries(&e), 1);
        assert!(is_retryable(&e));
        assert_eq!(
            max_retries(&PlannerError::Timeout(Duration::from_secs(1))),
            u32::MAX
        );
        let t = PlannerError::Timeout(Duration::from_secs(27)).to_string();
        assert_eq!(t, "model request timed out after 27s");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(thinking: bool, stream: bool) -> ChatClient {
        let mut c = PlannerConfig {
            thinking,
            stream,
            ..PlannerConfig::default()
        };
        c.host.base_url = "http://h:1/v1/".into();
        ChatClient::new(&c).unwrap()
    }

    #[test]
    fn log_probabilities_are_asked_for_and_read_back() {
        let c = client(false, false).with_logprobs();
        assert_eq!(c.build_request(&[], &[])["logprobs"], true);
        assert!(client(false, false)
            .build_request(&[], &[])
            .get("logprobs")
            .is_none());
        let reply = json!({"choices": [{"message": {"content": "{\"x\":498}"},
            "logprobs": {"content": [
                {"token": "{\"", "logprob": 0.0}, {"token": "4", "logprob": -std::f64::consts::LN_2},
                {"token": "9", "logprob": 0.0}, {"token": "}", "logprob": -1.0}]}}]});
        let r = parse_full_response(&reply).unwrap();
        assert_eq!(r.token_logprobs.len(), 4);
        // digits "4" (p = 0.5) and "9" (p = 1.0)
        assert!((r.digit_confidence().unwrap() - 0.75).abs() < 1e-9);
        let none =
            parse_full_response(&json!({"choices": [{"message": {"content": "x"}}]})).unwrap();
        assert_eq!(none.digit_confidence(), None);
    }

    #[test]
    fn request_disables_thinking_by_default() {
        let r = client(false, false).build_request(&[json!({"role": "user", "content": "x"})], &[]);
        assert_eq!(r["chat_template_kwargs"]["enable_thinking"], false);
        assert_eq!(r["stream"], false);
        assert!(r.get("tools").is_none());
        assert!(r.get("stream_options").is_none());
    }

    #[test]
    fn request_with_thinking_omits_kwargs() {
        let r = client(true, false).build_request(&[], &[]);
        assert!(r.get("chat_template_kwargs").is_none());
    }

    #[test]
    fn streaming_request_asks_for_usage_and_tools_are_auto() {
        let r = client(false, true).build_request(&[], &[json!({"type": "function"})]);
        assert_eq!(r["stream_options"]["include_usage"], true);
        assert_eq!(r["tool_choice"], "auto");
        assert_eq!(r["tools"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn base_url_trailing_slash_is_normalised() {
        assert_eq!(
            client(false, false).url("chat/completions"),
            "http://h:1/v1/chat/completions"
        );
    }

    #[test]
    fn full_response_parses_string_and_object_arguments() {
        let v = json!({"choices": [{"finish_reason": "tool_calls", "message": {"content": null, "tool_calls": [
            {"id": "a", "function": {"name": "x", "arguments": "{\"k\":1}"}},
            {"id": "b", "function": {"name": "y", "arguments": {"k": 2}}}]}}],
            "usage": {"prompt_tokens": 7, "completion_tokens": 3}});
        let r = parse_full_response(&v).unwrap();
        assert_eq!(r.tool_calls[0].arguments, "{\"k\":1}");
        assert_eq!(r.tool_calls[1].arguments, "{\"k\":2}");
        assert_eq!(r.usage.prompt_tokens, 7);
        assert_eq!(r.content, "");
    }

    #[test]
    fn only_transient_errors_are_retried() {
        let http = |status| PlannerError::Http {
            status,
            body: String::new(),
        };
        assert!(is_retryable(&http(503)));
        assert!(is_retryable(&http(429)));
        assert!(!is_retryable(&http(400)));
        assert!(!is_retryable(&PlannerError::Timeout(Duration::from_secs(
            1
        ))));
        assert!(is_retryable(&PlannerError::Connect {
            url: String::new(),
            message: String::new()
        }));
    }

    /// A host that never answers the first request and answers the second at once.
    async fn stalling_host() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", l.local_addr().unwrap());
        let n = std::sync::Arc::new(AtomicUsize::new(0));
        let seen = n.clone();
        tokio::spawn(async move {
            loop {
                let (mut sock, _) = l.accept().await.unwrap();
                let i = seen.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 65536];
                    let _ = sock.read(&mut buf).await;
                    if i == 0 {
                        tokio::time::sleep(Duration::from_secs(30)).await;
                        return;
                    }
                    let body =
                        r#"{"choices":[{"finish_reason":"stop","message":{"content":"ok"}}]}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        (url, n)
    }

    #[tokio::test]
    async fn a_stalled_first_attempt_is_sent_once_more() {
        let (url, n) = stalling_host().await;
        let mut c = PlannerConfig::default();
        c.host.base_url = url;
        c.host.timeout_ms = 4_000;
        c.host.soft_timeout_ms = 300;
        c.host.retries = 0;
        let cl = ChatClient::new(&c).unwrap();
        let r = cl
            .complete(&[json!({"role": "user", "content": "x"})], &[])
            .await
            .unwrap();
        assert_eq!(r.content, "ok");
        assert_eq!(r.retries, 1);
        assert_eq!(n.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_host_that_stalls_twice_times_out_after_two_attempts() {
        use tokio::io::AsyncReadExt;
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", l.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let (mut s, _) = l.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut b = vec![0u8; 65536];
                    let _ = s.read(&mut b).await;
                    tokio::time::sleep(Duration::from_secs(30)).await;
                });
            }
        });
        let mut c = PlannerConfig::default();
        c.host.base_url = url;
        c.host.timeout_ms = 1_500;
        c.host.soft_timeout_ms = 300;
        c.host.retries = 0;
        let cl = ChatClient::new(&c).unwrap();
        let t = std::time::Instant::now();
        let e = cl.complete(&[], &[]).await.unwrap_err();
        assert!(matches!(e, PlannerError::Timeout(_)), "{e}");
        assert!(t.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn bare_origin_gets_v1_appended() {
        let mut c = PlannerConfig::default();
        c.host.base_url = "http://192.168.1.20:8080".into();
        let cl = ChatClient::new(&c).unwrap();
        assert_eq!(cl.url("models"), "http://192.168.1.20:8080/v1/models");
    }

    #[test]
    fn full_response_without_choices_is_error() {
        assert!(parse_full_response(&json!({})).is_err());
    }
}
