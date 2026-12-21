use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

/// A request to run one tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    /// Call id (assigned by the model host or generated locally).
    pub id: String,
    /// Tool name, for example `audio_change_volume`.
    pub name: String,
    /// Arguments object.
    pub arguments: Value,
}

impl ToolCall {
    /// Build a call with a fresh local id.
    pub fn new(name: impl Into<String>, arguments: Value) -> Self {
        Self {
            id: format!("call_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]),
            name: name.into(),
            arguments,
        }
    }

    /// Compact one-line form for logs and prompts, for example
    /// `audio_change_volume{"delta":-20}`.
    pub fn brief(&self) -> String {
        format!("{}{}", self.name, self.arguments)
    }
}

/// Fixed error codes from `spec/tools.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The target does not exist.
    NotFound,
    /// More than one target matched.
    Ambiguous,
    /// The OS refused the operation.
    PermissionDenied,
    /// The platform does not support the tool.
    Unsupported,
    /// The tool ran out of time.
    Timeout,
    /// Any other failure.
    Failed,
}

impl ErrorCode {
    /// Parse a spec error code, mapping unknown values to [`ErrorCode::Failed`].
    pub fn parse_lenient(s: &str) -> Self {
        match s {
            "not_found" => ErrorCode::NotFound,
            "ambiguous" => ErrorCode::Ambiguous,
            "permission_denied" => ErrorCode::PermissionDenied,
            "unsupported" => ErrorCode::Unsupported,
            "timeout" => ErrorCode::Timeout,
            _ => ErrorCode::Failed,
        }
    }
}

/// Error part of a failed outcome.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolError {
    /// Machine-readable code.
    pub code: ErrorCode,
    /// Human-readable message.
    pub message: String,
}

/// Result of running one tool: `ok`, a short `summary`, optional error and
/// tool-specific fields in `data`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolOutcome {
    /// Whether the tool succeeded.
    pub ok: bool,
    /// One short sentence.
    pub summary: String,
    /// Error details when `ok` is false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ToolError>,
    /// Tool-specific extra fields.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub data: Map<String, Value>,
}

impl ToolOutcome {
    /// A successful outcome.
    pub fn success(summary: impl Into<String>) -> Self {
        Self {
            ok: true,
            summary: summary.into(),
            error: None,
            data: Map::new(),
        }
    }

    /// A failed outcome.
    pub fn failure(code: ErrorCode, message: impl Into<String>) -> Self {
        let message = message.into();
        Self {
            ok: false,
            summary: message.clone(),
            error: Some(ToolError { code, message }),
            data: Map::new(),
        }
    }

    /// Parse the spec result shape from a JSON object. Unknown top-level keys
    /// are preserved in `data`.
    pub fn from_value(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let ok = obj.get("ok")?.as_bool()?;
        let summary = obj
            .get("summary")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let error = obj.get("error").and_then(|e| {
            let o = e.as_object()?;
            Some(ToolError {
                code: ErrorCode::parse_lenient(o.get("code").and_then(Value::as_str).unwrap_or("")),
                message: o
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            })
        });
        let data = obj
            .iter()
            .filter(|(k, _)| !matches!(k.as_str(), "ok" | "summary" | "error"))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        Some(Self {
            ok,
            summary,
            error,
            data,
        })
    }

    /// Whether the executor ran in dry-run mode (`dry_run: true` in the
    /// result, spec 0.2.0): it reported what it would do and changed nothing.
    pub fn dry_run(&self) -> bool {
        self.data
            .get("dry_run")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// The id of the observation this result is (`ui_tree`, `screen_capture`, spec 0.5.0).
    pub fn state_id(&self) -> Option<&str> {
        self.data.get("state_id").and_then(Value::as_str)
    }

    /// The `outcome.status` of a mutating result (spec 0.5.0): `dispatched`, `not_dispatched`,
    /// `refused`, `stale_state` or `uncertain`.
    pub fn outcome_status(&self) -> Option<&str> {
        self.data.get("outcome")?.get("status")?.as_str()
    }

    /// Why the executor refused the call as stale (`epoch`, `app_changed`, `screen_off`, ...),
    /// when it did: nothing was sent, and the agent must observe again.
    pub fn stale_reason(&self) -> Option<&str> {
        let o = self.data.get("outcome")?;
        (o.get("status")?.as_str()? == "stale_state")
            .then(|| o.get("reason").and_then(Value::as_str).unwrap_or("unknown"))
    }

    /// A stale refusal that observing again cannot fix: the screen is off or locked. The user
    /// has to wake or unlock the phone; a replan would only be refused again.
    pub fn needs_the_user(&self) -> bool {
        matches!(self.stale_reason(), Some("screen_off" | "keyguard"))
    }

    /// Input may have reached the device but the call did not end cleanly (`uncertain`): the
    /// effect is unknown, never assume nothing happened.
    pub fn is_uncertain(&self) -> bool {
        self.outcome_status() == Some("uncertain")
    }

    /// JSON form, as handed back to the planner in tool messages.
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("ok".into(), json!(self.ok));
        m.insert("summary".into(), json!(self.summary));
        if let Some(e) = &self.error {
            m.insert(
                "error".into(),
                serde_json::to_value(e).unwrap_or(Value::Null),
            );
        }
        for (k, v) in &self.data {
            m.insert(k.clone(), v.clone());
        }
        Value::Object(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_spec_shape_and_keeps_extra_fields() {
        let v = json!({"ok": true, "summary": "Volume 40", "volume": 40});
        let o = ToolOutcome::from_value(&v).unwrap();
        assert!(o.ok);
        assert_eq!(o.data["volume"], 40);
        assert_eq!(o.to_value(), v);
    }

    #[test]
    fn state_binding_facts_are_read_from_the_result() {
        let obs = ToolOutcome::from_value(&json!({"ok": true, "summary": "x", "state_id": "st-1"}))
            .unwrap();
        assert_eq!(obs.state_id(), Some("st-1"));
        assert_eq!(obs.stale_reason(), None);
        let stale = ToolOutcome::from_value(&json!({"ok": false, "summary": "x",
            "error": {"code": "failed", "message": "x"},
            "outcome": {"status": "stale_state", "reason": "epoch", "observe_again": true}}))
        .unwrap();
        assert_eq!(stale.stale_reason(), Some("epoch"));
        assert!(!stale.needs_the_user());
        let off = ToolOutcome::from_value(&json!({"ok": false, "summary": "x",
            "outcome": {"status": "stale_state", "reason": "screen_off"}}))
        .unwrap();
        assert!(off.needs_the_user());
        let unsure = ToolOutcome::from_value(&json!({"ok": false, "summary": "x",
            "outcome": {"status": "uncertain", "dispatched": null}}))
        .unwrap();
        assert!(unsure.is_uncertain());
        assert_eq!(unsure.stale_reason(), None);
    }

    #[test]
    fn dry_run_flag_is_optional() {
        let plain = ToolOutcome::from_value(&json!({"ok": true, "summary": "x"})).unwrap();
        assert!(!plain.dry_run());
        let dry =
            ToolOutcome::from_value(&json!({"ok": true, "summary": "x", "dry_run": true})).unwrap();
        assert!(dry.dry_run());
        assert_eq!(dry.to_value()["dry_run"], true);
    }

    #[test]
    fn parses_error() {
        let v =
            json!({"ok": false, "summary": "no", "error": {"code": "not_found", "message": "x"}});
        let o = ToolOutcome::from_value(&v).unwrap();
        assert_eq!(o.error.unwrap().code, ErrorCode::NotFound);
    }

    #[test]
    fn rejects_non_outcome() {
        assert!(ToolOutcome::from_value(&json!({"hello": 1})).is_none());
        assert!(ToolOutcome::from_value(&json!(3)).is_none());
    }

    #[test]
    fn unknown_error_code_is_failed() {
        assert_eq!(ErrorCode::parse_lenient("weird"), ErrorCode::Failed);
    }

    #[test]
    fn call_ids_are_unique() {
        let a = ToolCall::new("x", json!({}));
        let b = ToolCall::new("x", json!({}));
        assert_ne!(a.id, b.id);
    }
}
