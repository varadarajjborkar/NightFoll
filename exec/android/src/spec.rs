//! The tool catalogue. The 0.4.0 draft (spec/proposals/tools.0.4.0-android.json) is embedded at
//! build time, so `tools/list` is generated from the contract and cannot drift from it. When the
//! coordinator promotes the draft into spec/tools.json, change the include path and nothing else.

use serde_json::{json, Value};

pub const SPEC_JSON: &str = include_str!("../../../spec/proposals/tools.0.4.0-android.json");
pub const PLATFORM: &str = "android";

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
    serde_json::from_str(SPEC_JSON).expect("the embedded spec is valid JSON")
}

pub fn tool_defs() -> Vec<ToolDef> {
    spec()["tools"]
        .as_array()
        .expect("spec.tools is an array")
        .iter()
        .map(|t| ToolDef {
            name: t["name"].as_str().unwrap_or_default().to_string(),
            description: t["description"].as_str().unwrap_or_default().to_string(),
            risk: t["risk"].as_str().unwrap_or("safe").to_string(),
            platforms: t["platforms"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|p| p.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default(),
            idempotent: t["idempotent"].as_bool().unwrap_or(false),
            input_schema: t["input_schema"].clone(),
        })
        .filter(|t| t.platforms.iter().any(|p| p == PLATFORM))
        .collect()
}

impl ToolDef {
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
    use std::collections::BTreeMap;

    fn by_name(v: &Value) -> BTreeMap<String, Value> {
        v["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| (t["name"].as_str().unwrap().to_string(), t.clone()))
            .collect()
    }

    #[test]
    fn android_has_nineteen_tools() {
        let names: Vec<String> = tool_defs().into_iter().map(|t| t.name).collect();
        assert_eq!(names.len(), 19, "{names:?}");
        for n in [
            "ui_swipe",
            "device_nav",
            "device_info",
            "app_list_installed",
            "ui_tree",
            "ui_click",
        ] {
            assert!(names.iter().any(|x| x == n), "{n}");
        }
    }

    /// Backward compatibility: the draft only adds to spec/tools.json (0.3.1). Every existing
    /// tool keeps its schema, risk and rules, and the new tools are the only extra names.
    #[test]
    fn draft_is_additive_over_0_3_1() {
        let old: Value = serde_json::from_str(include_str!("../../../spec/tools.json")).unwrap();
        let new = spec();
        assert_eq!(old["version"], "0.3.1");
        assert_eq!(new["version"], "0.4.0");
        let (o, n) = (by_name(&old), by_name(&new));
        for (name, ot) in &o {
            let nt = n.get(name).unwrap_or_else(|| panic!("{name} vanished"));
            assert_eq!(
                nt["input_schema"], ot["input_schema"],
                "{name} schema changed"
            );
            assert_eq!(nt["risk"], ot["risk"], "{name} risk changed");
            assert_eq!(
                nt.get("risk_rules"),
                ot.get("risk_rules"),
                "{name} risk_rules changed"
            );
            assert_eq!(nt["idempotent"], ot["idempotent"], "{name}");
            // descriptions too: the macOS and Windows prompts are built from them and stay identical
            assert_eq!(
                nt["description"], ot["description"],
                "{name} description changed"
            );
            for p in ot["platforms"].as_array().unwrap() {
                assert!(
                    nt["platforms"].as_array().unwrap().contains(p),
                    "{name} lost platform {p}"
                );
            }
        }
        let extra: Vec<&String> = n.keys().filter(|k| !o.contains_key(*k)).collect();
        assert_eq!(
            extra,
            [
                "app_list_installed",
                "device_info",
                "device_nav",
                "ui_swipe"
            ]
        );
        assert_eq!(old["error_codes"], new["error_codes"]);
        assert_eq!(old["result_shape"], new["result_shape"]);
    }

    #[test]
    fn mcp_entries_equal_spec_entries() {
        let spec = spec();
        let all = by_name(&spec);
        for d in tool_defs() {
            let m = d.to_mcp();
            let s = &all[&d.name];
            assert_eq!(m["description"], s["description"]);
            assert_eq!(m["inputSchema"], s["input_schema"]);
            assert_eq!(m["annotations"]["risk"], s["risk"]);
        }
    }

    #[test]
    fn spec_error_codes_match_result_module() {
        let codes: Vec<String> = spec()["error_codes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c.as_str().unwrap().to_string())
            .collect();
        assert_eq!(codes, crate::result::ERROR_CODES.to_vec());
    }
}
