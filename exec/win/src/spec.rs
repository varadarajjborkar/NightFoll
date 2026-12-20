//! The tool catalogue. spec/tools.json is embedded at build time, so
//! `tools/list` is generated from the contract and cannot drift from it.

use serde_json::{json, Value};

pub const SPEC_JSON: &str = include_str!("../../../spec/tools.json");
pub const PLATFORM: &str = "windows";

#[derive(Debug, Clone)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub risk: String,
    pub platforms: Vec<String>,
    pub idempotent: bool,
    pub input_schema: Value,
}

pub fn spec() -> Value {
    serde_json::from_str(SPEC_JSON).expect("spec/tools.json is valid JSON")
}

pub fn tool_defs() -> Vec<ToolDef> {
    let spec = spec();
    spec["tools"]
        .as_array()
        .expect("spec.tools is an array")
        .iter()
        .filter(|t| {
            t["platforms"]
                .as_array()
                .is_none_or(|p| p.iter().any(|x| x == "windows"))
        })
        .map(|t| ToolDef {
            name: t["name"].as_str().unwrap_or_default().to_string(),
            description: t["description"].as_str().unwrap_or_default().to_string(),
            risk: t["risk"].as_str().unwrap_or("safe").to_string(),
            platforms: t["platforms"]
                .as_array()
                .map(|a| a.iter().filter_map(|p| p.as_str().map(String::from)).collect())
                .unwrap_or_default(),
            idempotent: t["idempotent"].as_bool().unwrap_or(false),
            input_schema: t["input_schema"].clone(),
        })
        .filter(|t| t.platforms.iter().any(|p| p == PLATFORM))
        .collect()
}

impl ToolDef {
    /// The MCP `tools/list` entry for this tool.
    pub fn to_mcp(&self) -> Value {
        json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": self.input_schema,
            "annotations": {
                "risk": self.risk,
                "platforms": self.platforms,
                "idempotent": self.idempotent,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_has_52_tools_for_windows() {
        assert_eq!(tool_defs().len(), 52);
        assert_eq!(spec()["version"], "0.4.0");
    }

    #[test]
    fn mcp_entries_equal_spec_entries() {
        let spec = spec();
        let defs = tool_defs();
        for (d, s) in defs.iter().zip(spec["tools"].as_array().unwrap()) {
            let m = d.to_mcp();
            assert_eq!(m["name"], s["name"]);
            assert_eq!(m["description"], s["description"]);
            assert_eq!(m["inputSchema"], s["input_schema"]);
            assert_eq!(m["annotations"]["risk"], s["risk"]);
            assert_eq!(m["annotations"]["platforms"], s["platforms"]);
            assert_eq!(m["annotations"]["idempotent"], s["idempotent"]);
        }
    }

    #[test]
    fn spec_error_codes_match_result_module() {
        let spec = spec();
        let codes: Vec<&str> = spec["error_codes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c.as_str().unwrap())
            .collect();
        assert_eq!(codes, crate::result::ERROR_CODES.to_vec());
    }
}
