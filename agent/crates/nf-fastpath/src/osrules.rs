//! OS terms the fast path can answer: "open spotlight", "open the start menu", "open the file
//! explorer" on a Mac, "open the recycle bin", "show the Downloads in the Dock".
//!
//! The phrases come from `spec/os_terms/*.json` (`fast` entries), so the planner prompt and the
//! fast path share one vocabulary. Matching is the same contract as the rest of the fast path:
//! exact words, or a single close sound-alike (`nf-fuzzy`, one letter off or the same sound) of
//! one phrase; two candidates, a name under four letters, or an installed app of that name
//! mean the planner decides.

use crate::apps::AppTier;
use crate::engine::DeferReason;
use crate::inputrules::known_folder;
use crate::rules::{call, one, rule, Built, Env, Rule, View};
use nf_core_types::Platform;
use nf_fuzzy::{score, score_phrase, Phrase};
use nf_osterms::OsTerms;
use serde_json::{json, Value};
use std::sync::OnceLock;

/// Lowest fuzzy score the fast path acts on: the same sound, the same letters run together,
/// or one letter off.
const ACT_SCORE: u32 = score::EDIT - 3;

struct Entry {
    phrase: Phrase,
    calls: Vec<(String, Value)>,
    pick: Vec<String>,
    defer: bool,
}

fn entries(platform: Platform) -> &'static Vec<Entry> {
    static MAC: OnceLock<Vec<Entry>> = OnceLock::new();
    static WIN: OnceLock<Vec<Entry>> = OnceLock::new();
    let cell = if platform == Platform::Windows {
        &WIN
    } else {
        &MAC
    };
    cell.get_or_init(|| {
        OsTerms::embedded(platform)
            .fast_phrases()
            .into_iter()
            .map(|e| Entry {
                phrase: Phrase::new(&e.name),
                calls: e.calls,
                pick: e.pick_installed,
                defer: e.defer,
            })
            .collect()
    })
}

/// Words that may follow a term name ("the start menu button", "the spotlight window").
const TAIL: &[&str] = &[
    "menu",
    "panel",
    "window",
    "app",
    "application",
    "box",
    "dialog",
    "picker",
    "button",
    "screen",
];

/// What a spoken name asks for.
enum Answer {
    Calls(Vec<(String, Value)>),
    /// App names to try in order (the first installed one is opened).
    OpenOneOf(Vec<String>),
    /// A system panel the fast path must not guess at.
    Defer,
}

/// The answer for a spoken name, when exactly one phrase (or several with the same calls)
/// answers it well enough.
fn resolve(spoken: &str, platform: Platform) -> Option<Answer> {
    let mut words: Vec<&str> = spoken.split_whitespace().collect();
    let mut tries = vec![words.join(" ")];
    while words.len() > 1 && TAIL.contains(&words.last().copied().unwrap_or("")) {
        words.pop();
        tries.push(words.join(" "));
    }
    for t in &tries {
        let p = Phrase::new(t);
        let mut best: Vec<(u32, &Entry)> = entries(platform)
            .iter()
            .filter_map(|e| score_phrase(&p, &e.phrase).map(|s| (s, e)))
            .filter(|(s, _)| *s >= ACT_SCORE)
            .collect();
        best.sort_by_key(|b| std::cmp::Reverse(b.0));
        let Some(top) = best.first() else { continue };
        // another phrase with other calls at nearly the same score is a question
        if best
            .iter()
            .skip(1)
            .any(|(s, e)| top.0 - s < 8 && (e.calls != top.1.calls || e.pick != top.1.pick))
        {
            return None;
        }
        let e = top.1;
        return Some(if e.defer {
            Answer::Defer
        } else if !e.pick.is_empty() {
            Answer::OpenOneOf(e.pick.clone())
        } else {
            Answer::Calls(e.calls.clone())
        });
    }
    None
}

pub(crate) fn osrules(r: &mut Vec<Rule>) {
    r.push(rule(
        "os.open",
        0,
        View::Plain,
        r"(?:open|show|show me|bring up|pull up|launch|go to|start)(?: up)? (?:the |my )?(?P<t>[a-z][a-z ]{2,38})",
        |c, env| {
            let t = c["t"].trim();
            // An app of that name wins, and so does anything with a reference in it.
            let installed = env
                .res
                .apps()
                .resolve(t, false)
                .is_some_and(|h| h.tier == AppTier::Installed);
            if t.starts_with("my ") {
                return Built::Skip;
            }
            // A defer entry holds even against an installed app of that name.
            let answer = resolve(t, env.platform);
            if installed && !matches!(answer, Some(Answer::Defer)) {
                return Built::Skip;
            }
            match answer {
                Some(Answer::Calls(calls)) => {
                    Built::Calls(calls.into_iter().map(|(n, a)| call(&n, a)).collect())
                }
                Some(Answer::OpenOneOf(names)) => {
                    let found = names.iter().find(|n| {
                        env.res
                            .apps()
                            .resolve(n, false)
                            .is_some_and(|h| h.tier == AppTier::Installed)
                    });
                    match found {
                        Some(n) => one("app_open", json!({"app": n})),
                        None => Built::Skip,
                    }
                }
                Some(Answer::Defer) => Built::Defer(DeferReason::NoMatch),
                None => Built::Skip,
            }
        },
    ));
    // "close the control center" (STT hears "command center" too; the notification center is the
    // same kind of panel): a menu bar panel closes on
    // Escape. Clicking its icon again would reopen it, and the planner clicked the wrong thing.
    r.push(rule(
        "panel.close",
        0,
        View::Plain,
        r"(?:close|dismiss|hide|get rid of|put away|exit)(?: out of)?(?: up)? (?:(?:the|this|that|my) )*(?:(?:control|controls|command|commands|controller) (?:center|centre|panel)|(?:notification|notifications) (?:center|centre|panel))(?: panel| window| menu)?",
        |_, _| one("ui_key", json!({"chord": "esc"})),
    ));
    // "show the Downloads folder in the Dock", "the dock folder Downloads", "downloads stack".
    let dirs = "downloads|documents|desktop|pictures";
    r.push(rule(
        "folder.dock_prefix",
        0,
        View::Plain,
        &format!(
            r"(?:open|show me|show|go to|bring up|pull up|launch)(?: up)? (?:(?:the|my) )*(?:dock|taskbar|task bar) (?:folder|stack) (?P<f>{dirs})"
        ),
        folder_call,
    ));
    r.push(rule(
        "folder.in_dock",
        0,
        View::Plain,
        &format!(
            r"(?:open|show me|show|go to|bring up|pull up|launch)(?: up)? (?:(?:the|my) )*(?P<f>{dirs})(?: folder| stack)? (?:in|from|on|at) (?:the |my )?(?:dock|taskbar|task bar)"
        ),
        folder_call,
    ));
}

fn folder_call(c: &regex::Captures<'_>, env: &Env<'_>) -> Built {
    match known_folder(&c["f"], env.platform) {
        Some(p) => one("file_open", json!({"path": p})),
        None => Built::Skip,
    }
}
