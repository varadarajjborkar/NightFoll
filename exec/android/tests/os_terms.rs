//! The starter Android term set (spec/proposals/os_terms_android.json) must only use tools the
//! Android executor lists, with arguments that pass the executor's own schema validation. The
//! full contract (80 terms, 12 to 20 core, briefs) applies when the file is promoted to
//! spec/os_terms/android.json and spec/tests/test_os_terms.py is extended with `android`.

use nf_exec_android::{schema, spec};
use serde_json::Value;

const TERMS: &str = include_str!("../../../spec/proposals/os_terms_android.json");

#[test]
fn every_example_call_is_valid_for_the_android_tool_list() {
    let d: Value = serde_json::from_str(TERMS).unwrap();
    assert_eq!(d["platform"], "android");
    let tools = spec::tool_defs();
    let mut calls = 0;
    for t in d["terms"].as_array().unwrap() {
        let id = t["id"].as_str().unwrap();
        assert!(!t["tools"].as_array().unwrap().is_empty(), "{id}");
        for c in t["tools"].as_array().unwrap() {
            let name = c["tool"].as_str().unwrap();
            let def = tools
                .iter()
                .find(|d| d.name == name)
                .unwrap_or_else(|| panic!("{id}: {name} is not an android tool"));
            schema::validate(&c["args"], &def.input_schema)
                .unwrap_or_else(|e| panic!("{id}: {name}: {e}"));
            calls += 1;
        }
    }
    assert!(calls >= 44);
}

#[test]
fn core_terms_have_short_briefs_and_names_are_unique() {
    let d: Value = serde_json::from_str(TERMS).unwrap();
    let terms = d["terms"].as_array().unwrap();
    let core = terms.iter().filter(|t| t["core"] == true).count();
    assert!((12..=20).contains(&core), "{core}");
    let mut names = std::collections::HashSet::new();
    for t in terms {
        assert!(names.insert(t["name"].as_str().unwrap().to_lowercase()));
        if t["core"] == true {
            let n = t["brief"].as_str().unwrap().len();
            assert!(n > 0 && n <= 230, "{}: {n}", t["id"]);
        }
        assert!(t["what"].as_str().unwrap().len() <= 260);
        for s in t["synonyms"].as_array().unwrap() {
            let s = s.as_str().unwrap();
            assert_eq!(s, s.to_lowercase());
        }
    }
}
