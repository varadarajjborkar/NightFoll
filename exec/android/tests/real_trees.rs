//! Real YouTube trees (a Galaxy M13, 1080x2408), anonymised: every handle is a synthetic one,
//! structure, classes, bounds and content descriptions are as the phone gave them. The tree text
//! the agent receives is pinned in a golden file next to each dump, so the agent's tests (in
//! `nf-screen`) parse the executor's real output. Regenerate with `NF_BLESS=1 cargo test`.

use nf_exec_android::uitree::{parse_hierarchy, render, RenderOpts};

fn check(name: &str, xml: &str) {
    let h = parse_hierarchy(xml).expect("the dump parses");
    let r = render(
        &h,
        &RenderOpts {
            max_depth: 12,
            max_nodes: 400,
            screen: (1080, 2408),
        },
    );
    let path = format!("{}/tests/fixtures/{name}.tree", env!("CARGO_MANIFEST_DIR"));
    let text = format!("{}\n", r.text);
    if std::env::var("NF_BLESS").is_ok() {
        std::fs::write(&path, &text).unwrap();
    }
    let want = std::fs::read_to_string(&path).expect("golden tree file");
    assert_eq!(text, want, "{name}: run with NF_BLESS=1 to regenerate");
    assert!(!r.truncated, "{name} must fit the node limit");
}

#[test]
fn the_comments_sheet_tree_is_pinned() {
    check(
        "yt_comments_open",
        include_str!("fixtures/yt_comments_open.xml"),
    );
}

#[test]
fn the_watch_page_without_a_sheet_tree_is_pinned() {
    check(
        "yt_watch_no_sheet",
        include_str!("fixtures/yt_watch_no_sheet.xml"),
    );
}
