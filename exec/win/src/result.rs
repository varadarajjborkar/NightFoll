//! Tool result and error types. The wire shape follows spec/tools.json
//! `result_shape`: `ok`, `summary`, `error{code,message}` plus tool fields.

use serde_json::{json, Map, Value};

pub const ERROR_CODES: [&str; 6] = [
    "not_found",
    "ambiguous",
    "permission_denied",
    "unsupported",
    "timeout",
    "failed",
];

#[derive(Debug, Clone)]
pub struct ToolError {
    pub code: &'static str,
    pub message: String,
    pub extra: Map<String, Value>,
}

impl ToolError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        debug_assert!(ERROR_CODES.contains(&code));
        ToolError {
            code,
            message: message.into(),
            extra: Map::new(),
        }
    }
    pub fn not_found(m: impl Into<String>) -> Self {
        Self::new("not_found", m)
    }
    pub fn ambiguous(m: impl Into<String>) -> Self {
        Self::new("ambiguous", m)
    }
    pub fn denied(m: impl Into<String>) -> Self {
        Self::new("permission_denied", m)
    }
    pub fn unsupported(m: impl Into<String>) -> Self {
        Self::new("unsupported", m)
    }
    pub fn timeout(m: impl Into<String>) -> Self {
        Self::new("timeout", m)
    }
    pub fn failed(m: impl Into<String>) -> Self {
        Self::new("failed", m)
    }
    pub fn with(mut self, k: &str, v: impl Into<Value>) -> Self {
        self.extra.insert(k.to_string(), v.into());
        self
    }
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("ok".into(), Value::Bool(false));
        m.insert("summary".into(), Value::String(self.message.clone()));
        m.insert(
            "error".into(),
            json!({"code": self.code, "message": self.message}),
        );
        for (k, v) in &self.extra {
            m.insert(k.clone(), v.clone());
        }
        Value::Object(m)
    }
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

#[cfg(windows)]
impl From<windows::core::Error> for ToolError {
    fn from(e: windows::core::Error) -> Self {
        let code = e.code().0 as u32;
        // E_ACCESSDENIED = 0x80070005
        if code == 0x8007_0005 {
            ToolError::denied(format!("access denied: {}", e.message()))
        } else {
            ToolError::failed(format!("{} (0x{:08X})", e.message().trim(), code))
        }
    }
}

/// Successful tool output: a one-line summary plus tool-specific fields and
/// an optional PNG image (returned as an MCP image content block).
#[derive(Debug, Clone, Default)]
pub struct Out {
    pub summary: String,
    pub fields: Map<String, Value>,
    pub image_png: Option<Vec<u8>>,
}

impl Out {
    pub fn new(summary: impl Into<String>) -> Self {
        Out {
            summary: summary.into(),
            fields: Map::new(),
            image_png: None,
        }
    }
    pub fn with(mut self, k: &str, v: impl Into<Value>) -> Self {
        self.fields.insert(k.to_string(), v.into());
        self
    }
    pub fn image(mut self, png: Vec<u8>) -> Self {
        self.image_png = Some(png);
        self
    }
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("ok".into(), Value::Bool(true));
        m.insert("summary".into(), Value::String(self.summary.clone()));
        for (k, v) in &self.fields {
            m.insert(k.clone(), v.clone());
        }
        Value::Object(m)
    }
}

pub type ToolResult = Result<Out, ToolError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ok_shape() {
        let v = Out::new("done").with("percent", 40).to_value();
        assert_eq!(v["ok"], true);
        assert_eq!(v["summary"], "done");
        assert_eq!(v["percent"], 40);
    }

    #[test]
    fn error_shape_uses_spec_codes() {
        let v = ToolError::not_found("no such app").with("candidates", json!(["a"])).to_value();
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"]["code"], "not_found");
        assert_eq!(v["error"]["message"], "no such app");
        assert_eq!(v["candidates"][0], "a");
    }
}
