//! Secure-field guard (docs/design/safety-floor.md, rule 1), Android edition. Same contract as the
//! Windows executor: typing into a password field is refused unless the agent said out of band
//! (`params._meta["nightfoll/allow_secure"]`) that the request asked to enter a password.

use crate::result::ToolError;
use serde_json::{Map, Value};

pub const META_KEY: &str = "nightfoll/allow_secure";
/// Reserved key the MCP layer puts into validated arguments; schemas forbid extra arguments, so a
/// client cannot send it as an argument.
pub const ARG: &str = "__allow_secure";
pub const REASON: &str = "floor.secure_field";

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

pub fn allowed(a: &Map<String, Value>) -> bool {
    a.get(ARG).and_then(Value::as_bool).unwrap_or(false)
}

pub fn refusal() -> ToolError {
    ToolError::denied(format!("{REASON}: the focused field is a password field"))
        .with("reason_code", REASON)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn meta_flag_is_copied_and_cannot_be_forged() {
        let mut a = Map::new();
        apply_meta(&json!({"name": "ui_type"}), &mut a);
        assert!(!allowed(&a));
        apply_meta(&json!({"_meta": {META_KEY: true}}), &mut a);
        assert!(allowed(&a));
        let mut b = Map::new();
        b.insert(ARG.into(), json!(true));
        apply_meta(&json!({"_meta": {META_KEY: false}}), &mut b);
        assert!(!allowed(&b));
    }

    #[test]
    fn refusal_shape() {
        let r = refusal();
        assert_eq!(r.code, "permission_denied");
        assert!(r.message.starts_with("floor.secure_field:"));
    }
}
