//! nf-exec-android: MCP server over stdio that drives an Android phone through ADB.
//!
//!   nf-exec-android                    serve MCP on stdin/stdout (the default device)
//!   nf-exec-android --device SERIAL    pick a device (`adb devices`; wireless is host:port)
//!   nf-exec-android --mock             serve a fake feed phone, no adb needed
//!   nf-exec-android --list             print the tool names
//!   nf-exec-android --call TOOL [JSON] run one tool and print the result

use nf_exec_android::adb::{Adb, RealAdb};
use nf_exec_android::mcp::{Server, SERVER_VERSION};
use nf_exec_android::mock_phone::FakePhone;
use nf_exec_android::tools::Executor;
use std::io::{BufRead, Write};
use std::sync::Arc;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut serial: Option<String> = std::env::var("NF_ANDROID_SERIAL")
        .ok()
        .filter(|s| !s.is_empty());
    let mut mock = false;
    while let Some(i) = args.iter().position(|a| a == "--device" || a == "--mock") {
        if args[i] == "--mock" {
            mock = true;
            args.remove(i);
        } else {
            args.remove(i);
            if i < args.len() {
                serial = Some(args.remove(i));
            }
        }
    }
    let adb: Arc<dyn Adb> = if mock {
        Arc::new(FakePhone::new())
    } else {
        Arc::new(RealAdb::new(serial))
    };
    let server = Server::new(Arc::new(Executor::new(adb)));
    match args.first().map(|s| s.as_str()) {
        Some("--version") => println!("nf-exec-android {SERVER_VERSION}"),
        Some("--list") => {
            for t in nf_exec_android::spec::tool_defs() {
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
            if let Some(resp) = server.handle_line(&line) {
                let v: serde_json::Value = serde_json::from_str(&resp).unwrap_or_default();
                let r = v.get("result").cloned().unwrap_or(v);
                println!(
                    "{}",
                    serde_json::to_string_pretty(&r["structuredContent"]).unwrap_or_default()
                );
            }
        }
        Some("--help") | Some("-h") => {
            println!("nf-exec-android: NightFoll Android executor (MCP over stdio, ADB)\n  no arguments        serve MCP on stdin/stdout\n  --device SERIAL     use this device\n  --mock              fake feed phone, no adb\n  --list              print tool names\n  --call TOOL [JSON]  run one tool and print the result\n  --version");
        }
        _ => serve(&server),
    }
}

fn serve(server: &Server) {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let log = std::env::var_os("NF_EXEC_LOG").is_some();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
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
