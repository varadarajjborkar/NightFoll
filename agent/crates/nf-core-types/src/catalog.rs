use crate::{Platform, Risk};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

/// The canonical catalogue shipped with the repository, `spec/tools.json`.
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
}

impl ToolSpec {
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
    /// The catalogue compiled into the binary.
    pub fn embedded() -> Self {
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
        assert_eq!(c.tools().len(), 50);
        assert!(c.get("audio_change_volume").is_some());
        assert_eq!(c.get("system_lock").unwrap().risk, Risk::Confirm);
        assert!(c.get("nope").is_none());
    }

    #[test]
    fn every_tool_supports_both_platforms() {
        let c = ToolCatalog::embedded();
        assert_eq!(c.for_platform(Platform::MacOs).count(), c.tools().len());
        assert_eq!(c.for_platform(Platform::Windows).count(), c.tools().len());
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
