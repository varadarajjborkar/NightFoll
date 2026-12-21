use crate::{Platform, Risk};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

/// The canonical catalogue shipped with the repository, `spec/tools.json` (0.6.0: the 0.3.2
/// tools, `android` added to the platforms of the ones the phone implements, four phone tools,
/// an optional `state_id` on the acting tools).
const EMBEDDED_SPEC: &str = include_str!("../../../../spec/tools.json");

/// Failure while loading a catalogue.
#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    /// File could not be read.
    #[error("cannot read tool catalogue {path}: {source}")]
    Io {
        /// Path that failed.
        path: String,
        /// Underlying error.
        source: std::io::Error,
    },
    /// JSON was malformed or did not match the spec shape.
    #[error("invalid tool catalogue: {0}")]
    Parse(String),
}

/// One condition on an argument inside a [`RiskRule`]. Every field that is set must hold.
/// Strings compare case-insensitively with whitespace ignored.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Condition {
    /// The argument equals this value.
    #[serde(default)]
    pub equals: Option<Value>,
    /// The (string) argument is one of these.
    #[serde(default, rename = "in")]
    pub one_of: Option<Vec<String>>,
    /// The (string) argument ends with one of these suffixes.
    #[serde(default)]
    pub ends_with_any: Option<Vec<String>>,
    /// The argument is present (`true`) or absent (`false`).
    #[serde(default)]
    pub present: Option<bool>,
}

fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

impl Condition {
    fn holds(&self, arg: Option<&Value>) -> bool {
        let present = arg.is_some_and(|v| !v.is_null());
        if let Some(want) = self.present {
            if want != present {
                return false;
            }
        }
        if !present {
            return self.equals.is_none() && self.one_of.is_none() && self.ends_with_any.is_none();
        }
        let v = arg.expect("checked present");
        if let Some(eq) = &self.equals {
            let same = match (eq, v) {
                (Value::String(a), Value::String(b)) => norm(a) == norm(b),
                (a, b) => a == b,
            };
            if !same {
                return false;
            }
        }
        if let Some(list) = &self.one_of {
            let Some(s) = v.as_str() else { return false };
            if !list.iter().any(|x| norm(x) == norm(s)) {
                return false;
            }
        }
        if let Some(sfx) = &self.ends_with_any {
            let Some(s) = v.as_str() else { return false };
            let s = norm(s);
            if !sfx.iter().any(|x| s.ends_with(&norm(x))) {
                return false;
            }
        }
        true
    }
}

/// A call-dependent risk, from `risk_rules` in `spec/tools.json`: when every condition holds the
/// call is treated as `risk`.
#[derive(Debug, Clone, Deserialize)]
pub struct RiskRule {
    /// Risk when the rule matches.
    pub risk: Risk,
    /// Why, in plain words (shown in the confirmation prompt).
    #[serde(default)]
    pub reason: String,
    /// Conditions by argument name; all must hold.
    #[serde(default)]
    pub when: BTreeMap<String, Condition>,
}

impl RiskRule {
    /// Whether the rule applies to a call with these arguments.
    pub fn matches(&self, args: &Value) -> bool {
        !self.when.is_empty() && self.when.iter().all(|(k, c)| c.holds(args.get(k)))
    }
}

/// One tool from `spec/tools.json`.
#[derive(Debug, Clone, Deserialize)]
pub struct ToolSpec {
    /// Tool name, `snake_case` with a domain prefix.
    pub name: String,
    /// Short description shown to the planner.
    pub description: String,
    /// Risk class.
    pub risk: Risk,
    /// Platform identifiers the tool applies to.
    pub platforms: Vec<String>,
    /// Whether repeating the call is harmless.
    pub idempotent: bool,
    /// JSON Schema of the arguments.
    pub input_schema: Value,
    /// Argument-dependent risk rules (spec 0.3.0); empty for older catalogues.
    #[serde(default)]
    pub risk_rules: Vec<RiskRule>,
}

impl ToolSpec {
    /// The first rule that applies to a call with these arguments and raises it to `Confirm`.
    pub fn matching_rule(&self, args: &Value) -> Option<&RiskRule> {
        self.risk_rules
            .iter()
            .find(|r| r.risk == Risk::Confirm && r.matches(args))
    }

    /// Risk of a call: the tool risk, raised by a matching rule.
    pub fn effective_risk(&self, args: &Value) -> Risk {
        if self.risk == Risk::Confirm || self.matching_rule(args).is_some() {
            Risk::Confirm
        } else {
            Risk::Safe
        }
    }

    /// Whether the tool is defined for `platform`.
    pub fn supports(&self, platform: Platform) -> bool {
        self.platforms
            .iter()
            .any(|p| Platform::parse(p) == Some(platform))
    }
}

#[derive(Debug, Deserialize)]
struct RawCatalog {
    version: String,
    #[serde(default)]
    error_codes: Vec<String>,
    tools: Vec<ToolSpec>,
}

/// The full tool catalogue with name lookup.
#[derive(Debug, Clone)]
pub struct ToolCatalog {
    /// Spec version string.
    pub version: String,
    /// Allowed error codes.
    pub error_codes: Vec<String>,
    tools: Vec<ToolSpec>,
    index: HashMap<String, usize>,
}

impl ToolCatalog {
    /// The catalogue of a computer, compiled into the binary: every tool that macOS or Windows
    /// implements (the phone-only tools are left out, so a computer's planner prompt and tool
    /// list are the 0.3.2 ones).
    pub fn embedded() -> Self {
        let mut c = Self::embedded_android();
        c.tools
            .retain(|t| t.supports(Platform::MacOs) || t.supports(Platform::Windows));
        c.index = c
            .tools
            .iter()
            .enumerate()
            .map(|(i, t)| (t.name.clone(), i))
            .collect();
        c
    }

    /// The whole catalogue, phone tools included (the phone agent filters it by platform).
    pub fn embedded_android() -> Self {
        Self::from_json(EMBEDDED_SPEC).expect("embedded spec/tools.json must be valid")
    }

    /// Parse a catalogue from JSON text.
    pub fn from_json(text: &str) -> Result<Self, CatalogError> {
        let raw: RawCatalog =
            serde_json::from_str(text).map_err(|e| CatalogError::Parse(e.to_string()))?;
        let mut index = HashMap::new();
        for (i, t) in raw.tools.iter().enumerate() {
            if index.insert(t.name.clone(), i).is_some() {
                return Err(CatalogError::Parse(format!(
                    "duplicate tool name {}",
                    t.name
                )));
            }
            if !t.input_schema.is_object() {
                return Err(CatalogError::Parse(format!(
                    "tool {} has no input_schema",
                    t.name
                )));
            }
        }
        Ok(Self {
            version: raw.version,
            error_codes: raw.error_codes,
            tools: raw.tools,
            index,
        })
    }

    /// Load a catalogue from a file (config override of the embedded copy).
    pub fn from_path(path: &Path) -> Result<Self, CatalogError> {
        let text = std::fs::read_to_string(path).map_err(|source| CatalogError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Self::from_json(&text)
    }

    /// All tools in spec order.
    pub fn tools(&self) -> &[ToolSpec] {
        &self.tools
    }

    /// Look up a tool by name.
    pub fn get(&self, name: &str) -> Option<&ToolSpec> {
        self.index.get(name).map(|&i| &self.tools[i])
    }

    /// Tools defined for `platform`.
    pub fn for_platform(&self, platform: Platform) -> impl Iterator<Item = &ToolSpec> {
        self.tools.iter().filter(move |t| t.supports(platform))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_spec_loads() {
        let c = ToolCatalog::embedded();
        assert_eq!(c.tools().len(), 57);
        assert_eq!(c.version, "0.6.0");
        assert!(
            c.get("ui_swipe").is_none(),
            "phone-only tools stay off a computer"
        );
        assert!(c.get("audio_change_volume").is_some());
        assert_eq!(c.get("system_lock").unwrap().risk, Risk::Confirm);
        assert!(c.get("nope").is_none());
    }

    #[test]
    fn the_full_catalogue_adds_the_phone_tools() {
        let c = ToolCatalog::embedded_android();
        assert_eq!(c.version, "0.6.0");
        let names: Vec<&str> = c
            .for_platform(Platform::Android)
            .map(|t| t.name.as_str())
            .collect();
        for n in [
            "ui_swipe",
            "device_nav",
            "app_open",
            "ui_tree",
            "device_info",
        ] {
            assert!(names.contains(&n), "{n}");
        }
        assert!(!names.contains(&"dock_list"));
        // additive: every 0.3.2 tool is unchanged for the host
        let old =
            ToolCatalog::from_json(include_str!("../../../../spec/versions/tools.0.3.2.json"))
                .unwrap();
        // window_arrange (0.6.0) is the one tool added since
        assert_eq!(old.tools().len() + 1, ToolCatalog::embedded().tools().len());
        for t in old.tools() {
            let d = c.get(&t.name).expect("0.3.2 tool kept");
            // 0.5.0 adds only the optional state_id and continues
            let mut schema = d.input_schema.clone();
            if let Some(p) = schema.get_mut("properties").and_then(|p| p.as_object_mut()) {
                p.remove("state_id");
                p.remove("continues");
            }
            assert_eq!(schema, t.input_schema, "{}", t.name);
            assert_eq!(d.risk, t.risk, "{}", t.name);
        }
    }

    #[test]
    fn risk_rules_from_the_spec() {
        use serde_json::json;
        let c = ToolCatalog::embedded();
        let quit = c.get("app_quit").unwrap();
        assert_eq!(quit.effective_risk(&json!({"app": "Slack"})), Risk::Safe);
        assert_eq!(
            quit.effective_risk(&json!({"app": "Slack", "force": false})),
            Risk::Safe
        );
        assert_eq!(
            quit.effective_risk(&json!({"app": "Slack", "force": true})),
            Risk::Confirm
        );
        let open = c.get("file_open").unwrap();
        for p in [
            "~/Downloads/Setup.EXE",
            "/Applications/Foo.app",
            "~/run.sh ",
            "C:\\x\\a.msi",
        ] {
            assert_eq!(
                open.effective_risk(&json!({"path": p})),
                Risk::Confirm,
                "{p}"
            );
        }
        for p in ["~/Documents/report.pdf", "~/Downloads", "~/notes.txt"] {
            assert_eq!(open.effective_risk(&json!({"path": p})), Risk::Safe, "{p}");
        }
        let key = c.get("ui_key").unwrap();
        assert_eq!(
            key.effective_risk(&json!({"chord": "Cmd + Shift + Delete"})),
            Risk::Confirm
        );
        // quit and move-to-Trash chords are instant (user decision 2026-12-19, spec 0.3.1)
        for instant in ["Cmd + Q", "alt+f4", "cmd+delete"] {
            assert_eq!(
                key.effective_risk(&json!({"chord": instant})),
                Risk::Safe,
                "{instant}"
            );
        }
        assert_eq!(key.effective_risk(&json!({"chord": "cmd+w"})), Risk::Safe);
        assert_eq!(
            key.effective_risk(&json!({"chord": "space", "hold_ms": 2000})),
            Risk::Safe
        );
        assert_eq!(
            c.get("ui_drag").unwrap().effective_risk(&json!({})),
            Risk::Safe
        );
        assert_eq!(
            c.get("system_lock").unwrap().effective_risk(&json!({})),
            Risk::Confirm
        );
    }

    #[test]
    fn rule_conditions() {
        use serde_json::json;
        let r: RiskRule = serde_json::from_value(json!({
            "risk": "confirm", "reason": "x",
            "when": {"feature": {"equals": "wifi"}, "enabled": {"equals": false}, "note": {"present": false}}
        }))
        .unwrap();
        assert!(r.matches(&json!({"feature": "WiFi", "enabled": false})));
        assert!(!r.matches(&json!({"feature": "wifi", "enabled": true})));
        assert!(!r.matches(&json!({"feature": "wifi", "enabled": false, "note": "a"})));
        assert!(!r.matches(&json!({"feature": "wifi"})));
        let empty: RiskRule = serde_json::from_value(json!({"risk": "confirm"})).unwrap();
        assert!(
            !empty.matches(&json!({})),
            "a rule without conditions never matches"
        );
    }

    #[test]
    fn platform_lists_follow_the_spec() {
        let c = ToolCatalog::embedded();
        assert_eq!(c.for_platform(Platform::MacOs).count(), c.tools().len());
        // the menu and Control Center tools are macOS only
        let mac_only = [
            "menu_select",
            "menu_list",
            "menubar_click",
            "control_center",
            "window_arrange",
        ];
        assert_eq!(
            c.for_platform(Platform::Windows).count(),
            c.tools().len() - mac_only.len()
        );
        for n in mac_only {
            assert!(!c.get(n).unwrap().supports(Platform::Windows), "{n}");
        }
    }

    #[test]
    fn rejects_duplicates() {
        let j = r#"{"version":"x","tools":[
          {"name":"a","description":"","risk":"safe","platforms":[],"idempotent":true,"input_schema":{"type":"object"}},
          {"name":"a","description":"","risk":"safe","platforms":[],"idempotent":true,"input_schema":{"type":"object"}}]}"#;
        assert!(ToolCatalog::from_json(j).is_err());
    }

    #[test]
    fn missing_file_is_io_error() {
        let e = ToolCatalog::from_path(Path::new("/definitely/not/here.json")).unwrap_err();
        assert!(matches!(e, CatalogError::Io { .. }));
    }
}
