//! Mandatory read-back for writes: typing is done when the field shows the text.

use nf_core_types::ToolOutcome;
use serde_json::Value;

/// What the field showed after the write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Readback {
    /// The value contains the intended text.
    Held,
    /// The value was read and does not contain it.
    Missing,
    /// The field could not be read (a password field, no accessibility, a custom canvas).
    Unknown,
}

fn norm(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Pure comparison used by executors and tests: the value holds the text. A trailing newline in
/// the intended text (it submitted the field) is not part of what the field keeps.
pub fn holds(intended: &str, value: &str) -> bool {
    let want = norm(intended);
    !want.is_empty() && norm(value).contains(&want)
}

/// What the executor's answer to `ui_type` says. Executors report `value_holds_text`; one that
/// only reports `value_changed` says less (a change is not proof the text is all there).
pub fn of(outcome: &ToolOutcome) -> Readback {
    if let Some(b) = outcome
        .data
        .get("value_holds_text")
        .and_then(Value::as_bool)
    {
        return if b { Readback::Held } else { Readback::Missing };
    }
    if outcome.data.get("value_changed").and_then(Value::as_bool) == Some(false) {
        return Readback::Missing;
    }
    Readback::Unknown
}

/// The sentence for a write whose read-back failed.
pub fn missing_sentence(chars: usize) -> String {
    format!(
        "I typed {chars} characters, but the box does not show them, so I cannot say it went in."
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_value_must_hold_the_text() {
        assert!(holds("hello world", "Hello   world and more"));
        assert!(holds("hi\n", "hi"));
        assert!(!holds("hello world", "hello"));
        assert!(!holds("", "anything"));
    }

    #[test]
    fn the_executor_answer_is_read() {
        let mut o = ToolOutcome::success("Typed 5 characters.");
        assert_eq!(of(&o), Readback::Unknown);
        o.data.insert("value_holds_text".into(), json!(true));
        assert_eq!(of(&o), Readback::Held);
        o.data.insert("value_holds_text".into(), json!(false));
        assert_eq!(of(&o), Readback::Missing);
        let mut p = ToolOutcome::success("Typed 5 characters.");
        p.data.insert("value_changed".into(), json!(false));
        assert_eq!(of(&p), Readback::Missing);
    }
}
