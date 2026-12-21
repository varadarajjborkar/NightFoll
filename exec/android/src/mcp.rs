//! MCP server over stdio: JSON-RPC 2.0, one message per line.
//! Implements initialize, ping, tools/list and tools/call (spec 2025-06-18).

use crate::result::{Out, ToolError, ToolResult};
use crate::schema;
use crate::spec::{self, ToolDef};
use crate::tools::{self, Executor};
use crate::util::base64_encode;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{mpsc, Arc};

pub const SERVER_NAME: &str = "nf-exec-android";
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
const SUPPORTED_VERSIONS: [&str; 2] = ["2025-11-25", "2025-06-18"];

pub struct Server {
    tools: Vec<ToolDef>,
    index: HashMap<String, usize>,
    exec: Arc<Executor>,
}

impl Server {
    pub fn new(exec: Arc<Executor>) -> Self {
        let tools = spec::tool_defs();
        let index = tools
            .iter()
            .enumerate()
            .map(|(i, t)| (t.name.clone(), i))
            .collect();
        Server { tools, index, exec }
    }

    /// Handle one line of input. Returns the line to write back, if any.
    pub fn handle_line(&self, line: &str) -> Option<String> {
        let line = line.trim();
        if line.is_empty() {
            return None;
        }
        let msg: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                return Some(error_response(
                    Value::Null,
                    -32700,
                    &format!("parse error: {e}"),
                ));
            }
        };
        if msg.is_array() {
            return Some(error_response(
                Value::Null,
                -32600,
                "batch requests are not supported",
            ));
        }
        let method = msg.get("method").and_then(|m| m.as_str());
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        // no method: a response from the client to a request we never send, ignored
        let method = method?;
        let id = match id {
            Some(id) if !id.is_null() => id,
            // Notification: never answered.
            _ => return None,
        };
        let result = match method {
            "initialize" => Ok(self.initialize(&params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(self.tools_list()),
            "tools/call" => self.tools_call(&params),
            "resources/list" => Ok(json!({"resources": []})),
            "resources/templates/list" => Ok(json!({"resourceTemplates": []})),
            "prompts/list" => Ok(json!({"prompts": []})),
            _ => Err((-32601, format!("method not found: {method}"))),
        };
        Some(match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}).to_string(),
            Err((code, m)) => error_response(id, code, &m),
        })
    }

    fn initialize(&self, params: &Value) -> Value {
        let requested = params
            .get("protocolVersion")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let version = if SUPPORTED_VERSIONS.contains(&requested) {
            requested
        } else {
            SUPPORTED_VERSIONS[1]
        };
        json!({
            "protocolVersion": version,
            "capabilities": {"tools": {"listChanged": false}},
            "serverInfo": {
                "name": SERVER_NAME,
                "title": "NightFoll Android executor",
                "version": SERVER_VERSION,
            },
            "instructions": "Executes actions on an Android phone through ADB. Tool results are JSON with ok, summary and tool-specific fields. Errors use error.code in not_found, ambiguous, permission_denied, unsupported, timeout, failed."
        })
    }

    pub fn tools_list(&self) -> Value {
        json!({"tools": self.tools.iter().map(|t| t.to_mcp()).collect::<Vec<_>>()})
    }

    fn tools_call(&self, params: &Value) -> Result<Value, (i64, String)> {
        let name = params
            .get("name")
            .and_then(|n| n.as_str())
            .ok_or((-32602, "missing tool name".to_string()))?;
        let idx = *self
            .index
            .get(name)
            .ok_or((-32602, format!("unknown tool: {name}")))?;
        let def = &self.tools[idx];
        let args = params.get("arguments").cloned().unwrap_or(Value::Null);
        let started = std::time::Instant::now();
        let outcome = match schema::validate(&args, &def.input_schema) {
            Err(m) => Err(ToolError::failed(format!(
                "invalid arguments for {name}: {m}"
            ))),
            Ok(mut norm) => {
                crate::secure::apply_meta(params, &mut norm);
                let dry = tools::dry_run();
                let res = if dry && !tools::is_read_only(name) {
                    Ok(Out::new(format!("Dry run: would run {name}."))
                        .with("tool", name)
                        .with("arguments", Value::Object(norm)))
                } else {
                    self.run_with_timeout(name, norm)
                };
                // spec 0.2.0: every result of a dry-run executor says so
                match res {
                    Ok(o) if dry => Ok(o.with("dry_run", true)),
                    Err(e) if dry => Err(e.with("dry_run", true)),
                    other => other,
                }
            }
        };
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        Ok(render(outcome, elapsed_ms))
    }

    fn run_with_timeout(&self, name: &str, args: serde_json::Map<String, Value>) -> ToolResult {
        let exec = Arc::clone(&self.exec);
        let owned = name.to_string();
        let budget = tools::timeout_for(name);
        let (tx, rx) = mpsc::channel();
        let spawn = std::thread::Builder::new()
            .name(format!("tool-{name}"))
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    exec.call(&owned, &args)
                }));
                let r = r.unwrap_or_else(|p| {
                    let msg = p
                        .downcast_ref::<&str>()
                        .map(|s| s.to_string())
                        .or_else(|| p.downcast_ref::<String>().cloned())
                        .unwrap_or_else(|| "panic".into());
                    Err(ToolError::failed(format!("internal error: {msg}")))
                });
                let _ = tx.send(r);
            });
        if let Err(e) = spawn {
            return Err(ToolError::failed(format!("cannot start worker: {e}")));
        }
        match rx.recv_timeout(budget) {
            Ok(r) => r,
            Err(_) => {
                // never leave a finger pressed on the glass behind a timed-out call
                self.exec.on_timeout();
                let mut e = ToolError::timeout(format!(
                    "{name} did not finish within {} s",
                    budget.as_secs()
                ));
                // input may have reached the phone: say uncertain, and the epoch moves on
                if let Some(o) = self.exec.timeout_outcome(name) {
                    e = e.with("outcome", o);
                }
                Err(e)
            }
        }
    }
}

/// Convert a tool outcome into an MCP `CallToolResult`.
pub fn render(outcome: ToolResult, elapsed_ms: f64) -> Value {
    match outcome {
        Ok(out) => {
            let mut structured = out.to_value();
            structured["elapsed_ms"] = json!((elapsed_ms * 10.0).round() / 10.0);
            let mut content = vec![json!({"type": "text", "text": structured.to_string()})];
            if let Some(png) = &out.image_png {
                content.push(json!({
                    "type": "image",
                    "data": base64_encode(png),
                    "mimeType": "image/png",
                }));
            }
            json!({"content": content, "structuredContent": structured, "isError": false})
        }
        Err(e) => {
            let mut structured = e.to_value();
            structured["elapsed_ms"] = json!((elapsed_ms * 10.0).round() / 10.0);
            json!({
                "content": [{"type": "text", "text": structured.to_string()}],
                "structuredContent": structured,
                "isError": true,
            })
        }
    }
}

fn error_response(id: Value, code: i64, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adb::MockAdb;

    fn server() -> Server {
        let adb = MockAdb::new()
            .on(
                "wm size",
                "Physical size: 1080x2400\nPhysical density: 420\n",
            )
            .on("input tap", "");
        Server::new(Arc::new(Executor::new(Arc::new(adb))))
    }

    fn call(s: &Server, line: &str) -> Value {
        serde_json::from_str(&s.handle_line(line).expect("response")).unwrap()
    }

    #[test]
    fn initialize_negotiates_version() {
        let s = server();
        let r = call(
            &s,
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#,
        );
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(r["result"]["serverInfo"]["name"], "nf-exec-android");
        assert!(r["result"]["capabilities"]["tools"].is_object());
        let r = call(
            &s,
            r#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}"#,
        );
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
    }

    #[test]
    fn notifications_get_no_response() {
        let s = server();
        assert!(s
            .handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
            .is_none());
        assert!(s.handle_line("").is_none());
    }

    #[test]
    fn tools_list_is_the_android_slice_of_the_spec() {
        let s = server();
        let r = call(&s, r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#);
        let tools = r["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 19);
        let spec = spec::spec();
        for m in tools {
            let t = spec["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["name"] == m["name"])
                .unwrap();
            assert_eq!(m["inputSchema"], t["input_schema"]);
            assert_eq!(m["annotations"]["risk"], t["risk"]);
        }
    }

    #[test]
    fn tools_call_validates_arguments() {
        let s = server();
        let r = call(
            &s,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"ui_click","arguments":{"x":10,"y":20}}}"#,
        );
        assert_eq!(r["result"]["isError"], false, "{r}");
        assert_eq!(r["result"]["structuredContent"]["x"], 10);
        for (name, args) in [
            ("ui_swipe", r#"{"direction":"sideways"}"#),
            ("ui_swipe", r#"{}"#),
            ("ui_swipe", r#"{"direction":"up","distance":3}"#),
            ("ui_click", r#"{"x":1,"y":2,"hold_ms":99999}"#),
            ("device_nav", r#"{"target":"nowhere"}"#),
            ("ui_move", r#"{"x":1,"y":2}"#),
        ] {
            let line = format!(
                r#"{{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{{"name":"{name}","arguments":{args}}}}}"#
            );
            let v = call(&s, &line);
            let bad = v.get("error").is_some() || v["result"]["isError"] == true;
            assert!(bad, "{name} {args}: {v}");
        }
    }

    #[test]
    fn unknown_method_and_tool_are_errors() {
        let s = server();
        assert_eq!(
            call(&s, r#"{"jsonrpc":"2.0","id":6,"method":"nope"}"#)["error"]["code"],
            -32601
        );
        assert_eq!(
            call(
                &s,
                r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"audio_set_volume","arguments":{"percent":5}}}"#
            )["error"]["code"],
            -32602
        );
        assert_eq!(call(&s, "not json")["error"]["code"], -32700);
    }

    #[test]
    fn ping_and_string_ids() {
        let s = server();
        let r = call(&s, r#"{"jsonrpc":"2.0","id":"abc","method":"ping"}"#);
        assert_eq!(r["id"], "abc");
        assert_eq!(r["result"], json!({}));
    }
}
