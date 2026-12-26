//! One long sentence over a form (`agent/parts.rs`), with a stand-in for the model.
use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply, MockState, MockWindow};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, LetterMode, Letters, RequestReport};
use serde_json::{json, Value};
use std::sync::Arc;

const ALARM: &str = "e1 TextField \"Time\" @500,160,380,32\n e2 TextField \"Label\" @500,208,380,32\n e3 RadioButton \"Weekdays\" @500,256,120,28\n e4 CheckBox \"Snooze\" =\"1\" @500,304,380,28\n e5 Button \"Save\" @500,360,140,34";

/// Two pages: the box and the button of the second stand where those of the first stood.
const PAGE_1: &str = "e21 TextField \"Your name\" @500,160,380,32\n e22 Button \"Next\" @650,400,140,34\n e28 CheckBox \"News\" =\"0\" @500,304,380,28";
const PAGE_2: &str = "e23 TextField \"Village\" @500,160,380,32\n e24 Button \"Next\" @650,400,140,34\n e29 CheckBox \"News\" =\"0\" @500,304,380,28";

/// A wizard of one box a page: no page is a form by itself, and "Next" stands where it stood.
const WIZ_1: &str =
    "e51 TextField \"Your name\" @500,160,380,32\n e52 Button \"Next\" @650,400,140,34";
const WIZ_2: &str =
    "e53 TextField \"Village\" @500,160,380,32\n e52 Button \"Next\" @650,400,140,34";

/// A list: one box and a button that adds what stands in it. No form.
const LIST: &str = "e41 TextField \"New item\" @500,600,380,32\n e42 Button \"Add\" @900,600,80,32";

/// A page and the one after it, whose button has the same number and another name.
const ONE_PAGE: &str = "e31 TextField \"Your name\" @500,160,380,32\n e32 Button \"Next\" @650,400,140,34\n e38 CheckBox \"News\" =\"0\" @500,304,380,28";

thread_local! {
    /// The reads of the screen in the last run on this thread.
    static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn look(left: &str, next: &str, on: usize, text: &str) -> Value {
    json!({"have": "", "left": left, "next": next, "on": on, "text": text})
}

/// What was pressed and typed, and the prompts of the looks.
async fn run(
    said: &str,
    parts: bool,
    plan: Vec<(&str, Value)>,
    looks: Vec<Value>,
) -> (RequestReport, Vec<String>, Vec<String>) {
    run_on(ALARM, said, parts, plan, looks).await
}

async fn run_on(
    tree: &str,
    said: &str,
    parts: bool,
    plan: Vec<(&str, Value)>,
    looks: Vec<Value>,
) -> (RequestReport, Vec<String>, Vec<String>) {
    let mock = MockExecutor::from_state(MockState {
        running: vec!["Rooster".into()],
        windows: vec![MockWindow {
            app: "Rooster".into(),
            title: "New alarm".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["Rooster".into()]),
        ui_tree: Some(tree.into()),
        ..MockState::default()
    });
    mock.set_args_hook(Arc::new(|name: &str, a: &Value, s: &mut MockState| {
        let tree = s.ui_tree.clone().unwrap_or_default();
        let text = a["text"].as_str().unwrap_or("");
        s.ui_tree = Some(match (name, a["ref"].as_str()) {
            ("ui_type", Some("e1")) => {
                tree.replace("\"Time\" @", &format!("\"Time\" =\"{text}\" @"))
            }
            ("ui_type", Some("e21")) => tree.replace("name\" @", &format!("name\" =\"{text}\" @")),
            ("ui_type", Some("e23")) => {
                tree.replace("\"Village\" @", &format!("\"Village\" =\"{text}\" @"))
            }
            ("ui_type", Some("e31")) => tree.replace("name\" @", &format!("name\" =\"{text}\" @")),
            ("ui_click", Some("e32")) if tree.contains("Next") => {
                "e32 Button \"Finish\" @650,400,140,34\n e33 StaticText \"Check\" @500,160,380,32"
                    .into()
            }
            // One box and a button that takes what stands in it and empties the box.
            ("ui_type", Some("e41")) => {
                tree.replacen(" @500,600", &format!(" =\"{text}\" @500,600"), 1)
            }
            ("ui_click", Some("e42")) => {
                let sent = tree
                    .split(" =\"")
                    .nth(1)
                    .and_then(|r| r.split('"').next())
                    .unwrap_or("")
                    .to_string();
                let cleared = tree.replace(&format!(" =\"{sent}\" @500,600"), " @500,600");
                format!("{cleared}\n e49 StaticText \"{sent}\" @100,300,300,20")
            }
            ("ui_type", Some("e51")) => tree.replace("name\" @", &format!("name\" =\"{text}\" @")),
            ("ui_type", Some("e53")) => {
                tree.replace("\"Village\" @", &format!("\"Village\" =\"{text}\" @"))
            }
            ("ui_click", Some("e52")) if tree.contains("Village") => {
                "e55 Button \"Finish\" @650,400,140,34\n e56 StaticText \"Check\" @500,160,380,32"
                    .into()
            }
            ("ui_click", Some("e52")) => WIZ_2.into(),
            ("ui_click", Some("e55")) => "e57 StaticText \"All set\" @500,160,380,32".into(),
            ("ui_click", Some("e22")) => PAGE_2.into(),
            ("ui_click", Some("e24")) => "e25 StaticText \"All set\" @500,160,380,32".into(),
            ("ui_type", Some("e2")) => {
                tree.replace("\"Label\" @", &format!("\"Label\" =\"{text}\" @"))
            }
            ("ui_click", Some("e3")) => tree.replace("28\n e4", "28 [selected]\n e4"),
            ("ui_click", Some("e5")) => format!("{tree}\n e9 StaticText \"Saved\" @100,400,90,40"),
            _ => tree,
        });
    }));
    let llm = MockOpenAi::start().await;
    // The rules may press the first thing themselves: then no plan is asked for.
    if !plan.is_empty() {
        llm.push(MockReply::ToolCalls(
            plan.into_iter().map(|(n, a)| (n.to_string(), a)).collect(),
        ));
    }
    for l in looks {
        llm.push(MockReply::Text(l.to_string()));
    }
    let mut cfg = Config::default();
    cfg.planner.host.base_url = llm.base_url();
    cfg.planner.host.timeout_ms = 3000;
    cfg.telemetry.enabled = false;
    cfg.executor.call_timeout_ms = 3000;
    cfg.perception.settle_ms = 10;
    cfg.perception.start_wait_ms = 10;
    cfg.perception.settle_cap_ms = 50;
    let mut a = Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock.clone()),
            confirmer: Arc::new(FixedConfirmer(Answer::Yes)),
            installed_override: mock.state().installed,
            previous_installed: None,
        },
    )
    .await
    .unwrap();
    a.set_finish_requests(true);
    a.set_parts(parts);
    // The rules that leave a look out are on in every test here: none may end a form early.
    a.set_letters(Letters {
        enough: LetterMode::On,
        ..Letters::default()
    });
    let r = a.handle(Transcript::from_text(said)).await;
    let reads = mock.calls().iter().filter(|c| c.name == "ui_tree").count();
    READS.with(|r| r.set(reads));
    let acts = mock
        .calls()
        .into_iter()
        .filter(|c| ["ui_click", "ui_type"].contains(&c.name.as_str()))
        .map(|c| {
            format!(
                "{} {}{}",
                c.name,
                c.arguments["ref"].as_str().unwrap_or("-"),
                c.arguments["text"]
                    .as_str()
                    .map(|t| format!(" {t}"))
                    .unwrap_or_default()
            )
        })
        .collect();
    let looks = llm
        .requests()
        .iter()
        .filter(|r| {
            r["messages"][0]["content"]
                .as_str()
                .unwrap_or("")
                .contains("one step at a time")
        })
        .filter_map(|r| {
            r["messages"]
                .as_array()?
                .last()?
                .get("content")?
                .as_str()
                .map(str::to_string)
        })
        .collect();
    (r, acts, looks)
}

/// The plan presses Save at once: the time goes in first, and Save is pressed once.
#[tokio::test]
async fn a_button_that_confirms_waits_for_the_values() {
    let save = || vec![("ui_click", json!({"ref": "e5"}))];
    let looks = vec![
        look("the time, then save", "type", 1, "6:15"),
        look("save it", "click", 5, ""),
        look("", "none", 0, ""),
    ];
    let said = "Make the time six fifteen and save it";
    let (r, acts, seen) = run(said, true, save(), looks).await;
    assert_eq!(acts, ["ui_type e1 6:15", "ui_click e5"], "{}", r.render());
    assert!(seen[0].contains("no box holds the 6"), "{}", seen[0]);
    assert!(!seen[1].contains("no box holds"), "{}", seen[1]);
    let (_, acts, _) = run(said, false, save(), Vec::new()).await;
    assert_eq!(acts[0], "ui_click e5", "off, the plan runs as it is");
}

/// What is owed is asked for once. A model that can not place it is not driven on.
#[tokio::test]
async fn what_can_not_be_placed_is_not_asked_for_again() {
    let looks = vec![
        look("the label", "type", 2, "gym"),
        look("", "none", 0, ""),
        look("again", "click", 4, ""),
    ];
    let (r, acts, seen) = run(
        "Weekdays, label gym, and 40 of something",
        true,
        vec![("ui_click", json!({"ref": "e3"}))],
        looks,
    )
    .await;
    assert_eq!(
        acts,
        ["ui_click e3", "ui_type e2 gym"],
        "{:?} {:?} {seen:?}",
        r.rules,
        r.looks
    );
    assert_eq!(seen.len(), 2);
}

/// Both pages are filled in, although the model wants the second value in the first box.
#[tokio::test]
async fn a_form_of_two_pages_is_filled_in_to_its_end() {
    let looks = vec![
        look("the name", "type", 1, "Greta"),
        look("the village", "type", 1, "Birkholm"),
        look("on to the village", "click", 2, ""),
        look("the village", "type", 1, "Birkholm"),
        look("finish", "click", 2, ""),
        look("", "none", 0, ""),
    ];
    let plan = vec![("ui_type", json!({"text": "Greta"}))];
    let said = "Name Greta, village Birkholm, and finish the setup";
    let (r, acts, _) = run_on(PAGE_1, said, true, plan, looks).await;
    let want = [
        "ui_type e21 Greta",
        "ui_click e22",
        "ui_type e23 Birkholm",
        "ui_click e24",
    ];
    assert_eq!(acts, want, "{:?} {:?}", r.rules, r.looks);
}

/// "Next" was asked for once, and a button of that name stands on the next page too.
#[tokio::test]
async fn one_page_on_is_one_page_on() {
    let looks = vec![
        look("the name", "type", 1, "Hugo"),
        look("on", "click", 2, ""),
        look("on", "click", 2, ""),
        look("on", "click", 2, ""),
    ];
    let plan = vec![("ui_type", json!({"text": "Hugo"}))];
    let said = "Enter Hugo as my name and go to the next step";
    let (r, acts, _) = run_on(PAGE_1, said, true, plan, looks).await;
    assert_eq!(
        acts,
        ["ui_type e21 Hugo", "ui_click e22"],
        "{:?} {:?}",
        r.rules,
        r.looks
    );
}

/// "Finish" of the last page stands under the number "Next" had: it is another button.
#[tokio::test]
async fn the_button_of_the_last_page_is_not_a_repeat() {
    let looks = vec![
        look("the name", "type", 1, "Greta"),
        look("on", "click", 2, ""),
        look("finish", "click", 1, ""),
        look("", "none", 0, ""),
    ];
    let plan = vec![("ui_type", json!({"text": "Greta"}))];
    let said = "Name Greta, and finish the setup";
    let (r, acts, _) = run_on(ONE_PAGE, said, true, plan, looks).await;
    let want = ["ui_type e31 Greta", "ui_click e32", "ui_click e32"];
    assert_eq!(acts, want, "{:?} {:?}", r.rules, r.looks);
}

/// "Hit rename" is the second act: the first one is not left out for it.
#[tokio::test]
async fn a_button_named_last_is_not_pressed_first() {
    let looks = vec![
        look("the label, then save", "type", 2, "gym"),
        look("save", "click", 5, ""),
        look("", "none", 0, ""),
    ];
    let plan = vec![("ui_type", json!({"text": "gym"}))];
    let said = "Okay, make it gym and hit save";
    let (r, acts, _) = run(said, true, plan, looks).await;
    let want = ["ui_type e2 gym", "ui_click e5"];
    assert_eq!(acts, want, "{:?} {:?}", r.rules, r.looks);
}

/// A box to tick that was named in full is found, whatever else the sentence says.
#[tokio::test]
async fn a_box_named_in_full_is_not_missing() {
    let looks = vec![
        look("the label, then snooze", "type", 2, "gym"),
        look("snooze", "click", 4, ""),
        look("", "none", 0, ""),
    ];
    let plan = vec![("ui_type", json!({"text": "gym"}))];
    let said = "Type gym there as label and tick snooze";
    let (r, acts, _) = run_on(&ALARM.replace("=\"1\"", "=\"0\""), said, true, plan, looks).await;
    let want = ["ui_type e2 gym", "ui_click e4"];
    assert_eq!(acts, want, "{:?} {:?}", r.rules, r.looks);
}

/// No form: the button took what stood in the box, and a value typed after it does not make it
/// new. "Add it" was asked once (in a chat it would be Send pressed twice).
#[tokio::test]
async fn a_button_that_took_something_is_not_pressed_again() {
    let looks = vec![
        look("add it", "click", 2, ""),
        look("the item", "type", 1, "eggs"),
        look("add it", "click", 2, ""),
        look("", "none", 0, ""),
        look("", "none", 0, ""),
    ];
    let plan = vec![("ui_type", json!({"ref": "e41", "text": "oat milk"}))];
    let said = "Type oat milk and eggs and add it";
    let (r, acts, _) = run_on(LIST, said, true, plan, looks).await;
    let adds = acts.iter().filter(|a| *a == "ui_click e42").count();
    assert_eq!(adds, 1, "{acts:?} {:?} {:?}", r.rules, r.looks);
}

/// The form is read once for a sentence, as the request's own read: with parts on, a sentence
/// reads the screen no more often than with them off (before, a form sentence read it once more
/// and "open Safari and go to the news" twice more).
#[tokio::test]
async fn a_sentence_reads_the_screen_no_more_than_before() {
    for (tree, said) in [
        (ALARM, "open Safari and go to the news"),
        (ALARM, "scroll down and click the first one"),
        (
            ALARM,
            "Set it for seven thirty, call it gym, and repeat it on weekdays",
        ),
        (ALARM, "label gym and save"),
        (LIST, "Type oat milk and eggs and add it"),
        (LIST, "put oat milk in the box and press add"),
    ] {
        let mut n = [0; 2];
        for (i, on) in [false, true].into_iter().enumerate() {
            let plan = vec![("ui_click", json!({"ref": "e42"}))];
            let _ = run_on(tree, said, on, plan, vec![look("", "none", 0, "")]).await;
            n[i] = READS.with(|r| r.get());
        }
        assert!(n[1] <= n[0], "{said}: {} reads off, {} on", n[0], n[1]);
    }
}

/// Pages of one box each: after the page turned, "Next" of the new page is another button, and
/// the setup is finished.
#[tokio::test]
async fn a_wizard_of_single_boxes_is_finished() {
    let looks = vec![
        look("on", "click", 2, ""),
        look("the village", "type", 1, "Birkholm"),
        look("on", "click", 2, ""),
        look("finish", "click", 1, ""),
        look("", "none", 0, ""),
    ];
    let plan = vec![("ui_type", json!({"ref": "e51", "text": "Greta"}))];
    let said = "Name Greta, village Birkholm, and finish the setup";
    let (r, acts, _) = run_on(WIZ_1, said, true, plan, looks).await;
    let want = [
        "ui_type e51 Greta",
        "ui_click e52",
        "ui_type e53 Birkholm",
        "ui_click e52",
        "ui_click e55",
    ];
    assert_eq!(acts, want, "{:?} {:?}", r.rules, r.looks);
}

/// The look forgot the choice and pressed Save. Nothing else is missing by its word, and still the
/// screen is looked at again: "Weekdays" was said and is not taken. Asked for once is not done.
#[tokio::test]
async fn no_look_is_left_out_while_something_is_owed() {
    let looks = || {
        vec![
            look("save it", "click", 5, ""),
            look("weekdays", "click", 3, ""),
            look("", "none", 0, ""),
        ]
    };
    let said = "Save the weekdays alarm as gym";
    let plan = || vec![("ui_type", json!({"ref": "e2", "text": "gym"}))];
    let (r, acts, seen) = run(said, true, plan(), looks()).await;
    let want = ["ui_type e2 gym", "ui_click e5", "ui_click e3"];
    assert_eq!(acts, want, "{:?} {:?}", r.rules, r.looks);
    assert_eq!(seen.len(), 3);
    assert!(
        seen[0].contains("\"Weekdays\" is not chosen"),
        "{}",
        seen[0]
    );
}

/// The windows and what is in them are kept for a moment. The look a sentence begins with never
/// takes what the request before it saw: the page may be another one by then.
#[tokio::test]
async fn a_sentence_does_not_begin_with_the_screen_of_the_one_before() {
    let seen = |r: &str| {
        json!({
            "front": {"app": "Rooster", "pid": 1},
            "windows": [{"id": 1, "pid": 1, "app": "Rooster", "title": "New alarm", "x": 0, "y": 0,
                "w": 1200, "h": 800, "visible": 1.0, "focused": true, "minimized": false}],
            "trees": [{"window": 1, "tree": format!(
                "e1 TextField \"Time\" @500,160,380,32\n {r} Button \"Save\" @500,360,140,34")}]
        })
    };
    let mock = MockExecutor::from_state(MockState {
        running: vec!["Rooster".into()],
        windows: vec![MockWindow {
            app: "Rooster".into(),
            title: "New alarm".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["Rooster".into()]),
        attention: Some(seen("e5")),
        ..MockState::default()
    });
    let llm = MockOpenAi::start().await;
    llm.set_fallback(|_| MockReply::Text(look("", "none", 0, "").to_string()));
    let mut cfg = Config::default();
    cfg.planner.host.base_url = llm.base_url();
    cfg.telemetry.enabled = false;
    cfg.perception.settle_ms = 10;
    cfg.perception.start_wait_ms = 10;
    cfg.perception.settle_cap_ms = 50;
    let mut a = Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock.clone()),
            confirmer: Arc::new(FixedConfirmer(Answer::No)),
            installed_override: mock.state().installed,
            previous_installed: None,
        },
    )
    .await
    .unwrap();
    a.set_finish_requests(true);
    a.set_parts(true);
    for want in ["e5", "e77"] {
        mock.with_state(|s| s.attention = Some(seen(want)));
        let r = a
            .handle(Transcript::from_text("click on Save for me please"))
            .await;
        let on = r.calls.iter().find(|c| c.tool == "ui_click");
        assert_eq!(
            on.map(|c| c.args["ref"].clone()),
            Some(json!(want)),
            "{:?} {}",
            r.rules,
            r.message
        );
    }
}
