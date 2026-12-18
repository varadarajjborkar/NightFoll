use serde_json::{json, Value};

/// Protocol revision the client asks for.
pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// Serialise a request line (without the trailing newline).
pub(crate) fn request(id: u64, method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

/// Serialise a notification line.
pub(crate) fn notification(method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "method": method, "params": params}).to_string()
}

/// Serialise a success response to a server request.
pub(crate) fn response(id: &Value, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

/// Serialise an error response to a server request.
pub(crate) fn error_response(id: &Value, code: i64, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_is_single_line_json() {
        let s = request(7, "tools/list", json!({}));
        assert!(!s.contains('\n'));
        let v: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(v["id"], 7);
        assert_eq!(v["method"], "tools/list");
        assert_eq!(v["jsonrpc"], "2.0");
    }

    #[test]
    fn notification_has_no_id() {
        let v: Value = serde_json::from_str(&notification("x", json!({}))).unwrap();
        assert!(v.get("id").is_none());
    }

    #[test]
    fn error_response_shape() {
        let v: Value = serde_json::from_str(&error_response(&json!(3), -32601, "no")).unwrap();
        assert_eq!(v["error"]["code"], -32601);
        assert_eq!(v["id"], 3);
    }
}
