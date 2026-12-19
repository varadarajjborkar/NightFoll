//! Safety floor, secure-field guard (docs/design/safety-floor.md, rule 1).
//!
//! Typing into a password field (UIA `IsPassword`) is refused unless the agent said, out of band,
//! that the user's request asked to enter a password. The agent sends that as MCP `_meta`
//! (`nightfoll/allow_secure`), never as a tool argument, so spec/tools.json is unchanged. The
//! typed text is never read, logged or put in a result here.
//!
//! This file is pure (no Win32 calls); the UIA read lives in `win/uia.rs`.

use crate::keys::{Chord, VK_SHIFT};
use crate::result::ToolError;
use crate::tools::Args;
use serde_json::{Map, Value};

/// `params._meta` key sent by the agent.
pub const META_KEY: &str = "nightfoll/allow_secure";
/// Reserved key the MCP layer puts into the (already validated) arguments. The tool schemas have
/// `additionalProperties: false`, so a client cannot send it as an argument.
pub const ARG: &str = "__allow_secure";
/// Reason code surfaced by the agent.
pub const REASON: &str = "floor.secure_field";

/// Copy the out-of-band flag of a `tools/call` into the validated arguments.
pub fn apply_meta(params: &Value, args: &mut Map<String, Value>) {
    args.remove(ARG);
    let allowed = params
        .get("_meta")
        .and_then(|m| m.get(META_KEY))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if allowed {
        args.insert(ARG.to_string(), Value::Bool(true));
    }
}

/// Whether typing into a secure field is allowed for this call.
pub fn allowed(a: &Args) -> bool {
    a.get(ARG).and_then(Value::as_bool).unwrap_or(false)
}

/// The refusal: `permission_denied`, message starting with the reason code.
pub fn refusal() -> ToolError {
    ToolError::denied(format!("{REASON}: the focused field is a password field"))
        .with("reason_code", REASON)
}

/// Whether this chord types a character (a letter, digit, punctuation or space, with at most
/// Shift held) rather than being a shortcut or a control key.
pub fn types_character(c: &Chord) -> bool {
    if c.mods.iter().any(|m| m.vk != VK_SHIFT) {
        return false;
    }
    matches!(c.key.vk,
        0x20 // space
        | 0x30..=0x39 // digits
        | 0x41..=0x5A // letters
        | 0xBA..=0xC0 // ; = , - . / `
        | 0xDB..=0xDF // [ \ ] '
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::parse_chord;
    use serde_json::json;

    #[test]
    fn meta_flag_is_copied_and_a_client_cannot_forge_it() {
        let mut a = Map::new();
        a.insert("text".into(), json!("x"));
        apply_meta(&json!({"name": "ui_type"}), &mut a);
        assert!(!allowed(&a));
        apply_meta(&json!({"_meta": {META_KEY: true}}), &mut a);
        assert!(allowed(&a));
        // a forged argument is removed when the meta says nothing
        let mut b = Map::new();
        b.insert(ARG.into(), json!(true));
        apply_meta(&json!({"_meta": {META_KEY: false}}), &mut b);
        assert!(!allowed(&b));
        apply_meta(&json!({"_meta": {"other": true}}), &mut b);
        assert!(!allowed(&b));
    }

    #[test]
    fn refusal_is_permission_denied_with_the_code_and_no_text() {
        let e = refusal();
        assert_eq!(e.code, "permission_denied");
        assert!(e.message.starts_with("floor.secure_field:"));
        assert_eq!(e.extra.get("reason_code"), Some(&json!(REASON)));
    }

    #[test]
    fn only_plain_character_chords_are_guarded() {
        for c in ["a", "7", "shift+a", "space", ";", "shift+1"] {
            assert!(types_character(&parse_chord(c).unwrap()), "{c}");
        }
        for c in ["ctrl+a", "ctrl+c", "enter", "tab", "esc", "left", "f5", "alt+x", "win+d", "ctrl+shift+t"] {
            assert!(!types_character(&parse_chord(c).unwrap()), "{c}");
        }
    }
}
