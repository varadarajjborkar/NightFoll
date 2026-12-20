#![allow(dead_code, missing_docs)]
//! Shared helpers of the fixture tests.

use nf_screen::{parse_tree, Affordance, Element};
use std::path::Path;

pub mod sim;

/// Read `tests/fixtures/<name>.tree`: the tree text without the notes, and the expected
/// affordance of each element line.
pub fn load(name: &str) -> (String, Vec<Option<Affordance>>) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(format!("{name}.tree"));
    let raw = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
    let mut tree = String::new();
    let mut want: Vec<Option<Affordance>> = Vec::new();
    for line in raw.lines() {
        let (body, note) = match line.rsplit_once("  # ") {
            Some((b, n)) => (b, Some(n.trim())),
            None => (line, None),
        };
        tree.push_str(body);
        tree.push('\n');
        if body.trim_start().starts_with('e') {
            want.push(Some(match note {
                Some(n) => Affordance::from_name(n).unwrap_or_else(|| panic!("note {n:?}")),
                None => Affordance::Unknown,
            }));
        }
    }
    (tree, want)
}

/// The elements of a fixture.
pub fn elements(name: &str) -> Vec<Element> {
    parse_tree(&load(name).0)
}
