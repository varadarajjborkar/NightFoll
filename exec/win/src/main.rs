//! nf-exec-win: MCP server over stdio. Also offers a one-shot CLI for
//! diagnostics: `nf-exec-win --call <tool> '<json args>'`.

use nf_exec_win::mcp::{render, Server, SERVER_VERSION};
use std::io::{BufRead, Write};

fn main() {
    nf_exec_win::tools::process_init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(|s| s.as_str()) {
        Some("--version") => {
            println!("nf-exec-win {SERVER_VERSION}");
        }
        Some("--list") => {
            for t in nf_exec_win::spec::tool_defs() {
                println!("{}", t.name);
            }
        }
        Some("--call") => {
            let name = args.get(1).cloned().unwrap_or_default();
            let json = args.get(2).cloned().unwrap_or_else(|| "{}".into());
            let line = serde_json::json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": name, "arguments": serde_json::from_str::<serde_json::Value>(&json).unwrap_or_default()}
            })
            .to_string();
            let server = Server::new();
            if let Some(resp) = server.handle_line(&line) {
                let v: serde_json::Value = serde_json::from_str(&resp).unwrap_or_default();
                let r = v.get("result").cloned().unwrap_or(v);
                println!("{}", serde_json::to_string_pretty(&r["structuredContent"]).unwrap_or_default());
            }
        }
        Some("--help") | Some("-h") => {
            println!("nf-exec-win: NightFoll Windows executor (MCP over stdio)\n  no arguments        serve MCP on stdin/stdout\n  --list              print tool names\n  --call TOOL [JSON]  run one tool and print the result\n  --version");
        }
        _ => serve(),
    }
    let _ = render; // keep the public API exercised by the binary
}

fn serve() {
    let server = Server::new();
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let log = std::env::var_os("NF_EXEC_LOG").is_some();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        if log {
            eprintln!("<- {}", line.chars().take(300).collect::<String>());
        }
        if let Some(resp) = server.handle_line(&line) {
            if log {
                eprintln!("-> {}", resp.chars().take(300).collect::<String>());
            }
            if writeln!(out, "{resp}").is_err() || out.flush().is_err() {
                break;
            }
        }
    }
}
