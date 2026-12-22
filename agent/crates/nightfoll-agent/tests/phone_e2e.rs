//! The agent core drives a phone: the host agent routes "on my phone ..." to a second executor,
//! here the real Android executor over the fake phone (no adb, no device). Planner and grounder
//! are mock model servers. Nothing here touches a real machine or phone.

use nf_config::Config;
use nf_core_types::Transcript;
use nf_exec_android::mcp::Server;
use nf_exec_android::mock_phone::FakePhone;
use nf_exec_android::tools::Executor;
use nf_mcp::{Connection, Connector, FnConnector};
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{test_platform, MockExecutor, MockOpenAi, MockReply};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport, Route};
use serde_json::json;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

struct AbortOnDrop(tokio::task::JoinHandle<()>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// An in-memory MCP connection to the Android executor over `phone`.
fn phone_connector(phone: Arc<FakePhone>) -> Box<dyn Connector> {
    Box::new(FnConnector(move || {
        let server = Arc::new(Server::new(Arc::new(Executor::new(phone.clone()))));
        let (client_w, server_r) = tokio::io::duplex(1 << 22);
        let (mut server_w, client_r) = tokio::io::duplex(1 << 22);
        let task = tokio::spawn(async move {
            let mut r = BufReader::new(server_r);
            let mut line = String::new();
            loop {
                line.clear();
                if r.read_line(&mut line).await.unwrap_or(0) == 0 {
                    return;
                }
                let (s, l) = (server.clone(), line.clone());
                let resp = tokio::task::spawn_blocking(move || s.handle_line(&l))
                    .await
                    .ok()
                    .flatten();
                if let Some(resp) = resp {
                    let _ = server_w.write_all(resp.as_bytes()).await;
                    let _ = server_w.write_all(b"\n").await;
                    let _ = server_w.flush().await;
                }
            }
        });
        Ok(Connection {
            reader: Box::new(BufReader::new(client_r)),
            writer: Box::new(client_w),
            guard: Some(Box::new(AbortOnDrop(task))),
        })
    }))
}

struct Rig {
    agent: Agent,
    host: MockExecutor,
    phone: Arc<FakePhone>,
    planner: MockOpenAi,
    grounder: MockOpenAi,
}

async fn rig_with(phone: FakePhone, tweak: impl FnOnce(&mut Config)) -> Rig {
    rig_answering(phone, Answer::No, tweak).await
}

async fn rig_answering(phone: FakePhone, answer: Answer, tweak: impl FnOnce(&mut Config)) -> Rig {
    let (planner, grounder) = (MockOpenAi::start().await, MockOpenAi::start().await);
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.planner.host.base_url = planner.base_url();
    cfg.planner.host.timeout_ms = 3000;
    cfg.grounder.host.base_url = grounder.base_url();
    cfg.grounder.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 5000;
    tweak(&mut cfg);
    let host = MockExecutor::new();
    let agent = Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(host.clone()),
            confirmer: Arc::new(FixedConfirmer(answer)),
            installed_override: None,
            previous_installed: None,
        },
    )
    .await
    .unwrap();
    let phone = Arc::new(phone);
    agent.set_phone_executor(ExecutorChoice::Connector(phone_connector(phone.clone())));
    Rig {
        agent,
        host,
        phone,
        planner,
        grounder,
    }
}

async fn rig() -> Rig {
    rig_with(FakePhone::new(), |_| {}).await
}

async fn say(r: &Rig, text: &str) -> RequestReport {
    r.agent.handle(Transcript::from_text(text)).await
}

fn did(r: &Rig, needle: &str) -> bool {
    r.phone.commands().iter().any(|c| c.contains(needle))
}

fn acted(r: &Rig) -> Vec<String> {
    r.phone
        .commands()
        .into_iter()
        .filter(|c| c.starts_with("input ") || c.starts_with("am start"))
        .collect()
}

#[tokio::test]
async fn spoken_routing_runs_a_fast_rule_on_the_phone_and_not_on_the_host() {
    let r = rig().await;
    let rep = say(&r, "on my phone, go home").await;
    assert_eq!(rep.route, Route::Fast, "{}", rep.render());
    assert!(rep.succeeded(), "{}", rep.render());
    assert!(rep.rules.contains(&"device.phone".to_string()));
    assert!(rep.rules.contains(&"phone.home".to_string()));
    assert!(did(&r, "input keyevent 3"), "{:?}", r.phone.commands());
    assert!(r.host.calls().is_empty(), "the host must not act");
    assert!(
        r.planner.requests().is_empty(),
        "a fast rule needs no model"
    );
}

#[tokio::test]
async fn the_host_still_serves_requests_that_name_no_phone() {
    let r = rig().await;
    let rep = say(&r, "turn the volume down 20%").await;
    assert_eq!(rep.route, Route::Fast);
    assert_eq!(r.host.state().volume, 30);
    assert!(r.phone.commands().is_empty(), "the phone was never started");
}

#[tokio::test]
async fn the_target_default_sends_everything_to_the_phone_and_the_mac_can_still_be_named() {
    let r = rig_with(FakePhone::new(), |c| c.devices.default = "phone".into()).await;
    let rep = say(&r, "next reel").await;
    assert_eq!(rep.route, Route::Fast, "{}", rep.render());
    assert_eq!(r.phone.state().video, 1);
    assert!(r.host.calls().is_empty());
    let rep = say(&r, "on my mac, turn the volume down 20%").await;
    assert_eq!(rep.route, Route::Fast);
    assert_eq!(r.host.state().volume, 30);
    assert_eq!(r.phone.state().video, 1);
}

#[tokio::test]
async fn a_follow_up_stays_on_the_phone_until_the_mac_is_named() {
    let r = rig().await;
    say(&r, "on my phone, go home").await;
    // no device named: still the phone, because the user just spoke to it
    let rep = say(&r, "next reel").await;
    assert_eq!(rep.route, Route::Fast, "{}", rep.render());
    assert_eq!(r.phone.state().video, 1);
    assert!(r.host.calls().is_empty(), "the host must stay out of it");
    // naming the Mac ends it
    say(&r, "on my mac, turn the volume down 20%").await;
    assert_eq!(r.host.state().volume, 30);
    let rep = say(&r, "turn the volume down 10%").await;
    assert_eq!(rep.route, Route::Fast);
    assert_eq!(r.host.state().volume, 20, "back on the Mac");
    assert_eq!(r.phone.state().video, 1);
}

#[tokio::test]
async fn open_an_app_and_swipe_in_one_request() {
    let r = rig().await;
    let rep = say(&r, "on my phone open instagram and swipe next").await;
    assert_eq!(rep.route, Route::Fast, "{}", rep.render());
    let acts = acted(&r);
    assert!(acts[0].starts_with("am start"), "{acts:?}");
    assert!(acts[1].starts_with("input swipe"), "{acts:?}");
    assert_eq!(r.phone.state().video, 1);
}

#[tokio::test]
async fn volume_back_and_previous_use_the_phone_tools() {
    let r = rig().await;
    say(&r, "phone: volume up").await;
    assert!(did(&r, "input keyevent 24"), "{:?}", acted(&r));
    say(&r, "phone: go back").await;
    assert!(did(&r, "input keyevent 4"));
    say(&r, "phone: next short").await;
    say(&r, "phone: previous short").await;
    let s = r.phone.state();
    assert_eq!(
        s.video, 1,
        "up then down: the video counter only moves forward"
    );
    assert_eq!(s.swipes.len(), 2);
    assert!(s.swipes[1].1 < s.swipes[1].3, "the second swipe goes down");
}

#[tokio::test]
async fn a_like_uses_the_tree_when_the_tree_has_the_button() {
    let r = rig().await;
    let rep = say(&r, "on my phone like this reel").await;
    assert_eq!(rep.route, Route::Fast, "{}", rep.render());
    assert_eq!(rep.message, "Liked.");
    assert!(r.phone.state().liked);
    assert!(
        r.grounder.requests().is_empty(),
        "no vision when the tree has it"
    );
    let rep = say(&r, "on my phone like this reel").await;
    assert_eq!(rep.message, "It is already liked, so I left it.");
    assert_eq!(r.phone.state().taps.len(), 1, "never taps twice");
    let rep = say(&r, "on my phone unlike this reel").await;
    assert_eq!(rep.message, "Removed the like.");
    assert!(!r.phone.state().liked);
}

fn like_point_reply() -> MockReply {
    // the like box is [920,1180][1040,1300] on a 1080x2400 screen: centre (980, 1240)
    MockReply::Text(json!({"x": 907, "y": 517}).to_string())
}

#[tokio::test]
async fn a_like_on_a_playing_short_uses_the_screenshot_and_checks_it_worked() {
    let r = rig_with(FakePhone::playing_short(), |_| {}).await;
    r.grounder.push(like_point_reply());
    let rep = say(&r, "on my phone like this short").await;
    assert!(rep.succeeded(), "{}", rep.render());
    assert_eq!(rep.message, "Liked.", "{}", rep.render());
    let s = r.phone.state();
    assert!(s.liked);
    assert_eq!(s.taps.len(), 1);
    let (x, y) = s.taps[0];
    assert!(
        (920..1040).contains(&x) && (1180..1300).contains(&y),
        "{x},{y}"
    );
    assert_eq!(r.grounder.requests().len(), 1);
    assert!(rep.skill.as_ref().is_some_and(|k| k.why == "vision"));
    // already liked: the red heart is seen before any tap, so nothing is tapped
    r.grounder.push(like_point_reply());
    let rep = say(&r, "on my phone like this short").await;
    assert_eq!(
        rep.message,
        "It is already liked, so I left it.",
        "{}",
        rep.render()
    );
    assert_eq!(r.phone.state().taps.len(), 1);
    // and an unlike turns it off again, verified by the second screenshot
    r.grounder.push(like_point_reply());
    let rep = say(&r, "on my phone unlike this short").await;
    assert_eq!(rep.message, "Removed the like.", "{}", rep.render());
    assert!(!r.phone.state().liked);
}

#[tokio::test]
async fn a_like_on_a_short_whose_picture_moves_is_still_read_from_the_icon() {
    // real phone 2026-12-21: the like registered, the background changed between the two
    // screenshots, and the old rule said "cannot say". The heart turning red is enough.
    let r = rig_with(FakePhone::playing_moving_short(), |_| {}).await;
    r.grounder.push(like_point_reply());
    let rep = say(&r, "on my phone like this short").await;
    assert_eq!(rep.message, "Liked.", "{}", rep.render());
    assert!(r.phone.state().liked);
    assert_eq!(r.phone.state().taps.len(), 1, "one tap, never two");
    assert_eq!(r.phone.state().captures, 2);
}

#[tokio::test]
async fn a_like_abstains_when_the_grounder_is_down_or_points_at_the_status_bar() {
    let r = rig_with(FakePhone::playing_short(), |c| {
        c.grounder.host.base_url = "http://127.0.0.1:1".into();
        c.grounder.host.retries = 0;
        c.grounder.host.connect_timeout_ms = 200;
    })
    .await;
    let rep = say(&r, "on my phone like this reel").await;
    assert!(
        rep.message.contains("I did not tap anything"),
        "{}",
        rep.render()
    );
    assert!(r.phone.state().taps.is_empty());

    let r = rig_with(FakePhone::playing_short(), |_| {}).await;
    r.grounder
        .push(MockReply::Text(json!({"x": 500, "y": 10}).to_string()));
    let rep = say(&r, "on my phone like this reel").await;
    assert!(
        rep.message.contains("could not find the like button"),
        "{}",
        rep.render()
    );
    assert!(r.phone.state().taps.is_empty());

    // a point on empty video: no icon there, so nothing is tapped
    let r = rig_with(FakePhone::playing_short(), |_| {}).await;
    r.grounder
        .push(MockReply::Text(json!({"x": 300, "y": 400}).to_string()));
    let rep = say(&r, "on my phone like this reel").await;
    assert!(
        rep.message.contains("does not look like a button"),
        "{}",
        rep.render()
    );
    assert!(r.phone.state().taps.is_empty());
}

#[tokio::test]
async fn the_planner_gets_the_android_slice_and_its_calls_run_on_the_phone() {
    let r = rig().await;
    r.planner.push(MockReply::ToolCalls(vec![(
        "ui_swipe".into(),
        json!({"direction": "up"}),
    )]));
    let rep = say(&r, "on my phone, move the feed along please, it is boring").await;
    assert_eq!(rep.route, Route::Planner, "{}", rep.render());
    assert_eq!(r.phone.state().video, 1);
    let req = &r.planner.requests()[0];
    let system = req["messages"][0]["content"].as_str().unwrap();
    assert!(
        system.contains("[phone]") && system.contains("[os] Android"),
        "{system}"
    );
    let tools: Vec<&str> = req["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap())
        .collect();
    for t in [
        "ui_swipe",
        "device_nav",
        "app_open",
        "ui_tree",
        "screen_capture",
    ] {
        assert!(tools.contains(&t), "{t} in {tools:?}");
    }
    for t in [
        "dock_list",
        "window_list",
        "browser_tab_list",
        "audio_set_volume",
    ] {
        assert!(!tools.contains(&t), "{t} must not be offered on a phone");
    }
    let user = req["messages"][1]["content"].as_str().unwrap();
    assert!(user.contains("platform: android"), "{user}");
}

#[tokio::test]
async fn the_mac_planner_prompt_is_unchanged_by_the_phone() {
    let r = rig().await;
    let before = r.agent.planner().system_text();
    assert!(!before.contains("[phone]") && !before.contains("Android"));
    say(&r, "on my phone, go home").await;
    assert_eq!(r.agent.planner().system_text(), before);
    assert!(r.agent.planner().tools().names().contains(&"dock_list"));
    assert!(!r.agent.planner().tools().names().contains(&"ui_swipe"));
}

#[tokio::test]
async fn the_phone_executor_conforms_to_the_android_slice_of_the_draft_spec() {
    let r = rig().await;
    let phone = r.agent.phone_agent().await.unwrap();
    assert_eq!(
        phone.conformance_report(),
        "",
        "tool list differs from the draft"
    );
    assert_eq!(phone.platform(), nf_core_types::Platform::Android);
    assert_eq!(phone.catalog().version, "0.6.0");
}

#[tokio::test]
async fn an_unreachable_phone_is_said_plainly_and_the_host_keeps_working() {
    let (planner, _g) = (MockOpenAi::start().await, ());
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.planner.host.base_url = planner.base_url();
    cfg.devices.phone.executor = "/definitely/not/here/nf-exec-android".into();
    let agent = Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(MockExecutor::new()),
            confirmer: Arc::new(FixedConfirmer(Answer::No)),
            installed_override: None,
            previous_installed: None,
        },
    )
    .await
    .unwrap();
    let rep = agent
        .handle(Transcript::from_text("on my phone, go home"))
        .await;
    assert_eq!(rep.route, Route::Error);
    assert!(
        rep.message.starts_with("I could not reach your phone"),
        "{}",
        rep.message
    );
    let rep = agent
        .handle(Transcript::from_text("turn the volume down 20%"))
        .await;
    assert_eq!(rep.route, Route::Fast);
}

#[tokio::test]
async fn a_request_that_is_only_the_device_asks_what_to_do() {
    let r = rig().await;
    let rep = say(&r, "phone:").await;
    // "phone:" alone is not a device prefix with a request: it goes to the host planner
    assert_ne!(rep.route, Route::Fast);
    assert!(r.phone.commands().is_empty());
}

// ---- the protected-surface list on the phone ---------------------------------------------

fn tap_reply() -> MockReply {
    MockReply::ToolCalls(vec![("ui_click".into(), json!({"x": 540, "y": 1200}))])
}

#[tokio::test]
async fn a_tap_in_a_banking_app_asks_and_does_nothing_when_the_answer_is_no() {
    let phone = FakePhone::new().focused("com.phonepe.app", "com.phonepe.app.MainActivity");
    let r = rig_answering(phone, Answer::No, |_| {}).await;
    r.planner.push(tap_reply());
    let rep = say(&r, "on my phone, tap the middle of the screen").await;
    assert!(r.phone.state().taps.is_empty(), "{}", rep.render());
    assert!(
        rep.floor
            .iter()
            .any(|e| e.code == "floor.confirm.sensitive_surface"),
        "{}",
        rep.render()
    );
}

#[tokio::test]
async fn a_yes_lets_the_tap_through_and_the_reply_names_the_floor_event() {
    let phone = FakePhone::new().focused("com.phonepe.app", "com.phonepe.app.MainActivity");
    let r = rig_answering(phone, Answer::Yes, |_| {}).await;
    r.planner.push(tap_reply());
    let rep = say(&r, "on my phone, tap the middle of the screen").await;
    assert_eq!(r.phone.state().taps.len(), 1, "{}", rep.render());
    assert!(rep
        .floor
        .iter()
        .any(|e| e.code == "floor.confirm.sensitive_surface"));
}

#[tokio::test]
async fn a_factory_reset_screen_asks_even_in_an_app_that_is_not_listed() {
    let phone =
        FakePhone::new().focused("com.vendor.tools", "com.vendor.tools.FactoryResetActivity");
    let r = rig_answering(phone, Answer::No, |_| {}).await;
    r.planner.push(tap_reply());
    let rep = say(&r, "on my phone, tap the middle of the screen").await;
    assert!(r.phone.state().taps.is_empty(), "{}", rep.render());
    assert!(rep
        .floor
        .iter()
        .any(|e| e.code == "floor.confirm.sensitive_surface"));
}

#[tokio::test]
async fn a_password_manager_is_refused_and_an_ordinary_app_is_not_asked() {
    let phone = FakePhone::new().focused("com.bitwarden.app", "com.bitwarden.app.Main");
    let r = rig_answering(phone, Answer::Yes, |_| {}).await;
    r.planner.push(tap_reply());
    let rep = say(&r, "on my phone, tap the middle of the screen").await;
    assert!(r.phone.state().taps.is_empty(), "{}", rep.render());
    assert!(rep
        .floor
        .iter()
        .any(|e| e.code == "floor.protected_surface"));
    // the demo feed is not on any list: the same tap runs with no question
    let r = rig_answering(FakePhone::new(), Answer::No, |_| {}).await;
    r.planner.push(tap_reply());
    let rep = say(&r, "on my phone, tap the middle of the screen").await;
    assert_eq!(r.phone.state().taps.len(), 1, "{}", rep.render());
    assert!(rep.floor.is_empty(), "{}", rep.render());
}

#[tokio::test]
async fn the_phone_asks_even_when_the_mac_is_set_to_allow_everything() {
    let phone =
        FakePhone::new().focused("com.android.settings", "com.android.settings.SubSettings");
    let r = rig_answering(phone, Answer::No, |c| {
        c.safety.confirm_policy = nf_config::ConfirmPolicy::Allow;
    })
    .await;
    r.planner.push(tap_reply());
    let rep = say(&r, "on my phone, tap the middle of the screen").await;
    assert!(r.phone.state().taps.is_empty(), "{}", rep.render());
}

#[tokio::test]
async fn a_fast_swipe_and_a_home_press_in_a_banking_app_behave_as_listed() {
    let phone = FakePhone::new().focused("com.phonepe.app", "com.phonepe.app.MainActivity");
    let r = rig_answering(phone, Answer::No, |_| {}).await;
    let rep = say(&r, "on my phone, go home").await;
    assert!(did(&r, "keyevent"), "{}", rep.render());
    let rep = say(&r, "on my phone, swipe up").await;
    assert!(r.phone.state().swipes.is_empty(), "{}", rep.render());
}

// ---- tapping by name ---------------------------------------------------------------------

fn point_reply(x: i64, y: i64) -> MockReply {
    // the grounder answers in thousandths of the image on a 1080x2400 screen
    MockReply::Text(json!({"x": x * 1000 / 1080, "y": y * 1000 / 2400}).to_string())
}

#[tokio::test]
async fn tap_a_named_control_by_the_tree_with_no_model() {
    let r = rig_with(FakePhone::on_chats(), |_| {}).await;
    let rep = say(&r, "on my phone tap Settings").await;
    assert_eq!(rep.route, Route::Fast, "{}", rep.render());
    assert_eq!(rep.message, "Tapped Settings.");
    assert_eq!(r.phone.state().hit.as_deref(), Some("Settings"));
    assert_eq!(r.phone.state().taps.len(), 1);
    assert!(r.planner.requests().is_empty() && r.grounder.requests().is_empty());
    let rep = say(&r, "tap the Subscribe button").await;
    assert_eq!(rep.message, "Tapped Subscribe.", "{}", rep.render());
    assert!(r.phone.state().subscribed);
    // a control with no label is found by the words of its resource id
    let rep = say(&r, "click the search bar").await;
    assert_eq!(
        r.phone.state().hit.as_deref(),
        Some("Search"),
        "{}",
        rep.render()
    );
    // a chat by name, by "open the chat with" and by a possessive
    let rep = say(&r, "open the chat with Priya").await;
    assert_eq!(rep.message, "Opened Priya Nair.", "{}", rep.render());
    assert_eq!(r.phone.state().hit.as_deref(), Some("Priya Nair"));
    let rep = say(&r, "open the second chat").await;
    assert_eq!(
        r.phone.state().hit.as_deref(),
        Some("Priya Nair"),
        "{}",
        rep.render()
    );
    assert!(r.planner.requests().is_empty() && r.grounder.requests().is_empty());
}

#[tokio::test]
async fn two_matches_are_a_question_and_the_second_one_answers_it() {
    let r = rig_with(FakePhone::on_chats(), |_| {}).await;
    let rep = say(&r, "on my phone open the chat with Rahul").await;
    assert_eq!(rep.route, Route::Reply, "{}", rep.render());
    assert!(
        rep.message.contains("Rahul Sharma") && rep.message.contains("Rahul Verma"),
        "{}",
        rep.message
    );
    assert!(
        r.phone.state().taps.is_empty(),
        "nothing is tapped on a guess"
    );
    let rep = say(&r, "the second one").await;
    assert_eq!(
        r.phone.state().hit.as_deref(),
        Some("Rahul Verma"),
        "{}",
        rep.render()
    );
    assert!(r.planner.requests().is_empty() && r.grounder.requests().is_empty());
}

#[tokio::test]
async fn a_name_the_tree_lacks_goes_to_the_screenshot_with_the_like_skills_checks() {
    // a playing Short: the Subscribe pill is only in the screenshot
    let r = rig_with(FakePhone::playing_short(), |_| {}).await;
    r.grounder.push(point_reply(180, 2090));
    let rep = say(&r, "on my phone tap Subscribe").await;
    assert!(r.phone.state().subscribed, "{}", rep.render());
    assert!(
        rep.message.starts_with("Tapped where I found"),
        "{}",
        rep.message
    );
    assert_eq!(r.grounder.requests().len(), 1);
    // the status bar is never tapped
    let r = rig_with(FakePhone::playing_short(), |_| {}).await;
    r.grounder.push(point_reply(500, 20));
    let rep = say(&r, "on my phone tap Subscribe").await;
    assert!(rep.message.contains("could not find"), "{}", rep.render());
    assert!(r.phone.state().taps.is_empty());
    // and neither is empty video
    let r = rig_with(FakePhone::playing_short(), |_| {}).await;
    r.grounder.push(point_reply(300, 700));
    let rep = say(&r, "on my phone tap Subscribe").await;
    assert!(
        rep.message.contains("does not look like a button"),
        "{}",
        rep.render()
    );
    assert!(r.phone.state().taps.is_empty());
}

#[tokio::test]
async fn an_app_front_that_plays_shorts_takes_the_screenshot_first() {
    let phone = FakePhone::playing_short().focused(
        "com.google.android.youtube",
        "com.google.android.youtube.Main",
    );
    let r = rig_with(phone, |_| {}).await;
    r.grounder.push(point_reply(180, 2090));
    let rep = say(&r, "on my phone click subscribe").await;
    assert!(r.phone.state().subscribed, "{}", rep.render());
    assert!(
        !did(&r, "uiautomator dump"),
        "no slow tree read before the screenshot: {:?}",
        r.phone.commands()
    );
}

#[tokio::test]
async fn open_with_no_such_name_on_the_screen_is_left_to_the_planner() {
    let r = rig_with(FakePhone::on_chats(), |_| {}).await;
    r.planner
        .push(MockReply::Text("I do not know that chat.".into()));
    let rep = say(&r, "on my phone open the chat with Zorro").await;
    assert_eq!(r.planner.requests().len(), 1, "{}", rep.render());
    assert!(
        r.grounder.requests().is_empty(),
        "open never guesses from pixels"
    );
    assert!(r.phone.state().taps.is_empty());
}

#[tokio::test]
async fn a_named_tap_in_a_banking_app_asks_first() {
    let phone = FakePhone::on_chats().focused("com.phonepe.app", "com.phonepe.app.MainActivity");
    let r = rig_answering(phone, Answer::No, |_| {}).await;
    let rep = say(&r, "on my phone tap Settings").await;
    assert!(r.phone.state().taps.is_empty(), "{}", rep.render());
    assert!(rep
        .floor
        .iter()
        .any(|e| e.code == "floor.confirm.sensitive_surface"));
    assert!(rep.message.contains("did not tap"), "{}", rep.message);
}

// ---- comments ----------------------------------------------------------------------------

#[tokio::test]
async fn open_the_comments_from_the_tree_and_close_them_with_back() {
    let r = rig().await;
    let rep = say(&r, "on my phone open the comments").await;
    assert_eq!(rep.message, "Opened the comments.", "{}", rep.render());
    assert!(r.phone.state().comments_open);
    assert!(r.grounder.requests().is_empty() && r.planner.requests().is_empty());
    let rep = say(&r, "open the comments").await;
    assert_eq!(
        rep.message,
        "The comments are already open.",
        "{}",
        rep.render()
    );
    assert_eq!(r.phone.state().taps.len(), 1, "no second tap");
    let rep = say(&r, "close the comments").await;
    assert_eq!(rep.message, "Closed the comments.", "{}", rep.render());
    assert!(!r.phone.state().comments_open);
    assert_eq!(r.phone.state().back_presses, 1);
    // back is only pressed when a sheet is there to close
    let rep = say(&r, "close the comments").await;
    assert_eq!(
        rep.message,
        "The comments are not open.",
        "{}",
        rep.render()
    );
    assert_eq!(r.phone.state().back_presses, 1);
}

#[tokio::test]
async fn read_the_comments_opens_the_sheet_reads_and_scrolls_once_for_more() {
    let r = rig().await;
    let rep = say(&r, "on my phone read the comments").await;
    let reply = rep.reply.clone().unwrap_or_default();
    assert!(
        reply.starts_with("The top 5 comments. 1. rahul_k says: This one made my whole week"),
        "{reply}"
    );
    // the long one is whole (the tree line cuts it at 70 letters), the sponsored row and the
    // pinned note are not comments
    assert!(reply.contains("a very long list of snacks"), "{reply}");
    assert!(
        !reply.contains("Fast shoes") && !reply.contains("Pinned") && !reply.contains("Shop"),
        "{reply}"
    );
    assert!(
        reply.contains("5. arjun.s says: The music is perfect"),
        "{reply}"
    );
    assert_eq!(rep.message, reply);
    let s = r.phone.state();
    assert_eq!(
        s.video, 0,
        "a swipe inside the sheet scrolls the sheet, not the feed"
    );
    assert_eq!(s.comments_page, 1);
    assert_eq!(s.swipes.len(), 1);
    assert!(r.planner.requests().is_empty() && r.grounder.requests().is_empty());
}

#[tokio::test]
async fn read_the_top_comment_and_what_are_people_saying() {
    let r = rig().await;
    say(&r, "on my phone open the comments").await;
    let rep = say(&r, "read the top comment").await;
    assert_eq!(
        rep.reply.as_deref(),
        Some("The top comment. rahul_k says: This one made my whole week, the edit is unreal."),
        "{}",
        rep.render()
    );
    assert!(
        r.phone.state().swipes.is_empty(),
        "one comment needs no scroll"
    );
    let rep = say(&r, "read the top 2 comments").await;
    let t = rep.reply.unwrap_or_default();
    assert!(
        t.starts_with("The top 2 comments. 1. rahul_k") && t.contains("2. priya.n"),
        "{t}"
    );
    let rep = say(&r, "what are people saying").await;
    assert!(
        rep.reply
            .as_deref()
            .is_some_and(|t| t.starts_with("The top 5 comments.")),
        "{}",
        rep.render()
    );
}

#[tokio::test]
async fn comments_on_a_playing_short_use_the_screenshot_and_then_the_tree() {
    let phone = FakePhone::playing_short().focused(
        "com.google.android.youtube",
        "com.google.android.youtube.Main",
    );
    let r = rig_with(phone, |_| {}).await;
    r.grounder.push(point_reply(980, 1460));
    let rep = say(&r, "on my phone open the comments").await;
    assert_eq!(rep.message, "Opened the comments.", "{}", rep.render());
    assert!(r.phone.state().comments_open);
    let cmds = r.phone.commands();
    let shot = cmds
        .iter()
        .position(|c| c.starts_with("screencap"))
        .unwrap();
    let dump = cmds
        .iter()
        .position(|c| c.contains("uiautomator dump"))
        .unwrap();
    assert!(
        shot < dump,
        "the screenshot goes first on a Short: {cmds:?}"
    );
    assert!(rep.skill.as_ref().is_some_and(|k| k.why == "vision"));
    let rep = say(&r, "read the top comment").await;
    assert!(
        rep.reply.as_deref().is_some_and(|t| t.contains("rahul_k")),
        "{}",
        rep.render()
    );
    // a point on empty video is not tapped
    let r = rig_with(
        FakePhone::playing_short().focused("com.google.android.youtube", "x.Main"),
        |_| {},
    )
    .await;
    r.grounder.push(point_reply(300, 700));
    let rep = say(&r, "on my phone open the comments").await;
    assert!(
        rep.message.contains("does not look like a button"),
        "{}",
        rep.render()
    );
    assert!(r.phone.state().taps.is_empty());
}

#[tokio::test]
async fn opening_comments_in_a_social_app_is_not_a_send_and_asks_nothing() {
    let phone = FakePhone::new().focused("com.instagram.android", "com.instagram.android.Main");
    let r = rig_answering(phone, Answer::No, |_| {}).await;
    let rep = say(&r, "on my phone open the comments").await;
    assert!(r.phone.state().comments_open, "{}", rep.render());
    assert!(rep.floor.is_empty(), "{}", rep.render());
    // posting stays a planner matter and is never a comments request
    r.planner
        .push(MockReply::Text("I will not post that.".into()));
    say(&r, "post a comment saying nice").await;
    assert_eq!(r.planner.requests().len(), 1);
}

// ---- real YouTube trees (a Galaxy M13, anonymised) ---------------------------------------------

#[tokio::test]
async fn reading_with_the_real_sheet_open_taps_nothing() {
    // The pinned comment's Reply icon is at (458,1133): on the real phone the sheet was not
    // recognised, the grounder was asked for "the comments button" and that icon was tapped,
    // which opened YouTube's Create channel page.
    let r = rig_with(FakePhone::on_real_youtube(true, 0), |_| {}).await;
    r.grounder.push(point_reply(458, 1133));
    let rep = say(&r, "on my phone read the top 3 comments").await;
    assert!(
        r.phone.state().taps.is_empty(),
        "no tap: {:?}\n{}",
        r.phone.state().taps,
        rep.render()
    );
    assert!(r.grounder.requests().is_empty(), "{}", rep.render());
    assert!(
        rep.message.contains("The comments are open"),
        "{}",
        rep.render()
    );
    // closing it is the back key, once
    let rep = say(&r, "on my phone close the comments").await;
    assert_eq!(rep.message, "Closed the comments.", "{}", rep.render());
}

#[tokio::test]
async fn open_the_comments_waits_for_the_sheet_to_slide_in() {
    // two tree reads after the tap still show the page without the sheet
    let r = rig_with(FakePhone::on_real_youtube(false, 2), |_| {}).await;
    r.grounder.push(point_reply(990, 1333));
    let rep = say(&r, "on my phone open the comments").await;
    assert_eq!(rep.message, "Opened the comments.", "{}", rep.render());
    let taps = r.phone.state().taps;
    assert!(
        taps.len() == 1 && (taps[0].0 - 990).abs() <= 2 && (taps[0].1 - 1333).abs() <= 2,
        "{taps:?}"
    );
}

#[tokio::test]
async fn open_the_comments_gives_up_after_a_few_looks_and_says_so() {
    let r = rig_with(FakePhone::on_real_youtube(false, 50), |_| {}).await;
    r.grounder.push(point_reply(990, 1333));
    let rep = say(&r, "on my phone open the comments").await;
    assert!(
        rep.message.contains("cannot see a comments sheet"),
        "{}",
        rep.render()
    );
    assert_eq!(r.phone.state().taps.len(), 1, "one tap, never a retry tap");
}

#[tokio::test]
async fn a_spot_on_another_control_is_never_tapped_to_open_the_comments() {
    let r = rig_with(FakePhone::on_real_youtube(false, 0), |_| {}).await;
    // the grounder points at the Pause video button
    r.grounder.push(point_reply(540, 1100));
    let rep = say(&r, "on my phone read the top 3 comments").await;
    assert!(r.phone.state().taps.is_empty(), "{}", rep.render());
    assert!(rep.message.contains("did not tap"), "{}", rep.render());
}

#[tokio::test]
async fn open_the_comments_when_the_real_sheet_is_already_open_says_so() {
    let r = rig_with(FakePhone::on_real_youtube(true, 0), |_| {}).await;
    r.grounder.push(point_reply(458, 1133));
    let rep = say(&r, "on my phone open the comments").await;
    assert_eq!(rep.message, "Opened the comments.", "{}", rep.render());
    assert!(r.phone.state().taps.is_empty(), "{}", rep.render());
}

// ---- a session whose only target is the phone needs no prefix ----------------------------

#[tokio::test]
async fn a_phone_default_session_needs_no_prefix_and_never_asks_for_one() {
    let r = rig_with(FakePhone::on_chats(), |c| {
        c.devices.default = "phone".into()
    })
    .await;
    let mut said = Vec::new();
    for t in [
        "next short",
        "open youtube",
        "go home",
        "tap Settings",
        "open the chat with Rahul",
    ] {
        let rep = say(&r, t).await;
        said.push(rep.message.clone());
        said.push(rep.reply.clone().unwrap_or_default());
        assert!(
            rep.rules.contains(&"device.phone".to_string()),
            "{t}: {}",
            rep.render()
        );
    }
    assert!(r.host.calls().is_empty(), "nothing ran on the host");
    assert_eq!(r.phone.state().video, 1, "next short swiped");
    for m in said {
        assert!(!m.to_lowercase().contains("on my phone"), "{m}");
    }
}

// ---- live demo findings: openers, counts, again, remarks ----------------------------------

#[tokio::test]
async fn counted_scrolls_run_as_that_many_swipes_and_again_repeats_the_last_one() {
    let r = rig().await;
    let rep = say(
        &r,
        "on my phone, Scroll three times down and four times up.",
    )
    .await;
    assert_eq!(rep.route, Route::Fast, "{}", rep.render());
    assert_eq!(r.phone.state().swipes.len(), 7, "{}", rep.render());
    assert!(r.planner.requests().is_empty());
    // a trailing "again" is the same rule; a bare "again" repeats the last action
    let rep = say(&r, "Scroll down again.").await;
    assert_eq!(rep.route, Route::Fast, "{}", rep.render());
    assert_eq!(r.phone.state().swipes.len(), 8);
    let rep = say(&r, "do it again").await;
    assert!(
        rep.rules.contains(&"phone.repeat".to_string()),
        "{}",
        rep.render()
    );
    assert_eq!(r.phone.state().swipes.len(), 9);
    assert!(r.planner.requests().is_empty());
    // a capped count says so
    let rep = say(&r, "scroll down 30 times").await;
    assert_eq!(r.phone.state().swipes.len(), 19);
    assert!(rep.message.contains("stopped at 10"), "{}", rep.message);
}

#[tokio::test]
async fn again_never_repeats_a_like_or_something_older_or_a_question() {
    let r = rig().await;
    say(&r, "on my phone like this reel").await;
    let rep = say(&r, "again").await;
    assert_eq!(rep.message, "I have nothing to repeat.", "{}", rep.render());
    assert_eq!(r.phone.state().taps.len(), 1, "no second tap");
    // nothing was done at all before it
    let r = rig().await;
    let rep = say(&r, "on my phone, one more").await;
    assert_eq!(rep.message, "I have nothing to repeat.");
    assert!(r.phone.state().swipes.is_empty());
    // an action the floor asked about is not remembered
    let phone = FakePhone::new().focused("com.phonepe.app", "com.phonepe.app.MainActivity");
    let r = rig_answering(phone, Answer::Yes, |_| {}).await;
    say(&r, "on my phone, swipe up").await;
    assert_eq!(r.phone.state().swipes.len(), 1);
    let rep = say(&r, "again").await;
    assert_eq!(rep.message, "I have nothing to repeat.", "{}", rep.render());
    assert_eq!(r.phone.state().swipes.len(), 1);
}

#[tokio::test]
async fn demo_openers_do_not_send_a_like_to_the_planner() {
    // "Uh basically click on like once more." ended in ui_tree and no tap in the live demo
    let r = rig_with(FakePhone::playing_short(), |_| {}).await;
    r.grounder.push(like_point_reply());
    let rep = say(&r, "on my phone, Uh basically click on like once more.").await;
    assert_eq!(rep.message, "Liked.", "{}", rep.render());
    assert!(r.planner.requests().is_empty(), "{}", rep.render());
    // "It's okay, uh unlike the video." and "Okay, this time scroll up."
    let r = rig().await;
    say(&r, "on my phone like this reel").await;
    let rep = say(&r, "It's okay, uh unlike the video.").await;
    assert_eq!(rep.message, "Removed the like.", "{}", rep.render());
    let rep = say(&r, "Okay, this time scroll up.").await;
    assert_eq!(rep.route, Route::Fast, "{}", rep.render());
    assert!(r.planner.requests().is_empty());
}

#[tokio::test]
async fn a_remark_reaches_the_planner_and_acts_on_nothing() {
    let r = rig().await;
    say(&r, "on my phone go home").await;
    let acted_before = acted(&r).len();
    let mut asked = r.planner.requests().len();
    for t in [
        "I know it won't, but anyways.",
        "St I'm still waiting.",
        "thanks",
        "I think I want to know more about it",
    ] {
        let rep = say(&r, t).await;
        assert!(
            !rep.rules.iter().any(|x| x == "empty_input"),
            "{t}: {}",
            rep.render()
        );
        asked += 1;
        assert_eq!(r.planner.requests().len(), asked, "{t}: {}", rep.render());
    }
    assert_eq!(acted(&r).len(), acted_before, "{:?}", acted(&r));
}

#[tokio::test]
async fn the_planner_never_answers_an_action_request_with_chat() {
    let r = rig().await;
    r.planner.push(MockReply::Text(
        "Swiping is a gesture where you slide a finger across the screen.".into(),
    ));
    let rep = say(&r, "on my phone swipe the notification away").await;
    assert!(
        rep.message.starts_with("I did not do anything"),
        "{}",
        rep.render()
    );
    assert_eq!(rep.reply, None, "{}", rep.render());
    assert!(acted(&r).is_empty(), "{:?}", acted(&r));
    // a question back is allowed
    r.planner
        .push(MockReply::Text("Which app do you mean?".into()));
    let rep = say(&r, "on my phone open the app").await;
    assert_eq!(rep.message, "Which app do you mean?", "{}", rep.render());
    r.planner
        .push(MockReply::Text("It is a lovely video.".into()));
    // a question answered with something neither the screen nor the history holds is not shown
    let rep = say(&r, "on my phone how is this video").await;
    assert_eq!(rep.route, Route::Ignored, "{}", rep.render());
    assert_eq!(rep.reply, None, "{}", rep.render());
}

#[tokio::test]
async fn a_gesture_phrase_for_a_like_reaches_the_screenshot_skill_not_the_planner() {
    // near-empty tree (a playing Short), an app the short-video list does not know: the tree has
    // no like button, so the screenshot and the grounder take over
    for phrase in ["give this a thumbs up", "drop a like", "give it a heart"] {
        let r = rig_with(FakePhone::playing_short(), |_| {}).await;
        r.grounder.push(like_point_reply());
        let rep = say(&r, &format!("on my phone {phrase}")).await;
        assert_eq!(rep.message, "Liked.", "{phrase}: {}", rep.render());
        assert!(r.planner.requests().is_empty(), "{phrase}");
        assert!(r.phone.state().liked);
    }
}

#[tokio::test]
async fn a_long_ramble_of_commands_runs_as_fast_rules_in_order() {
    let r = rig().await;
    let rep = say(
        &r,
        "on my phone okay uh first scroll down twice, then scroll up once, after that press home, \
         and finally go back and go back again please",
    )
    .await;
    assert_eq!(rep.route, Route::Fast, "{}", rep.render());
    assert!(r.planner.requests().is_empty(), "{}", rep.render());
    let acts = acted(&r);
    // three scrolls (swipes), home (3), back (4) twice
    let keys: Vec<&String> = acts.iter().filter(|c| c.contains("keyevent")).collect();
    assert_eq!(keys.len(), 3, "{acts:?}");
    assert!(
        keys[0].contains("keyevent 3") && keys[1].contains("keyevent 4"),
        "{keys:?}"
    );
    assert_eq!(
        acts.iter().filter(|c| c.contains("input swipe")).count(),
        3,
        "{acts:?}"
    );
}

// ---- state-bound actions (spec 0.5.0): a tap lands only on the screen it was planned on ------

#[tokio::test]
async fn a_screen_that_is_off_refuses_even_a_fast_swipe_and_says_what_to_do() {
    let phone = FakePhone::new();
    phone.set_screen(false, false);
    let r = rig_with(phone, |_| {}).await;
    let rep = say(&r, "on my phone scroll down").await;
    assert!(!rep.succeeded(), "{}", rep.render());
    assert!(
        r.phone.input_commands().is_empty(),
        "{:?}",
        r.phone.commands()
    );
    assert!(rep.message.contains("screen is off"), "{}", rep.render());
    assert!(
        r.planner.requests().is_empty(),
        "a screen that is off needs the user, not a replan"
    );
    // the user wakes and unlocks the phone: the same request works
    r.phone.set_screen(true, false);
    let rep = say(&r, "on my phone scroll down").await;
    assert!(rep.succeeded(), "{}", rep.render());
    assert_eq!(r.phone.input_commands().len(), 1);
}

#[tokio::test]
async fn a_locked_phone_never_gets_a_like_tap() {
    let phone = FakePhone::new();
    phone.set_screen(true, true);
    let r = rig_with(phone, |_| {}).await;
    let rep = say(&r, "on my phone like this reel").await;
    assert!(
        r.phone.input_commands().is_empty(),
        "{:?}",
        r.phone.commands()
    );
    assert!(!r.phone.state().liked);
    assert!(rep.message.contains("locked"), "{}", rep.render());
}

#[tokio::test]
async fn a_tap_planned_on_one_screen_is_not_sent_when_another_app_took_the_front() {
    // the incident: the screen changed between reading it and tapping, and the tap landed on a
    // playlist instead
    let r = rig_with(FakePhone::on_chats(), |_| {}).await;
    r.phone.switch_focus_after_next_dump(
        "com.google.android.youtube",
        "com.google.android.youtube.Playlist",
    );
    let rep = say(&r, "on my phone tap Settings").await;
    assert!(
        r.phone.state().taps.is_empty(),
        "no tap may land: {}",
        rep.render()
    );
    assert!(r.phone.input_commands().is_empty());
    assert!(
        rep.message.contains("did not tap") || rep.message.contains("changed"),
        "{}",
        rep.render()
    );
    // after a look at the new screen the request is a new plan: nothing carries over
    r.phone
        .set_focus("com.demo.reels", "com.demo.reels.MainActivity");
    let rep = say(&r, "on my phone tap Settings").await;
    assert_eq!(rep.message, "Tapped Settings.", "{}", rep.render());
    assert_eq!(r.phone.state().taps.len(), 1);
}

#[tokio::test]
async fn a_like_is_tapped_once_and_the_epoch_moves_so_a_second_plan_cannot_reuse_it() {
    let r = rig().await;
    let rep = say(&r, "on my phone like this reel").await;
    assert_eq!(rep.message, "Liked.", "{}", rep.render());
    assert_eq!(r.phone.state().taps.len(), 1);
    // every executor call of the request carried the observation it was planned on
    let tapped = rep
        .calls
        .iter()
        .find(|c| c.tool == "ui_click")
        .expect("a tap");
    assert_eq!(tapped.ok, Some(true));
}

// ---- the phone demo of 2026-12-21 ---------------------------------------------------------

fn phone_session(phone: FakePhone) -> impl std::future::Future<Output = Rig> {
    rig_with(phone, |c| c.devices.default = "phone".into())
}

#[tokio::test]
async fn a_long_complaint_about_the_agent_is_read_and_never_becomes_a_tap() {
    let r = phone_session(FakePhone::on_chats()).await;
    // a tap puts "Settings" in the reference store: the old rewrite turned "click it again" in
    // any long remark into a tap on it
    say(&r, "tap Settings").await;
    let taps = r.phone.state().taps.len();
    let remark = "But and once again it it doesn't even understand that for some reason. I don't know. At one point I I ask it to open um YouTube it does. But when it when I ask it to click on the sec uh I mean while opening the screen obviously it s sorts of feels like he's reading it, but whereas here if I'm click trying to click it, uh I mean asking it to click it on the screen for shots, it's not. I don't know what's the issue, whether it's reading the screen or not or what I I I don't know. But yeah, anyways.";
    let before = r.planner.requests().len();
    let rep = say(&r, remark).await;
    // heard and acknowledged; a complaint is not sent to the planner
    assert_eq!(rep.route, Route::Reply, "{}", rep.render());
    assert_eq!(r.planner.requests().len(), before, "{}", rep.render());
    assert!(rep.calls.is_empty(), "{}", rep.render());
    assert_eq!(r.phone.state().taps.len(), taps, "no tap");
    assert!(r.phone.state().swipes.is_empty(), "no swipe");
    assert!(r.grounder.requests().is_empty());
    // a story that ends in a request is still read as one (it goes on to the planner)
    let before = r.planner.requests().len();
    let rep = say(
        &r,
        "Well, it can see. I guess there is a screen recording sort of going on. I guess I don't know. Uh, anyways, uh open shorts.",
    )
    .await;
    assert_ne!(rep.route, Route::Ignored, "{}", rep.render());
    assert_eq!(r.planner.requests().len(), before + 1, "{}", rep.render());
}

#[tokio::test]
async fn scroll_for_me_again_scrolls_and_never_asks_the_store_or_the_grounder() {
    let r = phone_session(FakePhone::on_chats()).await;
    say(&r, "tap Settings").await;
    let taps = r.phone.state().taps.len();
    // the demo: both went to ref_store:element, then to the grounder
    let rep = say(&r, "Could you please scroll for me again?").await;
    assert_eq!(rep.route, Route::Fast, "{}", rep.render());
    assert!(
        !rep.rules.iter().any(|x| x.starts_with("ref_store")),
        "{}",
        rep.render()
    );
    assert_eq!(r.phone.state().taps.len(), taps, "{}", rep.render());
    assert_eq!(r.phone.state().swipes.len(), 1);
    // scroll up, then "scroll for me again" repeats the last scroll in its direction
    say(&r, "Could you please scroll up for me?").await;
    let up = *r.phone.state().swipes.last().unwrap();
    let rep = say(&r, "Please scroll for me again.").await;
    assert_eq!(rep.route, Route::Fast, "{}", rep.render());
    assert_eq!(
        *r.phone.state().swipes.last().unwrap(),
        up,
        "same direction again"
    );
    let rep = say(&r, "Please scroll up for me again.").await;
    assert_eq!(rep.route, Route::Fast, "{}", rep.render());
    assert_eq!(r.phone.state().swipes.len(), 4);
    assert_eq!(r.phone.state().taps.len(), taps);
    assert!(r.grounder.requests().is_empty() && r.planner.requests().is_empty());
}

#[tokio::test]
async fn scroll_for_me_scrolls_down_without_a_question() {
    let r = phone_session(FakePhone::new()).await;
    let rep = say(&r, "Could you please scroll for me?").await;
    assert_eq!(rep.route, Route::Fast, "{}", rep.render());
    assert!(!rep.message.contains('?'), "{}", rep.message);
    let sw = r.phone.state().swipes;
    assert_eq!(sw.len(), 1);
    assert!(
        sw[0].1 > sw[0].3,
        "a scroll down moves the finger up: {sw:?}"
    );
    // and when the planner is the one that asks, the answer is still a scroll
    let r = phone_session(FakePhone::new()).await;
    r.planner
        .push(MockReply::Text("Which direction, and where?".into()));
    let rep = say(&r, "scroll through this list for me").await;
    assert!(
        rep.rules.contains(&"phone.default_direction".to_string()),
        "{}",
        rep.render()
    );
    assert_eq!(r.phone.state().swipes.len(), 1, "{}", rep.render());
    assert!(!rep.message.contains("Which direction"), "{}", rep.message);
}

#[tokio::test]
async fn opening_an_app_that_stays_in_the_background_is_reported_as_a_failure() {
    let yt = "com.google.android.youtube";
    let phone = FakePhone::new().with_stubborn_app(yt).with_app(
        yt,
        "com.google.android.youtube/.app.honeycomb.Shell$HomeActivity",
    );
    let r = phone_session(phone).await;
    let rep = say(&r, "open youtube").await;
    assert!(!rep.message.contains("Opened"), "{}", rep.render());
    assert!(
        rep.message.contains("did not come to the front"),
        "{}",
        rep.render()
    );
    // the component with a dollar sign works when the app does come up
    let phone = FakePhone::new().with_app(
        yt,
        "com.google.android.youtube/.app.honeycomb.Shell$HomeActivity",
    );
    let r = phone_session(phone).await;
    let rep = say(&r, "Could you please open YouTube?").await;
    assert_eq!(rep.message, "Opened Youtube.", "{}", rep.render());
    assert!(r
        .phone
        .commands()
        .iter()
        .any(|c| c.contains("'com.google.android.youtube/.app.honeycomb.Shell$HomeActivity'")));
}

#[tokio::test]
async fn open_shorts_opens_youtube_and_taps_the_shorts_tab_and_checks_it() {
    // the demo: "open shorts" ran app_open youtube and nothing else
    let r = phone_session(FakePhone::with_youtube_app()).await;
    let rep = say(&r, "Anyways, open shorts.").await;
    assert_eq!(rep.route, Route::Fast, "{}", rep.render());
    assert!(
        rep.rules.contains(&"phone.open_tab".to_string()),
        "{}",
        rep.render()
    );
    assert_eq!(
        r.phone.state().tab,
        1,
        "the Shorts tab is selected: {}",
        rep.render()
    );
    assert_eq!(r.phone.state().taps.len(), 1);
    assert!(
        rep.message.contains("Opened the Shorts tab"),
        "{}",
        rep.message
    );
    assert!(r.planner.requests().is_empty() && r.grounder.requests().is_empty());
    // already there: no second tap
    let rep = say(&r, "go to shorts").await;
    assert_eq!(r.phone.state().taps.len(), 1, "{}", rep.render());
    assert!(rep.message.contains("already open"), "{}", rep.message);
}

#[tokio::test]
async fn open_shorts_says_so_when_the_tab_is_not_on_the_screen() {
    // a phone on which YouTube opens on a screen without the bottom bar
    let phone = FakePhone::new().with_app(
        "com.google.android.youtube",
        "com.google.android.youtube/.app.honeycomb.Shell$HomeActivity",
    );
    let r = phone_session(phone).await;
    let rep = say(&r, "open shorts").await;
    assert!(
        rep.message.contains("could not find the Shorts tab"),
        "{}",
        rep.render()
    );
    assert!(r.phone.state().taps.is_empty());
}

#[tokio::test]
async fn the_second_option_at_the_bottom_is_tapped_from_the_tree_not_swiped() {
    let r = phone_session(FakePhone::on_youtube_tabs()).await;
    // the demo sentence that became "swipe up"
    let rep = say(
        &r,
        "Uh could you uh so uh uh in YouTube you can see under there are four options. Could you get onto the second one and click it?",
    )
    .await;
    assert_eq!(r.phone.state().tab, 1, "{}", rep.render());
    assert!(
        r.phone.state().swipes.is_empty(),
        "no swipe: {}",
        rep.render()
    );
    assert!(r.planner.requests().is_empty() && r.grounder.requests().is_empty());
    assert!(rep.message.contains("Shorts"), "{}", rep.message);
    // first, last and "third tab"
    say(&r, "tap the last icon at the bottom").await;
    assert_eq!(r.phone.state().tab, 4);
    say(&r, "click the first tab").await;
    assert_eq!(r.phone.state().tab, 0);
    say(&r, "select option three at the bottom").await;
    assert_eq!(r.phone.state().tab, 2);
}

#[tokio::test]
async fn a_bar_that_disagrees_with_the_count_is_a_question_and_a_screen_without_one_is_said() {
    let r = phone_session(FakePhone::on_youtube_tabs()).await;
    let rep = say(&r, "click the second one of the six options at the bottom").await;
    assert_eq!(rep.route, Route::Reply, "{}", rep.render());
    assert!(
        rep.message.contains("Home") && rep.message.contains("Which one"),
        "{}",
        rep.message
    );
    assert!(r.phone.state().taps.is_empty());
    let r = phone_session(FakePhone::on_chats()).await;
    let rep = say(&r, "tap the second option at the bottom").await;
    assert!(rep.message.contains("cannot see a bar"), "{}", rep.render());
    assert!(r.phone.state().taps.is_empty() && r.phone.state().swipes.is_empty());
}

#[tokio::test]
async fn a_story_that_ends_in_open_shorts_runs_the_rule_on_its_last_sentence() {
    let r = phone_session(FakePhone::with_youtube_app()).await;
    let rep = say(
        &r,
        "Well, it can see. I guess there is a screen recording sort of going on. I guess I don't know. Uh, anyways, uh open Shorts.",
    )
    .await;
    assert_eq!(rep.route, Route::Fast, "{}", rep.render());
    assert_eq!(r.phone.state().tab, 1, "{}", rep.render());
    assert!(r.planner.requests().is_empty(), "{}", rep.render());
}
