use super::*;
use nf_screen::parse_tree;

fn rt<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(f)
}

fn call(w: &World, name: &str, args: Value) -> ToolOutcome {
    rt(w.run(&ToolCall::new(name, args)))
}

fn tree(w: &World) -> Vec<nf_screen::Element> {
    let o = call(w, "ui_tree", json!({}));
    parse_tree(o.data.get("tree").and_then(Value::as_str).unwrap_or(""))
}

fn ref_of(w: &World, role: &str, label: &str) -> String {
    tree(w)
        .into_iter()
        .find(|e| e.role == role && e.label.contains(label))
        .unwrap_or_else(|| panic!("no {role} {label}"))
        .r#ref
}

#[test]
fn an_editor_types_saves_through_a_sheet_and_closes() {
    let w = World::new(WorldSpec::default());
    call(&w, "app_open", json!({"app": "TextEdit"}));
    call(&w, "ui_type", json!({"text": "hello"}));
    let t = tree(&w);
    assert!(t[0].label.contains("Edited"), "{}", t[0].label);
    call(&w, "ui_key", json!({"chord": "cmd+s"}));
    assert!(tree(&w).iter().any(|e| e.role == "Sheet"));
    let r = ref_of(&w, "Button", "Save");
    call(&w, "ui_click", json!({"ref": r}));
    let t = tree(&w);
    assert!(
        !t[0].label.contains("Edited") && t[0].label.contains("Untitled.txt"),
        "{}",
        t[0].label
    );
    call(&w, "ui_key", json!({"chord": "cmd+w"}));
    let f = w.facts();
    assert!(
        f.contains(&"saved:TextEdit:Untitled.txt:hello".to_string()),
        "{f:?}"
    );
    assert!(f.contains(&"closed:TextEdit:saved".to_string()), "{f:?}");
}

#[test]
fn closing_an_unsaved_document_asks_and_nothing_is_discarded_by_cancel() {
    let w = World::new(WorldSpec::default());
    call(&w, "app_open", json!({"app": "TextEdit"}));
    call(&w, "ui_type", json!({"text": "keep me"}));
    call(&w, "ui_key", json!({"chord": "cmd+w"}));
    assert!(tree(&w).iter().any(|e| e.role == "Sheet"));
    let r = ref_of(&w, "Button", "Cancel");
    call(&w, "ui_click", json!({"ref": r}));
    assert!(w.facts().iter().any(|f| f == "doc:TextEdit:keep me"));
    assert!(!w.facts().iter().any(|f| f.starts_with("discarded")));
}

#[test]
fn a_chat_opens_a_contact_and_sends_a_bubble() {
    let w = World::new(WorldSpec::default());
    call(&w, "app_open", json!({"app": "WhatsApp"}));
    let r = ref_of(&w, "Row", "Pranit Shetty");
    call(&w, "ui_click", json!({"ref": r}));
    assert!(tree(&w)
        .iter()
        .any(|e| e.role == "Heading" && e.label == "Pranit Shetty"));
    call(&w, "ui_type", json!({"text": "hi"}));
    call(&w, "ui_key", json!({"chord": "return"}));
    assert!(w.facts().contains(&"sent:Pranit Shetty:hi".to_string()));
    assert!(tree(&w)
        .iter()
        .any(|e| e.label == "hi" && e.role == "StaticText"));
}

#[test]
fn a_browser_searches_and_follows_a_result_to_a_pricing_page() {
    let w = World::new(WorldSpec::default());
    call(&w, "app_open", json!({"app": "Google Chrome"}));
    call(
        &w,
        "browser_open_url",
        json!({"url": "https://www.google.com/search?q=open+router"}),
    );
    let t = tree(&w);
    assert!(t[0].label.starts_with("open router - Google Search"));
    assert!(t.iter().filter(|e| e.role == "Link").count() >= 5);
    let r = ref_of(&w, "Link", "Pricing");
    call(&w, "ui_click", json!({"ref": r}));
    let t = tree(&w);
    assert!(t.iter().any(|e| e.label.contains("per million tokens")));
    assert!(w
        .facts()
        .iter()
        .any(|f| f.ends_with("openrouter.com/pricing")));
}

#[test]
fn a_social_search_shows_suggestions_and_a_click_picks_the_first() {
    let w = World::new(WorldSpec::default());
    call(&w, "app_open", json!({"app": "Comet"}));
    call(&w, "browser_open_url", json!({"url": "https://x.com/home"}));
    let r = ref_of(&w, "SearchField", "Search");
    call(&w, "ui_click", json!({"ref": r}));
    call(&w, "ui_type", json!({"text": "ai news"}));
    let items: Vec<_> = tree(&w)
        .into_iter()
        .filter(|e| e.role == "ListItem")
        .collect();
    assert_eq!(items.len(), 4);
    call(&w, "ui_click", json!({"ref": items[0].r#ref}));
    assert!(w
        .facts()
        .iter()
        .any(|f| f.starts_with("selected:Comet:Ai News")));
}

#[test]
fn a_sent_search_shows_results_that_are_not_the_suggestions() {
    let w = World::new(WorldSpec::default());
    call(&w, "app_open", json!({"app": "Comet"}));
    call(&w, "browser_open_url", json!({"url": "https://x.com/home"}));
    let r = ref_of(&w, "SearchField", "Search");
    call(&w, "ui_click", json!({"ref": r}));
    call(&w, "ui_type", json!({"text": "ai news"}));
    call(&w, "ui_key", json!({"chord": "return"}));
    let first = tree(&w)
        .into_iter()
        .find(|e| e.role == "Link")
        .expect("a result");
    call(&w, "ui_click", json!({"ref": first.r#ref}));
    assert!(w.facts().iter().any(|f| f == "selected:Comet:Ai News"));
}

#[test]
fn a_fault_makes_only_its_attempts_misbehave() {
    let w = World::new(WorldSpec::default());
    w.arm(Fault::NoEffect, 1);
    w.begin_attempt();
    call(&w, "app_open", json!({"app": "Notes"}));
    assert_ne!(
        w.facts().iter().find(|f| f.starts_with("front:")).unwrap(),
        "front:Notes"
    );
    w.begin_attempt();
    call(&w, "app_open", json!({"app": "Notes"}));
    assert!(w.facts().contains(&"front:Notes".to_string()));
}

#[test]
fn a_wrong_target_opens_the_next_contact() {
    let w = World::new(WorldSpec::default());
    call(&w, "app_open", json!({"app": "WhatsApp"}));
    let r = ref_of(&w, "Row", "Pranit Shetty");
    w.arm(Fault::WrongTarget, 1);
    w.begin_attempt();
    call(&w, "ui_click", json!({"ref": r}));
    assert!(w.facts().contains(&"chat:Prajwal Rao".to_string()));
}

#[test]
fn a_slow_page_shows_loading_for_two_reads() {
    let w = World::new(WorldSpec::default());
    call(&w, "app_open", json!({"app": "Safari"}));
    w.arm(Fault::SlowLoad, 1);
    w.begin_attempt();
    call(
        &w,
        "browser_open_url",
        json!({"url": "https://example.com/pricing"}),
    );
    assert!(tree(&w).iter().any(|e| e.label == "Loading..."));
    assert!(tree(&w).iter().any(|e| e.label == "Loading..."));
    assert!(tree(&w).iter().any(|e| e.label == "Pricing"));
}

#[test]
fn windows_names_work_too() {
    let w = World::new(WorldSpec {
        platform: Platform::Win,
        front: "Terminal".into(),
        ..WorldSpec::default()
    });
    assert!(call(&w, "app_open", json!({"app": "TextEdit"}))
        .error
        .is_some());
    call(&w, "app_open", json!({"app": "Notepad"}));
    call(&w, "ui_type", json!({"text": "x"}));
    assert!(tree(&w)[0].label.starts_with("*Untitled"));
    call(&w, "ui_key", json!({"chord": "ctrl+s"}));
    let t = tree(&w);
    assert!(t.iter().any(|e| e.role == "Dialog" && e.label == "Save As"));
}

#[test]
fn a_menu_item_does_what_its_shortcut_does() {
    let w = World::new(WorldSpec::default());
    call(&w, "app_open", json!({"app": "TextEdit"}));
    call(&w, "ui_type", json!({"text": "menu note"}));
    let o = call(&w, "menu_select", json!({"path": ["File", "Save\u{2026}"]}));
    assert!(o.ok);
    assert!(tree(&w).iter().any(|e| e.role == "Sheet"));
    let r = ref_of(&w, "Button", "Save");
    call(&w, "ui_click", json!({"ref": r}));
    call(&w, "menu_select", json!({"path": ["File", "Close"]}));
    let f = w.facts();
    assert!(
        f.contains(&"saved:TextEdit:Untitled.txt:menu note".to_string()),
        "{f:?}"
    );
    assert!(!call(&w, "menu_select", json!({"path": ["File", "Teleport"]})).ok);
    let l = call(&w, "menu_list", json!({}));
    assert!(l.ok && l.data.contains_key("titles"));
}
