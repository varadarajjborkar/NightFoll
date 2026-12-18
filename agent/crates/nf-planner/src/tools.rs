use jsonschema::Validator;
use nf_core_types::{Platform, Risk, ToolCall, ToolCatalog, ToolSpec};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// Which tools to offer.
#[derive(Debug, Clone)]
pub struct ToolSetOptions {
    /// Platform the agent runs on.
    pub platform: Platform,
    /// When set, only these names (typically what the executor listed).
    pub available: Option<HashSet<String>>,
    /// Offer `ui_*` and `screen_capture` fallback tools.
    pub include_ui_tools: bool,
    /// Names never offered.
    pub exclude: Vec<String>,
}

impl ToolSetOptions {
    /// Offer every tool of `platform`.
    pub fn for_platform(platform: Platform) -> Self {
        Self {
            platform,
            available: None,
            include_ui_tools: true,
            exclude: Vec::new(),
        }
    }
}

/// The tools offered to the model, with a compiled validator per tool.
pub struct ToolSet {
    specs: Vec<ToolSpec>,
    validators: HashMap<String, Validator>,
    openai: Vec<Value>,
}

impl std::fmt::Debug for ToolSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolSet")
            .field("tools", &self.names())
            .finish()
    }
}

fn is_ui_tool(name: &str) -> bool {
    name.starts_with("ui_") || name == "screen_capture"
}

impl ToolSet {
    /// Build from the catalogue. Fails if a schema in the spec is invalid,
    /// which would be a bug in `spec/tools.json`.
    pub fn new(catalog: &ToolCatalog, opts: &ToolSetOptions) -> Result<Self, String> {
        let mut specs = Vec::new();
        let mut validators = HashMap::new();
        let mut openai = Vec::new();
        for t in catalog.for_platform(opts.platform) {
            if opts.exclude.contains(&t.name) {
                continue;
            }
            if !opts.include_ui_tools && is_ui_tool(&t.name) {
                continue;
            }
            if let Some(avail) = &opts.available {
                if !avail.contains(&t.name) {
                    continue;
                }
            }
            let v = jsonschema::validator_for(&t.input_schema)
                .map_err(|e| format!("tool {} has an invalid schema: {e}", t.name))?;
            validators.insert(t.name.clone(), v);
            openai.push(json!({
                "type": "function",
                "function": {
                    "name": t.name,
                    "description": t.description,
                    "parameters": t.input_schema,
                }
            }));
            specs.push(t.clone());
        }
        Ok(Self {
            specs,
            validators,
            openai,
        })
    }

    /// Tool definitions in OpenAI `tools` format. Order is stable (spec
    /// order) so the serialised prefix is cacheable.
    pub fn openai_tools(&self) -> &[Value] {
        &self.openai
    }

    /// Names of offered tools.
    pub fn names(&self) -> Vec<&str> {
        self.specs.iter().map(|s| s.name.as_str()).collect()
    }

    /// Number of offered tools.
    pub fn len(&self) -> usize {
        self.specs.len()
    }

    /// Whether no tool is offered.
    pub fn is_empty(&self) -> bool {
        self.specs.is_empty()
    }

    /// Spec of a tool, if offered.
    pub fn spec(&self, name: &str) -> Option<&ToolSpec> {
        self.specs.iter().find(|s| s.name == name)
    }

    /// Risk class of a tool, if offered.
    pub fn risk(&self, name: &str) -> Option<Risk> {
        self.spec(name).map(|s| s.risk)
    }

    /// Strictly validate a call: the tool must be offered and the arguments
    /// must be an object that satisfies its JSON Schema. Returns every
    /// problem found, each one short enough to show to the model.
    pub fn validate(&self, call: &ToolCall) -> Result<(), Vec<String>> {
        let Some(v) = self.validators.get(&call.name) else {
            return Err(vec![format!("unknown tool \"{}\"", call.name)]);
        };
        if !call.arguments.is_object() {
            return Err(vec!["arguments must be a JSON object".into()]);
        }
        let errors: Vec<String> = v
            .iter_errors(&call.arguments)
            .map(|e| {
                let path = e.instance_path().to_string();
                if path.is_empty() {
                    e.to_string()
                } else {
                    format!("{path}: {e}")
                }
            })
            .collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// JSON Schema type of a parameter (`"integer"`, `"string"`, ...), used to
    /// type values recovered from XML-style inline tool calls.
    pub fn param_type(&self, tool: &str, param: &str) -> Option<String> {
        self.spec(tool)?
            .input_schema
            .get("properties")?
            .get(param)?
            .get("type")?
            .as_str()
            .map(str::to_string)
    }

    /// Rough size of the serialised tool list in characters (about four per
    /// token), a proxy for the prefill cost of the cached prefix.
    pub fn serialized_chars(&self) -> usize {
        self.openai.iter().map(|v| v.to_string().len()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set() -> ToolSet {
        ToolSet::new(
            &ToolCatalog::embedded(),
            &ToolSetOptions::for_platform(Platform::MacOs),
        )
        .unwrap()
    }

    #[test]
    fn offers_all_spec_tools() {
        let s = set();
        assert_eq!(s.len(), 50);
        assert_eq!(s.openai_tools().len(), 50);
        assert_eq!(s.openai_tools()[0]["function"]["name"], "app_open");
    }

    #[test]
    fn filters_ui_excluded_and_unavailable() {
        let c = ToolCatalog::embedded();
        let mut o = ToolSetOptions::for_platform(Platform::MacOs);
        o.include_ui_tools = false;
        o.exclude = vec!["system_sleep".into()];
        let s = ToolSet::new(&c, &o).unwrap();
        assert!(s.spec("ui_click").is_none());
        assert!(s.spec("screen_capture").is_none());
        assert!(s.spec("system_sleep").is_none());
        assert!(s.spec("system_lock").is_some());
        let mut o2 = ToolSetOptions::for_platform(Platform::MacOs);
        o2.available = Some(["audio_mute".to_string()].into_iter().collect());
        assert_eq!(ToolSet::new(&c, &o2).unwrap().names(), vec!["audio_mute"]);
    }

    #[test]
    fn valid_call_passes() {
        let s = set();
        assert!(s
            .validate(&ToolCall::new("audio_change_volume", json!({"delta": -20})))
            .is_ok());
        assert!(s
            .validate(&ToolCall::new("app_list_running", json!({})))
            .is_ok());
    }

    #[test]
    fn rejects_unknown_tool_and_non_object() {
        let s = set();
        assert!(s.validate(&ToolCall::new("rm_rf", json!({}))).is_err());
        assert!(s
            .validate(&ToolCall::new("audio_mute", json!([true])))
            .is_err());
    }

    #[test]
    fn rejects_missing_wrong_type_range_enum_and_extra() {
        let s = set();
        let bad = [
            ("audio_set_volume", json!({})),
            ("audio_set_volume", json!({"percent": "20"})),
            ("audio_set_volume", json!({"percent": 150})),
            ("audio_set_volume", json!({"percent": 20.5})),
            ("audio_change_volume", json!({"delta": -101})),
            (
                "system_toggle",
                json!({"feature": "teleport", "enabled": true}),
            ),
            ("audio_mute", json!({"muted": true, "extra": 1})),
            ("app_open", json!({"app": 5})),
        ];
        for (n, a) in bad {
            let r = s.validate(&ToolCall::new(n, a.clone()));
            assert!(r.is_err(), "{n} {a} should be rejected");
            assert!(!r.unwrap_err().is_empty());
        }
    }

    #[test]
    fn error_messages_name_the_field() {
        let s = set();
        let e = s
            .validate(&ToolCall::new("audio_set_volume", json!({"percent": 150})))
            .unwrap_err();
        assert!(e.iter().any(|m| m.contains("percent")), "{e:?}");
    }

    #[test]
    fn risk_lookup() {
        assert_eq!(set().risk("system_lock"), Some(Risk::Confirm));
        assert_eq!(set().risk("audio_mute"), Some(Risk::Safe));
    }
}
