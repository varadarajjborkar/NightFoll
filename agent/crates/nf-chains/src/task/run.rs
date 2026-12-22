//! Runs a task: the steps of a [`Ledger`] one after the other, each on fresh screen state, each
//! checked against the exact postcondition its action allows.
//!
//! Who plans and acts a step is the [`StepDoer`] (the agent's planner pipeline, or a scripted
//! stand-in in the evals). This runner reads the screen before and after, judges the step, gives a
//! failed step one replan with the failure in the prompt (a different approach; a send or a typed
//! text is never repeated), and stops at the first step that is not done, with a plain sentence of
//! where and why. A step that cannot be checked is never counted as done.

use super::bind::{self, Binding};
use super::ledger::{Ledger, Status, Value};
use super::read;
use super::steps::Kind;
use crate::observe::{Modal, Observation, Probe, ToolRunner, Want};
use crate::post::{check, combine, dismiss_button, same_site_url, same_text, Check, Post, Verdict};
use crate::unit::{UnitAction, UnitKind};
use async_trait::async_trait;
use nf_core_types::ToolCall;
use serde_json::json;

/// What the doer is given for one attempt at a step.
pub struct StepCtx<'a> {
    /// Index of the step (0-based).
    pub index: usize,
    /// The step.
    pub step: &'a super::ledger::Step,
    /// The whole ledger (for the `task:` block).
    pub ledger: &'a Ledger,
    /// The collected value a `TypeValue` step uses.
    pub value: Option<&'a Value>,
    /// Why the first attempt failed, on the replan: plan a different approach.
    pub failure: Option<&'a str>,
    /// The screen as it is now.
    pub before: &'a Observation,
}

/// What the doer did for one attempt.
#[derive(Debug, Clone, Default)]
pub struct StepDone {
    /// The calls that ran, in order.
    pub calls: Vec<ToolCall>,
    /// Short phrase for what was done ("opened TextEdit").
    pub did: String,
    /// A question put to the user instead of acting; the task waits for the answer.
    pub asked: Option<String>,
    /// The step could not run at all, with the reason.
    pub failed: Option<String>,
    /// Postconditions the doer knows from its own plan.
    pub extra: Vec<Post>,
    /// Something went out that cannot be taken back (a message was sent): never run again.
    pub irreversible: bool,
}

/// Plans and carries out one step.
#[async_trait]
pub trait StepDoer: Send + Sync {
    /// Do the step now, from the screen as it is.
    async fn do_step(&self, ctx: &StepCtx<'_>) -> StepDone;

    /// The names the machine knows what the user said by ("notepad" is TextEdit on a Mac). An open
    /// step is only done when what is in front is the thing it named, or one of these.
    fn aliases(&self, _spoken: &str) -> Vec<String> {
        Vec::new()
    }
}

/// How a task ended.
#[derive(Debug, Clone, PartialEq)]
pub enum End {
    /// Every step is done.
    Completed,
    /// Stopped at step `at` (0-based) for this reason.
    Stopped {
        /// The step.
        at: usize,
        /// Why, in plain words.
        why: String,
    },
    /// A question to the user is open at step `at`.
    Asked {
        /// The step.
        at: usize,
        /// The question.
        question: String,
    },
    /// The user cancelled before step `at`.
    Cancelled {
        /// The step that did not start.
        at: usize,
    },
}

/// The result of a task.
#[derive(Debug, Clone)]
pub struct TaskReport {
    /// How it ended.
    pub end: End,
    /// The line to say.
    pub say: String,
    /// The log block: one line per step.
    pub log: String,
}

/// Settings of one run.
#[derive(Debug, Clone)]
pub struct TaskCfg {
    /// Wait after an action before reading, in ms.
    pub settle_ms: u64,
    /// Reads of the screen after a step when a page is still loading.
    pub slow_reads: u8,
}

impl Default for TaskCfg {
    fn default() -> Self {
        Self {
            settle_ms: 250,
            slow_reads: 2,
        }
    }
}

fn main_call(calls: &[ToolCall]) -> Option<&ToolCall> {
    calls.iter().rev().find(|c| {
        !matches!(
            c.name.as_str(),
            "ui_tree" | "screen_capture" | "app_list_running" | "window_list" | "browser_tab_list"
        )
    })
}

/// The text a `ui_type` call typed last.
fn last_typed(calls: &[ToolCall]) -> Option<String> {
    calls
        .iter()
        .rev()
        .find(|c| c.name == "ui_type")
        .and_then(|c| c.arguments.get("text").and_then(|v| v.as_str()))
        .map(str::to_string)
}

/// Roles an option of a list ("the first result") has; a button of the window frame is not one.
const OPTION_ROLES: &[&str] = &[
    "Link",
    "ListItem",
    "Row",
    "Cell",
    "MenuItem",
    "Option",
    "Radio",
    "RadioButton",
    "Tab",
    "Item",
];

/// The option controls of the screen in reading order: the controls of the role that has most of
/// them (a list of links or rows).
fn option_list(before: &Observation) -> Option<(&'static str, Vec<&nf_screen::Element>)> {
    let els = before.elements.as_ref()?;
    let mut best: Option<(&'static str, Vec<&nf_screen::Element>)> = None;
    for role in OPTION_ROLES
        .iter()
        .filter(|r| !matches!(**r, "Tab" | "MenuItem"))
    {
        let v: Vec<&nf_screen::Element> = els.iter().filter(|e| e.role == *role).collect();
        if v.len() >= 2 && best.as_ref().is_none_or(|b| v.len() > b.1.len()) {
            best = Some((role, v));
        }
    }
    best
}

/// The options on screen in reading order, for a select step, with their refs, and which one the
/// step asks for. A small planner picks the right ref from a short list far more often than from
/// a whole page.
pub fn option_hint(before: &Observation, ask: &str) -> Option<String> {
    let (role, items) = option_list(before)?;
    let list: Vec<String> = items
        .iter()
        .take(6)
        .enumerate()
        .map(|(i, e)| format!("{} = {} \"{}\"", i + 1, e.r#ref, clip(e.lead(), 40)))
        .collect();
    let mut out = format!(
        "options on screen ({} controls, in order): {}",
        role.to_lowercase(),
        list.join("; ")
    );
    if let Some(n) = super::steps::ordinal(ask) {
        if let Some(e) = items.get(n - 1) {
            out.push_str(&format!("\nthe one asked for is option {n}: {}", e.r#ref));
        }
    }
    Some(out)
}

/// The control a select step with an ordinal ("the second result") means: its ref and its label.
/// `None` when the step names no ordinal or the screen shows no list of options: the planner
/// decides then.
pub fn option_pick(before: &Observation, ask: &str) -> Option<(String, String)> {
    let n = super::steps::ordinal(ask)?;
    let (_, items) = option_list(before)?;
    let e = items.get(n - 1)?;
    Some((e.r#ref.clone(), e.lead().to_string()))
}

/// What must hold after a step.
#[derive(Debug, Clone, Default)]
pub struct Expect {
    /// The exact postconditions.
    pub posts: Vec<Post>,
    /// The screen must change.
    pub change: bool,
    /// Reasons the step cannot have worked (no text was typed, the wrong option was clicked).
    pub notes: Vec<String>,
    /// Read-only getters to call after the step (a volume, a brightness).
    pub reads: Vec<ToolCall>,
    /// Nothing on screen can show it: only the tool's report exists, and the step ends unchecked.
    pub trust: bool,
}

/// The exact postconditions for a step, from its kind and what ran, plus whether the screen must
/// change. `None` when nothing can be checked on screen and the tool's report is all there is.
pub fn posts_for(
    step: &super::ledger::Step,
    aliases: &[String],
    done: &StepDone,
    value: Option<&Value>,
    before: &Observation,
    bound: Option<&Binding>,
) -> Expect {
    let mut posts: Vec<Post> = Vec::new();
    let mut change = false;
    let mut notes: Vec<String> = Vec::new();
    let mut reads: Vec<ToolCall> = Vec::new();
    let mut trust = false;
    let calls = &done.calls;
    let from_calls = |names: &[&str], posts: &mut Vec<Post>, change: &mut bool| {
        for c in calls.iter().filter(|c| names.contains(&c.name.as_str())) {
            let u = UnitAction::from_call(c.clone());
            posts.extend(u.posts);
            *change |= u.expects_change;
        }
    };
    match &step.kind {
        Kind::Open(spoken) if super::steps::opens_blank(&step.text).is_some() => {
            // A new tab or window has no name to match: it is judged by the call that makes
            // one (the tab count, or a changed screen), in the app named if one was.
            from_calls(
                &["browser_tab_new", "ui_key", "menu_select"],
                &mut posts,
                &mut change,
            );
            if posts.is_empty() && !change {
                notes.push(format!("no call opened {}", spoken.trim()));
            }
            if let Some(app) = super::steps::opens_blank(&step.text).filter(|a| !a.is_empty()) {
                let mut names: Vec<String> = aliases.to_vec();
                names.push(app);
                posts.push(Post::Named(names));
            }
        }
        Kind::Open(spoken) => {
            from_calls(
                &["app_open", "app_focus", "window_focus", "browser_open_url"],
                &mut posts,
                &mut change,
            );
            // "Open my rainy day playlist" is a press in the app; no title will say its name.
            if posts.is_empty() && calls.iter().any(|c| c.name == "ui_click") {
                return Expect {
                    posts,
                    change,
                    notes,
                    reads,
                    trust: true,
                };
            }
            if posts.is_empty() {
                notes.push("no open call ran".into());
            }
            // What opened must be what the step said, not just whatever the planner opened.
            let mut names: Vec<String> = aliases.to_vec();
            names.push(spoken.trim().to_string());
            names.extend(
                spoken
                    .split_whitespace()
                    .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '.'))
                    .filter(|w| {
                        !w.is_empty()
                            && !matches!(
                                w.to_lowercase().as_str(),
                                "the"
                                    | "my"
                                    | "up"
                                    | "app"
                                    | "browser"
                                    | "website"
                                    | "site"
                                    | "page"
                                    | "window"
                                    | "a"
                                    | "to"
                            )
                    })
                    .map(str::to_string),
            );
            if !spoken.trim().is_empty() {
                posts.push(Post::Named(names));
            }
        }
        Kind::Type(t) => {
            if t.trim().is_empty() {
                notes.push("the step names no text".into());
            } else {
                // What was typed is what was said: not a word more (a pointing word like "this"
                // left in, a paraphrase), checked on the call and on the field itself.
                if let Some(typed) = bind::typed_all(calls) {
                    if !same_text(&typed, t) {
                        notes.push(format!(
                            "it typed \"{}\" but the step says \"{}\"",
                            clip(&typed, 60),
                            clip(t, 60)
                        ));
                    }
                }
                posts.push(Post::FieldHolds(t.clone()));
                posts.push(Post::FieldAdds(t.clone()));
            }
        }
        Kind::TypeValue(_) => match value {
            Some(v) => posts.push(Post::FieldHolds(v.text.clone())),
            None => notes.push("there is no collected value to write".into()),
        },
        Kind::Save => {
            posts.push(Post::Saved);
            // a file name that was asked for must show in the title
            if let (Some(n), _) = super::steps::save_target(&step.text) {
                posts.push(Post::WindowTitleHas(n));
            }
        }
        Kind::Close(_) => {
            if let Some(c) = calls.iter().find(|c| c.name == "app_quit") {
                let app = c
                    .arguments
                    .get("app")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                posts.push(Post::AppClosed(app.to_string()));
            } else {
                posts.push(Post::AnyOf(vec![Post::WindowClosed, Post::TabDelta(-1)]));
                change = true;
            }
        }
        Kind::Search(q) => {
            posts.push(Post::ResultsFor(q.clone()));
            if let Some(used) = bind::query_used(calls) {
                if !same_text(&used, q) {
                    notes.push(format!(
                        "it searched for \"{}\", not \"{}\"",
                        clip(&used, 60),
                        clip(q, 60)
                    ));
                }
            }
            // The search belongs to the site or app the step before opened, unless the step
            // names another place.
            if !bind::names_other(&step.text, bound) {
                match bound {
                    Some(Binding::Site { host, .. }) => posts.push(Post::UrlHas(host.clone())),
                    Some(Binding::App(a)) => posts.push(Post::FrontIs(a.clone())),
                    None => {}
                }
            }
        }
        Kind::Select(rest) => {
            if let (Some(Binding::Site { host, name }), Some(u)) = (bound, before.url.as_ref()) {
                if !bind::names_other(&step.text, bound) && !same_site_url(u, host) {
                    notes.push(format!(
                        "the page is {u}, not {name}, where the step before left it"
                    ));
                }
            }
            from_calls(&["ui_click"], &mut posts, &mut change);
            // The item clicked must be the one asked for, and it is what must have opened.
            let clicked = calls
                .iter()
                .rev()
                .find(|c| c.name == "ui_click")
                .and_then(|c| c.arguments.get("ref").and_then(|v| v.as_str()))
                .and_then(|r| before.elements.as_ref()?.iter().find(|e| e.r#ref == r));
            if let (Some(e), Some(els)) = (clicked, before.elements.as_ref()) {
                // "Select any profile" and a button "Open Asha profile": the kind was named.
                let of_kind = matches!(e.role.as_str(), "Button" | "Image" | "Group")
                    && rest.to_lowercase().split_whitespace().any(|w| {
                        w.len() > 3 && e.label.to_lowercase().split_whitespace().any(|l| l == w)
                    });
                if !of_kind && !OPTION_ROLES.contains(&e.role.as_str()) {
                    notes.push(format!(
                        "it clicked a {} (\"{}\"), which is not one of the options",
                        e.role.to_lowercase(),
                        e.lead()
                    ));
                }
                let n = super::steps::ordinal(rest).unwrap_or(1);
                let sibs: Vec<&nf_screen::Element> =
                    els.iter().filter(|x| x.role == e.role).collect();
                let idx = sibs.iter().position(|x| x.r#ref == e.r#ref).unwrap_or(0) + 1;
                if super::steps::ordinal(rest).is_some() && idx != n {
                    notes.push(format!("it picked option {idx}, not option {n}"));
                }
                let addr = e
                    .label
                    .rsplit_once(" | ")
                    .map(|x| x.1.to_string())
                    .unwrap_or_default();
                posts.push(Post::OpenedItem {
                    lead: e.lead().to_string(),
                    addr,
                });
            }
            if posts.is_empty() {
                from_calls(&["ui_key"], &mut posts, &mut change);
            }
            if posts.is_empty() {
                notes.push("no click ran".into());
            }
        }
        Kind::Message(rest) => {
            posts.push(Post::ChatHeaderLike(rest.clone()));
            // What was said is what must show: the names the screen lists find the contact and
            // leave the message (the typed text can be hidden from logs).
            let roster: Vec<String> = before
                .elements
                .as_ref()
                .map(|els| {
                    els.iter()
                        .filter(|e| e.role == "Row" || e.role == "Cell")
                        .map(|e| e.lead().to_string())
                        .collect()
                })
                .unwrap_or_default();
            let said = super::contacts::pick(rest, &roster)
                .map(|p| p.text)
                .filter(|t| !t.trim().is_empty());
            match said.or_else(|| last_typed(calls)) {
                Some(t) => {
                    posts.push(Post::FieldEmpty);
                    posts.push(Post::ElementHasLoose(t));
                }
                // the doer found the text already in the box and only pressed send
                None if !done.extra.is_empty() => {}
                None => notes.push("no message text was typed".into()),
            }
            change = true;
        }
        Kind::Send => {
            posts.push(Post::FieldEmpty);
            change = true;
        }
        Kind::Play(_) => posts.push(Post::Playing),
        Kind::NewDoc(_) => {
            // a new document shows as a new window or a changed title: the screen must change,
            // and a step that ran nothing is no creation
            change = true;
            posts.push(Post::ScreenChanged);
            if calls.is_empty() {
                notes.push("nothing was done to make it".into());
            }
        }
        Kind::Hold => {}
        Kind::Read(_) => {}
        Kind::Other => {
            if let Some(c) = main_call(calls) {
                let u = UnitAction::from_call(c.clone());
                if u.kind == UnitKind::SystemSetting {
                    // A relative change needs a reading from before the step, which the runner
                    // does not take; an absolute one is read back with its getter.
                    let abs: Vec<Post> = u
                        .posts
                        .into_iter()
                        .filter(|p| !matches!(p, Post::ReadingMoved { .. }))
                        .collect();
                    if abs.is_empty() {
                        trust = true;
                    } else {
                        reads = u.reads;
                        posts.extend(abs);
                    }
                } else {
                    posts.extend(u.posts);
                    change |= u.expects_change;
                    trust = u.trust_tool;
                }
            }
        }
    }
    posts.extend(done.extra.iter().cloned());
    Expect {
        posts,
        change,
        notes,
        reads,
        trust,
    }
}

fn spoken_of(step: &super::ledger::Step) -> String {
    match &step.kind {
        Kind::Open(t) => t.clone(),
        _ => String::new(),
    }
}

fn brief_did(step: &super::ledger::Step, done: &StepDone) -> String {
    if !done.did.trim().is_empty() {
        done.did.trim().to_string()
    } else {
        step.text.clone()
    }
}

fn new_modal(before: &Observation, after: &Observation) -> Option<Modal> {
    let (b, a) = (before.modals()?, after.modals()?);
    a.into_iter()
        .find(|m| !b.iter().any(|x| x.title == m.title && x.role == m.role))
}

enum Attempt {
    Done {
        evidence: String,
        checked: bool,
        check: String,
    },
    /// Did not work; `replan` says a second approach may be tried.
    Blocked {
        why: String,
        replan: bool,
    },
    /// Could not be read.
    Unknown(String),
    /// A dialog the recovery may not touch.
    HandBack(String),
    Asked(String),
}

/// Whether a failed attempt may be tried again by a different approach.
fn may_replan(
    step: &super::ledger::Step,
    done: &StepDone,
    before: &Observation,
    after: &Observation,
    value: Option<&Value>,
) -> bool {
    // A message that may have gone out is never sent again, unless the screen shows it is not
    // there (a dialog ate the keys): then a second try cannot double it.
    if done.irreversible {
        let sent = last_typed(&done.calls);
        let absent = match (sent, after.elements.as_ref()) {
            (Some(t), Some(els)) => !els
                .iter()
                .any(|e| e.label.contains(t.trim()) && e.role != "TextField"),
            _ => false,
        };
        if !absent {
            return false;
        }
    }
    // A scroll is never repeated: if the first one moved and the check missed it, a second
    // one lands past the place.
    if done.calls.iter().any(|c| c.name == "ui_scroll") {
        return false;
    }
    if done.calls.iter().any(|c| {
        let k = UnitKind::of(c);
        matches!(k, UnitKind::SendMessage | UnitKind::Like)
            || crate::risk::needs_confirm(c, None, &step.text).is_some()
    }) {
        return false;
    }
    // An action that changed the screen and still missed (the wrong item opened, text went to
    // the wrong place) is not run again from the new screen: a second click or typing there
    // would act on something else. Only an attempt that left no trace, or a step that is safe to
    // do again (open, search, save, play, a message that did not go out), gets another try.
    let left_trace = before.same_as(after) != Some(true);
    // Typed text that is nowhere on screen (a dialog ate it) cannot be doubled by typing again.
    let typed_nowhere = match (&step.kind, after.elements.as_ref()) {
        (Kind::Type(t), Some(els)) => !text_on_screen(els, t),
        (Kind::TypeValue(_), Some(els)) => value.is_some_and(|v| !text_on_screen(els, &v.text)),
        _ => false,
    };
    if typed_nowhere {
        return true;
    }
    // A click that left no trace is not made again: nothing read from the screen says the second
    // one would do what the first did not.
    if !left_trace && !done.calls.is_empty() && done.calls.iter().all(|c| c.name == "ui_click") {
        return false;
    }
    let safe_again = matches!(
        step.kind,
        Kind::Open(_)
            | Kind::Search(_)
            | Kind::Save
            | Kind::Play(_)
            | Kind::Message(_)
            | Kind::Send
    );
    !left_trace || safe_again
}

/// Whether the start of `text` shows in a text field of the screen.
fn text_on_screen(els: &[nf_screen::Element], text: &str) -> bool {
    let head: String = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(12)
        .collect();
    els.iter().any(|e| {
        e.is_text_input()
            && e.label != "Address and search bar"
            && e.value
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .contains(&head)
    })
}

async fn attempt<R: ToolRunner + ?Sized>(
    runner: &R,
    doer: &dyn StepDoer,
    ledger: &Ledger,
    i: usize,
    failure: Option<&str>,
    cfg: &TaskCfg,
    value: Option<&Value>,
) -> (Attempt, StepDone, Observation) {
    let probe = Probe::new(runner);
    let step = &ledger.steps[i];
    let before = probe.observe(Want::ALL).await;
    let done = doer
        .do_step(&StepCtx {
            index: i,
            step,
            ledger,
            value,
            failure,
            before: &before,
        })
        .await;
    if let Some(q) = done.asked.clone() {
        return (Attempt::Asked(q), done, before);
    }
    if let Some(why) = done.failed.clone() {
        return (
            Attempt::Blocked {
                why,
                replan: !done.irreversible,
            },
            done,
            before,
        );
    }
    runner.settle(cfg.settle_ms).await;
    let exp = posts_for(
        step,
        &doer.aliases(&spoken_of(step)),
        &done,
        value,
        &before,
        ledger.bound.as_ref(),
    );
    let (posts, change, notes) = (&exp.posts, exp.change, &exp.notes);
    let mut after = probe.observe_with(Want::ALL, &exp.reads).await;
    // A page still loading shows nothing yet: read again a couple of times before judging.
    let mut reads = 0;
    let mut verdict = judge_step(posts, change, notes, &before, &after, exp.trust);
    while matches!(verdict, Verdict::Blocked(_)) && reads < cfg.slow_reads && !done.calls.is_empty()
    {
        reads += 1;
        runner.settle(cfg.settle_ms).await;
        after = probe.observe_with(Want::ALL, &exp.reads).await;
        verdict = judge_step(posts, change, notes, &before, &after, exp.trust);
    }
    // A dialog that was not there before.
    if let Some(m) = new_modal(&before, &after) {
        let saving = matches!(step.kind, Kind::Save);
        let save_btn = m
            .buttons
            .iter()
            .find(|(_, l)| l.trim().eq_ignore_ascii_case("save"))
            .map(|(r, _)| r.clone());
        if let (true, Some(r)) = (saving, save_btn) {
            // The sheet a save step brings up is the user's own request: answer it with its Save
            // button (the name it offers), then check again.
            let mut done = done;
            let (file, folder) = super::steps::save_target(&step.text);
            // A named folder is chosen on the sheet or the sheet is handed back: saving to a
            // guessed place is worse than not saving.
            if let Some(f) = &folder {
                if !choose_folder(runner, &probe, &after, f, cfg, &mut done).await {
                    return (
                        Attempt::HandBack(format!(
                            "the save sheet is open and I could not choose the folder \"{f}\" on it"
                        )),
                        done,
                        after,
                    );
                }
            }
            if let Some(n) = &file {
                let t = ToolCall::new("ui_type", json!({ "text": n }));
                let _ = runner.run(&t).await;
                done.calls.push(t);
                runner.settle(cfg.settle_ms).await;
            }
            let click = ToolCall::new("ui_click", json!({ "ref": r }));
            let _ = runner.run(&click).await;
            done.calls.push(click);
            runner.settle(cfg.settle_ms).await;
            let after2 = probe.observe_with(Want::ALL, &exp.reads).await;
            return match judge_step(posts, change, notes, &before, &after2, exp.trust) {
                Verdict::Verified(ev) => (
                    Attempt::Done {
                        evidence: format!(
                            "{}; the save dialog \"{}\" was answered with its Save button",
                            ev.join("; "),
                            m.title
                        ),
                        checked: true,
                        check: describe_all(posts),
                    },
                    done,
                    after2,
                ),
                Verdict::Blocked(w) => (
                    Attempt::Blocked {
                        why: format!(
                            "the save dialog \"{}\" was answered and the document is still not saved ({w})",
                            m.title
                        ),
                        replan: true,
                    },
                    done,
                    after2,
                ),
                Verdict::Unknown(w) => (Attempt::Unknown(w), done, after2),
            };
        }
        match dismiss_button(&m) {
            Some(r) => {
                let _ = runner
                    .run(&ToolCall::new("ui_click", json!({ "ref": r })))
                    .await;
                runner.settle(cfg.settle_ms).await;
                let after2 = probe.observe_with(Want::ALL, &exp.reads).await;
                return match judge_step(posts, change, notes, &before, &after2, exp.trust) {
                    Verdict::Verified(ev) => (
                        Attempt::Done {
                            evidence: ev.join("; "),
                            checked: true,
                            check: describe_all(posts),
                        },
                        done,
                        after2,
                    ),
                    _ => {
                        let again = may_replan(step, &done, &before, &after2, value);
                        (
                            Attempt::Blocked {
                                why: format!("a dialog came up (\"{}\"), I closed it, and the step did not go through", m.title),
                                replan: again,
                            },
                            done,
                            after2,
                        )
                    }
                };
            }
            None => {
                return (
                    Attempt::HandBack(format!("a dialog came up: \"{}\"", m.title)),
                    done,
                    after,
                )
            }
        }
    }
    let out = match verdict {
        Verdict::Verified(_) if exp.trust && posts.is_empty() => Attempt::Done {
            evidence: "the tool reported success; nothing on screen can show it".into(),
            checked: false,
            check: "none (the tool's own report)".into(),
        },
        Verdict::Verified(ev) => Attempt::Done {
            evidence: ev.join("; "),
            checked: true,
            check: describe_all(posts),
        },
        Verdict::Blocked(w) => Attempt::Blocked {
            replan: may_replan(step, &done, &before, &after, value),
            why: w,
        },
        Verdict::Unknown(w) => Attempt::Unknown(w),
    };
    (out, done, after)
}

/// Pick a folder on a save sheet: the sheet's location control ("Where") is opened and the entry
/// named is clicked, then the control must show it. `false` when the sheet has no such control or
/// the entry is not in it.
async fn choose_folder<R: ToolRunner + ?Sized>(
    runner: &R,
    probe: &Probe<'_, R>,
    sheet: &Observation,
    folder: &str,
    cfg: &TaskCfg,
    done: &mut StepDone,
) -> bool {
    let want = folder.to_lowercase();
    let Some(pop) = sheet.elements.as_ref().and_then(|els| {
        els.iter().find(|e| {
            matches!(e.role.as_str(), "PopUpButton" | "ComboBox" | "MenuButton") && {
                let l = format!("{} {}", e.label, e.value).to_lowercase();
                l.contains("where") || l.contains("location") || l.contains("save in")
            }
        })
    }) else {
        return false;
    };
    if format!("{} {}", pop.label, pop.value)
        .to_lowercase()
        .contains(&want)
    {
        return true;
    }
    let open = ToolCall::new("ui_click", json!({ "ref": pop.r#ref }));
    let _ = runner.run(&open).await;
    done.calls.push(open);
    runner.settle(cfg.settle_ms).await;
    let menu = probe.observe(Want::ALL).await;
    let Some(item) = menu.elements.as_ref().and_then(|els| {
        els.iter()
            .find(|e| e.role == "MenuItem" && e.label.to_lowercase().contains(&want))
    }) else {
        return false;
    };
    let pick = ToolCall::new("ui_click", json!({ "ref": item.r#ref }));
    let _ = runner.run(&pick).await;
    done.calls.push(pick);
    runner.settle(cfg.settle_ms).await;
    let now = probe.observe(Want::ALL).await;
    now.elements.as_ref().is_some_and(|els| {
        els.iter().any(|e| {
            matches!(e.role.as_str(), "PopUpButton" | "ComboBox" | "MenuButton")
                && format!("{} {}", e.label, e.value)
                    .to_lowercase()
                    .contains(&want)
        })
    })
}

fn judge_step(
    posts: &[Post],
    change: bool,
    notes: &[String],
    before: &Observation,
    after: &Observation,
    trust: bool,
) -> Verdict {
    if let Some(n) = notes.first() {
        return Verdict::Blocked(n.clone());
    }
    if trust && posts.is_empty() {
        return Verdict::Verified(Vec::new());
    }
    let mut checks: Vec<Check> = posts.iter().map(|p| check(p, before, after)).collect();
    if change && before.same_as(after) == Some(true) {
        checks.push(Check::Fail("nothing on screen changed".into()));
    }
    if checks.is_empty() {
        return Verdict::Unknown("nothing on screen can show it".into());
    }
    combine(checks)
}

fn clip(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n {
        s
    } else {
        format!("{}...", s.chars().take(n).collect::<String>())
    }
}

/// Run the ledger's steps. `cancelled` is polled between steps and before a replan;
/// `before_step` runs before each step starts and may amend the steps that have not run (a
/// correction heard while the task runs).
pub async fn run_task<R: ToolRunner + ?Sized>(
    runner: &R,
    doer: &dyn StepDoer,
    ledger: &mut Ledger,
    cfg: &TaskCfg,
    cancelled: &(dyn Fn() -> bool + Send + Sync),
    before_step: &mut (dyn FnMut(&mut Ledger, usize) + Send),
) -> TaskReport {
    let n = ledger.steps.len();
    if n == 0 || n > ledger.budget {
        return TaskReport {
            end: End::Stopped {
                at: 0,
                why: format!("{n} steps is not a task I can run in a row"),
            },
            say: "That is too many steps for me to do in a row, so I did not start.".into(),
            log: ledger.log_block(),
        };
    }
    let probe = Probe::new(runner);
    let mut last_after: Option<Observation> = None;
    for i in 0..n {
        if matches!(ledger.steps[i].status, Status::Done | Status::Unchecked) {
            continue;
        }
        before_step(ledger, i);
        if cancelled() {
            for s in ledger.steps.iter_mut().skip(i) {
                s.status = Status::Skipped;
            }
            let say = format!(
                "Cancelled before step {} of {n}. Done so far: {}.",
                i + 1,
                ledger.done_so_far()
            );
            return TaskReport {
                end: End::Cancelled { at: i },
                say,
                log: ledger.log_block(),
            };
        }
        ledger.start(i);
        // Steps the runner does by itself: reading a value, leaving things as they are.
        match ledger.steps[i].kind.clone() {
            Kind::Read(what) => {
                ledger.steps[i].attempts = 1;
                let mut obs = probe.observe(Want::ALL).await;
                let mut res = read::read(&what, &obs);
                let mut tries = 0;
                while res.is_err() && tries < cfg.slow_reads {
                    tries += 1;
                    runner.settle(cfg.settle_ms).await;
                    obs = probe.observe(Want::ALL).await;
                    res = read::read(&what, &obs);
                }
                match res {
                    Ok(v) => {
                        let lines = v.text.lines().count();
                        let ev = format!(
                            "{} line{} of {} from {} \"{}\"",
                            lines,
                            if lines == 1 { "" } else { "s" },
                            v.name,
                            v.source.app,
                            clip(&v.source.window, 40)
                        );
                        let did = format!("read the {}", v.name);
                        ledger.finish(i, &did, "text found in the page", &ev, true);
                        ledger.keep(v);
                        last_after = Some(obs);
                        continue;
                    }
                    Err(why) => {
                        ledger.fail(i, &why);
                        let say = ledger.stop_line(i, &why);
                        return TaskReport {
                            end: End::Stopped { at: i, why },
                            say,
                            log: ledger.log_block(),
                        };
                    }
                }
            }
            Kind::Hold => {
                ledger.steps[i].attempts = 1;
                let obs = probe.observe(Want::ALL).await;
                let same = last_after
                    .as_ref()
                    .map(|a| a.state_differs(&obs) != Some(true))
                    .unwrap_or(true);
                let open_dialog = obs.modals().is_some_and(|m| !m.is_empty());
                if same && !open_dialog && !obs.is_blind() {
                    let ev = format!(
                        "left as it is: {} in front, \"{}\"",
                        obs.front_app.clone().unwrap_or_default(),
                        clip(&obs.window_title.clone().unwrap_or_default(), 40)
                    );
                    ledger.finish(
                        i,
                        "kept it ready",
                        "screen unchanged since the step before",
                        &ev,
                        true,
                    );
                    last_after = Some(obs);
                    continue;
                }
                let why = if open_dialog {
                    "a dialog is open on top of it".to_string()
                } else if obs.is_blind() {
                    "I could not read the screen".to_string()
                } else {
                    "the screen changed after the step before".to_string()
                };
                ledger.fail(i, &why);
                let say = ledger.stop_line(i, &why);
                return TaskReport {
                    end: End::Stopped { at: i, why },
                    say,
                    log: ledger.log_block(),
                };
            }
            _ => {}
        }
        let value = if matches!(ledger.steps[i].kind, Kind::TypeValue(_)) {
            let want = match &ledger.steps[i].kind {
                Kind::TypeValue(w) => w.clone(),
                _ => String::new(),
            };
            ledger.value_for(&want).cloned()
        } else {
            None
        };
        let snapshot = ledger.clone();
        let mut failure: Option<String> = None;
        let mut outcome: Option<(Attempt, StepDone)> = None;
        for round in 0..2 {
            ledger.steps[i].attempts = round + 1;
            let (a, d, _after) = attempt(
                runner,
                doer,
                &snapshot,
                i,
                failure.as_deref(),
                cfg,
                value.as_ref(),
            )
            .await;
            match a {
                Attempt::Blocked { why, replan } if round == 0 && replan && !cancelled() => {
                    ledger.steps[i].retried = why.clone();
                    failure = Some(why);
                    continue;
                }
                other => {
                    outcome = Some((other, d));
                    break;
                }
            }
        }
        let (a, done) = outcome.expect("one round always ends");
        match a {
            Attempt::Done {
                evidence,
                checked,
                check,
            } => {
                let did = brief_did(&ledger.steps[i], &done);
                // an empty tab or window belongs to no site, whatever was open before it
                if super::steps::opens_blank(&ledger.steps[i].text).is_some()
                    && matches!(ledger.bound, Some(Binding::Site { .. }))
                {
                    ledger.bound = None;
                }
                if let Kind::Open(spoken) = &ledger.steps[i].kind {
                    if let Some(b) = Binding::from_open(spoken, &done.calls) {
                        ledger.bound = Some(b);
                    }
                }
                ledger.finish(i, &did, &check, &clip(&evidence, 160), checked);
                last_after = Some(probe.observe(Want::ALL).await);
                // a site reached by a jump is named by the page it landed on
                if let Some(Binding::Site { host, .. }) = ledger.bound.as_mut() {
                    if host == "?" {
                        *host = last_after
                            .as_ref()
                            .and_then(|o| o.url.as_deref())
                            .map(bind::host_of)
                            .unwrap_or_default();
                    }
                }
                if matches!(&ledger.bound, Some(Binding::Site { host, .. }) if host.is_empty()) {
                    ledger.bound = None;
                }
            }
            Attempt::Blocked { why, .. } => {
                ledger.fail(i, &why);
                let say = ledger.stop_line(i, &why);
                return TaskReport {
                    end: End::Stopped { at: i, why },
                    say,
                    log: ledger.log_block(),
                };
            }
            Attempt::Unknown(w) => {
                ledger.fail(i, &format!("I could not check it: {w}"));
                let why = format!("I could not tell if it worked ({w})");
                let say = ledger.stop_line(i, &why);
                return TaskReport {
                    end: End::Stopped { at: i, why },
                    say,
                    log: ledger.log_block(),
                };
            }
            Attempt::HandBack(w) => {
                ledger.fail(i, &w);
                let why = format!("{w}. I did not touch it, over to you");
                let say = ledger.stop_line(i, &why);
                return TaskReport {
                    end: End::Stopped { at: i, why },
                    say,
                    log: ledger.log_block(),
                };
            }
            Attempt::Asked(q) => {
                if let Some(s) = ledger.steps.get_mut(i) {
                    s.status = Status::Pending;
                }
                for s in ledger.steps.iter_mut().skip(i + 1) {
                    s.status = Status::Pending;
                }
                return TaskReport {
                    end: End::Asked {
                        at: i,
                        question: q.clone(),
                    },
                    say: q,
                    log: ledger.log_block(),
                };
            }
        }
    }
    TaskReport {
        end: End::Completed,
        say: ledger.done_line(),
        log: ledger.log_block(),
    }
}

/// What a postcondition checks, in words, for the log.
pub fn describe(p: &Post) -> String {
    match p {
        Post::FrontIs(a) => format!("{a} is the front app"),
        Post::AppGone(a) | Post::AppClosed(a) => format!("{a} is not running"),
        Post::WindowTitleHas(t) => format!("window title has \"{t}\""),
        Post::UrlHas(t) | Post::UrlOrNewTab(t) => format!("page address has \"{t}\""),
        Post::TabDelta(d) => format!("tab count changed by {d}"),
        Post::FieldHolds(t) => format!("field holds \"{}\"", clip(t, 30)),
        Post::FieldAdds(_) => "nothing but that text was added".into(),
        Post::Named(n) => format!(
            "what is in front is \"{}\"",
            n.first().cloned().unwrap_or_default()
        ),
        Post::FieldEmpty => "field is empty".into(),
        Post::ElementHas(t) => format!("\"{}\" is on screen", clip(t, 30)),
        Post::Saved => "document saved (no dialog, no edited mark)".into(),
        Post::WindowClosed => "window closed".into(),
        Post::ChatHeaderLike(_) => "chat header is the named contact".into(),
        Post::ResultsFor(q) => format!("results list for \"{q}\""),
        Post::Playing => "media is playing".into(),
        Post::OpenedItem { lead, .. } => format!("\"{}\" opened", clip(lead, 30)),
        Post::AnyOf(l) => l.iter().map(describe).collect::<Vec<_>>().join(" or "),
        Post::ClickEffect(_) => "the click changed the screen".into(),
        other => format!("{other:?}")
            .split(['(', '{', ' '])
            .next()
            .unwrap_or("")
            .to_string(),
    }
}

fn describe_all(posts: &[Post]) -> String {
    let mut seen: Vec<String> = Vec::new();
    for p in posts {
        let d = describe(p);
        if !seen.contains(&d) {
            seen.push(d);
        }
    }
    if seen.is_empty() {
        "none".into()
    } else {
        seen.join("; ")
    }
}
