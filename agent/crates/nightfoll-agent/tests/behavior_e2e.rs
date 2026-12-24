//! Agent decisions from the 2026-12-21 demos: cancel and negation, remarks versus commands, the
//! tab undo, chains, contacts, stale retries, fragments and dictation. Mock executor only;
//! nothing touches the real machine. Utterances paraphrase the demo (slurs replaced); each case
//! has variants that are in no log and a second app.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply, MockState, MockWindow};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport, Route};
use serde_json::json;
use serde_json::Value;
use std::sync::Arc;

const CHATS: &str = "e1 Button \"New chat\" @10,10,30,30\n e2 SearchField \"Search\" @50,10,200,30\n e3 Row \"Mum | tell me when you land | 10:42\" @0,100,300,60\n e4 Row \"Priya Sharma | ok | Yesterday\" @0,160,300,60\n e5 Row \"Aryan Morkar | see you | Monday\" @0,220,300,60\n e6 TextArea \"Type a message\" @310,500,400,40\n e7 Button \"Send\" @720,500,40,40";

fn state(app: &str, tree: &str) -> MockState {
    MockState {
        running: vec![app.into(), "Finder".into()],
        windows: vec![MockWindow {
            app: app.into(),
            title: app.into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec![app.into(), "Finder".into()]),
        ui_tree: Some(tree.into()),
        ..MockState::default()
    }
}

async fn agent(mock: MockExecutor) -> Agent {
    agent_with(mock, None).await
}

async fn agent_with(mock: MockExecutor, planner: Option<&MockOpenAi>) -> Agent {
    let mut cfg = Config::default();
    if let Some(p) = planner {
        cfg.planner.host.base_url = p.base_url();
        cfg.planner.host.timeout_ms = 3000;
    }
    cfg.telemetry.enabled = false;
    // These tests pin how a request is split and ordered on a static mock machine whose screen
    // never changes; the verified task path has its own tests in task_e2e.rs.
    cfg.chains.tasks = false;
    if planner.is_none() {
        cfg.planner.host.timeout_ms = 500;
    }
    cfg.executor.call_timeout_ms = 3000;
    cfg.safety.floor.click_pacing_ms = 0;
    cfg.perception.settle_ms = 10;
    cfg.perception.start_wait_ms = 10;
    cfg.perception.settle_cap_ms = 50;
    let inst = mock.state().installed;
    Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock),
            confirmer: Arc::new(FixedConfirmer(Answer::No)),
            installed_override: inst,
            previous_installed: None,
        },
    )
    .await
    .unwrap()
}

async fn say(a: &Agent, t: &str) -> RequestReport {
    a.handle(Transcript::from_text(t)).await
}

fn acts(m: &MockExecutor) -> Vec<(String, Value)> {
    m.calls()
        .into_iter()
        .filter(|c| {
            !matches!(
                c.name.as_str(),
                "app_list_running"
                    | "window_list"
                    | "perception_poll"
                    | "ui_tree"
                    | "browser_tab_list"
                    | "ui_screenshot"
            )
        })
        .map(|c| (c.name, c.arguments))
        .collect()
}

// ---- item 1: cancel and negation ----

#[tokio::test]
async fn a_cancelled_request_runs_nothing_and_the_clause_after_it_runs() {
    for (app, said, clicked) in [
        (
            "WhatsApp",
            "Uh send this message No no wait wait, don't send a message. First con uh first click on Priya Sharma.",
            "e4",
        ),
        (
            "Messages",
            "send the draft. Hold on, scratch that. Click on Aryan Morkar please",
            "e5",
        ),
    ] {
        let m = MockExecutor::from_state(state(app, CHATS));
        let a = agent(m.clone()).await;
        let r = say(&a, said).await;
        let calls = acts(&m);
        assert!(
            calls
                .iter()
                .all(|(n, args)| !(n == "ui_click" && args["ref"] == "e7")
                    && !(n == "ui_key" && args["chord"] == "enter")),
            "{said}: {calls:?} {}",
            r.render()
        );
        assert!(
            calls
                .iter()
                .any(|(n, args)| n == "ui_click" && args["ref"] == clicked),
            "{said}: {calls:?} {}",
            r.render()
        );
    }
}

#[tokio::test]
async fn a_cancel_with_nothing_after_it_does_nothing_at_all() {
    for said in [
        "send this message, no wait, don't send it",
        "delete the file. Actually no, never mind",
        "reply to Mum, cancel that",
        "don't send it",
    ] {
        let m = MockExecutor::from_state(state("WhatsApp", CHATS));
        let a = agent(m.clone()).await;
        let r = say(&a, said).await;
        assert_eq!(r.route, Route::Ignored, "{said}: {}", r.render());
        assert!(acts(&m).is_empty(), "{said}: {:?}", acts(&m));
    }
}

#[tokio::test]
async fn an_enter_the_utterance_did_not_ask_for_is_never_pressed() {
    for (app, said) in [
        ("WhatsApp", "Anyways."),
        ("WhatsApp", "Heil na bro"),
        ("Mail", "She said it was fine by the way"),
    ] {
        let model = MockOpenAi::start().await;
        model.set_fallback(|_| {
            MockReply::ToolCalls(vec![("ui_key".into(), json!({"chord":"enter"}))])
        });
        let m = MockExecutor::from_state(state(app, CHATS));
        let a = agent_with(m.clone(), Some(&model)).await;
        say(&a, said).await;
        assert!(
            acts(&m).iter().all(|(n, _)| n != "ui_key"),
            "{said}: {:?}",
            acts(&m)
        );
    }
}

#[tokio::test]
async fn a_send_verb_in_the_utterance_still_presses_enter() {
    let model = MockOpenAi::start().await;
    model.set_fallback(|_| MockReply::ToolCalls(vec![("ui_key".into(), json!({"chord":"enter"}))]));
    let m = MockExecutor::from_state(state("WhatsApp", CHATS));
    let a = agent_with(m.clone(), Some(&model)).await;
    let r = say(&a, "submit the form").await;
    assert!(
        acts(&m).iter().any(|(n, _)| n == "ui_key"),
        "{:?} {}",
        acts(&m),
        r.render()
    );
}

#[tokio::test]
async fn a_negated_click_never_reaches_the_grounder_or_the_tree() {
    for said in ["don't click on Send", "please do not press the Send button"] {
        let m = MockExecutor::from_state(state("Messages", CHATS));
        let a = agent(m.clone()).await;
        let r = say(&a, said).await;
        assert!(
            acts(&m).iter().all(|(n, _)| n != "ui_click"),
            "{said}: {:?} {}",
            acts(&m),
            r.render()
        );
    }
}

#[tokio::test]
async fn a_kind_and_a_place_pick_the_row_at_that_place() {
    // two rows of one kind; the speaker says which by where it is
    const TWO: &str =
        "e1 Row \"Inbox | 3 new\" @0,100,300,60\n e2 Row \"Drafts | 1\" @0,500,300,60";
    for (said, want) in [
        ("click on the row at the top", "e1"),
        (
            "Click on row rather. I mean if you can see a row at the bottom, please click on that.",
            "e2",
        ),
    ] {
        let m = MockExecutor::from_state(state("Mail", TWO));
        let a = agent(m.clone()).await;
        let r = say(&a, said).await;
        let c = acts(&m);
        assert!(
            c.iter()
                .any(|(n, args)| n == "ui_click" && args["ref"] == want),
            "{said}: {c:?} {}",
            r.render()
        );
    }
}

#[tokio::test]
async fn short_remarks_after_an_action_do_not_repeat_it() {
    // The planner would repeat the scroll for anything: no classifier stops the remark any more,
    // the repeat guard stops the identical call.
    for (app, first, remarks) in [
        (
            "Safari",
            "scroll down",
            vec!["Anyways.", "Hmm sup bro", "Fine."],
        ),
        (
            "Notes",
            "scroll down",
            vec!["Okay.", "I don't know why.", "Fine."],
        ),
    ] {
        let model = MockOpenAi::start().await;
        model.set_fallback(|_| MockReply::ToolCalls(vec![("ui_scroll".into(), json!({"dy": 5}))]));
        let m = MockExecutor::from_state(state(app, CHATS));
        let a = agent_with(m.clone(), Some(&model)).await;
        say(&a, first).await;
        let base = acts(&m).len();
        for r in remarks {
            let rep = say(&a, r).await;
            assert_eq!(acts(&m).len(), base, "{r}: {:?} {}", acts(&m), rep.render());
        }
    }
}

#[tokio::test]
async fn a_scroll_asked_again_is_still_a_scroll() {
    let m = MockExecutor::from_state(state("Safari", CHATS));
    let a = agent(m.clone()).await;
    say(&a, "scroll down").await;
    say(&a, "scroll down").await;
    say(&a, "again").await;
    let n = acts(&m).iter().filter(|(n, _)| n == "ui_scroll").count();
    assert_eq!(n, 3, "{:?}", acts(&m));
}

#[tokio::test]
async fn a_stale_ref_is_found_again_by_label_in_the_new_tree_not_asked_of_the_planner() {
    // The tree renumbers after the first read; the first click fails as stale; the retry must
    // click the new ref of the same button, with no planner round (no model is configured).
    for (app, said, label, role) in [
        (
            "Safari",
            "click on the Subscribe button",
            "Subscribe",
            "Button",
        ),
        (
            "Mail",
            "please press the Archive button",
            "Archive",
            "Button",
        ),
    ] {
        let before = format!("e2 SearchField \"Search\" @0,0,100,20\n e5 {role} \"{label}\" @0,50,100,30\n e6 Button \"Share\" @0,90,100,30");
        let after = format!("e11 SearchField \"Search\" @0,0,100,20\n e12 {role} \"{label}\" @0,50,100,30\n e13 Button \"Share\" @0,90,100,30");
        let m = MockExecutor::from_state(state(app, &before));
        m.with_state(|s| s.stale_refs = true);
        let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        m.set_args_hook(Arc::new(move |tool, _args, s: &mut MockState| {
            if tool == "ui_tree" && reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= 1 {
                s.ui_tree = Some(after.clone());
            }
        }));
        let a = agent(m.clone()).await;
        let r = say(&a, said).await;
        let clicks: Vec<String> = acts(&m)
            .into_iter()
            .filter(|(n, _)| n == "ui_click")
            .map(|(_, a)| a["ref"].as_str().unwrap_or("").to_string())
            .collect();
        assert_eq!(clicks, ["e5", "e12"], "{said}: {}", r.render());
        assert!(
            r.rules.iter().any(|x| x == "stale_reresolved"),
            "{:?}",
            r.rules
        );
    }
}

#[tokio::test]
async fn closing_a_name_that_is_no_app_closes_the_tab_and_a_mixed_chain_splits() {
    for (said, closes) in [
        (
            "Could you please undo one more time? Okay, uh this time please close the GitHub and please close the X tab as well.",
            2,
        ),
        (
            "Undo again. Then close the Reddit tab and close the Docs.",
            2,
        ),
    ] {
        let model = MockOpenAi::start().await;
        // The plans name the tabs in the order the request does.
        let order: Vec<&'static str> = if said.contains("GitHub") {
            vec!["GitHub", "X"]
        } else {
            vec!["Docs"]
        };
        let n = std::sync::atomic::AtomicUsize::new(0);
        model.set_fallback(move |_| {
            let i = n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let app = order[i.min(order.len() - 1)];
            MockReply::ToolCalls(vec![("app_quit".into(), json!({ "app": app }))])
        });
        let m = MockExecutor::from_state(MockState {
            running: vec!["Comet".into(), "Finder".into()],
            windows: vec![MockWindow {
                app: "Comet".into(),
                title: "X - Comet".into(),
                focused: true,
                ..MockWindow::default()
            }],
            installed: Some(vec!["Comet".into(), "Finder".into()]),
            tabs: vec!["Home".into(), "GitHub".into(), "X".into(), "Reddit".into(), "Docs".into()],
            tab_urls: vec![
                "https://a.com".into(),
                "https://github.com".into(),
                "https://x.com".into(),
                "https://reddit.com".into(),
                "https://docs.google.com".into(),
            ],
            ..MockState::default()
        });
        let a = agent_with(m.clone(), Some(&model)).await;
        let r = say(&a, said).await;
        let c = acts(&m);
        assert!(c.iter().all(|(n, _)| n != "app_quit"), "{said}: {c:?} {}", r.render());
        let tabs = c.iter().filter(|(n, _)| n == "browser_tab_close").count();
        assert_eq!(tabs, closes, "{said}: {c:?} {}", r.render());
        let keys = c.iter().filter(|(n, _)| n == "ui_key").count();
        assert_eq!(keys, 1, "the undo runs once: {c:?}");
    }
}

#[tokio::test]
async fn a_name_that_is_no_app_opens_as_a_site_in_one_step_when_a_browser_runs() {
    // The planner first tries an app open, or an invented scheme; neither runs.
    for (said, plan, host) in [
        (
            "could you please launch Kaggle for me",
            ("app_open", json!({ "app": "Kaggle" })),
            "kaggle.com",
        ),
        (
            "bring up Reddit for me",
            ("browser_open_url", json!({ "url": "comet://reddit" })),
            "reddit.com",
        ),
    ] {
        let model = MockOpenAi::start().await;
        let (name, args) = plan;
        model.set_fallback(move |_| MockReply::ToolCalls(vec![(name.into(), args.clone())]));
        let m = MockExecutor::from_state(MockState {
            running: vec!["Comet".into(), "Finder".into()],
            installed: Some(vec!["Comet".into(), "Finder".into()]),
            ..MockState::default()
        });
        let a = agent_with(m.clone(), Some(&model)).await;
        let r = say(&a, said).await;
        let c = acts(&m);
        assert!(c.iter().all(|(n, _)| n != "app_open"), "{said}: {c:?}");
        let urls: Vec<String> = c
            .iter()
            .filter(|(n, _)| n == "browser_open_url")
            .map(|(_, a)| a["url"].as_str().unwrap_or("").to_string())
            .collect();
        assert_eq!(urls.len(), 1, "{said}: {c:?} {}", r.render());
        assert!(
            urls[0].contains(host) && urls[0].starts_with("https://"),
            "{said}: {urls:?}"
        );
        assert!(
            !r.render().contains("not installed"),
            "{said}: {}",
            r.render()
        );
    }
}

#[tokio::test]
async fn a_label_stops_at_the_sentence_and_a_second_request_is_its_own_step() {
    const PAGE: &str = "e1 Button \"Show more\" @10,10,80,30\n e2 Button \"Clear\" @10,60,80,30\n e3 Button \"Reply\" @10,110,80,30\n e4 ScrollArea \"Posts\" @0,200,600,500";
    for (said, want) in [
        (
            "Could you please click on show more? I want to see the rest of it. Yeah, could you please scroll now?",
            ("e1", true),
        ),
        ("hit clear because I don't want those", ("e2", false)),
        (
            "please press reply since I have to answer. Then scroll down",
            ("e3", true),
        ),
    ] {
        let m = MockExecutor::from_state(state("Notes", PAGE));
        let a = agent(m.clone()).await;
        let r = say(&a, said).await;
        let c = acts(&m);
        assert!(
            c.iter()
                .any(|(n, args)| n == "ui_click" && args["ref"] == want.0),
            "{said}: {c:?} {}",
            r.render()
        );
        if want.1 {
            assert!(c.iter().any(|(n, _)| n == "ui_scroll"), "{said}: {c:?} {}", r.render());
        }
    }
}

#[tokio::test]
async fn a_remark_or_an_ungrounded_answer_gets_no_reply() {
    for (said, reply) in [
        ("I'm having my lunch right now.", "Enjoy your meal."),
        (
            "Why would anyone make the tab stuck, right?",
            "The tab is locked and can only be moved by the owner.",
        ),
        ("The coffee here is really great.", "Glad you like it!"),
    ] {
        let model = MockOpenAi::start().await;
        model.set_fallback({
            let reply = reply.to_string();
            move |_| MockReply::Text(reply.clone())
        });
        let m = MockExecutor::from_state(state("Notes", CHATS));
        let a = agent_with(m.clone(), Some(&model)).await;
        let r = say(&a, said).await;
        assert!(acts(&m).is_empty(), "{said}: {:?}", acts(&m));
        assert!(r.reply.is_none(), "{said}: {}", r.render());
        assert!(!r.message.contains(reply), "{said}: {}", r.render());
        assert!(matches!(r.route, Route::Ignored), "{said}: {}", r.render());
    }
}

#[tokio::test]
async fn a_person_in_the_visible_list_is_a_row_not_an_app() {
    for (app, said, want) in [
        ("WhatsApp", "Open Aryan Murker chat.", "e5"),
        ("WhatsApp", "open Aryan Murker", "e5"),
        ("Slack", "could you please open Priya Sharma", "e4"),
        ("Messages", "open Mum", "e3"),
    ] {
        let m = MockExecutor::from_state(state(app, CHATS));
        let a = agent(m.clone()).await;
        let r = say(&a, said).await;
        let c = acts(&m);
        assert!(c.iter().all(|(n, _)| n != "app_open"), "{said}: {c:?}");
        assert!(
            c.iter()
                .any(|(n, args)| n == "ui_click" && args["ref"] == want),
            "{said}: {c:?} {}",
            r.render()
        );
    }
}

#[tokio::test]
async fn a_name_not_in_the_list_is_not_offered_as_a_download() {
    let model = MockOpenAi::start().await;
    model.set_fallback(|_| {
        MockReply::ToolCalls(vec![("app_open".into(), json!({"app": "Zebra Quartz"}))])
    });
    let m = MockExecutor::from_state(state("WhatsApp", CHATS));
    let a = agent_with(m.clone(), Some(&model)).await;
    let r = say(&a, "open Zebra Quartz").await;
    assert!(
        !r.message.to_lowercase().contains("website"),
        "{}",
        r.render()
    );
    assert!(
        acts(&m).iter().all(|(n, _)| n != "browser_open_url"),
        "{:?}",
        acts(&m)
    );
}

#[tokio::test]
async fn dictation_keeps_every_sentence_the_planner_cut() {
    for (app, said, planned, want) in [
        (
            "WhatsApp",
            "Yeah. Uh could you please uh i input there what I'm saying like uh hi, how how are you? Uh what's in a mind today? Just a add in there.",
            "hi, how are you?",
            "hi, how are you? what's in a mind today?",
        ),
        (
            "Notes",
            "could you please put there what I am saying like um buy milk, eggs and bread. Also call the dentist. Just add it in there.",
            "buy milk, eggs and bread.",
            "buy milk, eggs and bread. Also call the dentist.",
        ),
    ] {
        let model = MockOpenAi::start().await;
        let planned = planned.to_string();
        model.set_fallback(move |_| MockReply::ToolCalls(vec![("ui_type".into(), json!({"text": planned}))]));
        let m = MockExecutor::from_state(state(app, CHATS));
        let a = agent_with(m.clone(), Some(&model)).await;
        say(&a, said).await;
        let typed: Vec<String> = acts(&m)
            .into_iter()
            .filter(|(n, _)| n == "ui_type")
            .map(|(_, a)| a["text"].as_str().unwrap_or("").to_string())
            .collect();
        assert_eq!(typed.iter().map(|t| t.trim_end_matches('.')).collect::<Vec<_>>(), [want.trim_end_matches('.')], "{said}");
    }
}

#[tokio::test]
async fn fragments_reach_the_planner_and_never_act() {
    // Nothing stands in front of the planner: a clipped sentence is read like any other, and a
    // planner that answers it with chat changes nothing on the machine.
    let model = MockOpenAi::start().await;
    model.set_fallback(|_| MockReply::Text("She's what, she's a girl?".into()));
    let m = MockExecutor::from_state(state("WhatsApp", CHATS));
    let a = agent_with(m.clone(), Some(&model)).await;
    let mut asked = 0;
    for said in [
        "She's",
        "Could you please uh",
        "Wait.",
        "He's",
        "Can you uh",
        "Um sup bro.",
    ] {
        let r = say(&a, said).await;
        assert!(
            !r.rules.iter().any(|x| x == "empty_input"),
            "{said}: {}",
            r.render()
        );
        asked += 1;
        assert_eq!(model.requests().len(), asked, "{said}: {}", r.render());
    }
    assert!(acts(&m).is_empty());
}

#[tokio::test]
async fn a_named_option_wins_over_the_kind_word_the_planner_kept() {
    for (app, said, tree, want) in [
        (
            "ChatGPT",
            "Well uh now can uh now c uh change it to chat uh to fr uh change it to chat from work version.",
            "e1 CheckBox \"Chat\" @700,40,60,30\n e2 Button \"Work\" @770,40,60,30\n e3 Button \"Personal\" @840,40,60,30",
            "e2",
        ),
        (
            "Slack",
            "please switch to the workspace called Design Team",
            "e1 Button \"Home\" @0,40,60,30\n e2 Button \"Design Team\" @0,80,60,30\n e3 Button \"Workspace\" @0,120,60,30",
            "e2",
        ),
    ] {
        let model = MockOpenAi::start().await;
        model.set_fallback(|_| {
            MockReply::ToolCalls(vec![("ui_click".into(), json!({"ref": "screen:the chat button"}))])
        });
        let m = MockExecutor::from_state(state(app, tree));
        let a = agent_with(m.clone(), Some(&model)).await;
        let r = say(&a, said).await;
        let c = acts(&m);
        assert!(
            c.iter().any(|(n, a)| n == "ui_click" && a["ref"] == want),
            "{said}: {c:?} {}",
            r.render()
        );
    }
}

#[tokio::test]
async fn a_question_about_state_changes_nothing() {
    for (app, said, tool) in [
        (
            "System Settings",
            "Is this command center?",
            "control_center",
        ),
        ("Safari", "Is this the settings page?", "settings_open"),
        ("Notes", "does that look right to you?", "ui_key"),
    ] {
        let model = MockOpenAi::start().await;
        let t = tool.to_string();
        model.set_fallback(move |_| MockReply::ToolCalls(vec![(t.clone(), json!({}))]));
        let m = MockExecutor::from_state(state(app, CHATS));
        let a = agent_with(m.clone(), Some(&model)).await;
        let r = say(&a, said).await;
        assert!(
            acts(&m).iter().all(|(n, _)| n != tool),
            "{said}: {:?} {}",
            acts(&m),
            r.render()
        );
    }
}

#[tokio::test]
async fn a_question_is_read_by_the_planner_and_changes_nothing() {
    // A planner that answers a question with a click is held to reads only.
    let model = MockOpenAi::start().await;
    model.set_fallback(|_| MockReply::ToolCalls(vec![("ui_click".into(), json!({"ref": "e7"}))]));
    let m = MockExecutor::from_state(state("WhatsApp", CHATS));
    let a = agent_with(m.clone(), Some(&model)).await;
    let mut asked = 0;
    for said in [
        "Has it understood?",
        "Is it working now?",
        "did it finish?",
        "are you done with that?",
    ] {
        let r = say(&a, said).await;
        asked += 1;
        assert_ne!(r.route, Route::Ignored, "{said}: {}", r.render());
        assert_eq!(model.requests().len(), asked, "{said}: {}", r.render());
        assert!(
            r.rules.iter().any(|x| x == "question_not_acted"),
            "{said}: {}",
            r.render()
        );
    }
    assert!(acts(&m).is_empty(), "{:?}", acts(&m));
}

#[tokio::test]
async fn a_send_button_is_not_clicked_without_a_send_word() {
    for (app, said, asked) in [
        ("WhatsApp", "Heil na bro", false),
        ("Messages", "Anyways.", false),
        ("WhatsApp", "submit the form", true),
        ("Messages", "please publish the page", true),
    ] {
        let model = MockOpenAi::start().await;
        model.set_fallback(|_| {
            MockReply::ToolCalls(vec![("ui_click".into(), json!({"ref": "e7"}))])
        });
        let m = MockExecutor::from_state(state(app, CHATS));
        let a = agent_with(m.clone(), Some(&model)).await;
        // the planner has just been shown the screen with its Send button
        say(&a, "click on the search field").await;
        let n = acts(&m).iter().filter(|(_, a)| a["ref"] == "e7").count();
        let r = say(&a, said).await;
        let sent = acts(&m).iter().filter(|(_, a)| a["ref"] == "e7").count() - n;
        assert_eq!(sent > 0, asked, "{said}: {:?} {}", acts(&m), r.render());
    }
}

#[tokio::test]
async fn a_planned_action_is_vetoed_when_nothing_was_asked() {
    for (said, asks, acted) in [
        ("you never get the simple ones right", false, false),
        ("honestly that list is in a strange order", false, false),
        ("the second one would be nice", true, true),
        // A plain request is not put to the veto, whatever the model would say.
        ("could you please click the second one", false, true),
    ] {
        let model = MockOpenAi::start().await;
        model.set_fallback(move |body| {
            if body.get("response_format").is_some() {
                MockReply::Text(json!({"words": "", "asks": asks}).to_string())
            } else {
                MockReply::ToolCalls(vec![("ui_click".into(), json!({"ref": "e7"}))])
            }
        });
        let m = MockExecutor::from_state(state("WhatsApp", CHATS));
        let mut a = agent_with(m.clone(), Some(&model)).await;
        a.set_ask_gate(true);
        let r = say(&a, said).await;
        let vetoed = r.rules.iter().any(|x| x == "evidence.nothing_asked");
        if acted {
            assert!(!vetoed, "{said}: {}", r.render());
        } else {
            assert!(acts(&m).is_empty(), "{said}: {}", r.render());
        }
    }
}

#[tokio::test]
async fn an_act_that_was_not_wanted_is_not_done_again() {
    let model = MockOpenAi::start().await;
    model.set_fallback(|_| MockReply::ToolCalls(vec![("ui_click".into(), json!({"ref": "e7"}))]));
    let m = MockExecutor::from_state(state("WhatsApp", CHATS));
    let mut a = agent_with(m.clone(), Some(&model)).await;
    a.set_finish_requests(true);
    say(&a, "click on the search field").await;
    let n = acts(&m).len();
    let r = say(&a, "Hey, no, I didn't ask you to click that.").await;
    assert_eq!(acts(&m).len(), n, "{}", r.render());
}
