//! The agent always listens: the demos of 2026-12-21 17:39 to 18:02 (listen session 1). No
//! classifier stands in front of the planner, the license guard refuses only risky effects, a
//! correction carries the turn before it, and a destructive key needs a delete verb. Mock
//! executor and mock model only; nothing touches the real machine. Each case has a paraphrase
//! that is in no log and a second app.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{
    test_platform, MockConfig, MockExecutor, MockOpenAi, MockReply, MockScreen, MockState,
    MockWindow,
};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport, Route};
use serde_json::{json, Value};
use std::sync::Arc;

const CHATS: &str = "e1 Button \"New chat\" @10,10,30,30\n e2 SearchField \"Search\" @50,10,200,30\n e3 Row \"Mum | tell me when you land | 10:42\" @0,100,300,60\n e4 Row \"Priya Sharma | ok | Yesterday\" @0,160,300,60\n e6 TextArea \"Type a message\" @310,500,400,40\n e7 Button \"Send\" @720,500,40,40";

fn win(app: &str, title: &str, focused: bool) -> MockWindow {
    MockWindow {
        app: app.into(),
        title: title.into(),
        focused,
        ..MockWindow::default()
    }
}

fn state(app: &str) -> MockState {
    MockState {
        running: vec![app.into(), "Finder".into()],
        windows: vec![win(app, app, true)],
        installed: Some(vec![app.into(), "Finder".into()]),
        ui_tree: Some(CHATS.into()),
        ..MockState::default()
    }
}

async fn agent(mock: MockExecutor, model: &MockOpenAi) -> Agent {
    let mut cfg = Config::default();
    cfg.planner.host.base_url = model.base_url();
    cfg.planner.host.timeout_ms = 3000;
    cfg.telemetry.enabled = false;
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
                    | "screen_capture"
            )
        })
        .map(|c| (c.name, c.arguments))
        .collect()
}

fn planner_text(model: &MockOpenAi) -> Vec<String> {
    model.requests().iter().map(Value::to_string).collect()
}

// ---- item 1: every utterance is read; one drop only ----

#[tokio::test]
async fn every_utterance_with_a_word_in_it_reaches_the_planner() {
    for app in ["WhatsApp", "Notes"] {
        let model = MockOpenAi::start().await;
        model.set_fallback(|_| MockReply::Text("Which one do you mean?".into()));
        let m = MockExecutor::from_state(state(app));
        let a = agent(m.clone(), &model).await;
        let mut asked = 0;
        for said in [
            "Okay.",
            "Yeah.",
            "sorry?",
            "Thanks.",
            "Cross, Cross as in the red one, red option,",
            "I don't know why it can't close that",
            "I'll close it, there we go",
            "So anyways, uh",
        ] {
            let r = say(&a, said).await;
            asked += 1;
            assert!(
                !r.rules.iter().any(|x| x == "empty_input"),
                "{said}: {}",
                r.render()
            );
            assert!(
                !r.render().contains("ignored (remark)") && !r.render().contains("filler only"),
                "{said}: {}",
                r.render()
            );
            assert_eq!(
                model.requests().len(),
                asked,
                "{app} {said}: {}",
                r.render()
            );
        }
        assert!(acts(&m).is_empty(), "{:?}", acts(&m));
    }
}

#[tokio::test]
async fn only_a_transcript_with_no_word_in_it_is_dropped() {
    let model = MockOpenAi::start().await;
    let m = MockExecutor::from_state(state("WhatsApp"));
    let a = agent(m.clone(), &model).await;
    for said in ["Uh", "Um.", "Hmm", "uh, um", "Mm-hmm.", "Uhm", "Er", "Ah."] {
        let r = say(&a, said).await;
        assert_eq!(r.route, Route::Ignored, "{said}: {}", r.render());
        assert!(r.render().contains("empty input"), "{said}: {}", r.render());
    }
    assert!(model.requests().is_empty());
    assert!(acts(&m).is_empty());
}

// ---- item 3: a correction carries the turn before it ----

#[tokio::test]
async fn a_clarification_reaches_the_planner_with_the_previous_request_and_its_outcome() {
    for (app, first, second) in [
        (
            "WhatsApp",
            "please press cross on finder",
            "Cross as in the red one",
        ),
        ("Notes", "open the last tab", "I meant the last X tab"),
        ("Messages", "delete that", "as in use backspace"),
        (
            "Notes",
            "scroll to the post",
            "I asked you to open notifications",
        ),
    ] {
        let model = MockOpenAi::start().await;
        model.set_fallback(|_| MockReply::Text("Which one do you mean?".into()));
        let m = MockExecutor::from_state(state(app));
        let a = agent(m.clone(), &model).await;
        say(&a, first).await;
        let before = model.requests().len();
        let r = say(&a, second).await;
        assert_eq!(
            model.requests().len(),
            before + 1,
            "{second}: {}",
            r.render()
        );
        let sent = planner_text(&model).pop().unwrap();
        assert!(sent.contains("previous request:"), "{second}: {sent}");
        assert!(sent.contains(first), "{second}: {sent}");
        // an ordinary request after it carries no such line
        say(&a, "what is on the screen").await;
        let sent = planner_text(&model).pop().unwrap();
        assert!(!sent.contains("previous request:"), "{sent}");
    }
}

// ---- item 2: the license guard refuses risky effects only ----

#[tokio::test]
async fn ordinary_navigation_is_never_refused_and_a_risky_effect_is_refused_plainly() {
    for (app, scroll_said, key_said, risky_said) in [
        (
            "WhatsApp",
            "A scroll such that we just pass by two more posts.",
            "as in use backspace to completely delete it.",
            "Pre scroll down.",
        ),
        (
            "Notes",
            "scrolling a bit so that two more chats go by",
            "use the delete key on that word",
            "uh nice, that is great",
        ),
    ] {
        // a scroll, then a backspace: the planner proposes them, the guard lets them run
        let model = MockOpenAi::start().await;
        model.push(MockReply::ToolCalls(vec![(
            "ui_scroll".into(),
            json!({"dy": 10}),
        )]));
        model.push(MockReply::ToolCalls(vec![(
            "ui_key".into(),
            json!({"chord": "backspace"}),
        )]));
        let m = MockExecutor::from_state(state(app));
        let a = agent(m.clone(), &model).await;
        let r = say(&a, scroll_said).await;
        assert!(r.refusals.is_empty(), "{scroll_said}: {}", r.render());
        let r = say(&a, key_said).await;
        assert!(r.refusals.is_empty(), "{key_said}: {}", r.render());
        let names: Vec<String> = acts(&m).into_iter().map(|(n, _)| n).collect();
        assert!(names.contains(&"ui_scroll".to_string()), "{names:?}");
        assert!(names.contains(&"ui_key".to_string()), "{names:?}");

        // a system toggle the utterance never asked for is refused, and said so
        let model = MockOpenAi::start().await;
        model.push(MockReply::ToolCalls(vec![(
            "system_toggle".into(),
            json!({"feature": "do_not_disturb", "enabled": true}),
        )]));
        let m = MockExecutor::from_state(state(app));
        let a = agent(m.clone(), &model).await;
        let r = say(&a, risky_said).await;
        assert!(
            acts(&m).iter().all(|(n, _)| n != "system_toggle"),
            "{:?}",
            acts(&m)
        );
        assert_eq!(r.route, Route::Refused, "{}", r.render());
        assert!(!r.message.contains("Done."), "{}", r.render());
        assert!(r.message.starts_with("I did not"), "{}", r.render());
    }
}

#[tokio::test]
async fn the_previous_utterance_licenses_a_risky_effect_that_this_one_only_continues() {
    let model = MockOpenAi::start().await;
    model.push(MockReply::ToolCalls(vec![(
        "audio_change_volume".into(),
        json!({"delta": -10}),
    )]));
    let m = MockExecutor::from_state(state("Notes"));
    let a = agent(m.clone(), &model).await;
    // "volume" is named in the previous turn, "a bit more" continues it
    say(&a, "turn the volume down").await;
    model.push(MockReply::ToolCalls(vec![(
        "audio_change_volume".into(),
        json!({"delta": -10}),
    )]));
    let r = say(&a, "a bit more").await;
    assert!(r.refusals.is_empty(), "{}", r.render());
}

// ---- item 4: destructive keys and close ----

#[tokio::test]
async fn close_trash_closes_the_window_and_never_presses_cmd_delete() {
    for (said, title) in [
        ("Please close trash", "Trash"),
        ("close the downloads window", "Downloads"),
        ("could you close documents", "Documents"),
    ] {
        let model = MockOpenAi::start().await;
        // a planner that would press cmd+delete if asked
        model.set_fallback(|_| {
            MockReply::ToolCalls(vec![("ui_key".into(), json!({"chord": "cmd+delete"}))])
        });
        let mut st = state("Notes");
        st.windows = vec![win("Finder", title, true), win("Notes", "Notes", false)];
        st.running = vec!["Finder".into(), "Notes".into()];
        let m = MockExecutor::from_state(st);
        let a = agent(m.clone(), &model).await;
        let r = say(&a, said).await;
        let calls = acts(&m);
        assert!(
            calls.iter().all(|(n, args)| !(n == "ui_key"
                && args["chord"].as_str().is_some_and(|c| c.contains("delete")))),
            "{said}: {calls:?} {}",
            r.render()
        );
        assert!(
            calls.iter().any(|(n, args)| n == "window_close"
                && args["app"] == "Finder"
                && args["title"] == title),
            "{said}: {calls:?} {}",
            r.render()
        );
        assert_eq!(m.state().windows.len(), 1);
    }
}

#[tokio::test]
async fn a_planner_cmd_delete_without_a_delete_verb_is_refused_and_with_one_it_runs() {
    for (said, runs) in [
        ("please close the thing", false),
        ("what does the bin hold", false),
        ("delete that file", true),
        ("empty the trash", true),
        ("move it to the trash", true),
    ] {
        let model = MockOpenAi::start().await;
        model.set_fallback(|_| {
            MockReply::ToolCalls(vec![("ui_key".into(), json!({"chord": "cmd+delete"}))])
        });
        let m = MockExecutor::from_state(state("Notes"));
        let a = agent(m.clone(), &model).await;
        let r = say(&a, said).await;
        // refused by the license guard, or (the verb is there) passed on to the floor
        let licensed = !r.refusals.iter().any(|x| x.contains("license.unlicensed"));
        assert_eq!(licensed, runs, "{said}: {}", r.render());
        if !runs {
            assert!(!acts(&m).iter().any(|(n, _)| n == "ui_key"), "{said}");
            assert!(!r.message.contains("Done."), "{said}: {}", r.render());
        }
    }
}

#[tokio::test]
async fn close_or_quit_finder_closes_its_windows_and_says_so() {
    for said in [
        "please close finder",
        "quit finder",
        "could you close the finder app",
    ] {
        let model = MockOpenAi::start().await;
        model.set_fallback(|_| {
            MockReply::ToolCalls(vec![("app_quit".into(), json!({"app": "Finder"}))])
        });
        let mut st = state("Notes");
        st.windows = vec![
            win("Finder", "Downloads", true),
            win("Finder", "Trash", false),
            win("Notes", "Notes", false),
        ];
        st.running = vec!["Finder".into(), "Notes".into()];
        let m = MockExecutor::from_state(st);
        let a = agent(m.clone(), &model).await;
        let r = say(&a, said).await;
        assert!(
            r.message.contains("cannot quit, so I closed its 2 windows"),
            "{said}: {}",
            r.render()
        );
        assert!(!r.message.contains("Failed"), "{said}: {}", r.render());
        let left: Vec<String> = m.state().windows.iter().map(|w| w.app.clone()).collect();
        assert_eq!(left, vec!["Notes".to_string()], "{said}");
    }
}

// ---- item 5: scroll ----

const FEED: &str = "e1 Window \"Feed\" @0,0,1000,900\n e2 ScrollArea \"Posts\" @0,100,1000,800\n e3 Row \"post one\" @0,100,1000,200\n e4 Row \"post two\" @0,300,1000,200\n e5 Row \"post three\" @0,500,1000,200\n e6 Row \"post four\" @0,700,1000,200";

fn feed_state(app: &str) -> MockState {
    let mut st = state(app);
    st.ui_tree = Some(FEED.into());
    st
}

fn scroll_dys(m: &MockExecutor) -> Vec<i64> {
    acts(m)
        .into_iter()
        .filter(|(n, _)| n == "ui_scroll")
        .filter_map(|(_, a)| a["dy"].as_i64())
        .collect()
}

#[tokio::test]
async fn a_scroll_with_no_amount_goes_about_eighty_percent_of_the_visible_height() {
    for (app, said, want) in [
        ("Preview", "scroll down", vec![640]),
        ("Notes", "please scroll", vec![640]),
        ("Preview", "scroll up", vec![-640]),
        ("Notes", "scroll down a little", vec![240]),
        ("Notes", "scroll more", vec![960]),
        ("Notes", "scroll even more", vec![1600]),
    ] {
        let model = MockOpenAi::start().await;
        model.set_fallback(|_| MockReply::ToolCalls(vec![("ui_scroll".into(), json!({"dy": 5}))]));
        let m = MockExecutor::from_state(feed_state(app));
        let a = agent(m.clone(), &model).await;
        let r = say(&a, said).await;
        assert_eq!(scroll_dys(&m), want, "{app} {said}: {}", r.render());
    }
}

#[tokio::test]
async fn a_count_of_times_repeats_and_a_count_of_posts_moves_by_post_height() {
    let model = MockOpenAi::start().await;
    model.set_fallback(|_| MockReply::ToolCalls(vec![("ui_scroll".into(), json!({"dy": 5}))]));
    let m = MockExecutor::from_state(feed_state("Notes"));
    let a = agent(m.clone(), &model).await;
    say(&a, "Scroll even more, go down three times as your speed.").await;
    assert_eq!(scroll_dys(&m), vec![1600, 1600, 1600]);

    // two posts: the height of two rows of the list in view (200 each)
    let model = MockOpenAi::start().await;
    model.set_fallback(|_| MockReply::ToolCalls(vec![("ui_scroll".into(), json!({"dy": 10}))]));
    let m = MockExecutor::from_state(feed_state("Preview"));
    let a = agent(m.clone(), &model).await;
    let r = say(&a, "A scroll such that we just pass by two more posts.").await;
    assert_eq!(scroll_dys(&m), vec![400], "{}", r.render());
    assert!(r.refusals.is_empty(), "{}", r.render());

    // a list that shows no rows: half a screen for each
    let model = MockOpenAi::start().await;
    model.set_fallback(|_| MockReply::ToolCalls(vec![("ui_scroll".into(), json!({"dy": 10}))]));
    let mut st = feed_state("Notes");
    st.ui_tree =
        Some("e1 Window \"Feed\" @0,0,1000,900\n e2 ScrollArea \"Posts\" @0,100,1000,800".into());
    let m = MockExecutor::from_state(st);
    let a = agent(m.clone(), &model).await;
    say(&a, "skip three videos").await;
    assert_eq!(scroll_dys(&m), vec![1200]);
}

#[tokio::test]
async fn an_amount_the_user_gave_is_kept() {
    let model = MockOpenAi::start().await;
    model.set_fallback(|_| MockReply::ToolCalls(vec![("ui_scroll".into(), json!({"dy": 3}))]));
    let m = MockExecutor::from_state(feed_state("Notes"));
    let a = agent(m.clone(), &model).await;
    say(&a, "scroll down 3 lines").await;
    assert_eq!(scroll_dys(&m), vec![3]);
}

#[tokio::test]
async fn our_own_scroll_changing_the_window_is_not_drift_and_success_is_never_claimed_after_refusals(
) {
    // Preview puts the page in the window title: every scroll changes it.
    let mut st = feed_state("Preview");
    st.front_window_title = Some("doc.pdf (page 1 of 20)".into());
    st.screen_image = Some("img0".into());
    let m = MockExecutor::with_config(MockConfig {
        screen: Some(MockScreen {
            image_b64: "AAAA".into(),
            mime: "image/png".into(),
            width: 10,
            height: 10,
            origin_x: 0.0,
            origin_y: 0.0,
            screen_per_pixel: 1.0,
        }),
        ..MockConfig::default()
    });
    m.with_state(|s| *s = st);
    let n = Arc::new(std::sync::atomic::AtomicUsize::new(1));
    let n2 = n.clone();
    m.set_args_hook(Arc::new(move |tool, _args, s: &mut MockState| {
        if tool == "ui_scroll" {
            let k = n2.fetch_add(3, std::sync::atomic::Ordering::SeqCst) + 3;
            s.front_window_title = Some(format!("doc.pdf (page {k} of 20)"));
            s.screen_image = Some(format!("img{k}"));
        }
    }));
    let model = MockOpenAi::start().await;
    let a = agent(m.clone(), &model).await;
    let r = say(&a, "Yeah, scroll more. I need to go all the way down.").await;
    assert!(r.refusals.is_empty(), "{}", r.render());
    assert!(
        !r.floor.iter().any(|e| e.code == "floor.target_drift"),
        "{}",
        r.render()
    );
    assert!(
        scroll_dys(&m).len() >= 2,
        "{:?} {}",
        scroll_dys(&m),
        r.render()
    );
    assert!(
        r.message.starts_with("Scrolled to the bottom"),
        "{}",
        r.render()
    );
}

// ---- item 6: clear a text field ----

#[tokio::test]
async fn whatever_is_typed_is_cleared_in_any_app_and_never_offered_as_an_addition() {
    for (app, tree, said, field) in [
        (
            "WhatsApp",
            "e1 Button \"New chat\" @10,10,30,30\n e6 TextArea \"Type a message\" =\"see you tomorrow\" @310,500,400,40",
            "Uh I asked you to delete whatever is typed in there.",
            "e6",
        ),
        (
            "Notes",
            "e1 Window \"Notes\" @0,0,900,700\n e2 SearchField \"Search\" =\"groceries\" @10,10,200,30",
            "clear the search box",
            "e2",
        ),
        (
            "Messages",
            "e4 TextField \"iMessage\" =\"on my way\" @310,500,400,40 [focused]",
            "erase what I wrote",
            "e4",
        ),
    ] {
        let model = MockOpenAi::start().await;
        let mut st = state(app);
        st.ui_tree = Some(tree.into());
        let m = MockExecutor::from_state(st);
        let a = agent(m.clone(), &model).await;
        let r = say(&a, said).await;
        let names: Vec<(String, Value)> = acts(&m);
        let keys: Vec<String> = names
            .iter()
            .filter(|(n, _)| n == "ui_key")
            .map(|(_, a)| a["chord"].as_str().unwrap_or("").to_string())
            .collect();
        assert!(keys.len() == 2 && keys[1] == "backspace", "{app}: {names:?} {}", r.render());
        assert!(keys[0].ends_with("+a"), "{app}: {keys:?}");
        assert_eq!(
            names.iter().any(|(n, a)| n == "ui_click" && a["ref"] == field),
            app != "Messages",
            "{app}: {names:?}"
        );
        assert!(!r.message.contains("Add that"), "{app}: {}", r.render());
        assert!(model.requests().is_empty(), "the planner was not needed: {}", r.render());
    }
}
