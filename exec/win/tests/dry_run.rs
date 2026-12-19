//! Dry-run mode: state-changing tools are answered without running, read-only
//! tools run, and every result carries `dry_run: true` (spec 0.2.0). This file
//! holds a single test because it sets a process-wide environment variable.

use nf_exec_win::mcp::Server;
use nf_exec_win::result::{Out, ToolResult};
use serde_json::{json, Map, Value};

fn handler(name: &str, _args: &Map<String, Value>) -> ToolResult {
    Ok(Out::new(format!("really ran {name}")))
}

fn call(s: &Server, name: &str, args: Value) -> Value {
    let req = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let resp: Value = serde_json::from_str(&s.handle_line(&req.to_string()).unwrap()).unwrap();
    resp["result"]["structuredContent"].clone()
}

#[test]
fn dry_run_flags_every_result_and_skips_state_changes() {
    let s = Server::with_handler(handler);
    let live = call(&s, "audio_set_volume", json!({"percent": 10}));
    assert_eq!(live["summary"], "really ran audio_set_volume");
    assert!(live.get("dry_run").is_none());

    std::env::set_var("NF_EXEC_DRY_RUN", "1");
    let change = call(&s, "audio_set_volume", json!({"percent": 10}));
    assert_eq!(change["ok"], true);
    assert_eq!(change["dry_run"], true);
    assert!(change["summary"].as_str().unwrap().starts_with("Dry run"));
    assert_eq!(change["arguments"]["percent"], 10);

    let read = call(&s, "display_get_dark_mode", json!({}));
    assert_eq!(read["summary"], "really ran display_get_dark_mode");
    assert_eq!(read["dry_run"], true);

    for (name, args) in [
        ("ui_move", json!({"x": 5, "y": 5, "hold_ms": 500})),
        ("ui_drag", json!({"from_x": 1, "from_y": 1, "to_x": 9, "to_y": 9})),
        ("ui_click", json!({"x": 5, "y": 5, "modifiers": ["cmd"], "hold_ms": 200})),
        ("ui_key", json!({"chord": "space", "hold_ms": 1000})),
    ] {
        let r = call(&s, name, args);
        assert_eq!(r["dry_run"], true, "{name}");
        assert!(r["summary"].as_str().unwrap().starts_with("Dry run"), "{name}");
    }

    let bad = call(&s, "audio_set_volume", json!({"percent": 500}));
    assert_eq!(bad["ok"], false);
    std::env::remove_var("NF_EXEC_DRY_RUN");
}
