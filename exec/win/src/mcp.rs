//! MCP server over stdio: JSON-RPC 2.0, one message per line.
//! Implements initialize, ping, tools/list and tools/call (spec 2025-06-18).

use crate::result::{Out, ToolError, ToolResult};
use crate::schema;
use crate::spec::{self, ToolDef};
use crate::util::base64_encode;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::mpsc;
use std::time::Duration;

pub const SERVER_NAME: &str = "nf-exec-win";
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
const SUPPORTED_VERSIONS: [&str; 2] = ["2025-11-25", "2025-06-18"];

type Handler = fn(&str, &Map<String, Value>) -> ToolResult;

pub struct Server {
    tools: Vec<ToolDef>,
    index: HashMap<String, usize>,
    handler: Handler,
}

impl Server {
    pub fn new() -> Self {
        Self::with_handler(crate::tools::dispatch)
    }

    pub fn with_handler(handler: Handler) -> Self {
        let tools = spec::tool_defs();
        let index = tools
            .iter()
            .enumerate()
            .map(|(i, t)| (t.name.clone(), i))
            .collect();
        Server {
            tools,
            index,
            handler,
        }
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
                return Some(error_response(Value::Null, -32700, &format!("parse error: {e}")));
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
        let method = match method {
            Some(m) => m,
            // A response from the client to a request we never send: ignore.
            None => return None,
        };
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
                "title": "NightFoll Windows executor",
                "version": SERVER_VERSION,
            },
            "instructions": "Executes desktop actions on Windows. Tool results are JSON with ok, summary and tool-specific fields. Errors use error.code in not_found, ambiguous, permission_denied, unsupported, timeout, failed."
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
            Err(m) => Err(ToolError::failed(format!("invalid arguments for {name}: {m}"))),
            Ok(mut norm) => {
                crate::secure::apply_meta(params, &mut norm);
                let dry = crate::tools::dry_run();
                let res = if dry && !crate::tools::is_read_only(name) {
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

    fn run_with_timeout(&self, name: &str, args: Map<String, Value>) -> ToolResult {
        let handler = self.handler;
        let owned = name.to_string();
        let budget = crate::tools::timeout_for(name);
        let (tx, rx) = mpsc::channel();
        let spawn = std::thread::Builder::new()
            .name(format!("tool-{name}"))
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                crate::tools::thread_init();
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    handler(&owned, &args)
                }));
                crate::tools::thread_exit();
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
                // never leave a key or mouse button pressed behind a timed-out call
                crate::tools::on_timeout();
                Err(ToolError::timeout(format!(
                    "{name} did not finish within {} s",
                    budget.as_secs()
                )))
            }
        }
    }
}

impl Default for Server {
    fn default() -> Self {
        Self::new()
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

pub fn budget(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

#[allow(dead_code)]
fn _assert_out_used(_: Out) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn echo(name: &str, args: &Map<String, Value>) -> ToolResult {
        Ok(Out::new(format!("ran {name}")).with("args", Value::Object(args.clone())))
    }

    fn server() -> Server {
        Server::with_handler(echo)
    }

    fn call(s: &Server, line: &str) -> Value {
        serde_json::from_str(&s.handle_line(line).expect("response")).unwrap()
    }

    #[test]
    fn initialize_negotiates_version() {
        let s = server();
        let r = call(&s, r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#);
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(r["result"]["serverInfo"]["name"], "nf-exec-win");
        assert!(r["result"]["capabilities"]["tools"].is_object());
        let r = call(&s, r#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}"#);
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
    fn the_cursor_caption_is_ignored_here_and_changes_nothing() {
        // The Mac overlay draws a caption under the agent cursor; Windows has no agent cursor, so a
        // caption in `_meta` or as a notification must be harmless and leave the result as it was.
        let s = server();
        assert!(s
            .handle_line(r#"{"jsonrpc":"2.0","method":"notifications/nightfoll/caption","params":{"text":"Which tab?"}}"#)
            .is_none());
        let plain = call(&s, r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"screen_capture","arguments":{}}}"#);
        let with = call(&s, r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"screen_capture","arguments":{},"_meta":{"nightfoll/caption":"Looking"}}}"#);
        assert_eq!(plain["result"]["isError"], with["result"]["isError"]);
        assert_eq!(plain["result"]["structuredContent"]["summary"], with["result"]["structuredContent"]["summary"]);
        assert_eq!(
            plain["result"]["structuredContent"]["args"],
            with["result"]["structuredContent"]["args"]
        );
    }

    #[test]
    fn tools_list_matches_spec_file_exactly() {
        let s = server();
        let r = call(&s, r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#);
        let tools = r["result"]["tools"].as_array().unwrap();
        let spec = spec::spec();
        // the macOS-only tools are not served here
        let spec_tools: Vec<&serde_json::Value> = spec["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["platforms"].as_array().is_none_or(|p| p.iter().any(|x| x == "windows")))
            .collect();
        assert_eq!(tools.len(), spec_tools.len());
        for (m, t) in tools.iter().zip(spec_tools) {
            assert_eq!(m["name"], t["name"]);
            assert_eq!(m["description"], t["description"]);
            assert_eq!(m["inputSchema"], t["input_schema"]);
            assert_eq!(m["annotations"]["risk"], t["risk"]);
            assert_eq!(m["annotations"]["platforms"], t["platforms"]);
            assert_eq!(m["annotations"]["idempotent"], t["idempotent"]);
        }
    }

    #[test]
    fn tools_call_validates_and_applies_defaults() {
        let s = server();
        let r = call(&s, r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"screen_capture","arguments":{}}}"#);
        assert_eq!(r["result"]["isError"], false);
        assert_eq!(r["result"]["structuredContent"]["args"]["target"], "window");
        assert_eq!(r["result"]["structuredContent"]["args"]["max_side"], 1280);
        let r = call(&s, r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"audio_set_volume","arguments":{"percent":150}}}"#);
        assert_eq!(r["result"]["isError"], true);
        assert_eq!(r["result"]["structuredContent"]["error"]["code"], "failed");
    }

    #[test]
    fn settings_open_pane_defaults_to_general() {
        let s = server();
        let r = call(&s, r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"settings_open","arguments":{}}}"#);
        assert_eq!(r["result"]["isError"], false);
        assert_eq!(r["result"]["structuredContent"]["args"]["pane"], "general");
    }

    #[test]
    fn new_getters_and_relative_tab_arguments_validate() {
        let s = server();
        for name in ["display_get_brightness", "display_get_dark_mode", "system_get_toggle"] {
            let line = format!(r#"{{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{{"name":"{name}","arguments":{{}}}}}}"#);
            assert_eq!(call(&s, &line)["result"]["isError"], false, "{name}");
        }
        let r = call(&s, r#"{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"system_get_toggle","arguments":{"feature":"lasers"}}}"#);
        assert_eq!(r["result"]["isError"], true);
        let r = call(&s, r#"{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"browser_tab_switch","arguments":{"relative":"next"}}}"#);
        assert_eq!(r["result"]["structuredContent"]["args"]["relative"], "next");
        let r = call(&s, r#"{"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"browser_tab_switch","arguments":{"relative":"sideways"}}}"#);
        assert_eq!(r["result"]["isError"], true);
    }

    #[test]
    fn input_tools_validate_modifiers_paths_and_hold_limits() {
        let s = server();
        let run = |name: &str, args: &str| {
            let line = format!(r#"{{"jsonrpc":"2.0","id":20,"method":"tools/call","params":{{"name":"{name}","arguments":{args}}}}}"#);
            call(&s, &line)["result"].clone()
        };
        let r = run("ui_drag", r#"{"from_x":1,"from_y":2,"to_x":30,"to_y":40,"path":[{"x":5,"y":5}],"modifiers":["CTRL"],"hold_ms":300}"#);
        assert_eq!(r["isError"], false);
        let a = &r["structuredContent"]["args"];
        assert_eq!(a["duration_ms"], 400, "default applied");
        assert_eq!(a["button"], "left");
        assert_eq!(a["modifiers"][0], "ctrl");
        assert_eq!(a["path"][0]["x"].as_f64(), Some(5.0));
        for (name, args) in [
            ("ui_drag", r#"{"hold_ms":10001}"#),
            ("ui_drag", r#"{"duration_ms":-5}"#),
            ("ui_drag", r#"{"path":[{"x":1}]}"#),
            ("ui_drag", r#"{"x":1,"y":2}"#),
            ("ui_click", r#"{"x":1,"y":2,"modifiers":["hyper"]}"#),
            ("ui_move", r#"{"x":1,"y":2,"hold_ms":99999}"#),
            ("ui_key", r#"{"chord":"a","hold_ms":20000}"#),
        ] {
            assert_eq!(run(name, args)["isError"], true, "{name} {args}");
        }
        assert_eq!(run("ui_scroll", r#"{"dy":3,"x":10,"y":20}"#)["isError"], false);
        assert_eq!(run("ui_move", r#"{"ref":"e3","hold_ms":800}"#)["isError"], false);
    }

    #[test]
    fn unknown_method_and_tool_are_errors() {
        let s = server();
        let r = call(&s, r#"{"jsonrpc":"2.0","id":6,"method":"nope"}"#);
        assert_eq!(r["error"]["code"], -32601);
        let r = call(&s, r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"nope","arguments":{}}}"#);
        assert_eq!(r["error"]["code"], -32602);
        let r = call(&s, "not json");
        assert_eq!(r["error"]["code"], -32700);
    }

    #[test]
    fn ping_and_string_ids() {
        let s = server();
        let r = call(&s, r#"{"jsonrpc":"2.0","id":"abc","method":"ping"}"#);
        assert_eq!(r["id"], "abc");
        assert_eq!(r["result"], json!({}));
    }
}
