//! The tool catalogue. spec/tools.json (0.5.0: 0.4.0 plus state-bound actions) is embedded
//! at build time, so `tools/list` is generated from the contract and cannot drift from it.

use serde_json::{json, Value};

pub const SPEC_JSON: &str = include_str!("../../../spec/tools.json");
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

    /// Backward compatibility: 0.5.0 only adds an optional `state_id` argument to the tools that
    /// act on the screen, and result fields. Everything else of 0.4.0 is byte-identical.
    #[test]
    fn spec_is_additive_over_0_4_0() {
        let old: Value =
            serde_json::from_str(include_str!("../../../spec/versions/tools.0.4.0.json")).unwrap();
        let new = spec();
        assert_eq!(old["version"], "0.4.0");
        assert_eq!(new["version"], "0.6.0");
        let (o, mut n) = (by_name(&old), by_name(&new));
        // 0.6.0 adds window_arrange, a macOS-only tool the phone does not offer
        assert!(n.remove("window_arrange").is_some());
        assert_eq!(o.keys().collect::<Vec<_>>(), n.keys().collect::<Vec<_>>());
        let bound = [
            "ui_click",
            "ui_move",
            "ui_drag",
            "ui_scroll",
            "ui_swipe",
            "ui_type",
            "ui_key",
        ];
        for (name, ot) in &o {
            let nt = &n[name];
            let mut ns = nt["input_schema"].clone();
            if bound.contains(&name.as_str()) {
                let st = ns["properties"].as_object_mut().unwrap().remove("state_id");
                assert_eq!(st.unwrap()["type"], "string", "{name}");
                let c = ns["properties"]
                    .as_object_mut()
                    .unwrap()
                    .remove("continues");
                assert_eq!(c.unwrap()["type"], "boolean", "{name}");
            }
            assert_eq!(
                ns, ot["input_schema"],
                "{name} schema changed beyond state_id"
            );
            for k in [
                "risk",
                "risk_rules",
                "idempotent",
                "description",
                "platforms",
            ] {
                assert_eq!(nt.get(k), ot.get(k), "{name}.{k} changed");
            }
        }
        // the six error codes stay: a stale call is `failed` plus an `outcome`
        assert_eq!(old["error_codes"], new["error_codes"]);
        assert!(new["result_shape"]["outcome"].is_object());
        assert!(new["result_shape"]["state_id"].is_string());
    }

    /// 0.4.0 only adds to spec/versions/tools.0.3.2.json (kept loadable for readers that pin it).
    #[test]
    fn the_0_4_0_copy_is_additive_over_0_3_2() {
        let old: Value =
            serde_json::from_str(include_str!("../../../spec/versions/tools.0.3.2.json")).unwrap();
        let new: Value =
            serde_json::from_str(include_str!("../../../spec/versions/tools.0.4.0.json")).unwrap();
        assert_eq!(old["version"], "0.3.2");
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
                nt["description"], ot["description"],
                "{name} description changed"
            );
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
