use crate::client::RawToolCall;
use serde_json::{Map, Value};

const OPEN: &str = "<tool_call>";
const CLOSE: &str = "</tool_call>";

/// Recover tool calls that a server left inside the message text instead of
/// parsing them into `tool_calls`, for example when it runs without a tool
/// parser.
///
/// Two formats are understood:
///
/// * Hermes / Qwen3: `<tool_call>{"name": "x", "arguments": {...}}</tool_call>`
/// * Qwen3.5 / Qwen3-Coder XML:
///   `<tool_call><function=x><parameter=k>v</parameter></function></tool_call>`
///
/// `param_type(tool, param)` should return the JSON Schema type of a
/// parameter (`"integer"`, `"number"`, `"boolean"`, `"string"`) so XML values,
/// which are plain text, get the right JSON type. Unknown parameters stay
/// strings. Returns the calls and the remaining text with the markup (and any
/// `<think>` block) removed.
pub fn parse_inline_tool_calls(
    text: &str,
    param_type: &dyn Fn(&str, &str) -> Option<String>,
) -> (Vec<RawToolCall>, String) {
    let text = strip_think(text);
    let mut calls = Vec::new();
    let mut rest = String::new();
    let mut cursor = 0;
    while let Some(rel) = text[cursor..].find(OPEN) {
        let start = cursor + rel;
        rest.push_str(&text[cursor..start]);
        let body_start = start + OPEN.len();
        let (body, next) = match text[body_start..].find(CLOSE) {
            Some(e) => (
                &text[body_start..body_start + e],
                body_start + e + CLOSE.len(),
            ),
            None => (&text[body_start..], text.len()),
        };
        if let Some(c) = parse_block(body.trim(), param_type) {
            calls.push(c);
        }
        cursor = next;
    }
    rest.push_str(&text[cursor..]);
    (calls, rest.trim().to_string())
}

fn strip_think(text: &str) -> String {
    let mut out = String::new();
    let mut cur = text;
    while let Some(s) = cur.find("<think>") {
        out.push_str(&cur[..s]);
        match cur[s..].find("</think>") {
            Some(e) => cur = &cur[s + e + "</think>".len()..],
            None => return out,
        }
    }
    out.push_str(cur);
    // A bare closing tag means the opening was in the prompt.
    match out.find("</think>") {
        Some(e) => out[e + "</think>".len()..].to_string(),
        None => out,
    }
}

fn parse_block(
    body: &str,
    param_type: &dyn Fn(&str, &str) -> Option<String>,
) -> Option<RawToolCall> {
    if body.starts_with('{') {
        let v: Value = serde_json::from_str(body).ok()?;
        let name = v.get("name")?.as_str()?.to_string();
        let args = v
            .get("arguments")
            .or_else(|| v.get("parameters"))
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()));
        let arguments = match args {
            Value::String(s) => s,
            other => other.to_string(),
        };
        return Some(RawToolCall {
            id: String::new(),
            name,
            arguments,
        });
    }
    let f = body.find("<function=")?;
    let after = &body[f + "<function=".len()..];
    let name_end = after.find('>')?;
    let name = after[..name_end].trim().to_string();
    let inner = &after[name_end + 1..];
    let inner = inner.split("</function>").next().unwrap_or(inner);
    let mut args = Map::new();
    let mut cur = inner;
    while let Some(p) = cur.find("<parameter=") {
        let a = &cur[p + "<parameter=".len()..];
        let k_end = a.find('>')?;
        let key = a[..k_end].trim().to_string();
        let v_rest = &a[k_end + 1..];
        let (raw, next) = match v_rest.find("</parameter>") {
            Some(e) => (&v_rest[..e], &v_rest[e + "</parameter>".len()..]),
            None => (v_rest, ""),
        };
        let raw = raw.strip_prefix('\n').unwrap_or(raw);
        let raw = raw.strip_suffix('\n').unwrap_or(raw);
        args.insert(key.clone(), typed(raw, param_type(&name, &key).as_deref()));
        cur = next;
    }
    Some(RawToolCall {
        id: String::new(),
        name,
        arguments: Value::Object(args).to_string(),
    })
}

fn typed(raw: &str, ty: Option<&str>) -> Value {
    let t = raw.trim();
    match ty {
        Some("integer") => t
            .parse::<i64>()
            .map(Value::from)
            .unwrap_or_else(|_| Value::String(raw.to_string())),
        Some("number") => t
            .parse::<f64>()
            .ok()
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number)
            .unwrap_or_else(|| Value::String(raw.to_string())),
        Some("boolean") => match t {
            "true" | "True" => Value::Bool(true),
            "false" | "False" => Value::Bool(false),
            _ => Value::String(raw.to_string()),
        },
        _ => Value::String(raw.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn types(tool: &str, param: &str) -> Option<String> {
        match (tool, param) {
            ("audio_set_volume", "percent") => Some("integer".into()),
            ("audio_mute", "muted") => Some("boolean".into()),
            _ => None,
        }
    }

    #[test]
    fn parses_hermes_json_format() {
        let t = "Sure.\n<tool_call>\n{\"name\": \"audio_set_volume\", \"arguments\": {\"percent\": 30}}\n</tool_call>";
        let (calls, rest) = parse_inline_tool_calls(t, &types);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "audio_set_volume");
        assert_eq!(calls[0].arguments, "{\"percent\":30}");
        assert_eq!(rest, "Sure.");
    }

    #[test]
    fn parses_qwen_xml_format_with_types() {
        let t = "<tool_call>\n<function=audio_set_volume>\n<parameter=percent>\n30\n</parameter>\n</function>\n</tool_call>\n<tool_call>\n<function=audio_mute>\n<parameter=muted>\ntrue\n</parameter>\n</function>\n</tool_call>";
        let (calls, rest) = parse_inline_tool_calls(t, &types);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].arguments, "{\"percent\":30}");
        assert_eq!(calls[1].arguments, "{\"muted\":true}");
        assert!(rest.is_empty());
    }

    #[test]
    fn xml_unknown_param_stays_string() {
        let t = "<tool_call><function=app_open><parameter=app>1Password</parameter></function></tool_call>";
        let (calls, _) = parse_inline_tool_calls(t, &types);
        assert_eq!(calls[0].arguments, "{\"app\":\"1Password\"}");
    }

    #[test]
    fn strips_think_blocks_and_keeps_plain_text() {
        let (calls, rest) = parse_inline_tool_calls("<think>hmm</think>Which app?", &types);
        assert!(calls.is_empty());
        assert_eq!(rest, "Which app?");
        let (_, rest2) = parse_inline_tool_calls("reasoning</think>Done", &types);
        assert_eq!(rest2, "Done");
    }

    #[test]
    fn unterminated_block_and_garbage_are_tolerated() {
        let (calls, _) = parse_inline_tool_calls(
            "<tool_call>{\"name\":\"audio_mute\",\"arguments\":{\"muted\":true}}",
            &types,
        );
        assert_eq!(calls.len(), 1);
        let (calls, _) = parse_inline_tool_calls("<tool_call>{not json}</tool_call>", &types);
        assert!(calls.is_empty());
    }

    #[test]
    fn string_arguments_are_passed_through() {
        let t = "<tool_call>{\"name\":\"audio_mute\",\"arguments\":\"{\\\"muted\\\": true}\"}</tool_call>";
        let (calls, _) = parse_inline_tool_calls(t, &types);
        assert_eq!(calls[0].arguments, "{\"muted\": true}");
    }
}
