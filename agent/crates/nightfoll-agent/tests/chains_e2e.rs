//! The chains layer through the agent: the command gate, search-then-select and the per-step
//! check of a chain. Mock executor and mock model hosts only.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockState};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport, Route};
use std::sync::Arc;

const RESULTS: &str = "e1 Window \"YouTube\" @0,0,1200,800\n e2 Link \"Sponsored Learn trading fast 5 minutes by AdCo 1M views\" @0,100,500,60\n e3 Link \"Speed reaching 1 million subscribers 14 minutes, 2 seconds by Speed 5.1M views 2 months ago\" @0,160,500,60\n e4 Link \"Cooking pasta at home 8 minutes by Chef 1M views 1 year ago\" @0,220,500,60\n";

fn browser() -> MockExecutor {
    let mock = MockExecutor::from_state(MockState {
        running: vec!["Safari".into(), "Finder".into()],
        installed: Some(vec!["Safari".into(), "Finder".into()]),
        tabs: vec!["Home".into()],
        tab_urls: vec!["https://example.com/".into()],
        ui_tree: Some(RESULTS.into()),
        front_window_title: Some("Home".into()),
        ..MockState::default()
    });
    mock.set_args_hook(Arc::new(|tool, args, s: &mut MockState| {
        if tool == "browser_open_url" {
            s.tabs.push("Results".into());
            s.tab_urls.push(args["url"].as_str().unwrap_or("").into());
            s.current_tab = s.tabs.len() - 1;
        }
        if tool == "ui_click" && args["ref"] == "e3" {
            s.front_window_title = Some("Speed reaching 1 million subscribers - YouTube".into());
        }
    }));
    mock
}

async fn agent(mock: MockExecutor, tweak: impl FnOnce(&mut Config)) -> Agent {
    let mut cfg = Config::default();
    // These tests pin the per-chain check on a static mock machine; tasks have task_e2e.rs.
    cfg.chains.tasks = false;
    cfg.telemetry.enabled = false;
    cfg.planner.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 3000;
    cfg.safety.floor.click_pacing_ms = 0;
    cfg.perception.stream = false;
    cfg.perception.settle_ms = 1;
    cfg.perception.start_wait_ms = 1;
    cfg.perception.launch_wait_ms = 1;
    cfg.chains.settle_ms = 1;
    tweak(&mut cfg);
    let inst = mock.state().installed;
    Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock),
            confirmer: Arc::new(FixedConfirmer(Answer::Yes)),
            installed_override: inst,
            previous_installed: None,
        },
    )
    .await
    .unwrap()
}

async fn say(a: &Agent, text: &str) -> RequestReport {
    a.handle(Transcript::from_text(text)).await
}

fn acted(mock: &MockExecutor) -> Vec<String> {
    mock.calls()
        .into_iter()
        .map(|c| c.name)
        .filter(|n| {
            !matches!(
                n.as_str(),
                "app_list_running"
                    | "window_list"
                    | "perception_poll"
                    | "ui_tree"
                    | "browser_tab_list"
            )
        })
        .collect()
}

#[tokio::test]
async fn a_remark_is_read_and_a_complaint_is_only_acknowledged() {
    let mock = browser();
    let a = agent(mock.clone(), |_| {}).await;
    // A remark that does not judge the agent still reaches the planner.
    let said = "I think the chain is not ready yet and that is fine";
    let r = say(&a, said).await;
    assert!(
        r.planner.is_some() || r.rules.iter().any(|x| x == "model_unreachable"),
        "{said}: {}",
        r.render()
    );
    // A complaint or a question about the agent is never a command and never gets a claim.
    for said in [
        "it keeps opening the wrong thing and I do not know why",
        "you did that wrong",
        "why is it so slow today",
        "this is really not working, what is going on",
    ] {
        let r = say(&a, said).await;
        assert!(r.planner.is_none(), "{said}: {}", r.render());
        assert_eq!(r.message, "Okay.", "{said}");
    }
    assert!(acted(&mock).is_empty(), "{:?}", acted(&mock));
}

#[tokio::test]
async fn a_correction_that_names_what_should_have_happened_is_planned() {
    let mock = browser();
    let a = agent(mock.clone(), |_| {}).await;
    for said in [
        "Uh I just wanted uh Reddit, not subreddit Reddit. Mm-hmm.",
        "You didn't search Reddit on Chrome.",
        "It requires a double click.",
    ] {
        let r = say(&a, said).await;
        assert_ne!(r.route, Route::Ignored, "{said}: {}", r.render());
    }
}

#[tokio::test]
async fn search_then_select_asks_once_then_opens_the_winner() {
    // The mock page stands for the results of the search the chain makes; prompt 3 does not look
    // at the screen first, so this test pins it (the v6 case is the next test).
    let mock = browser();
    let a = agent(mock.clone(), |c| {
        c.chains.search = true;
        c.planner.prompt_version = 3;
    })
    .await;
    let r = say(&a, "open the video of Speed reaching 1 million subscribers").await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert_eq!(
        r.reply.as_deref(),
        Some("Open Speed reaching 1 million subscribers, Speed?"),
        "{}",
        r.render()
    );
    let url = mock
        .calls()
        .into_iter()
        .find(|c| c.name == "browser_open_url")
        .expect("opened the results page")
        .arguments["url"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        url.starts_with("https://www.youtube.com/results?search_query=speed+reaching"),
        "{url}"
    );
    // Nothing was clicked yet, and the sponsored row was never offered.
    assert!(!acted(&mock).iter().any(|n| n == "ui_click"));
    let r = say(&a, "yes").await;
    let click = mock
        .calls()
        .into_iter()
        .find(|c| c.name == "ui_click")
        .expect("clicked the winner");
    assert_eq!(click.arguments["ref"], "e3", "{}", r.render());
    assert!(r.message.contains("Opened"), "{}", r.render());
}

#[tokio::test]
async fn under_prompt_v6_a_video_already_on_the_screen_is_clicked_without_a_search() {
    // Precedence: the front window beats the web. The title is on the page in front, so the
    // click is the answer; the search chain is for a title that is not there (next test).
    let mock = browser();
    let a = agent(mock.clone(), |c| c.chains.search = true).await;
    let r = say(&a, "open the video of Speed reaching 1 million subscribers").await;
    let t = acted(&mock);
    assert_eq!(t, ["ui_click"], "{t:?}\n{}", r.render());
    let click = mock
        .calls()
        .into_iter()
        .find(|c| c.name == "ui_click")
        .unwrap();
    assert_eq!(click.arguments["ref"], "e3", "{}", r.render());
}

#[tokio::test]
async fn under_prompt_v6_a_video_that_is_not_on_the_screen_is_searched_for() {
    let mock = browser();
    let a = agent(mock.clone(), |c| c.chains.search = true).await;
    let r = say(&a, "open the video of Quantum gravity for beginners").await;
    assert!(
        acted(&mock).iter().any(|n| n == "browser_open_url"),
        "{:?}\n{}",
        acted(&mock),
        r.render()
    );
    assert!(!acted(&mock).iter().any(|n| n == "ui_click"));
}

#[tokio::test]
async fn a_close_second_candidate_is_read_out_and_picked_by_ordinal() {
    let mock = browser();
    mock.with_state(|s| {
        s.ui_tree = Some(
            "e1 Window\n e2 Link \"Rain sounds for sleeping 10 hours by Calm Rain 1M views 1 year ago\" @0,0,5,5\n e3 Link \"Rain sounds for sleeping deep by Nature Co 2M views 1 year ago\" @0,0,5,5\n".into(),
        );
    });
    let a = agent(mock.clone(), |c| c.chains.search = true).await;
    let r = say(&a, "open the video of rain sounds for sleeping").await;
    assert!(
        r.reply.as_deref().unwrap_or("").contains("Which one?"),
        "{}",
        r.render()
    );
    mock.with_state(|s| {
        s.front_window_title = Some("Rain sounds for sleeping deep - YouTube".into())
    });
    let r = say(&a, "the second one").await;
    let click = mock
        .calls()
        .into_iter()
        .find(|c| c.name == "ui_click")
        .unwrap();
    assert_eq!(click.arguments["ref"], "e3", "{}", r.render());
}

#[tokio::test]
async fn a_presented_list_resolves_through_the_entity_store_after_the_question_lapsed() {
    let mock = browser();
    mock.with_state(|s| {
        s.ui_tree = Some(
            "e1 Window\n e2 Link \"Rain sounds for sleeping 10 hours by Calm Rain 1M views 1 year ago\" @0,0,5,5\n e3 Link \"Rain sounds for sleeping deep by Nature Co 2M views 1 year ago\" @0,0,5,5\n".into(),
        );
    });
    let a = agent(mock.clone(), |c| c.chains.search = true).await;
    let r = say(&a, "open the video of rain sounds for sleeping").await;
    assert!(r.reply.as_deref().unwrap_or("").contains("Which one?"));
    // A long, unrelated request is not an answer: the standing question is dropped.
    let _ = say(
        &a,
        "what time is it right now in Tokyo and also in London for me today please",
    )
    .await;
    let r = say(&a, "open the second one").await;
    assert!(
        r.rules.iter().any(|x| x == "ref_store:list"),
        "{}",
        r.render()
    );
}

#[tokio::test]
async fn no_match_stays_on_the_results_page() {
    let mock = browser();
    mock.with_state(|s| {
        s.ui_tree = Some("e1 Window\n e2 Link \"Cooking pasta at home 8 minutes by Chef 1M views 1 year ago\" @0,0,5,5\n".into());
    });
    let a = agent(mock.clone(), |c| c.chains.search = true).await;
    let r = say(&a, "open the video of Speed reaching 1 million subscribers").await;
    assert_eq!(r.route, Route::Reply);
    assert!(r.message.contains("did not find"), "{}", r.render());
    assert!(!acted(&mock).iter().any(|n| n == "ui_click"));
}

#[tokio::test]
async fn a_named_app_is_not_searched_for() {
    let mock = browser();
    let a = agent(mock.clone(), |c| c.chains.search = true).await;
    let r = say(&a, "open Safari").await;
    assert!(
        !r.rules.iter().any(|x| x == "search_then_select"),
        "{:?}",
        r.rules
    );
}

const LIST: &str =
    "e1 Window \"WhatsApp\" @0,0,900,700\n e2 Row \"Me | hi | 10:00\" @0,100,300,60\n";

fn messaging(opens: bool) -> MockExecutor {
    let mock = MockExecutor::from_state(MockState {
        running: vec!["Terminal".into(), "Finder".into()],
        installed: Some(vec!["WhatsApp".into(), "Terminal".into(), "Finder".into()]),
        ui_tree: Some("e1 Window \"Terminal\" @0,0,900,700\n".into()),
        ..MockState::default()
    });
    mock.set_args_hook(Arc::new(move |tool, args, s: &mut MockState| {
        if tool == "app_open" && args["app"] == "WhatsApp" && opens {
            s.running.insert(0, "WhatsApp".into());
            s.ui_tree = Some(LIST.into());
        }
        if tool == "app_list_running" && !opens {
            // The tool said ok but the app never came forward: every read shows Terminal in front.
            s.running = vec!["Terminal".into(), "Finder".into()];
        }
        if tool == "ui_click" {
            s.ui_tree = Some(format!("{LIST} e3 StaticText \"clicked\" @0,0,5,5\n"));
        }
    }));
    mock
}

#[tokio::test]
async fn a_verified_chain_stops_when_the_first_step_did_not_take() {
    let mock = messaging(false);
    let a = agent(mock.clone(), |c| c.chains.verify = true).await;
    let r = say(&a, "open WhatsApp and then click the chat called me").await;
    assert!(
        !acted(&mock).iter().any(|n| n == "ui_click"),
        "{:?}\n{}",
        acted(&mock),
        r.render()
    );
    assert!(r.message.contains("I stopped"), "{}", r.message);
}

#[tokio::test]
async fn a_verified_chain_goes_on_when_each_step_shows_its_effect() {
    let mock = messaging(true);
    let a = agent(mock.clone(), |c| c.chains.verify = true).await;
    let r = say(&a, "open WhatsApp and then click the chat called me").await;
    assert!(
        acted(&mock).iter().any(|n| n == "ui_click"),
        "{:?}\n{}",
        acted(&mock),
        r.render()
    );
    assert!(!r.message.contains("I stopped"), "{}", r.message);
}
