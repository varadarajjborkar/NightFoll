#![allow(missing_docs)]
//! Every generic skill, run step by step against the fixture simulator. No real app, no real
//! input: a screen is a text fixture, a click is a rule.

mod common;

use common::sim::{rule, run, End, Sim};
use nf_screen::{plan_request, Scope, Skill, Who};

fn whatsapp(start: &'static str) -> Sim {
    Sim::new(
        "WhatsApp",
        start,
        &[
            "whatsapp_empty",
            "whatsapp_short",
            "whatsapp_search_anita",
            "whatsapp_chat_anita",
            "whatsapp_twins",
            "whatsapp_chat",
            "whatsapp_menu",
            "whatsapp_react",
            "whatsapp_reply",
        ],
        vec![
            rule(
                "whatsapp_empty",
                "ui_click",
                "Vaibhav Naudiyal",
                "",
                "whatsapp_chat",
            ),
            rule(
                "whatsapp_empty",
                "ui_click",
                "Priya Sharma",
                "",
                "whatsapp_chat",
            ),
            rule(
                "whatsapp_short",
                "ui_type",
                "Search",
                "anita",
                "whatsapp_search_anita",
            ),
            rule(
                "whatsapp_search_anita",
                "ui_click",
                "Anita Desai",
                "",
                "whatsapp_chat_anita",
            ),
            rule(
                "whatsapp_chat",
                "ui_click",
                "meeting",
                "right",
                "whatsapp_menu",
            ),
            rule(
                "whatsapp_chat",
                "ui_click",
                "notes",
                "right",
                "whatsapp_menu",
            ),
            rule("whatsapp_menu", "ui_click", "Reply", "", "whatsapp_reply"),
            rule("whatsapp_menu", "ui_click", "React", "", "whatsapp_react"),
            rule(
                "whatsapp_react",
                "ui_click",
                "\u{1f44d}",
                "",
                "whatsapp_chat",
            ),
        ],
    )
}

fn plan(s: &str) -> Vec<Skill> {
    plan_request(s, None)
        .unwrap_or_else(|| panic!("no plan for {s}"))
        .steps
}

fn composer_value(sim: &Sim) -> String {
    let sc = sim.scene();
    let c = sc.composer().expect("a composer");
    sim.screens[sim.cur][c].value.clone()
}

#[test]
fn open_a_chat_by_a_misheard_name() {
    let mut sim = whatsapp("whatsapp_empty");
    let r = run(&mut sim, plan("open the chat with Vaibhav Nadial"), false);
    assert_eq!(
        r.end,
        End::Done("Opened Vaibhav Naudiyal".into()),
        "{:?}",
        r.tools
    );
    assert_eq!(sim.cur, "whatsapp_chat");
    assert_eq!(r.tools, ["ui_click"]);
}

#[test]
fn a_name_not_in_the_list_is_searched_for_then_opened() {
    let mut sim = whatsapp("whatsapp_short");
    let r = run(&mut sim, plan("open the chat named Anita Desai"), false);
    assert_eq!(
        r.end,
        End::Done("Opened Anita Desai".into()),
        "{:?}",
        r.tools
    );
    assert_eq!(sim.cur, "whatsapp_chat_anita");
    // click the search box, type the name, click the result
    assert_eq!(r.tools, ["ui_click", "ui_type", "ui_click"]);
}

#[test]
fn two_sound_alike_names_are_a_question() {
    let mut sim = whatsapp("whatsapp_twins");
    let r = run(&mut sim, plan("open the chat with Vaibhav Nadial"), false);
    match r.end {
        End::Ask(q) => assert!(
            q.contains("Vaibhav Naudiyal") && q.contains("Naudiyaal"),
            "{q}"
        ),
        e => panic!("{e:?}"),
    }
    assert!(r.tools.is_empty());
}

#[test]
fn compose_types_into_the_message_box_and_never_sends() {
    let mut sim = whatsapp("whatsapp_chat");
    let r = run(
        &mut sim,
        plan("type hello how are you in the message box"),
        true,
    );
    assert!(matches!(r.end, End::Done(_)), "{:?}", r.end);
    assert_eq!(composer_value(&sim), "hello how are you");
    assert!(sim.sent.is_empty());
    assert!(r.send_requests.is_empty());
    let d = r.draft.unwrap();
    assert!(d.readback_ok && d.recipient_ok);
    // The text went into the composer by ref.
    assert_eq!(sim.log.last().unwrap().0, "ui_type");
    assert!(sim.log.last().unwrap().1.get("ref").is_some());
}

#[test]
fn a_send_in_the_content_is_typed_not_sent() {
    let mut sim = whatsapp("whatsapp_chat");
    let r = run(
        &mut sim,
        plan("type can you send me the notes for him"),
        true,
    );
    assert!(matches!(r.end, End::Done(_)));
    assert_eq!(composer_value(&sim), "can you send me the notes");
    assert!(sim.sent.is_empty() && r.send_requests.is_empty());
    let mut sim = whatsapp("whatsapp_chat");
    run(&mut sim, plan("write send me the pdf"), true);
    assert_eq!(composer_value(&sim), "send me the pdf");
    assert!(sim.sent.is_empty());
}

#[test]
fn an_explicit_send_frame_types_checks_and_asks_for_the_send() {
    let mut sim = whatsapp("whatsapp_chat");
    let r = run(&mut sim, plan("could you send hi how are you for me"), true);
    assert_eq!(r.send_requests.len(), 1);
    let (chat, text, auto_ok, doubt) = &r.send_requests[0];
    assert_eq!(chat, "Vaibhav Naudiyal");
    assert_eq!(text, "hi how are you");
    assert!(*auto_ok, "{doubt}");
    assert_eq!(sim.sent, ["hi how are you"]);
    assert!(
        matches!(r.end, End::Done(ref m) if m == "Sent"),
        "{:?}",
        r.end
    );
    // The send went through the Send button next to the box.
    assert_eq!(sim.log.last().unwrap().0, "ui_click");
}

#[test]
fn send_names_the_chat_and_a_declined_send_leaves_the_draft() {
    let mut sim = whatsapp("whatsapp_chat");
    let r = run(
        &mut sim,
        plan("tell him that I'll send the notes tonight"),
        false,
    );
    assert_eq!(r.send_requests.len(), 1);
    assert_eq!(r.end, End::Fail("send declined".into()));
    assert!(sim.sent.is_empty());
    assert_eq!(composer_value(&sim), "I'll send the notes tonight");
}

#[test]
fn text_that_is_not_what_was_typed_is_never_auto_sent() {
    let mut sim = whatsapp("whatsapp_chat");
    // Something was already in the box.
    let c = sim.scene().composer().unwrap();
    sim.screens.get_mut("whatsapp_chat").unwrap()[c].value = "old draft ".into();
    let r = run(&mut sim, plan("send hello for me"), true);
    let (_, _, auto_ok, doubt) = &r.send_requests[0];
    assert!(!auto_ok);
    assert!(doubt.contains("not what I typed"), "{doubt}");
}

#[test]
fn a_follow_up_send_without_a_draft_of_ours_is_a_question() {
    let mut sim = whatsapp("whatsapp_chat");
    let c = sim.scene().composer().unwrap();
    sim.screens.get_mut("whatsapp_chat").unwrap()[c].value = "typed by hand".into();
    let r = run(&mut sim, plan("send it"), true);
    let (_, text, auto_ok, _) = &r.send_requests[0];
    assert_eq!(text, "typed by hand");
    assert!(!auto_ok);
    // An empty box has nothing to send.
    let mut sim = whatsapp("whatsapp_chat");
    let r = run(&mut sim, plan("send it"), true);
    assert!(matches!(r.end, End::Fail(_)));
    assert!(r.send_requests.is_empty());
}

#[test]
fn a_trailing_send_without_a_pause_stays_a_question() {
    let mut sim = whatsapp("whatsapp_chat");
    let r = run(&mut sim, plan("type I will call you and send it"), true);
    let (_, text, auto_ok, doubt) = &r.send_requests[0];
    assert_eq!(text, "I will call you");
    assert!(!auto_ok);
    assert!(doubt.contains("did not say"), "{doubt}");
}

#[test]
fn a_name_first_message_opens_the_chat_then_types() {
    let mut sim = whatsapp("whatsapp_empty");
    let r = run(&mut sim, plan("send Vaibhav Nadial I'll be late"), true);
    assert_eq!(sim.cur, "whatsapp_chat");
    let (chat, text, auto_ok, doubt) = &r.send_requests[0];
    assert_eq!(chat, "Vaibhav Naudiyal");
    assert_eq!(text, "I'll be late");
    assert!(*auto_ok, "{doubt}");
    assert_eq!(sim.sent, ["I'll be late"]);
}

#[test]
fn an_unknown_capitalised_name_is_never_typed_into_the_open_chat() {
    let mut sim = whatsapp("whatsapp_chat");
    let r = run(&mut sim, plan("send Zaheer I reached home"), true);
    assert!(
        matches!(r.end, End::Fail(ref m) if m.contains("Zaheer")),
        "{:?}",
        r.end
    );
    assert!(sim.sent.is_empty());
    assert!(composer_value(&sim).is_empty());
    // An everyday first word is message text for the open chat.
    let mut sim = whatsapp("whatsapp_chat");
    let r = run(&mut sim, plan("send Hello how are you"), true);
    assert_eq!(sim.sent, ["Hello how are you"], "{:?}", r.end);
}

#[test]
fn write_to_a_named_chat_types_but_does_not_send() {
    let mut sim = whatsapp("whatsapp_empty");
    let r = run(&mut sim, plan("write hi to Vaibhav"), true);
    assert!(matches!(r.end, End::Done(_)), "{:?}", r.end);
    assert_eq!(sim.cur, "whatsapp_chat");
    assert_eq!(composer_value(&sim), "hi");
    assert!(sim.sent.is_empty() && r.send_requests.is_empty());
}

#[test]
fn the_wrong_chat_blocks_the_automatic_send() {
    // Clicking the row opens a chat with another name.
    let mut sim = whatsapp("whatsapp_empty");
    sim.rules.clear();
    sim.rules.push(rule(
        "whatsapp_empty",
        "ui_click",
        "Priya",
        "",
        "whatsapp_chat",
    ));
    let r = run(&mut sim, plan("tell Priya Sharma that I am late"), true);
    let (_, _, auto_ok, doubt) = &r.send_requests[0];
    assert!(!auto_ok);
    assert!(doubt.contains("header"), "{doubt}");
}

#[test]
fn reply_to_a_message_about_the_meeting() {
    let mut sim = whatsapp("whatsapp_chat");
    let r = run(
        &mut sim,
        plan("reply to the message about the meeting saying I'll be late"),
        true,
    );
    assert_eq!(sim.cur, "whatsapp_reply", "{:?}", r.end);
    // right click the bubble, click Reply, type, send
    assert_eq!(
        r.tools,
        ["ui_click", "ui_click", "ui_type", "send"],
        "{:?}",
        r.end
    );
    assert_eq!(sim.log[0].1["button"], "right");
    assert_eq!(sim.sent, ["I'll be late"]);
    let (_, text, auto_ok, doubt) = &r.send_requests[0];
    assert_eq!(text, "I'll be late");
    assert!(*auto_ok, "{doubt}");
}

#[test]
fn react_thumbs_up_to_his_last_message() {
    let mut sim = whatsapp("whatsapp_chat");
    let r = run(&mut sim, plan("react thumbs up to his last message"), false);
    assert_eq!(
        r.end,
        End::Done("Reacted with \u{1f44d}".into()),
        "{:?}",
        r.tools
    );
    // right click "Can you send me the notes?", React, the thumb
    assert_eq!(r.tools, ["ui_click", "ui_click", "ui_click"]);
    assert_eq!(sim.log[0].1["button"], "right");
    assert!(sim.sent.is_empty());
}

#[test]
fn which_message_is_a_question_when_two_fit() {
    let mut sim = whatsapp("whatsapp_chat");
    let r = run(
        &mut sim,
        plan("react thumbs up to the message about the dinner"),
        false,
    );
    assert!(
        matches!(r.end, End::Fail(ref m) if m.contains("find that message")),
        "{:?}",
        r.end
    );
}

fn slack() -> Sim {
    Sim::new(
        "Slack",
        "slack_channel",
        &[
            "slack_channel",
            "slack_hover",
            "slack_picker",
            "slack_picker_empty",
            "slack_thread",
        ],
        vec![
            rule("slack_channel", "ui_move", "meeting", "", "slack_hover"),
            rule(
                "slack_hover",
                "ui_click",
                "Reply in thread",
                "",
                "slack_thread",
            ),
            rule(
                "slack_hover",
                "ui_click",
                "Add reaction",
                "",
                "slack_picker_empty",
            ),
            rule(
                "slack_picker_empty",
                "ui_type",
                "Search all emoji",
                "thumbs",
                "slack_picker",
            ),
            rule("slack_picker", "ui_click", "thumbsup", "", "slack_channel"),
        ],
    )
}

#[test]
fn slack_reply_in_thread_after_a_hover_when_right_click_shows_nothing() {
    let mut sim = slack();
    let r = run(
        &mut sim,
        plan("reply to the message about the meeting saying on it"),
        true,
    );
    assert_eq!(sim.cur, "slack_thread", "{:?} {:?}", r.end, r.tools);
    assert_eq!(
        r.tools,
        ["ui_click", "ui_move", "ui_click", "ui_type", "send"]
    );
    assert_eq!(sim.sent, ["on it"]);
}

#[test]
fn slack_reaction_through_the_emoji_picker_search() {
    let mut sim = slack();
    let r = run(
        &mut sim,
        plan("react thumbs up to the message about the meeting"),
        false,
    );
    assert_eq!(
        r.end,
        End::Done("Reacted with \u{1f44d}".into()),
        "{:?} {:?}",
        r.end,
        r.tools
    );
    assert_eq!(
        r.tools,
        ["ui_click", "ui_move", "ui_click", "ui_type", "ui_click"]
    );
    assert_eq!(sim.cur, "slack_channel");
}

#[test]
fn telegram_reaction_bar_is_clicked_directly() {
    let mut sim = Sim::new(
        "Telegram",
        "telegram_chat",
        &["telegram_chat", "telegram_menu"],
        vec![
            rule(
                "telegram_chat",
                "ui_click",
                "tickets",
                "right",
                "telegram_menu",
            ),
            rule("telegram_menu", "ui_click", "\u{2764}", "", "telegram_chat"),
        ],
    );
    let r = run(
        &mut sim,
        plan("react with a heart to the message about the tickets"),
        false,
    );
    assert_eq!(
        r.end,
        End::Done("Reacted with \u{2764}\u{fe0f}".into()),
        "{:?}",
        r.tools
    );
    assert_eq!(r.tools, ["ui_click", "ui_click"]);
}

#[test]
fn messages_tapback_goes_through_the_menu_then_the_popover() {
    let mut sim = Sim::new(
        "Messages",
        "messages_chat",
        &["messages_chat", "messages_menu", "messages_tapback"],
        vec![
            rule(
                "messages_chat",
                "ui_click",
                "running late",
                "right",
                "messages_menu",
            ),
            rule(
                "messages_menu",
                "ui_click",
                "Tapback",
                "",
                "messages_tapback",
            ),
            rule(
                "messages_tapback",
                "ui_click",
                "Thumbs Up",
                "",
                "messages_chat",
            ),
        ],
    );
    let r = run(&mut sim, plan("react thumbs up to my last message"), false);
    assert!(matches!(r.end, End::Done(_)), "{:?} {:?}", r.end, r.tools);
    assert_eq!(r.tools, ["ui_click", "ui_click", "ui_click"]);
}

#[test]
fn in_app_search_types_into_the_search_box_without_enter() {
    let mut sim = Sim::new("Spotify", "spotify", &["spotify"], vec![]);
    let r = run(&mut sim, plan("search for Arijit Singh here"), false);
    assert!(
        matches!(r.end, End::Done(ref m) if m.contains("Arijit Singh")),
        "{:?}",
        r.end
    );
    assert_eq!(r.tools, ["ui_click", "ui_type"]);
    assert!(!sim.log.iter().any(|(t, _)| t == "ui_key"));
    let f = sim.scene().search().unwrap();
    assert_eq!(sim.screens["spotify"][f].value, "Arijit Singh");
}

#[test]
fn search_names_an_app_that_must_be_in_front() {
    let mut sim = Sim::new("Finder", "finder", &["finder"], vec![]);
    let skills = plan("search finder for invoice");
    assert_eq!(
        skills[0],
        Skill::InAppSearch {
            query: "invoice".into(),
            scope: Scope::App("finder".into())
        }
    );
    let r = run(&mut sim, skills, false);
    assert!(matches!(r.end, End::Done(_)), "{:?}", r.end);
    // The same request in another app is left to the planner.
    let mut sim = whatsapp("whatsapp_chat");
    let r = run(&mut sim, plan("search slack for standup"), false);
    assert_eq!(r.end, End::Decline);
    assert!(r.tools.is_empty());
}

#[test]
fn type_in_the_search_bar_is_a_search_not_a_message() {
    let mut sim = Sim::new("Spotify", "spotify", &["spotify"], vec![]);
    let r = run(&mut sim, plan("type kesariya in the search bar"), true);
    assert!(matches!(r.end, End::Done(_)));
    assert!(sim.sent.is_empty() && r.send_requests.is_empty());
}

#[test]
fn a_thin_tree_falls_back_to_the_grounder_once() {
    let mut sim = whatsapp("whatsapp_empty");
    sim.vision.push(("message box", "whatsapp_chat"));
    let r = run(&mut sim, plan("type hello in the message box"), false);
    assert_eq!(r.visions, ["the message box"], "{:?}", r.end);
    assert_eq!(composer_value(&sim), "hello");
    // Without a grounder result there is no endless retry.
    let mut sim = whatsapp("whatsapp_empty");
    let r = run(&mut sim, plan("type hello in the message box"), false);
    assert!(matches!(r.end, End::Fail(_)), "{:?}", r.end);
    assert_eq!(r.visions.len(), 1);
}

#[test]
fn an_executor_failure_stops_the_skill() {
    let sim = whatsapp("whatsapp_chat");
    let mut r = nf_screen::Runner::new(
        Skill::Compose {
            text: "x".into(),
            to: Who::Current,
        },
        "cmd",
        None,
    );
    assert!(matches!(
        r.next(&sim.scene(), None),
        nf_screen::Next::Do(nf_screen::Do::Call {
            tool: "ui_type",
            ..
        })
    ));
    let failed = nf_screen::ActResult {
        ok: false,
        summary: "unknown element ref 'e9'".into(),
    };
    match r.next(&sim.scene(), Some(&failed)) {
        nf_screen::Next::Fail(m) => assert!(m.contains("unknown element ref")),
        n => panic!("{n:?}"),
    }
}

fn zap(start: &'static str) -> Sim {
    Sim::new(
        "Zaptalk",
        start,
        &["zap_list", "zap_chat"],
        vec![
            rule("zap_list", "ui_click", "Shreya", "", "zap_chat"),
            rule("zap_list", "ui_click", "Aishwarya", "", "zap_chat"),
            rule("zap_list", "ui_click", "Karthikeyan", "", "zap_chat"),
            rule("zap_list", "ui_click", "Harshvardhan", "", "zap_chat"),
            rule("zap_list", "ui_click", "Rajesh", "", "zap_chat"),
        ],
    )
}

fn discord() -> Sim {
    Sim::new("Discord", "discord_dm", &["discord_dm"], vec![])
}

fn gmail() -> Sim {
    Sim::new("Google Chrome", "gmail_compose", &["gmail_compose"], vec![])
}

#[test]
fn indian_names_heard_a_little_wrong_still_find_the_one_chat() {
    for (said, want) in [
        ("open the chat with Shreya Shrikanthan", "Shreya Srikanthan"),
        (
            "open the chat with Aishwarya Ragunathan",
            "Aishwarya Raghunathan",
        ),
        (
            "open the chat with Kartikeyan Subramaniam",
            "Karthikeyan Subramanian",
        ),
        (
            "open the chat with Harshvardan Khandelwal",
            "Harshvardhan Khandelwal",
        ),
        ("open the chat with Rajesh", "Rajesh Kumar"),
    ] {
        let mut sim = zap("zap_list");
        let r = run(&mut sim, plan(said), false);
        // The one chat screen shows Shreya's header, so only the first name is confirmed.
        assert!(
            matches!(&r.end, End::Done(m) if m.starts_with(&format!("Opened {want}"))),
            "{said}: {:?}",
            r.end
        );
        assert_eq!(r.tools, ["ui_click"], "{said}");
    }
}

#[test]
fn a_first_name_shared_by_two_people_is_a_question() {
    let mut sim = zap("zap_list");
    let r = run(&mut sim, plan("open the chat with Kumar"), false);
    match r.end {
        End::Ask(q) => assert!(
            q.contains("Rajesh Kumar") && q.contains("Rajeev Kumar"),
            "{q}"
        ),
        e => panic!("{e:?}"),
    }
    assert!(r.tools.is_empty());
}

#[test]
fn an_unknown_app_gets_a_message_typed_checked_and_sent_by_name() {
    let mut sim = zap("zap_list");
    let r = run(
        &mut sim,
        plan("tell Shreya Shrikanthan I reached home"),
        true,
    );
    let (chat, text, auto_ok, doubt) = &r.send_requests[0];
    assert_eq!(chat, "Shreya Srikanthan");
    assert_eq!(text, "I reached home");
    assert!(*auto_ok, "{doubt}");
    assert_eq!(sim.sent, ["I reached home"]);
    // Typing only: the same request with a type verb never reaches the send.
    let mut sim = zap("zap_list");
    let r = run(&mut sim, plan("write I reached home to Shreya"), true);
    assert!(matches!(r.end, End::Done(_)), "{:?}", r.end);
    assert!(sim.sent.is_empty() && r.send_requests.is_empty());
    assert_eq!(composer_value(&sim), "I reached home");
}

#[test]
fn discord_has_no_send_button_so_enter_sends() {
    let mut sim = discord();
    let r = run(&mut sim, plan("tell him I'm on my way"), true);
    let (chat, text, auto_ok, doubt) = &r.send_requests[0];
    assert_eq!(chat, "Vaibhav Naudiyal");
    assert_eq!(text, "I'm on my way");
    assert!(*auto_ok, "{doubt}");
    assert_eq!(sim.sent, ["I'm on my way"]);
    assert_eq!(sim.log.last().unwrap().1["chord"], "enter");
}

#[test]
fn signal_is_a_layout_nobody_wrote_a_rule_for() {
    let mut sim = Sim::new("Signal", "holdout_signal", &["holdout_signal"], vec![]);
    let r = run(&mut sim, plan("send I'll call you tonight for me"), true);
    let (chat, _, auto_ok, doubt) = &r.send_requests[0];
    assert_eq!(chat, "Priya Sharma");
    assert!(*auto_ok, "{doubt}");
    assert_eq!(sim.sent, ["I'll call you tonight"]);
}

#[test]
fn gmail_web_types_into_the_body_and_the_send_button_sends_it() {
    let mut sim = gmail();
    let r = run(
        &mut sim,
        plan("type thanks for the update in the message box"),
        true,
    );
    assert!(matches!(r.end, End::Done(_)), "{:?}", r.end);
    assert_eq!(composer_value(&sim), "thanks for the update");
    assert!(sim.sent.is_empty());
    let r = run(&mut sim, plan("send it"), true);
    assert_eq!(sim.sent, ["thanks for the update"], "{:?}", r.end);
    assert_eq!(sim.log.last().unwrap().0, "ui_click");
}

#[test]
fn a_follow_up_send_works_when_the_box_cannot_be_read() {
    // Demo v3: WhatsApp showed the box without its text, so "send that message" had nothing to send.
    use nf_screen::{Do, Draft, Next, Runner, Skill};
    let mut sim = whatsapp("whatsapp_chat");
    let c = sim.scene().composer().unwrap();
    sim.screens.get_mut("whatsapp_chat").unwrap()[c].value = String::new();
    let draft = Draft {
        text: "hey how are you".into(),
        chat: "Vaibhav Naudiyal".into(),
        recipient_ok: true,
        readback_ok: false,
    };
    let mut r = Runner::new(Skill::Send { explicit: true }, "cmd", Some(draft.clone()));
    match r.next(&sim.scene(), None) {
        Next::Do(Do::Send {
            text,
            auto_ok,
            doubt,
            ..
        }) => {
            assert_eq!(text, "hey how are you");
            assert!(auto_ok, "{doubt}");
        }
        n => panic!("{n:?}"),
    }
    // Another chat open: still a question, never an automatic send.
    let mut other = draft.clone();
    other.chat = "Someone Else".into();
    let mut r = Runner::new(Skill::Send { explicit: true }, "cmd", Some(other));
    match r.next(&sim.scene(), None) {
        Next::Do(Do::Send { auto_ok, .. }) => assert!(!auto_ok),
        n => panic!("{n:?}"),
    }
    // No draft of our own: nothing to send.
    let mut r = Runner::new(Skill::Send { explicit: true }, "cmd", None);
    assert!(matches!(r.next(&sim.scene(), None), Next::Fail(_)));
}
