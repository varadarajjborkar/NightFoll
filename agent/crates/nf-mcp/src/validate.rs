use nf_core_types::{Platform, Risk, ToolCatalog};
use serde_json::Value;

/// A tool as reported by `tools/list`.
#[derive(Debug, Clone, PartialEq)]
pub struct ListedTool {
    /// Tool name.
    pub name: String,
    /// Description.
    pub description: String,
    /// `inputSchema`.
    pub input_schema: Value,
    /// Risk declared by the executor in its annotations, when present.
    pub risk: Option<Risk>,
    /// Raw annotations object.
    pub annotations: Value,
}

impl ListedTool {
    /// Parse one entry of the `tools` array. Returns `None` without a name.
    pub fn from_value(v: &Value) -> Option<Self> {
        let name = v.get("name")?.as_str()?.to_string();
        let annotations = v.get("annotations").cloned().unwrap_or(Value::Null);
        let meta = v.get("_meta").cloned().unwrap_or(Value::Null);
        let risk = [
            annotations.get("risk"),
            meta.get("risk"),
            meta.get("nightfoll/risk"),
            annotations.get("nightfoll/risk"),
        ]
        .into_iter()
        .flatten()
        .find_map(|r| r.as_str().and_then(Risk::parse));
        Some(Self {
            name,
            description: v
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            input_schema: v.get("inputSchema").cloned().unwrap_or(Value::Null),
            risk,
            annotations,
        })
    }
}

/// Result of comparing `tools/list` with `spec/tools.json`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolListReport {
    /// Spec tools for this platform that the executor does not list.
    pub missing: Vec<String>,
    /// Executor tools that the spec does not define. Allowed, but the planner
    /// is never shown them.
    pub unexpected: Vec<String>,
    /// Tools whose `inputSchema` differs from the spec.
    pub schema_mismatch: Vec<String>,
    /// Tools where the executor declares a different risk than the spec.
    pub risk_mismatch: Vec<String>,
}

impl ToolListReport {
    /// Whether the executor exposes every spec tool with the right shape.
    /// Extra tools are fine.
    pub fn is_conformant(&self) -> bool {
        self.missing.is_empty() && self.schema_mismatch.is_empty() && self.risk_mismatch.is_empty()
    }

    /// Multi-line description of the problems, empty when conformant and
    /// nothing unexpected.
    pub fn describe(&self) -> String {
        let mut out = Vec::new();
        for (label, items) in [
            ("missing from executor", &self.missing),
            ("not in spec (ignored)", &self.unexpected),
            ("schema differs from spec", &self.schema_mismatch),
            ("risk differs from spec", &self.risk_mismatch),
        ] {
            if !items.is_empty() {
                out.push(format!("{label}: {}", items.join(", ")));
            }
        }
        out.join("\n")
    }
}

/// Compare an executor's tool list with the catalogue for `platform`.
///
/// The catalogue is authoritative: the planner only ever sees spec tools that
/// the executor also lists, with the spec's schema and risk.
pub fn validate_tool_list(
    listed: &[ListedTool],
    catalog: &ToolCatalog,
    platform: Platform,
) -> ToolListReport {
    let mut report = ToolListReport::default();
    for spec in catalog.for_platform(platform) {
        match listed.iter().find(|t| t.name == spec.name) {
            None => report.missing.push(spec.name.clone()),
            Some(t) => {
                if !schemas_equivalent(&t.input_schema, &spec.input_schema) {
                    report.schema_mismatch.push(spec.name.clone());
                }
                if t.risk.is_some_and(|r| r != spec.risk) {
                    report.risk_mismatch.push(spec.name.clone());
                }
            }
        }
    }
    for t in listed {
        if catalog.get(&t.name).is_none() {
            report.unexpected.push(t.name.clone());
        }
    }
    report
}

/// Structural JSON equality that ignores `description` strings (executors may
/// reword them) and key order.
fn schemas_equivalent(a: &Value, b: &Value) -> bool {
    strip_descriptions(a) == strip_descriptions(b)
}

fn strip_descriptions(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .filter(|(k, val)| !(k.as_str() == "description" && val.is_string()))
                .map(|(k, val)| (k.clone(), strip_descriptions(val)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(strip_descriptions).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn listed_from_catalog(c: &ToolCatalog) -> Vec<ListedTool> {
        c.tools()
            .iter()
            .map(|t| {
                ListedTool::from_value(&json!({
                    "name": t.name,
                    "description": "reworded",
                    "inputSchema": t.input_schema,
                    "annotations": {"risk": match t.risk { Risk::Safe => "safe", Risk::Confirm => "confirm" }},
                }))
                .unwrap()
            })
            .collect()
    }

    #[test]
    fn exact_copy_is_conformant() {
        let c = ToolCatalog::embedded();
        let r = validate_tool_list(&listed_from_catalog(&c), &c, Platform::MacOs);
        assert!(r.is_conformant(), "{}", r.describe());
        assert!(r.unexpected.is_empty());
    }

    #[test]
    fn detects_missing_extra_schema_and_risk() {
        let c = ToolCatalog::embedded();
        let mut l = listed_from_catalog(&c);
        l.retain(|t| t.name != "app_open");
        l.push(ListedTool::from_value(&json!({"name": "custom_tool", "inputSchema": {}})).unwrap());
        for t in &mut l {
            if t.name == "audio_set_volume" {
                t.input_schema = json!({"type": "object"});
            }
            if t.name == "system_lock" {
                t.risk = Some(Risk::Safe);
            }
        }
        let r = validate_tool_list(&l, &c, Platform::Windows);
        assert_eq!(r.missing, vec!["app_open"]);
        assert_eq!(r.unexpected, vec!["custom_tool"]);
        assert_eq!(r.schema_mismatch, vec!["audio_set_volume"]);
        assert_eq!(r.risk_mismatch, vec!["system_lock"]);
        assert!(!r.is_conformant());
        assert!(r.describe().contains("app_open"));
    }

    #[test]
    fn risk_is_read_from_meta_too() {
        let t =
            ListedTool::from_value(&json!({"name": "x", "_meta": {"nightfoll/risk": "confirm"}}))
                .unwrap();
        assert_eq!(t.risk, Some(Risk::Confirm));
    }

    #[test]
    fn entry_without_name_is_rejected() {
        assert!(ListedTool::from_value(&json!({"description": "x"})).is_none());
    }
}
