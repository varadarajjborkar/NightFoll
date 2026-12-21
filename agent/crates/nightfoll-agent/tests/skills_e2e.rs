//! The generic app skills through the agent: mock executor playing a chat app from the text
//! fixtures, mock model hosts. Nothing here touches the real machine.

use nf_config::{Config, ConfirmPolicy};
use nf_core_types::Transcript;
use nf_safety::{Answer, FixedConfirmer};
use nf_testkit::{
    test_platform, ArgsHook, MockExecutor, MockOpenAi, MockReply, MockState, MockWindow,
};
use nightfoll_agent::{Agent, AgentOptions, ExecutorChoice, RequestReport, Route};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CHAT: &str = include_str!("../../nf-screen/tests/fixtures/whatsapp_chat.tree");
const MENU: &str = include_str!("../../nf-screen/tests/fixtures/whatsapp_menu.tree");
const REPLY: &str = include_str!("../../nf-screen/tests/fixtures/whatsapp_reply.tree");
const NOTES: &str = include_str!("../../nf-screen/tests/fixtures/notes.tree");

type Sent = Arc<Mutex<Vec<String>>>;

fn line_of<'a>(tree: &'a str, r: &str) -> Option<&'a str> {
    tree.lines()
        .find(|l| l.trim_start().starts_with(&format!("{r} ")))
}

/// Put `text` into the value of the element line `r`.
fn set_value(tree: &str, r: &str, text: &str) -> String {
    tree.lines()
        .map(|l| {
            if !l.trim_start().starts_with(&format!("{r} ")) {
                return l.to_string();
            }
            let at = l.find(" @").unwrap_or(l.len());
            let head = match l.find(" =\"") {
                Some(v) if v < at => &l[..v],
                _ => &l[..at],
            };
            format!("{head} =\"{text}\"{}", &l[at..])
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn composer_ref(tree: &str) -> String {
    tree.lines()
        .find(|l| l.contains("TextArea \"Type a message\""))
        .and_then(|l| l.trim_start().split(' ').next())
        .unwrap_or("")
        .to_string()
}

fn deliver(s: &mut MockState, sent: &Sent) {
    let tree = s.ui_tree.clone().unwrap_or_default();
    let Some(line) = tree
        .lines()
        .find(|l| l.contains("TextArea \"Type a message\""))
    else {
        return;
    };
    let Some(v) = line.find(" =\"") else { return };
    let rest = &line[v + 3..];
    let text = rest[..rest.find('"').unwrap_or(0)].to_string();
    if text.is_empty() {
        return;
    }
    sent.lock().unwrap().push(text);
    let r = line.trim_start().split(' ').next().unwrap().to_string();
    s.ui_tree = Some(set_value(&tree, &r, ""));
}

/// A chat app: right click on a message opens its menu, Reply shows the reply banner, typing
/// fills the box, the Send button or Enter delivers.
fn chat_hook(sent: Sent) -> ArgsHook {
    Arc::new(move |tool: &str, args: &Value, s: &mut MockState| {
        let tree = s.ui_tree.clone().unwrap_or_default();
        let r = args.get("ref").and_then(Value::as_str).unwrap_or("");
        let line = line_of(&tree, r).unwrap_or("").to_string();
        match tool {
            "ui_click" => {
                if args.get("button").and_then(Value::as_str) == Some("right")
                    && line.contains("meeting")
                {
                    s.ui_tree = Some(MENU.into());
                } else if line.contains("MenuItem \"Reply\"") {
                    s.ui_tree = Some(REPLY.into());
                } else if line.contains("Button \"Send\"") {
                    deliver(s, &sent);
                }
            }
            "ui_type" => {
                let text = args["text"].as_str().unwrap_or("");
                // Without a ref the text goes to the focused box: the message box here.
                let target = if r.is_empty() {
                    composer_ref(&tree)
                } else {
                    r.to_string()
                };
                if !target.is_empty() {
                    s.ui_tree = Some(set_value(&tree, &target, text));
                }
            }
            "ui_key" if args["chord"] == "enter" => deliver(s, &sent),
            _ => {}
        }
    })
}

fn state(tree: &str) -> MockState {
    MockState {
        running: vec!["WhatsApp".into(), "Finder".into()],
        windows: vec![MockWindow {
            app: "WhatsApp".into(),
            title: "WhatsApp".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["WhatsApp".into(), "Finder".into()]),
        ui_tree: Some(tree.to_string()),
        ..MockState::default()
    }
}

async fn agent(
    mock: MockExecutor,
    planner: Option<&MockOpenAi>,
    confirm: Answer,
    tweak: impl FnOnce(&mut Config),
) -> Agent {
    let mut cfg = Config::default();
    cfg.telemetry.enabled = false;
    cfg.planner.host.timeout_ms = 3000;
    cfg.executor.call_timeout_ms = 3000;
    cfg.safety.floor.click_pacing_ms = 0;
    cfg.perception.stream = false;
    cfg.perception.settle_ms = 1;
    cfg.compose.auto_send_ms = 60;
    if let Some(p) = planner {
        cfg.planner.host.base_url = p.base_url();
    }
    tweak(&mut cfg);
    let inst = mock.state().installed;
    Agent::new(
        cfg,
        AgentOptions {
            platform: test_platform(),
            executor: ExecutorChoice::Mock(mock),
            confirmer: Arc::new(FixedConfirmer(confirm)),
            installed_override: inst,
            previous_installed: None,
        },
    )
    .await
    .unwrap()
}

/// A click on an element of the screen in front, with no planner: prompt v6 answers a name that is
/// on the screen at the precedence gate (route `Fast`, rule `salience:...`) where prompt 3 used the
/// screen route (`Screen`). Same executor call, same ref.
fn screen_click(r: &nightfoll_agent::RequestReport) -> bool {
    r.route == Route::Screen
        || (r.route == Route::Fast && r.rules.iter().any(|x| x.starts_with("salience:")))
}

async fn say(a: &Agent, text: &str) -> RequestReport {
    a.handle(Transcript::from_text(text)).await
}

fn tools(mock: &MockExecutor) -> Vec<String> {
    mock.calls()
        .into_iter()
        .map(|c| c.name)
        .filter(|n| {
            !matches!(
                n.as_str(),
                "app_list_running" | "window_list" | "perception_poll" | "ui_tree"
            )
        })
        .collect()
}

fn world(tree: &str) -> (MockExecutor, Sent) {
    let mock = MockExecutor::from_state(state(tree));
    let sent: Sent = Arc::default();
    mock.set_args_hook(chat_hook(sent.clone()));
    (mock, sent)
}

const REPLY_REQUEST: &str = "reply to the message about the meeting saying I'll be late";

#[tokio::test]
async fn reply_to_a_message_sends_after_the_countdown() {
    let (mock, sent) = world(CHAT);
    let a = agent(mock.clone(), None, Answer::No, |_| {}).await;
    let r = say(&a, REPLY_REQUEST).await;
    assert_eq!(r.route, Route::Skill, "{}", r.render());
    assert_eq!(
        tools(&mock),
        ["ui_click", "ui_click", "ui_type", "ui_click"],
        "{}",
        r.render()
    );
    assert_eq!(*sent.lock().unwrap(), ["I'll be late"]);
    let info = r.skill.as_ref().unwrap();
    assert_eq!(
        (info.intent.as_str(), info.why.as_str()),
        ("reply", "reply_to_message")
    );
    assert_eq!(info.sends, ["auto"]);
    assert!(r.message.contains("Sent"), "{}", r.message);
    assert!(r.succeeded());
    // The report and the telemetry-bound JSON never hold what was typed.
    let json = serde_json::to_string(&(&r.calls, &r.skill)).unwrap();
    assert!(
        !json.contains("be late") && !json.contains("meeting"),
        "{json}"
    );
    assert!(r.calls.iter().any(|c| c.args["text"] == "(12 characters)"));
}

#[tokio::test]
async fn with_auto_send_off_the_send_is_a_question() {
    let (mock, sent) = world(CHAT);
    let a = agent(mock.clone(), None, Answer::No, |c| {
        c.compose.auto_send = false
    })
    .await;
    let r = say(&a, REPLY_REQUEST).await;
    assert!(sent.lock().unwrap().is_empty());
    assert_eq!(r.skill.as_ref().unwrap().sends, ["asked_no"]);
    assert!(r.message.contains("did not send"), "{}", r.message);
    // A yes sends it.
    let (mock, sent) = world(CHAT);
    let a = agent(mock, None, Answer::Yes, |c| c.compose.auto_send = false).await;
    let r = say(&a, REPLY_REQUEST).await;
    assert_eq!(*sent.lock().unwrap(), ["I'll be late"]);
    assert_eq!(r.skill.as_ref().unwrap().sends, ["asked_yes"]);
}

#[tokio::test]
async fn the_confirm_policy_deny_leaves_the_draft_unsent() {
    let (mock, sent) = world(CHAT);
    let a = agent(mock, None, Answer::Yes, |c| {
        c.safety.confirm_policy = ConfirmPolicy::Deny;
    })
    .await;
    let r = say(&a, REPLY_REQUEST).await;
    assert!(sent.lock().unwrap().is_empty());
    assert_eq!(r.route, Route::Refused, "{}", r.render());
    assert_eq!(r.skill.as_ref().unwrap().sends, ["denied"]);
}

#[tokio::test]
async fn allow_policy_never_skips_the_question_for_a_doubtful_send() {
    // "type ... and send it" without a pause is a question even under `allow`.
    let (mock, sent) = world(CHAT);
    let a = agent(mock, None, Answer::No, |c| {
        c.safety.confirm_policy = ConfirmPolicy::Allow;
    })
    .await;
    let r = say(&a, "type I will call you and send it").await;
    assert!(sent.lock().unwrap().is_empty(), "{}", r.render());
    assert_eq!(r.skill.as_ref().unwrap().sends, ["asked_no"]);
}

#[tokio::test]
async fn a_cancelled_countdown_sends_nothing() {
    let (mock, sent) = world(CHAT);
    let a = Arc::new(agent(mock, None, Answer::No, |c| c.compose.auto_send_ms = 1500).await);
    let hub = a.cancel_hub();
    let a2 = a.clone();
    let t = tokio::spawn(async move { say(&a2, "send hello for me").await });
    tokio::time::sleep(Duration::from_millis(400)).await;
    hub.trigger();
    let r = t.await.unwrap();
    assert!(sent.lock().unwrap().is_empty(), "{}", r.render());
    assert_eq!(r.skill.as_ref().unwrap().sends, ["cancelled"]);
    assert!(r.message.contains("did not send"), "{}", r.message);
}

#[tokio::test]
async fn typing_never_sends() {
    let (mock, sent) = world(CHAT);
    let a = agent(mock.clone(), None, Answer::Yes, |_| {}).await;
    let r = say(&a, "type can you send me the notes in the message box").await;
    assert_eq!(r.route, Route::Skill, "{}", r.render());
    assert_eq!(tools(&mock), ["ui_type"]);
    assert!(sent.lock().unwrap().is_empty());
    assert!(r.skill.unwrap().sends.is_empty());
    // The text went into the box by ref.
    let typed = mock
        .calls()
        .into_iter()
        .find(|c| c.name == "ui_type")
        .unwrap();
    assert!(typed.arguments.get("ref").is_some());
    assert_eq!(typed.arguments["text"], "can you send me the notes");
}

#[tokio::test]
async fn an_explicit_send_frame_goes_through_without_a_question() {
    let (mock, sent) = world(CHAT);
    let a = agent(mock, None, Answer::No, |_| {}).await;
    let r = say(&a, "could you send hi how are you for me").await;
    assert_eq!(*sent.lock().unwrap(), ["hi how are you"], "{}", r.render());
    assert_eq!(r.skill.unwrap().sends, ["auto"]);
}

#[tokio::test]
async fn a_bare_send_without_a_draft_asks() {
    let (mock, sent) = world(set_value(CHAT, &composer_ref(CHAT), "typed by hand").as_str());
    let a = agent(mock, None, Answer::No, |_| {}).await;
    let r = say(&a, "send it").await;
    assert!(sent.lock().unwrap().is_empty());
    assert_eq!(r.skill.unwrap().sends, ["asked_no"]);
}

#[tokio::test]
async fn a_follow_up_send_sends_the_draft_that_was_typed() {
    let (mock, sent) = world(CHAT);
    let a = agent(mock, None, Answer::No, |_| {}).await;
    let r = say(&a, "type see you at five").await;
    // "type X" with nothing else is the fast path: typed into what has focus, never sent.
    assert_eq!(r.route, Route::Fast, "{}", r.render());
    assert!(sent.lock().unwrap().is_empty());
    let r = say(&a, "send it").await;
    assert_eq!(*sent.lock().unwrap(), ["see you at five"], "{}", r.render());
    assert_eq!(r.skill.unwrap().sends, ["auto"]);
    // The draft is spent.
    let r = say(&a, "send it").await;
    assert!(r.skill.is_none() || r.skill.unwrap().sends.iter().all(|s| s != "auto"));
}

#[tokio::test]
async fn every_way_the_user_asked_to_send_in_demo_v3_sends_the_draft() {
    for follow in [
        "Or could you send that Messages?",
        "could you send that message",
        "send that Messages",
        "I mean I I'm okay with you sending the Messages. Please go on.",
        "Uh also send it please",
        "send it",
        "send that message",
        "go ahead and send",
        "go ahead and send it",
        "you can send it",
        "you can send that message now",
        "yes send it",
        "please send the message",
        "hit send",
        "send the text",
        "How could you send this Messages?",
        "Uh I asked, could you please send this Messages? Send it.",
    ] {
        let (mock, sent) = world(CHAT);
        let a = agent(mock, None, Answer::No, |_| {}).await;
        say(&a, "type see you at five").await;
        assert!(sent.lock().unwrap().is_empty());
        let r = say(&a, follow).await;
        assert_eq!(
            *sent.lock().unwrap(),
            ["see you at five"],
            "{follow}: {}",
            r.render()
        );
        assert_ne!(r.route, Route::Reply, "{follow}: {}", r.render());
        assert!(!r.message.contains("can't send"), "{}", r.message);
    }
}

#[tokio::test]
async fn type_also_types_the_users_words_verbatim() {
    let (mock, sent) = world(CHAT);
    let a = agent(mock.clone(), None, Answer::No, |_| {}).await;
    let r = say(
        &a,
        "Uh could you also type what the fuck is going on? Uh how could you do this?",
    )
    .await;
    assert!(sent.lock().unwrap().is_empty());
    let typed: Vec<String> = mock
        .calls()
        .into_iter()
        .filter(|c| c.name == "ui_type")
        .map(|c| c.arguments["text"].as_str().unwrap_or("").to_string())
        .collect();
    assert_eq!(
        typed,
        ["what the fuck is going on? how could you do this?"],
        "{}",
        r.render()
    );
}

const REEL: &str = "e1 Window \"Instagram\" @0,0,1200,800\n e2 Button \"Like\" @900,400,40,40\n e3 Button \"Comment\" @900,450,40,40\n e4 Button \"Share\" @900,500,40,40\n";
const REEL_LIKED: &str = "e1 Window \"Instagram\" @0,0,1200,800\n e2 Button \"Unlike\" @900,400,40,40\n e3 Button \"Comment\" @900,450,40,40\n";

/// A page whose like button flips between Like and Unlike when clicked.
fn reel_world(start: &str) -> MockExecutor {
    let mock = MockExecutor::from_state(MockState {
        running: vec!["Safari".into(), "Finder".into()],
        windows: vec![MockWindow {
            app: "Safari".into(),
            title: "Instagram".into(),
            focused: true,
            ..MockWindow::default()
        }],
        installed: Some(vec!["Safari".into(), "Finder".into()]),
        ui_tree: Some(start.to_string()),
        ..MockState::default()
    });
    mock.set_args_hook(Arc::new(
        move |tool: &str, args: &Value, s: &mut MockState| {
            if tool == "ui_click" && args["ref"] == "e2" {
                let t = s.ui_tree.clone().unwrap_or_default();
                s.ui_tree = Some(
                    if t.contains("\"Unlike\"") {
                        REEL
                    } else {
                        REEL_LIKED
                    }
                    .to_string(),
                );
            }
        },
    ));
    mock
}

fn clicks(mock: &MockExecutor) -> usize {
    mock.calls().iter().filter(|c| c.name == "ui_click").count()
}

#[tokio::test]
async fn like_this_video_clicks_the_like_button_once_and_verifies() {
    let mock = reel_world(REEL);
    let a = agent(mock.clone(), None, Answer::No, |_| {}).await;
    let r = say(&a, "Could you like this video?").await;
    assert_eq!(r.route, Route::Skill, "{}", r.render());
    assert_eq!(clicks(&mock), 1, "{}", r.render());
    assert!(r.message.contains("Liked"), "{}", r.message);
    assert!(!r.message.contains("conversation"), "{}", r.message);
    // Asking again does not unlike it.
    let r = say(&a, "I mean could you hit the like button on this video?").await;
    assert_eq!(clicks(&mock), 1, "{}", r.render());
    assert!(r.message.contains("already liked"), "{}", r.message);
    // Unlike undoes it.
    let r = say(&a, "unlike this video").await;
    assert_eq!(clicks(&mock), 2, "{}", r.render());
}

#[tokio::test]
async fn open_prefers_the_control_on_the_screen_to_launching_an_app() {
    // Demo v3: "open Messages" launched Messages.app while the Instagram page showed a Messages
    // link, and "open updates" offered two apps while an Updates control was in front.
    let tree = "e1 Window \"Instagram\" @0,0,1200,800\n e2 Link \"Messages\" @10,100,100,30\n e3 Button \"Updates\" @10,140,100,30\n";
    let mock = reel_world(tree);
    // The page stays as it is after the click (the world's like button flip is for the reel).
    mock.set_args_hook(Arc::new(|_: &str, _: &Value, _: &mut MockState| {}));
    let a = agent(mock.clone(), None, Answer::No, |_| {}).await;
    let r = say(&a, "Could you please open Messages?").await;
    assert!(screen_click(&r), "{}", r.render());
    let names: Vec<_> = mock.calls().iter().map(|c| c.name.clone()).collect();
    assert!(!names.iter().any(|n| n == "app_open"), "{names:?}");
    assert_eq!(
        mock.calls()
            .iter()
            .find(|c| c.name == "ui_click")
            .unwrap()
            .arguments,
        serde_json::json!({"ref": "e2"})
    );
    let r = say(&a, "Um could you open updates?").await;
    assert!(screen_click(&r), "{}", r.render());
    assert_eq!(
        mock.calls()
            .iter()
            .rfind(|c| c.name == "ui_click")
            .unwrap()
            .arguments,
        serde_json::json!({"ref": "e3"})
    );
    // With nothing of that name on the page the app is launched as before.
    let mock = reel_world(REEL);
    let a = agent(mock.clone(), None, Answer::No, |_| {}).await;
    let r = say(&a, "Could you please open Messages?").await;
    assert_eq!(r.route, Route::Fast, "{}", r.render());
    assert!(mock.calls().iter().any(|c| c.name == "app_open"));
}

#[tokio::test]
async fn a_request_without_a_message_box_goes_on_to_the_planner() {
    let planner = MockOpenAi::start().await;
    planner.push(MockReply::Text("Which app should I write in?".into()));
    let (mock, sent) = world(NOTES);
    let a = agent(mock, Some(&planner), Answer::No, |_| {}).await;
    let r = say(&a, "write good morning").await;
    assert_eq!(r.route, Route::Reply, "{}", r.render());
    assert_eq!(planner.requests().len(), 1);
    assert!(sent.lock().unwrap().is_empty());
}

#[tokio::test]
async fn off_switch_leaves_these_requests_to_the_planner() {
    let planner = MockOpenAi::start().await;
    planner.push(MockReply::Text("ok".into()));
    let (mock, _) = world(CHAT);
    let a = agent(mock.clone(), Some(&planner), Answer::No, |c| {
        c.compose.enabled = false
    })
    .await;
    let r = say(&a, REPLY_REQUEST).await;
    assert_eq!(r.route, Route::Reply);
    assert!(!tools(&mock).contains(&"ui_type".to_string()));
}

#[tokio::test]
async fn the_fast_path_is_untouched() {
    let (mock, _) = world(CHAT);
    let a = agent(mock.clone(), None, Answer::No, |_| {}).await;
    let r = say(&a, "turn the volume down").await;
    assert_eq!(r.route, Route::Fast);
    assert!(r.skill.is_none());
    assert!(!mock.calls().iter().any(|c| c.name == "ui_tree"));
}

#[tokio::test]
async fn text_the_planner_typed_is_the_agents_own_draft() {
    // Demo 22:14: the planner typed the text, then "Send it" asked [y/N] because the agent did
    // not count it as its own. It sends after the countdown, with no question.
    let planner = MockOpenAi::start().await;
    planner.push(MockReply::ToolCalls(vec![(
        "ui_type".into(),
        json!({"text": "Hey there, this is from demo3"}),
    )]));
    let (mock, sent) = world(CHAT);
    let a = agent(mock, Some(&planner), Answer::No, |_| {}).await;
    let r = say(&a, "Yeah, at least he got to know what is his over here. It is contexting to you. Anyways, attention as well. Could you please type in here? Hey there, this is from demo3").await;
    assert_eq!(r.route, Route::Planner, "{}", r.render());
    assert!(sent.lock().unwrap().is_empty());
    let r = say(&a, "Send it.").await;
    assert_eq!(
        *sent.lock().unwrap(),
        ["Hey there, this is from demo3"],
        "{}",
        r.render()
    );
    assert_eq!(r.skill.unwrap().sends, ["auto"]);
}

#[tokio::test]
async fn add_in_the_chat_types_the_words_even_when_the_window_cannot_be_read() {
    // The demo regression runs with no readable screen: the words still go to the focused field,
    // the planner is never asked, and nothing is sent.
    let mock = MockExecutor::from_state(MockState {
        ui_tree: None,
        ..state(CHAT)
    });
    let a = agent(mock.clone(), None, Answer::No, |_| {}).await;
    let r = say(
        &a,
        "Uh in i in in the chat add in that I will be sending him the demo soon. This is from the demo.",
    )
    .await;
    assert_eq!(r.route, Route::Skill, "{}", r.render());
    let typed: Vec<_> = mock
        .calls()
        .into_iter()
        .filter(|c| c.name == "ui_type")
        .collect();
    assert_eq!(typed.len(), 1, "{}", r.render());
    assert_eq!(
        typed[0].arguments["text"],
        "I will be sending him the demo soon. This is from the demo"
    );
    assert!(!tools(&mock)
        .iter()
        .any(|t| t.contains("send") || t == "ui_click"));
}
