use nf_core_types::ToolCall;
use serde_json::Value;

fn s<'a>(c: &'a ToolCall, k: &str) -> Option<&'a str> {
    c.arguments.get(k).and_then(Value::as_str)
}

fn i(c: &ToolCall, k: &str) -> Option<i64> {
    c.arguments.get(k).and_then(Value::as_i64)
}

fn n(c: &ToolCall, k: &str) -> Option<f64> {
    c.arguments.get(k).and_then(Value::as_f64)
}

/// "e12" for an element ref, "300,200" for a point, "the pointer" when neither is given.
fn target(c: &ToolCall, r: &str, x: &str, y: &str) -> String {
    if let Some(e) = s(c, r) {
        return e.to_string();
    }
    match (n(c, x), n(c, y)) {
        (Some(px), Some(py)) => format!("{},{}", px.round() as i64, py.round() as i64),
        _ => "the pointer".to_string(),
    }
}

/// " with cmd+shift" for a call with modifiers, otherwise empty.
fn mods(c: &ToolCall) -> String {
    let m: Vec<&str> = c
        .arguments
        .get("modifiers")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if m.is_empty() {
        String::new()
    } else {
        format!(" with {}", m.join("+"))
    }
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
        "ui_key" => match i(c, "hold_ms") {
            Some(ms) if ms > 0 => {
                format!("Hold {} for {} ms", s(c, "chord").unwrap_or("a key"), ms)
            }
            _ => format!("Press {}", s(c, "chord").unwrap_or("a key")),
        },
        "ui_move" => format!("Move the pointer to {}", target(c, "ref", "x", "y")),
        "ui_drag" => format!(
            "Drag from {} to {}",
            target(c, "from_ref", "from_x", "from_y"),
            target(c, "to_ref", "to_x", "to_y")
        ),
        "ui_click" => {
            let mods = mods(c);
            let long = i(c, "hold_ms")
                .filter(|m| *m > 0)
                .map_or(String::new(), |m| format!(" and hold {m} ms"));
            format!("Click {}{}{}", target(c, "ref", "x", "y"), mods, long)
        }
        "file_open" => format!("Open {}", s(c, "path").unwrap_or("a file")),
        "audio_change_volume" => match i(c, "delta") {
            Some(d) if d < 0 => format!("Lower the volume by {}", -d),
            Some(d) => format!("Raise the volume by {d}"),
            None => "Change the volume".into(),
        },
        "audio_set_volume" => format!("Set the volume to {}", i(c, "percent").unwrap_or(0)),
        "app_open" => format!("Open {}", s(c, "app").unwrap_or("an app")),
        "menu_select" => {
            let path: Vec<&str> = c
                .arguments
                .get("path")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            match path.len() {
                0 => "Choose a menu item".into(),
                1 => format!("Open the {} menu", path[0]),
                _ => format!("Choose {}", path.join(" > ")),
            }
        }
        "menubar_click" => format!(
            "Click {} in the menu bar",
            s(c, "item").unwrap_or("a status item").replace('_', " ")
        ),
        "control_center" => match (s(c, "action"), s(c, "item")) {
            (Some("open"), _) => "Open Control Center".into(),
            (Some("close"), _) => "Close Control Center".into(),
            (Some("toggle"), Some(t)) => {
                let t = t.replace('_', " ");
                match c.arguments.get("enabled").and_then(Value::as_bool) {
                    Some(true) => format!("Turn on {t} in Control Center"),
                    Some(false) => format!("Turn off {t} in Control Center"),
                    None => format!("Flip {t} in Control Center"),
                }
            }
            _ => "Look at Control Center".into(),
        },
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
    fn describes_menu_and_control_center_calls() {
        let d = |n: &str, a: Value| describe_call(&ToolCall::new(n, a));
        assert_eq!(
            d("menu_select", json!({"path": ["File"]})),
            "Open the File menu"
        );
        assert_eq!(
            d("menu_select", json!({"path": ["File", "Export as PDF"]})),
            "Choose File > Export as PDF"
        );
        assert_eq!(
            d("menubar_click", json!({"item": "control_center"})),
            "Click control center in the menu bar"
        );
        assert_eq!(
            d(
                "control_center",
                json!({"action": "toggle", "item": "airdrop", "enabled": false})
            ),
            "Turn off airdrop in Control Center"
        );
        assert_eq!(
            d("control_center", json!({"action": "open"})),
            "Open Control Center"
        );
    }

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
        assert_eq!(
            describe_call(&ToolCall::new(
                "ui_drag",
                json!({"from_ref": "e1", "to_x": 300.4, "to_y": 20, "from_x": 1, "from_y": 2})
            )),
            "Drag from e1 to 300,20"
        );
        assert_eq!(
            describe_call(&ToolCall::new(
                "ui_click",
                json!({"x": 5, "y": 6, "modifiers": ["cmd", "shift"], "hold_ms": 700})
            )),
            "Click 5,6 with cmd+shift and hold 700 ms"
        );
        assert_eq!(
            describe_call(&ToolCall::new("ui_move", json!({"ref": "e4"}))),
            "Move the pointer to e4"
        );
        assert_eq!(
            describe_call(&ToolCall::new(
                "ui_key",
                json!({"chord": "space", "hold_ms": 2000})
            )),
            "Hold space for 2000 ms"
        );
    }
}
