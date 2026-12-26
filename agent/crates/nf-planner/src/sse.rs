use crate::client::{ChatResult, RawToolCall, Usage};
use serde_json::Value;
use std::time::{Duration, Instant};

/// Incremental server-sent-events decoder. Feed raw bytes, get the `data:`
/// payloads of completed events.
#[derive(Debug, Default)]
pub struct SseDecoder {
    buf: Vec<u8>,
}

impl SseDecoder {
    /// New empty decoder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add bytes and return payloads of every event completed so far. Handles
    /// `\n\n` and `\r\n\r\n` separators, multi-line `data:` fields, comments
    /// and events split across chunks.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        while let Some((end, sep)) = find_event_end(&self.buf) {
            let raw: Vec<u8> = self.buf.drain(..end + sep).collect();
            let text = String::from_utf8_lossy(&raw[..end]).to_string();
            let mut data = Vec::new();
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("data:") {
                    data.push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
                }
            }
            if !data.is_empty() {
                out.push(data.join("\n"));
            }
        }
        out
    }
}

fn find_event_end(buf: &[u8]) -> Option<(usize, usize)> {
    let mut i = 0;
    while i < buf.len() {
        if buf[i..].starts_with(b"\n\n") {
            return Some((i, 2));
        }
        if buf[i..].starts_with(b"\r\n\r\n") {
            return Some((i, 4));
        }
        i += 1;
    }
    None
}

/// Folds `chat.completion.chunk` payloads into one [`ChatResult`].
#[derive(Debug)]
pub struct StreamAccumulator {
    started: Instant,
    first_token: Option<Duration>,
    content: String,
    calls: Vec<RawToolCall>,
    finish_reason: Option<String>,
    usage: Usage,
    done: bool,
    logprobs: Vec<(String, f64)>,
}

impl StreamAccumulator {
    /// Start timing now.
    pub fn new() -> Self {
        Self {
            started: Instant::now(),
            first_token: None,
            content: String::new(),
            calls: Vec::new(),
            finish_reason: None,
            usage: Usage::default(),
            done: false,
            logprobs: Vec::new(),
        }
    }

    /// Whether `[DONE]` was seen.
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Feed one `data:` payload. Malformed JSON is reported as an error.
    pub fn feed(&mut self, payload: &str) -> Result<(), String> {
        let payload = payload.trim();
        if payload == "[DONE]" {
            self.done = true;
            return Ok(());
        }
        let v: Value = serde_json::from_str(payload).map_err(|e| format!("bad SSE chunk: {e}"))?;
        if let Some(err) = v.get("error") {
            return Err(format!("server error in stream: {err}"));
        }
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            self.usage = Usage::from_value(u);
        }
        let Some(choice) = v.get("choices").and_then(|c| c.get(0)) else {
            return Ok(());
        };
        if let Some(fr) = choice.get("finish_reason").and_then(Value::as_str) {
            self.finish_reason = Some(fr.to_string());
        }
        if let Some(toks) = choice
            .get("logprobs")
            .and_then(|l| l.get("content"))
            .and_then(Value::as_array)
        {
            for t in toks {
                if let (Some(tok), Some(lp)) = (
                    t.get("token").and_then(Value::as_str),
                    t.get("logprob").and_then(Value::as_f64),
                ) {
                    self.logprobs.push((tok.to_string(), lp));
                }
            }
        }
        let Some(delta) = choice.get("delta") else {
            return Ok(());
        };
        if let Some(text) = delta.get("content").and_then(Value::as_str) {
            if !text.is_empty() {
                self.mark_first_token();
                self.content.push_str(text);
            }
        }
        if let Some(tcs) = delta.get("tool_calls").and_then(Value::as_array) {
            for tc in tcs {
                self.mark_first_token();
                let idx = tc.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                while self.calls.len() <= idx {
                    self.calls.push(RawToolCall::default());
                }
                let slot = &mut self.calls[idx];
                if let Some(id) = tc.get("id").and_then(Value::as_str) {
                    slot.id = id.to_string();
                }
                if let Some(f) = tc.get("function") {
                    if let Some(n) = f.get("name").and_then(Value::as_str) {
                        slot.name.push_str(n);
                    }
                    if let Some(a) = f.get("arguments").and_then(Value::as_str) {
                        slot.arguments.push_str(a);
                    }
                }
            }
        }
        Ok(())
    }

    fn mark_first_token(&mut self) {
        if self.first_token.is_none() {
            self.first_token = Some(self.started.elapsed());
        }
    }

    /// Finish and produce the result.
    pub fn finish(self) -> ChatResult {
        ChatResult {
            content: self.content,
            tool_calls: self.calls,
            finish_reason: self.finish_reason,
            usage: self.usage,
            ttft: self.first_token,
            elapsed: self.started.elapsed(),
            retries: 0,
            token_logprobs: self.logprobs,
            top_logprobs: Vec::new(),
        }
    }
}

impl Default for StreamAccumulator {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoder_handles_split_chunks_and_crlf() {
        let mut d = SseDecoder::new();
        assert!(d.push(b"data: {\"a\":").is_empty());
        let out = d.push(b"1}\n\ndata: second\r\n\r\n: comment\n\n");
        assert_eq!(out, vec!["{\"a\":1}".to_string(), "second".to_string()]);
    }

    #[test]
    fn decoder_joins_multiline_data() {
        let mut d = SseDecoder::new();
        assert_eq!(d.push(b"data: a\ndata: b\n\n"), vec!["a\nb".to_string()]);
    }

    #[test]
    fn decoder_handles_utf8_split_across_chunks() {
        let mut d = SseDecoder::new();
        let s = "data: h\u{e9}llo\n\n".as_bytes().to_vec();
        let (a, b) = s.split_at(8);
        assert!(d.push(a).is_empty());
        assert_eq!(d.push(b), vec!["h\u{e9}llo".to_string()]);
    }

    #[test]
    fn accumulator_builds_tool_calls_from_deltas() {
        let mut a = StreamAccumulator::new();
        for p in [
            r#"{"choices":[{"delta":{"role":"assistant"}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c0","type":"function","function":{"name":"audio_change_volume","arguments":""}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"delta\":"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"-20}"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":1,"id":"c1","function":{"name":"audio_mute","arguments":"{}"}}]}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":100,"completion_tokens":9}}"#,
            "[DONE]",
        ] {
            a.feed(p).unwrap();
        }
        assert!(a.is_done());
        let r = a.finish();
        assert_eq!(r.tool_calls.len(), 2);
        assert_eq!(r.tool_calls[0].name, "audio_change_volume");
        assert_eq!(r.tool_calls[0].arguments, "{\"delta\":-20}");
        assert_eq!(r.tool_calls[1].id, "c1");
        assert_eq!(r.finish_reason.as_deref(), Some("tool_calls"));
        assert_eq!(r.usage.prompt_tokens, 100);
        assert!(r.ttft.is_some());
    }

    #[test]
    fn accumulator_collects_text() {
        let mut a = StreamAccumulator::new();
        a.feed(r#"{"choices":[{"delta":{"content":"Which "}}]}"#)
            .unwrap();
        a.feed(r#"{"choices":[{"delta":{"content":"app?"},"finish_reason":"stop"}]}"#)
            .unwrap();
        assert_eq!(a.finish().content, "Which app?");
    }

    #[test]
    fn accumulator_reports_garbage_and_server_errors() {
        let mut a = StreamAccumulator::new();
        assert!(a.feed("not json").is_err());
        assert!(a.feed(r#"{"error":{"message":"oom"}}"#).is_err());
    }
}
