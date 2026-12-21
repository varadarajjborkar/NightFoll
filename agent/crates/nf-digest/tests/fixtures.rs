//! The digest over the real and recorded trees of other crates: budget, speed, ids, and that it
//! says the same kind of thing for apps that have nothing in common.

use nf_digest::{DigestInput, Digester, Fact, TabInfo};
use std::path::PathBuf;

fn trees() -> Vec<(String, String)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut out = Vec::new();
    for dir in [
        root.join("../nf-screen/tests/fixtures"),
        root.join("../../../exec/android/tests/fixtures"),
    ] {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for f in rd.flatten() {
            let p = f.path();
            if p.extension().is_some_and(|e| e == "tree") {
                out.push((
                    p.file_name().unwrap().to_string_lossy().to_string(),
                    std::fs::read_to_string(&p).unwrap(),
                ));
            }
        }
    }
    out.sort();
    out
}

fn input<'a>(tree: &'a str, request: &'a str) -> DigestInput<'a> {
    DigestInput {
        tree,
        front_app: Some("App"),
        request,
        ..DigestInput::default()
    }
}

#[test]
fn every_tree_fits_the_budget_and_builds_fast() {
    let all = trees();
    assert!(all.len() >= 30, "fixtures found: {}", all.len());
    for (name, tree) in &all {
        let mut d = Digester::new();
        let out = d.build(&input(tree, "open the first one"));
        assert!(!out.text.is_empty(), "{name}");
        assert!(out.tokens <= 600, "{name}: {} tokens", out.tokens);
        assert!(out.build_us < 100_000, "{name}: {} us", out.build_us);
        assert!(!out.text.contains('\u{2014}'), "{name}");
        assert!(!out.text.ends_with('\n'), "{name}");
    }
}

#[test]
fn every_id_resolves_to_a_ref_of_the_tree() {
    for (name, tree) in trees() {
        let mut d = Digester::new();
        let out = d.build(&input(&tree, ""));
        for e in &out.entries {
            assert!(
                tree.lines()
                    .any(|l| l.trim_start().starts_with(&format!("{} ", e.r#ref))),
                "{name}: {e:?}"
            );
            assert!(out.text.contains(&e.id), "{name}: {} not in text", e.id);
        }
    }
}

/// A Wi-Fi style settings list of 60 rows plus chrome, as a macOS tree: the 400-node default.
fn big_settings() -> String {
    let mut t = String::from("e1 Window \"Wi-Fi\" @100,40,900,700\n e2 Button \"Back\" @110,50,28,28\n e3 SearchField \"Search\" @120,90,200,28\n");
    for i in 0..60 {
        let y = 130 + i * 40;
        t.push_str(&format!(
            " e{} Row \"Network {} | Secured\" @300,{y},640,36\n",
            10 + i,
            i
        ));
        t.push_str(&format!(
            "  e{} Button \"Info {}\" @900,{y},28,28\n",
            100 + i,
            i
        ));
    }
    t.push_str(" e300 CheckBox \"Wi-Fi\" @320,100,60,28 [selected]\n");
    t
}

#[test]
fn a_long_list_is_counted_and_the_named_row_is_shown() {
    let tree = big_settings();
    let mut d = Digester::new();
    let out = d.build(&input(&tree, "connect to network 12"));
    assert!(out.text.contains("list: 60 rows"), "{}", out.text);
    assert!(
        out.text.contains("\"Network 12 | Secured\""),
        "{}",
        out.text
    );
    assert!(out.text.contains("16 on screen"), "{}", out.text);
    // A row that is in the tree but scrolled out of the window is not offered as a target.
    let far = d.build(&input(&tree, "connect to network 47"));
    assert!(!far.text.contains("Network 47"), "{}", far.text);
    assert!(out.tokens <= 600, "{}", out.tokens);
}

#[test]
fn ids_stay_the_same_after_a_rebuild_and_after_rows_move() {
    let tree = big_settings();
    let mut d = Digester::new();
    let a = d.build(&input(&tree, "connect to network 3"));
    let id_of = |dg: &nf_digest::Digest, label: &str| {
        dg.entries
            .iter()
            .find(|e| e.label.starts_with(label))
            .map(|e| e.id.clone())
    };
    let first = id_of(&a, "Network 3 ").expect("row cited");
    // Same screen read again, a different request: the row keeps its id.
    let b = d.build(&input(&tree, "connect to network 3 please"));
    assert_eq!(id_of(&b, "Network 3 "), Some(first.clone()));
    // The tree is re-read: every ref changes, the id stays.
    let moved = tree.replace("e13 ", "e913 ");
    let c = d.build(&input(&moved, "connect to network 3"));
    assert_eq!(id_of(&c, "Network 3 "), Some(first.clone()));
    assert_eq!(c.resolve(&first).unwrap().r#ref, "e913");
    let mut args = serde_json::json!({"ref": first});
    assert!(c.rewrite_ref(&mut args));
    assert_eq!(args["ref"], "e913");
    // A plain executor ref is left alone.
    let mut plain = serde_json::json!({"ref": "e5"});
    assert!(!c.rewrite_ref(&mut plain));
}

#[test]
fn tabs_and_recent_actions_come_from_the_host() {
    let tabs = vec![
        TabInfo {
            index: 1,
            title: "GitHub - nightfoll".into(),
            active: false,
        },
        TabInfo {
            index: 2,
            title: "Inbox (3)".into(),
            active: true,
        },
    ];
    let recent = vec![Fact {
        call: "ui_type{\"text\":\"hello\"}".into(),
        ok: true,
        note: "typed 5 characters".into(),
    }];
    let mut d = Digester::new();
    let out = d.build(&DigestInput {
        tree: "e1 Window \"Inbox\" @0,0,1200,800\n e2 Button \"Compose\" @20,100,80,30",
        front_app: Some("Browser"),
        window_title: Some("Inbox"),
        tabs: &tabs,
        recent: &recent,
        ..DigestInput::default()
    });
    assert!(
        out.text
            .contains("tabs (2): t1 \"GitHub - nightfoll\", t2 \"Inbox (3)\" *"),
        "{}",
        out.text
    );
    assert!(out.text.contains("did: ui_type{"), "{}", out.text);
    assert!(out.text.contains("window: \"Inbox\""));
}

#[test]
fn a_dialog_and_a_menu_are_named_first() {
    let all = trees();
    let sheet = &all
        .iter()
        .find(|(n, _)| n == "safari_sheet.tree")
        .unwrap()
        .1;
    let mut d = Digester::new();
    let out = d.build(&input(sheet, ""));
    let lines: Vec<&str> = out.text.lines().collect();
    assert!(lines[2].starts_with("sheet is open"), "{}", out.text);
    assert!(lines[2].contains("Allow"), "{}", out.text);
    let menu = &all
        .iter()
        .find(|(n, _)| n == "whatsapp_menu.tree")
        .unwrap()
        .1;
    let out = d.build(&input(menu, ""));
    assert!(out.text.contains("menu open:"), "{}", out.text);
}

#[test]
fn an_empty_or_junk_tree_gives_an_empty_digest() {
    let mut d = Digester::new();
    assert!(d.build(&input("", "x")).text.is_empty());
    assert!(d.build(&input("not a tree\nat all", "x")).text.is_empty());
}

#[test]
fn a_password_value_never_reaches_the_digest() {
    let tree = "e1 Window \"Sign in\" @0,0,800,600\n e2 TextField \"Password\" =\"hunter2\" @100,100,300,30\n e3 TextField \"Email\" =\"a@b.c\" @100,150,300,30";
    let mut d = Digester::new();
    let out = d.build(&input(tree, ""));
    assert!(!out.text.contains("hunter2"), "{}", out.text);
    assert!(out.text.contains("hidden"));
    assert!(out.text.contains("a@b.c"));
}

/// A web page at the executor's default of 400 nodes: a tab strip, a toolbar, a sidebar of links, a
/// feed of 80 cards (link, text, two buttons) and a footer of links.
#[test]
fn four_hundred_nodes_fit_the_budget_and_build_fast() {
    let mut t = String::from("e1 Window \"Feed\" @0,30,1440,870\n");
    let mut n = 2;
    let mut add = |s: String| {
        t.push_str(&s.replace("{n}", &n.to_string()));
        n += 1;
    };
    for i in 0..5 {
        add(format!(
            " e{{n}} Tab \"Tab {i}\" @{},34,200,32\n",
            80 + i * 204
        ));
    }
    for (i, b) in ["Back", "Forward", "Reload"].iter().enumerate() {
        add(format!(
            " e{{n}} Button \"{b}\" @{},80,28,28\n",
            20 + i * 36
        ));
    }
    add(" e{n} TextField \"Address and search bar\" @130,78,900,32\n".to_string());
    for i in 0..12 {
        add(format!(
            " e{{n}} Link \"Topic {i}\" @20,{},180,24\n",
            140 + i * 30
        ));
    }
    for i in 0..90 {
        let y = 140 + i * 90;
        add(format!(
            " e{{n}} Link \"Post title number {i} about something\" @260,{y},700,28\n"
        ));
        add(format!(
            " e{{n}} StaticText \"posted by user{i} 3h ago\" @260,{},400,20\n",
            y + 30
        ));
        add(format!(" e{{n}} Button \"Upvote\" @260,{},60,24\n", y + 56));
        add(format!(
            " e{{n}} Button \"Comments {i}\" @330,{},90,24\n",
            y + 56
        ));
    }
    for i in 0..30 {
        add(format!(
            " e{{n}} Link \"Footer {i}\" @{},880,90,18\n",
            20 + i * 45
        ));
    }
    let mut d = Digester::new();
    let out = d.build(&input(&t, "open the comments of post 7"));
    assert!(out.elements >= 400, "{}", out.elements);
    assert!(out.tokens <= 600, "{}: {}", out.tokens, out.text);
    assert!(out.build_us < 100_000, "{} us", out.build_us);
    println!(
        "400 nodes: {} tokens, {} us, level {}",
        out.tokens, out.build_us, out.level
    );
}
