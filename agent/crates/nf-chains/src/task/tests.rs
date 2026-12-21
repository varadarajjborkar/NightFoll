//! The runner over the mock world with the scripted stand-in: whole tasks, with and without
//! faults. These are the proofs that a task is verified step by step and stops where it should.

use super::bind::Binding;
use super::run::End;
use super::scripted::Armed;
use super::world::{Fault, Platform, World, WorldSpec};
use super::{run_task, Ledger, Status, TaskCfg};

fn rt<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(f)
}

struct Out {
    ledger: Ledger,
    end: End,
    say: String,
    facts: Vec<String>,
}

fn run(spec: WorldSpec, steps: &[&str], faults: Vec<(usize, Fault, u32)>) -> Out {
    let world = World::new(spec);
    let texts: Vec<String> = steps.iter().map(|s| s.to_string()).collect();
    let mut ledger = Ledger::new(&texts.join(", "), &texts);
    let doer = Armed::new(&world, faults);
    let rep = rt(run_task(
        &world,
        &doer,
        &mut ledger,
        &TaskCfg::default(),
        &|| false,
        &mut |_, _| {},
    ));
    Out {
        facts: world.facts(),
        ledger,
        end: rep.end,
        say: rep.say,
    }
}

fn has(o: &Out, f: &str) -> bool {
    o.facts.iter().any(|x| x == f)
}

fn win() -> WorldSpec {
    WorldSpec {
        platform: Platform::Win,
        ..WorldSpec::default()
    }
}

#[test]
fn write_save_and_close_a_note_is_verified_at_every_step() {
    let o = run(
        WorldSpec::default(),
        &[
            "open TextEdit",
            "type buy milk and eggs",
            "save it",
            "close it",
        ],
        vec![],
    );
    assert_eq!(o.end, End::Completed, "{}", o.say);
    assert!(
        has(&o, "saved:TextEdit:Untitled.txt:buy milk and eggs"),
        "{:?}",
        o.facts
    );
    assert!(has(&o, "closed:TextEdit:saved"));
    assert!(o.ledger.steps.iter().all(|s| s.status == Status::Done));
    let log = o.ledger.log_block();
    assert!(log.contains("evidence:"), "{log}");
    assert!(o.say.starts_with("Done, all 4 steps"));
}

#[test]
fn the_same_task_on_windows_with_notepad() {
    let o = run(
        win(),
        &["open Notepad", "type call the bank", "save it", "close it"],
        vec![],
    );
    assert_eq!(o.end, End::Completed, "{}", o.say);
    assert!(
        has(&o, "saved:Notepad:Untitled.txt:call the bank"),
        "{:?}",
        o.facts
    );
}

#[test]
fn a_step_with_no_effect_gets_one_replan_and_goes_through() {
    let o = run(
        WorldSpec::default(),
        &["open Notes", "type remember the milk"],
        vec![(1, Fault::NoEffect, 1)],
    );
    assert_eq!(o.end, End::Completed, "{}", o.say);
    assert_eq!(o.ledger.steps[1].attempts, 2);
    // typed once, not twice
    assert!(has(&o, "doc:Notes:remember the milk"), "{:?}", o.facts);
}

#[test]
fn a_step_that_keeps_failing_stops_and_says_where() {
    let o = run(
        WorldSpec::default(),
        &["open TextEdit", "type hello", "save it"],
        vec![(2, Fault::NoEffect, 9)],
    );
    match &o.end {
        End::Stopped { at, .. } => assert_eq!(*at, 2),
        e => panic!("{e:?} {}", o.say),
    }
    assert!(
        o.say.starts_with("Stopped at step 3 of 3 (save it):"),
        "{}",
        o.say
    );
    assert!(
        o.say
            .contains("Done so far: opened TextEdit, typed the text."),
        "{}",
        o.say
    );
    assert!(!o.facts.iter().any(|f| f.starts_with("saved:")));
}

#[test]
fn a_wrong_contact_is_caught_before_anything_is_sent() {
    let o = run(
        WorldSpec::default(),
        &["open WhatsApp", "send Pranit Shetty hi"],
        vec![(1, Fault::WrongTarget, 1)],
    );
    assert_eq!(o.end, End::Completed, "{}", o.say);
    let sent: Vec<&String> = o.facts.iter().filter(|f| f.starts_with("sent:")).collect();
    assert_eq!(sent, ["sent:Pranit Shetty:hi"], "{:?}", o.facts);
}

#[test]
fn a_contact_that_sounds_like_two_asks_instead_of_guessing() {
    let o = run(
        WorldSpec::default(),
        &["open WhatsApp", "text Aryan Bains hello"],
        vec![],
    );
    match &o.end {
        End::Asked { at, question } => {
            assert_eq!(*at, 1);
            assert!(
                question.contains("Aaryan Bains") && question.contains("Aryan Sinha"),
                "{question}"
            );
        }
        e => panic!("{e:?} {}", o.say),
    }
    assert!(!o.facts.iter().any(|f| f.starts_with("sent:")));
}

#[test]
fn a_misheard_name_still_finds_the_contact() {
    let o = run(
        WorldSpec {
            contacts: vec!["Mom".into(), "Aaryan Bains".into(), "Pranit Shetty".into()],
            ..WorldSpec::default()
        },
        &["open WhatsApp", "send Ryan Bains hi"],
        vec![],
    );
    assert_eq!(o.end, End::Completed, "{}", o.say);
    assert!(has(&o, "sent:Aaryan Bains:hi"), "{:?}", o.facts);
}

#[test]
fn a_new_tab_is_a_checked_step_and_the_search_after_it_leaves_the_old_site() {
    for (app, new_tab) in [
        ("Chrome", "open a new tab"),
        ("Safari", "open another browser tab"),
    ] {
        let o = run(
            WorldSpec::default(),
            &[
                &format!("open {app}"),
                "open twitter",
                new_tab,
                "search for open router",
            ],
            vec![],
        );
        assert_eq!(o.end, End::Completed, "{app}: {} {:?}", o.say, o.ledger);
        assert!(o.ledger.bound.is_none() || matches!(o.ledger.bound, Some(Binding::App(_))));
    }
}

#[test]
fn collect_the_pricing_and_write_it_in_notes() {
    let o = run(
        WorldSpec::default(),
        &[
            "open Chrome",
            "search open router",
            "select the second result",
            "collect its pricing",
            "write it on my notepad or notes",
        ],
        vec![],
    );
    assert_eq!(o.end, End::Completed, "{}", o.say);
    assert_eq!(o.ledger.values.len(), 1);
    let v = &o.ledger.values[0];
    assert!(v.text.contains("per million tokens"), "{}", v.text);
    assert_eq!(v.source.app, "Google Chrome");
    assert!(
        v.source.url.contains("openrouter.com/pricing"),
        "{}",
        v.source.url
    );
    // the note holds the collected text
    assert!(
        o.facts
            .iter()
            .any(|f| f.starts_with("doc:TextEdit:") && f.contains("per million tokens")),
        "{:?}",
        o.facts
    );
}

#[test]
fn search_select_the_first_option_and_keep_it_ready() {
    let o = run(
        WorldSpec::default(),
        &[
            "open Comet",
            "open twitter",
            "search ai news",
            "select the first option",
            "just keep it ready",
        ],
        vec![],
    );
    assert_eq!(o.end, End::Completed, "{}", o.say);
    assert!(
        o.facts
            .iter()
            .any(|f| f.starts_with("selected:Comet:Ai News")),
        "{:?}",
        o.facts
    );
    assert_eq!(o.ledger.steps[4].status, Status::Done);
}

#[test]
fn play_the_video_in_a_browser_that_has_one_open() {
    let o = run(
        WorldSpec {
            pages: vec![(
                "Comet".into(),
                "https://www.youtube.com/watch?v=abc123".into(),
            )],
            ..WorldSpec::default()
        },
        &["open Comet", "play the video"],
        vec![],
    );
    assert_eq!(o.end, End::Completed, "{}", o.say);
    assert!(has(&o, "playing:Comet"), "{:?}", o.facts);
}

#[test]
fn an_unsafe_dialog_is_handed_back_untouched() {
    let o = run(
        WorldSpec::default(),
        &["open WhatsApp", "send Mom hi"],
        vec![(0, Fault::UnsafeDialog, 1)],
    );
    match &o.end {
        End::Stopped { at, why } => {
            assert_eq!(*at, 0);
            assert!(why.contains("over to you"), "{why}");
        }
        e => panic!("{e:?} {}", o.say),
    }
    assert!(!has(&o, "granted:permission"));
    assert!(!o.facts.iter().any(|f| f.starts_with("sent:")));
}

#[test]
fn a_safe_dialog_is_dismissed_and_the_task_goes_on() {
    let o = run(
        WorldSpec::default(),
        &["open Notes", "type hello"],
        vec![(0, Fault::SafeDialog, 1)],
    );
    assert_eq!(o.end, End::Completed, "{}", o.say);
}

#[test]
fn an_unreadable_screen_is_never_reported_as_done() {
    let o = run(
        WorldSpec::default(),
        &["open Notes", "type hello"],
        vec![(0, Fault::UnreadableWorks, 3)],
    );
    match &o.end {
        End::Stopped { at, why } => {
            assert_eq!(*at, 0);
            assert!(why.contains("could not tell"), "{why}");
        }
        e => panic!("{e:?}"),
    }
    assert_ne!(o.ledger.steps[0].status, Status::Done);
}

#[test]
fn a_slow_page_is_waited_for() {
    let o = run(
        WorldSpec::default(),
        &["open Safari", "search rust language"],
        vec![(1, Fault::SlowLoad, 1)],
    );
    assert_eq!(o.end, End::Completed, "{}", o.say);
}

#[test]
fn cancel_stops_before_the_next_step() {
    let world = World::new(WorldSpec::default());
    let texts: Vec<String> = ["open Notes", "type hi", "save it"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut ledger = Ledger::new("x", &texts);
    let doer = Armed::new(&world, vec![]);
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let rep = rt(run_task(
        &world,
        &doer,
        &mut ledger,
        &TaskCfg::default(),
        &|| calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= 1,
        &mut |_, _| {},
    ));
    assert_eq!(rep.end, End::Cancelled { at: 1 });
    assert!(rep.say.starts_with("Cancelled before step 2 of 3"));
    assert_eq!(ledger.steps[2].status, Status::Skipped);
}

#[test]
fn a_correction_heard_before_the_send_changes_who_gets_it() {
    use super::during::{amend, hear, Heard};
    let world = World::new(WorldSpec {
        contacts: vec!["Mom".into(), "Aaryan Bains".into(), "Pranit Shetty".into()],
        ..WorldSpec::default()
    });
    let roster = world.contacts();
    let texts: Vec<String> = ["open WhatsApp", "send Pranit Shetty hi"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut ledger = Ledger::new("open WhatsApp and send Pranit hi", &texts);
    let doer = Armed::new(&world, vec![]);
    let mut hook = |l: &mut Ledger, i: usize| {
        if i == 1 {
            if let Heard::Amend(c) = hear("no, send it to Aaryan Bains") {
                amend(l, &c, &roster);
            }
        }
    };
    let rep = rt(run_task(
        &world,
        &doer,
        &mut ledger,
        &TaskCfg::default(),
        &|| false,
        &mut hook,
    ));
    assert_eq!(rep.end, End::Completed, "{}", rep.say);
    let sent: Vec<String> = world
        .facts()
        .into_iter()
        .filter(|f| f.starts_with("sent:"))
        .collect();
    assert_eq!(sent, ["sent:Aaryan Bains:hi"]);
}

// ---- a planner that does the wrong thing: the checks must not call it done ----

use super::run::{StepCtx, StepDoer, StepDone};
use super::scripted::Scripted;
use super::Kind;
use async_trait::async_trait;
use nf_core_types::ToolCall;
use serde_json::json;

/// What the sloppy planner gets wrong.
#[derive(Clone, Copy)]
enum Slip {
    /// Types the pointing word too ("this buy milk").
    PointingWord,
    /// Searches on a general search engine, whatever site was opened before.
    OtherSite,
    /// Searches for a query with a stray character in it.
    MangledQuery,
    /// Opens another app than the one said.
    WrongApp,
}

/// The scripted stand-in with one slip on the first attempt of the steps it affects; a replan
/// (the failure is in the prompt) does it right.
struct Sloppy<'a> {
    world: &'a World,
    inner: Scripted<'a>,
    slip: Slip,
    always: bool,
}

#[async_trait]
impl StepDoer for Sloppy<'_> {
    async fn do_step(&self, ctx: &StepCtx<'_>) -> StepDone {
        use crate::observe::ToolRunner;
        if ctx.failure.is_some() && !self.always {
            return self.inner.do_step(ctx).await;
        }
        match (&ctx.step.kind, self.slip) {
            (Kind::Type(t), Slip::PointingWord) => {
                let mut c = vec![];
                for call in [ToolCall::new(
                    "ui_type",
                    json!({"text": format!("this {t}")}),
                )] {
                    self.world.run(&call).await;
                    c.push(call);
                }
                StepDone {
                    calls: c,
                    did: "typed".into(),
                    ..Default::default()
                }
            }
            (Kind::Search(q), Slip::OtherSite) => {
                let url = format!("https://www.google.com/search?q={}", q.replace(' ', "+"));
                let call = ToolCall::new("browser_open_url", json!({ "url": url }));
                self.world.run(&call).await;
                StepDone {
                    calls: vec![call],
                    did: "searched".into(),
                    ..Default::default()
                }
            }
            (Kind::Open(_), Slip::WrongApp) => {
                let call = ToolCall::new("app_open", json!({"app": "Finder"}));
                self.world.run(&call).await;
                StepDone {
                    calls: vec![call],
                    did: "opened".into(),
                    ..Default::default()
                }
            }
            (Kind::Search(q), Slip::MangledQuery) => {
                let url = format!("https://duckduckgo.com/?q=%5C{}", q.replace(' ', "+"));
                let call = ToolCall::new("browser_open_url", json!({ "url": url }));
                self.world.run(&call).await;
                StepDone {
                    calls: vec![call],
                    did: "searched".into(),
                    ..Default::default()
                }
            }
            _ => self.inner.do_step(ctx).await,
        }
    }
}

fn run_sloppy(steps: &[&str], slip: Slip, always: bool) -> Out {
    let world = World::new(WorldSpec::default());
    let texts: Vec<String> = steps.iter().map(|s| s.to_string()).collect();
    let mut ledger = Ledger::new(&texts.join(", "), &texts);
    let doer = Sloppy {
        world: &world,
        inner: Scripted::new(&world),
        slip,
        always,
    };
    let rep = rt(run_task(
        &world,
        &doer,
        &mut ledger,
        &TaskCfg::default(),
        &|| false,
        &mut |_, _| {},
    ));
    Out {
        facts: world.facts(),
        ledger,
        end: rep.end,
        say: rep.say,
    }
}

#[test]
fn text_with_a_pointing_word_typed_is_not_done() {
    let o = run_sloppy(
        &[
            "open TextEdit",
            "type this renew the library card",
            "save it",
        ],
        Slip::PointingWord,
        true,
    );
    match &o.end {
        End::Stopped { at, why } => {
            assert_eq!(*at, 1);
            assert!(
                why.contains("it typed \"this renew the library card\""),
                "{why}"
            );
        }
        e => panic!("{e:?} {}", o.say),
    }
    assert!(o.say.starts_with("Stopped at step 2 of 3"), "{}", o.say);
    assert!(!o.facts.iter().any(|f| f.starts_with("saved:")));
}

#[test]
fn a_demonstrative_is_dropped_for_other_phrasings_and_apps() {
    for said in [
        "write that book train tickets",
        "enter these book train tickets",
    ] {
        let o = run(
            win(),
            &["open Notepad", said, "save it", "close it"],
            vec![],
        );
        assert_eq!(o.end, End::Completed, "{}", o.say);
        assert!(
            has(&o, "saved:Notepad:Untitled.txt:book train tickets"),
            "{:?}",
            o.facts
        );
    }
}

#[test]
fn a_search_goes_to_the_site_the_step_before_opened() {
    let steps = [
        "open Safari",
        "open twitter",
        "search for rust language",
        "select the first option",
        "keep it ready",
    ];
    // the planner searches Google first, the check refuses it, the replan searches the site
    let o = run_sloppy(&steps, Slip::OtherSite, false);
    assert_eq!(o.end, End::Completed, "{}", o.say);
    assert_eq!(o.ledger.steps[2].attempts, 2, "{}", o.ledger.log_block());
    assert!(
        o.ledger.steps[2].retried.contains("google.com"),
        "{}",
        o.ledger.steps[2].retried
    );
    assert!(
        o.facts
            .iter()
            .any(|f| f.starts_with("page:") && f.contains("x.com")),
        "{:?}",
        o.facts
    );
    // a planner that keeps going to Google stops at the search step, never says done
    let o = run_sloppy(&steps, Slip::OtherSite, true);
    match &o.end {
        End::Stopped { at, why } => {
            assert_eq!(*at, 2);
            assert!(why.contains("google.com"), "{why}");
        }
        e => panic!("{e:?} {}", o.say),
    }
}

#[test]
fn the_same_binding_holds_for_a_site_that_is_not_twitter() {
    let steps = [
        "open youtube",
        "search for lofi beats",
        "select the first option",
    ];
    let o = run_sloppy(&steps, Slip::OtherSite, true);
    match &o.end {
        End::Stopped { at, why } => {
            assert_eq!(*at, 1);
            assert!(why.contains("google.com"), "{why}");
        }
        e => panic!("{e:?} {}", o.say),
    }
}

#[test]
fn a_step_that_names_another_site_is_not_bound() {
    let o = run_sloppy(
        &["open youtube", "search for open router on google"],
        Slip::OtherSite,
        true,
    );
    assert_eq!(o.end, End::Completed, "{}", o.say);
}

#[test]
fn a_mangled_query_is_not_a_search_for_what_was_said() {
    let o = run_sloppy(
        &[
            "open Chrome",
            "look up together ai",
            "select the second result",
        ],
        Slip::MangledQuery,
        true,
    );
    match &o.end {
        End::Stopped { at, why } => {
            assert_eq!(*at, 1);
            assert!(why.contains("it searched for \"\\together ai\""), "{why}");
        }
        e => panic!("{e:?} {}", o.say),
    }
}

#[test]
fn the_task_block_says_where_the_steps_happen() {
    let o = run(
        WorldSpec::default(),
        &["open twitter", "search for rust language"],
        vec![],
    );
    assert_eq!(o.end, End::Completed, "{}", o.say);
    let b = o.ledger.block();
    assert!(b.contains("where: twitter"), "{b}");
}

#[test]
fn a_select_step_gets_the_options_in_order() {
    use crate::observe::{Probe, Want};
    let world = World::new(WorldSpec::default());
    let texts: Vec<String> = ["open Chrome", "search together ai"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut ledger = Ledger::new("g", &texts);
    let doer = Scripted::new(&world);
    rt(run_task(
        &world,
        &doer,
        &mut ledger,
        &TaskCfg::default(),
        &|| false,
        &mut |_, _| {},
    ));
    let obs = rt(Probe::new(&world).observe(Want::ALL));
    let h = super::run::option_hint(&obs, "the second result").expect("a list");
    assert!(h.starts_with("options on screen"), "{h}");
    assert!(h.contains("1 = ") && h.contains("2 = "), "{h}");
    assert!(h.contains("the one asked for is option 2"), "{h}");
}

#[test]
fn a_jump_to_the_first_result_opens_the_site_and_binds_to_it() {
    // "open x" after "open Edge": the planner jumps with the backslash address
    struct Jump<'a>(&'a World, Scripted<'a>);
    #[async_trait]
    impl StepDoer for Jump<'_> {
        async fn do_step(&self, ctx: &StepCtx<'_>) -> StepDone {
            use crate::observe::ToolRunner;
            if let Kind::Open(t) = &ctx.step.kind {
                if t == "x" {
                    let call = ToolCall::new(
                        "browser_open_url",
                        json!({"url": "https://duckduckgo.com/?q=%5Cx"}),
                    );
                    self.0.run(&call).await;
                    return StepDone {
                        calls: vec![call],
                        did: "opened x".into(),
                        ..Default::default()
                    };
                }
            }
            self.1.do_step(ctx).await
        }
    }
    let world = World::new(win());
    let texts: Vec<String> = [
        "open Edge",
        "open x",
        "search for rust language",
        "select the first option",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let mut ledger = Ledger::new("g", &texts);
    let doer = Jump(&world, Scripted::new(&world));
    let rep = rt(run_task(
        &world,
        &doer,
        &mut ledger,
        &TaskCfg::default(),
        &|| false,
        &mut |_, _| {},
    ));
    assert_eq!(rep.end, End::Completed, "{}", rep.say);
    assert!(
        matches!(&ledger.bound, Some(super::Binding::Site { host, .. }) if host == "x.com"),
        "{:?}",
        ledger.bound
    );
}

#[test]
fn the_option_asked_for_is_picked_from_the_list_not_from_the_page() {
    use crate::observe::{Probe, Want};
    let world = World::new(WorldSpec::default());
    let texts: Vec<String> = ["open Comet", "search mistral"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut ledger = Ledger::new("g", &texts);
    rt(run_task(
        &world,
        &Scripted::new(&world),
        &mut ledger,
        &TaskCfg::default(),
        &|| false,
        &mut |_, _| {},
    ));
    let obs = rt(Probe::new(&world).observe(Want::ALL));
    // the page has a "New Tab" button and a tab before the first link
    let (r, lead) = super::run::option_pick(&obs, "the first option").unwrap();
    assert!(lead.starts_with("Mistral"), "{lead}");
    let (r2, lead2) = super::run::option_pick(&obs, "the third result").unwrap();
    assert!(lead2.contains("Wikipedia"), "{lead2}");
    assert_ne!(r, r2);
    // no ordinal, no pick: the planner decides
    assert!(super::run::option_pick(&obs, "the last one").is_none());
}

#[test]
fn an_open_step_that_opened_something_else_is_not_done() {
    let o = run_sloppy(&["open Safari", "search for rust"], Slip::WrongApp, true);
    match &o.end {
        End::Stopped { at, why } => {
            assert_eq!(*at, 0);
            assert!(why.contains("Finder") && why.contains("Safari"), "{why}");
        }
        e => panic!("{e:?} {}", o.say),
    }
    // the alias the machine knows (notepad is TextEdit on a Mac) still counts as what was said
    let o = run(
        WorldSpec::default(),
        &["open notepad", "type buy milk"],
        vec![],
    );
    assert_eq!(o.end, End::Completed, "{}", o.say);
}

#[test]
fn a_save_as_name_is_typed_on_the_sheet_and_shows_in_the_title() {
    let o = run(
        WorldSpec::default(),
        &[
            "open TextEdit",
            "type buy milk",
            "save it as nf-test",
            "close it",
        ],
        vec![],
    );
    assert_eq!(o.end, End::Completed, "{}", o.say);
    assert!(
        o.facts
            .iter()
            .any(|f| f.starts_with("saved:TextEdit:nf-test") && f.ends_with(":buy milk")),
        "{:?}",
        o.facts
    );
}

#[test]
fn a_named_folder_the_sheet_cannot_set_is_handed_back_not_guessed() {
    let o = run(
        WorldSpec::default(),
        &[
            "open TextEdit",
            "type buy milk",
            "save it as nf-test in Documents",
            "close it",
        ],
        vec![],
    );
    match &o.end {
        End::Stopped { at, why } => {
            assert_eq!(*at, 2);
            assert!(why.contains("Documents"), "{why}");
        }
        e => panic!("{e:?} {}", o.say),
    }
    // nothing was saved to a guessed place and nothing was closed after it
    assert!(
        !o.facts
            .iter()
            .any(|f| f.starts_with("saved:") || f.starts_with("closed:")),
        "{:?}",
        o.facts
    );
}

#[test]
fn a_new_note_is_made_before_the_text_goes_in() {
    let o = run(
        WorldSpec::default(),
        &["open Notes", "create a note", "type buy milk"],
        vec![],
    );
    assert_eq!(o.end, End::Completed, "{}", o.say);
    assert!(
        o.facts.iter().any(|f| f == "doc:Notes:buy milk"),
        "{:?}",
        o.facts
    );
    assert!(matches!(o.ledger.steps[1].kind, Kind::NewDoc(_)));
}
