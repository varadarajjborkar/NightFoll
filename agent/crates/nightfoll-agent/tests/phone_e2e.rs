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
    assert_eq!(phone.catalog().version, "0.4.0");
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
