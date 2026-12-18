use nf_core_types::ToolCall;
use serde_json::Value;

fn s<'a>(c: &'a ToolCall, k: &str) -> Option<&'a str> {
    c.arguments.get(k).and_then(Value::as_str)
}

fn i(c: &ToolCall, k: &str) -> Option<i64> {
    c.arguments.get(k).and_then(Value::as_i64)
}

/// A short plain-English description of a call, suitable for a spoken or
/// on-screen confirmation prompt ("Lock the screen").
pub fn describe_call(c: &ToolCall) -> String {
    match c.name.as_str() {
        "system_lock" => "Lock the screen".into(),
        "system_sleep" => "Put the computer to sleep".into(),
        "app_quit" => match (
            s(c, "app"),
            c.arguments.get("force").and_then(Value::as_bool),
        ) {
            (Some(a), Some(true)) => format!("Force quit {a}, unsaved work may be lost"),
            (Some(a), _) => format!("Quit {a}"),
            _ => "Quit an app".into(),
        },
        "ui_key" => format!("Press {}", s(c, "chord").unwrap_or("a key")),
        "audio_change_volume" => match i(c, "delta") {
            Some(d) if d < 0 => format!("Lower the volume by {}", -d),
            Some(d) => format!("Raise the volume by {d}"),
            None => "Change the volume".into(),
        },
        "audio_set_volume" => format!("Set the volume to {}", i(c, "percent").unwrap_or(0)),
        "app_open" => format!("Open {}", s(c, "app").unwrap_or("an app")),
        _ => {
            let words = c.name.replace('_', " ");
            match &c.arguments {
                Value::Object(m) if !m.is_empty() => format!("{words} {}", c.arguments),
                _ => words,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn describes_known_and_unknown_calls() {
        assert_eq!(
            describe_call(&ToolCall::new("system_lock", json!({}))),
            "Lock the screen"
        );
        assert_eq!(
            describe_call(&ToolCall::new(
                "app_quit",
                json!({"app": "Slack", "force": true})
            )),
            "Force quit Slack, unsaved work may be lost"
        );
        assert_eq!(
            describe_call(&ToolCall::new("audio_change_volume", json!({"delta": -20}))),
            "Lower the volume by 20"
        );
        assert_eq!(
            describe_call(&ToolCall::new("window_close", json!({}))),
            "window close"
        );
        assert!(describe_call(&ToolCall::new("file_open", json!({"path": "/a"}))).contains("/a"));
    }
}
