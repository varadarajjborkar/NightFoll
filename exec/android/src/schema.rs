//! Minimal JSON Schema validation for tool arguments.
//!
//! Supports exactly what spec/tools.json uses: `type` (string, integer,
//! number, boolean, object), `properties`, `required`, `enum`, `minimum`,
//! `maximum`, `default` and `additionalProperties: false`. Lenient coercions
//! help a language model that sends `"20"` for an integer or `20.0` for an
//! integer; every other violation is an error the planner can read and fix.

use serde_json::{Map, Value};

/// Validate `args` against `schema`, apply defaults and coercions, and return
/// the normalized argument object.
pub fn validate(args: &Value, schema: &Value) -> Result<Map<String, Value>, String> {
    let empty = Map::new();
    let obj = match args {
        Value::Null => &empty,
        Value::Object(m) => m,
        _ => return Err("arguments must be an object".into()),
    };
    let props = schema
        .get("properties")
        .and_then(|p| p.as_object())
        .cloned()
        .unwrap_or_default();
    let mut out = Map::new();

    if schema.get("additionalProperties") == Some(&Value::Bool(false)) {
        for k in obj.keys() {
            if !props.contains_key(k) {
                let mut names: Vec<&String> = props.keys().collect();
                names.sort();
                return Err(format!(
                    "unknown argument '{}' (allowed: {})",
                    k,
                    names
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }
    }
    if let Some(req) = schema.get("required").and_then(|r| r.as_array()) {
        for r in req {
            if let Some(name) = r.as_str() {
                if !obj.contains_key(name) || obj[name].is_null() {
                    return Err(format!("missing required argument '{}'", name));
                }
            }
        }
    }
    for (name, def) in &props {
        match obj.get(name) {
            Some(v) if !v.is_null() => {
                out.insert(name.clone(), check_value(name, v, def)?);
            }
            _ => {
                if let Some(d) = def.get("default") {
                    out.insert(name.clone(), d.clone());
                }
            }
        }
    }
    Ok(out)
}

fn check_value(name: &str, v: &Value, def: &Value) -> Result<Value, String> {
    let ty = def.get("type").and_then(|t| t.as_str()).unwrap_or("");
    let value = match ty {
        "string" => match v {
            Value::String(_) => v.clone(),
            Value::Number(n) => Value::String(n.to_string()),
            _ => return Err(format!("'{}' must be a string", name)),
        },
        "boolean" => match v {
            Value::Bool(_) => v.clone(),
            Value::String(s) => match s.to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" => Value::Bool(true),
                "false" | "no" | "off" => Value::Bool(false),
                _ => return Err(format!("'{}' must be a boolean", name)),
            },
            _ => return Err(format!("'{}' must be a boolean", name)),
        },
        "integer" => {
            let f = number_of(v).ok_or_else(|| format!("'{}' must be an integer", name))?;
            if f.fract() != 0.0 || !f.is_finite() {
                return Err(format!("'{}' must be an integer", name));
            }
            Value::from(f as i64)
        }
        "number" => {
            let f = number_of(v).ok_or_else(|| format!("'{}' must be a number", name))?;
            serde_json::Number::from_f64(f)
                .map(Value::Number)
                .ok_or_else(|| format!("'{}' must be a finite number", name))?
        }
        "array" => {
            let items = v
                .as_array()
                .ok_or_else(|| format!("'{}' must be an array", name))?;
            if let Some(max) = def.get("maxItems").and_then(|m| m.as_u64()) {
                if items.len() as u64 > max {
                    return Err(format!("'{}' must have at most {} items", name, max));
                }
            }
            let mut out = Vec::new();
            for (i, item) in items.iter().enumerate() {
                match def.get("items") {
                    Some(idef) => out.push(check_value(&format!("{}[{}]", name, i), item, idef)?),
                    None => out.push(item.clone()),
                }
            }
            return Ok(Value::Array(out));
        }
        "object" => {
            if !v.is_object() {
                return Err(format!("'{}' must be an object", name));
            }
            return validate(v, def)
                .map(Value::Object)
                .map_err(|e| format!("'{}': {}", name, e));
        }
        _ => v.clone(),
    };
    if let Some(en) = def.get("enum").and_then(|e| e.as_array()) {
        let hit = en.iter().any(|e| match (e, &value) {
            (Value::String(a), Value::String(b)) => a.eq_ignore_ascii_case(b),
            _ => e == &value,
        });
        if !hit {
            let list: Vec<String> = en
                .iter()
                .map(|e| {
                    e.as_str()
                        .map(String::from)
                        .unwrap_or_else(|| e.to_string())
                })
                .collect();
            return Err(format!("'{}' must be one of: {}", name, list.join(", ")));
        }
        // normalize enum case
        if let Value::String(s) = &value {
            for e in en {
                if let Some(es) = e.as_str() {
                    if es.eq_ignore_ascii_case(s) {
                        return Ok(Value::String(es.to_string()));
                    }
                }
            }
        }
    }
    if let Some(f) = value.as_f64() {
        if let Some(min) = def.get("minimum").and_then(|m| m.as_f64()) {
            if f < min {
                return Err(format!("'{}' must be at least {}", name, min));
            }
        }
        if let Some(max) = def.get("maximum").and_then(|m| m.as_f64()) {
            if f > max {
                return Err(format!("'{}' must be at most {}", name, max));
            }
        }
    }
    Ok(value)
}

fn number_of(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().trim_end_matches('%').trim().parse::<f64>().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn vol_schema() -> Value {
        json!({"type":"object","properties":{"percent":{"type":"integer","minimum":0,"maximum":100}},"required":["percent"],"additionalProperties":false})
    }

    #[test]
    fn accepts_valid() {
        let m = validate(&json!({"percent": 40}), &vol_schema()).unwrap();
        assert_eq!(m["percent"], 40);
    }

    #[test]
    fn coerces_float_and_string() {
        assert_eq!(
            validate(&json!({"percent": 40.0}), &vol_schema()).unwrap()["percent"],
            40
        );
        assert_eq!(
            validate(&json!({"percent": "40%"}), &vol_schema()).unwrap()["percent"],
            40
        );
    }

    #[test]
    fn rejects_range_unknown_missing() {
        assert!(validate(&json!({"percent": 101}), &vol_schema()).is_err());
        assert!(validate(&json!({"percent": -1}), &vol_schema()).is_err());
        assert!(validate(&json!({"percent": 4.5}), &vol_schema()).is_err());
        assert!(validate(&json!({"percent": 1, "x": 2}), &vol_schema()).is_err());
        assert!(validate(&json!({}), &vol_schema()).is_err());
        assert!(validate(&json!([1]), &vol_schema()).is_err());
    }

    #[test]
    fn defaults_and_enums() {
        let s = json!({"type":"object","properties":{"target":{"type":"string","enum":["screen","window"],"default":"window"},"max_side":{"type":"integer","default":1280}},"required":[],"additionalProperties":false});
        let m = validate(&json!({}), &s).unwrap();
        assert_eq!(m["target"], "window");
        assert_eq!(m["max_side"], 1280);
        let m = validate(&json!({"target":"SCREEN"}), &s).unwrap();
        assert_eq!(m["target"], "screen");
        assert!(validate(&json!({"target":"monitor"}), &s).is_err());
    }

    #[test]
    fn arrays_and_nested_objects() {
        let s = json!({"type":"object","properties":{
            "modifiers":{"type":"array","items":{"type":"string","enum":["cmd","shift"]},"maxItems":2},
            "path":{"type":"array","maxItems":2,"items":{"type":"object","properties":{"x":{"type":"number"},"y":{"type":"number"}},"required":["x","y"],"additionalProperties":false}}
        },"required":[],"additionalProperties":false});
        assert!(validate(
            &json!({"modifiers":["cmd","SHIFT"],"path":[{"x":1,"y":2}]}),
            &s
        )
        .is_ok());
        assert_eq!(
            validate(&json!({"modifiers":["SHIFT"]}), &s).unwrap()["modifiers"][0],
            "shift"
        );
        assert!(validate(&json!({"modifiers":["hyper"]}), &s).is_err());
        assert!(validate(&json!({"modifiers":"cmd"}), &s).is_err());
        assert!(validate(&json!({"modifiers":["cmd","shift","cmd"]}), &s).is_err());
        assert!(validate(&json!({"path":[{"x":1}]}), &s).is_err());
        assert!(validate(&json!({"path":[[1,2]]}), &s).is_err());
        assert!(validate(
            &json!({"path":[{"x":1,"y":1},{"x":1,"y":1},{"x":1,"y":1}]}),
            &s
        )
        .is_err());
    }

    #[test]
    fn boolean_coercion() {
        let s = json!({"type":"object","properties":{"enabled":{"type":"boolean"}},"required":["enabled"],"additionalProperties":false});
        assert_eq!(
            validate(&json!({"enabled":"on"}), &s).unwrap()["enabled"],
            true
        );
        assert!(validate(&json!({"enabled":"maybe"}), &s).is_err());
    }
}
