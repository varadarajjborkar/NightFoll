//! The destructive-action guard.
//!
//! The live demo of 2026-12-20 turned "I'm out." into `app_quit {"app":"Code"}` and quit the
//! editor the agent was running in. Quitting, hiding or closing something is only done when the
//! transcript says so with a close-type verb, aimed at that target or at "this" or "it". The
//! planner and the fast path both pass through here, so a model that guesses cannot close
//! anything. Quitting the app that hosts the agent (its terminal or editor) always asks first.

use nf_core_types::ToolCall;
use nf_fastpath::AppIndex;
use nf_fuzzy::{best_span, words, Phrase};
use serde_json::Value;

/// Verbs that ask for something to be closed, quit or hidden, with spoken and recognizer variants.
const CLOSE_VERBS: &[&str] = &[
    "close",
    "closed",
    "closing",
    "closes",
    "clothes",
    "clause",
    "quit",
    "quits",
    "quitting",
    "quite",
    "exit",
    "exits",
    "exiting",
    "kill",
    "killed",
    "killing",
    "shut",
    "shutdown",
    "terminate",
    "terminated",
    "restart",
    "restarting",
    "relaunch",
    "reboot",
    "hide",
    "hides",
    "hiding",
    "bandh",
    "bund",
    "band",
];

/// Verbs that ask for something to be taken out of the Dock.
const REMOVE_VERBS: &[&str] = &[
    "remove", "removed", "removing", "delete", "deleted", "unpin", "unpinned", "drop", "clear",
    "close", "quit",
];

/// Words that make "this", "it" or "the window" the target.
const ANAPHORA: &[&str] = &[
    "this",
    "that",
    "it",
    "current",
    "front",
    "frontmost",
    "active",
    "window",
    "tab",
    "app",
    "application",
    "program",
    "everything",
    "all",
    "these",
    "those",
    "them",
    "foreground",
];

/// Words that ask for the pointer to move or an item to be dragged.
const MOVE_WORDS: &[&str] = &[
    "move",
    "moving",
    "hover",
    "hovering",
    "mouse",
    "pointer",
    "cursor",
    "point",
    "drag",
    "dragging",
    "slide",
    "slider",
    "shift",
    "put",
    "place",
    "drop",
    "over",
    "bring",
    "go",
    "show",
    "reveal",
    "select",
    "highlight",
    "volume",
    "brightness",
    "swipe",
    "resize",
];

/// A call that only moves the pointer (`ui_move`) when the request has no word that asks for it:
/// "From WhatsApp." (a clipped sentence) became `ui_move {"ref":"someone"}` in demo v3.
pub(crate) fn is_unasked_move(request: &str, call: &ToolCall) -> bool {
    call.name == "ui_move"
        && !words(request)
            .iter()
            .any(|w| MOVE_WORDS.contains(&w.as_str()))
}

/// Words of a request that may end in a submit: a message sent, a form confirmed, a search run.
const SUBMIT_WORDS: &[&str] = &[
    "send", "sent", "submit", "enter", "return", "post", "reply", "search", "find", "google",
    "look", "type", "write", "say", "tell", "text", "message", "dm", "ask", "confirm", "accept",
    "apply", "run", "save", "login", "log", "sign", "play", "open", "press", "hit", "go", "visit",
    "navigate", "share", "commit", "yes", "continue", "done",
];

/// A key press that submits (`enter`, `return`, `cmd+enter`) when the request has no word that
/// asks for a send or a submit. The 13:32 demo pressed enter on the cancelled message after
/// "Anyways." because a draft was in the context: only the current utterance may send.
pub(crate) fn is_unasked_submit(request: &str, call: &ToolCall) -> bool {
    if call.name != "ui_key" {
        return false;
    }
    let chord = call
        .arguments
        .get("chord")
        .or_else(|| call.arguments.get("key"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();
    let last = chord.rsplit(['+', '-', ' ']).next().unwrap_or("");
    matches!(last, "enter" | "return") && {
        // Any verb of a request ("send it", "confirm", "close the dialog") may need the enter.
        !nf_chains::gate::has_verb(request)
            && !words(request)
                .iter()
                .any(|x| SUBMIT_WORDS.contains(&x.as_str()))
    }
}

/// Whether the request asks for something to be sent or posted.
pub(crate) fn asks_to_send(request: &str) -> bool {
    // Stems, so "sending", "sends", "messages" and "posting" count.
    const SEND: &[&str] = &[
        "send", "sent", "submit", "post", "repl", "tweet", "share", "publish", "deliver", "text",
        "messag", "enter", "return", "forward", "email", "mail",
    ];
    words(request)
        .iter()
        .any(|w| w == "dm" || SEND.iter().any(|s| w.starts_with(s)))
}

/// Whether the label is that of a button that sends what was typed.
pub(crate) fn is_send_label(label: &str) -> bool {
    matches!(
        label
            .split(" | ")
            .next()
            .unwrap_or("")
            .trim()
            .to_lowercase()
            .as_str(),
        "send" | "submit" | "post" | "send message" | "reply" | "tweet" | "publish" | "send now"
    )
}

/// A call identical to the one that just ran, for an utterance with no verb and no word that asks
/// for a repeat ("again", "one more"): a remark after an undo pressed the undo key again, five
/// times, in the 13:32 demo. A repeat needs a repeat word or a command of its own.
pub(crate) fn is_unasked_repeat(
    request: &str,
    call: &ToolCall,
    last: Option<&nf_core_types::LastCall>,
) -> bool {
    const REPEAT: &[&str] = &[
        "again", "more", "same", "another", "twice", "repeat", "also", "keep", "continue", "too",
        "once", "thrice", "times",
    ];
    let Some(last) = last else { return false };
    last.age_s <= 60
        && last.call.name == call.name
        && last.call.arguments == call.arguments
        && !nf_chains::gate::has_verb(request)
        && !words(request).iter().any(|w| REPEAT.contains(&w.as_str()))
        // "you haven't clicked it yet": the last try did not do it.
        && !["haven't", "didn't", "hasn't", "haven\u{2019}t", "didn\u{2019}t"]
            .iter()
            .any(|n| request.to_lowercase().contains(n))
}

/// An utterance longer than this many words is a ramble: a destructive verb counts only in its
/// last [`TAIL_WORDS`] words.
pub(super) const LONG_UTTERANCE: usize = 24;
pub(super) const TAIL_WORDS: usize = 12;

/// What the guard decided for one call.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Guard {
    /// Run it.
    Allow,
    /// Do not run it; the short question or note to give the user instead.
    Drop(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Quit,
    Hide,
    Window,
    Tab,
    Dock,
    Chord,
}

/// What kind of destructive call this is, or `None` for a call the guard does not look at.
fn kind(call: &ToolCall) -> Option<Kind> {
    match call.name.as_str() {
        "app_quit" => Some(Kind::Quit),
        "app_hide" => Some(Kind::Hide),
        "window_close" => Some(Kind::Window),
        "browser_tab_close" => Some(Kind::Tab),
        "dock_remove" => Some(Kind::Dock),
        "ui_key" => {
            let chord = call.arguments.get("chord").and_then(Value::as_str)?;
            let c: String = chord
                .to_lowercase()
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            let c = c.replace("command", "cmd").replace("control", "ctrl");
            matches!(
                c.as_str(),
                "cmd+q" | "cmd+w" | "alt+f4" | "ctrl+w" | "ctrl+f4" | "cmd+shift+w" | "cmd+opt+q"
            )
            .then_some(Kind::Chord)
        }
        _ => None,
    }
}

/// Whether the call is one the guard looks at.
pub(crate) fn is_destructive(call: &ToolCall) -> bool {
    kind(call).is_some()
}

fn app_of(call: &ToolCall) -> Option<&str> {
    call.arguments
        .get("app")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|a| !a.is_empty())
}

/// True when the words hold one of `verbs` ("band" only counts with a "kar" word after it), or
/// "turn off", "switch off", "shut down", "get rid of".
fn has_verb(ws: &[String], verbs: &[&str]) -> bool {
    let single = ws.iter().enumerate().any(|(i, w)| {
        if !verbs.contains(&w.as_str()) || is_negated(ws, i) {
            return false;
        }
        match w.as_str() {
            "bandh" | "bund" | "band" => ws.get(i + 1).is_some_and(|n| n.starts_with("kar")),
            _ => true,
        }
    });
    single
        || ws.windows(2).any(|p| {
            matches!(
                (p[0].as_str(), p[1].as_str()),
                ("turn" | "switch", "off") | ("get", "rid")
            )
        })
}

/// Whether the verb at `i` is negated in its clause: "don't close it", "I never asked it to
/// close", "why can't it close finder". A negation right before it, or one that opens a
/// said, asked or wanted ("never asked it to close") a few words back, takes the verb out: what
/// was not asked for must not run. A request after it is another verb and still counts.
fn is_negated(ws: &[String], i: usize) -> bool {
    // "t" is what is left of "n't" once the apostrophe splits a word ("don", "t").
    const NEG: &[&str] = &[
        "never",
        "not",
        "didn't",
        "didnt",
        "don't",
        "dont",
        "doesn't",
        "doesnt",
        "wasn't",
        "wouldn't",
        "couldn't",
        "shouldn't",
        "haven't",
        "hadn't",
        "can't",
        "cant",
        "won't",
        "stop",
        "without",
        "t",
    ];
    const SAID: &[&str] = &[
        "ask", "asked", "said", "say", "told", "tell", "want", "wanted", "meant", "mean", "wish",
        "wished", "expect", "expected", "need", "needed",
    ];
    let near = &ws[i.saturating_sub(3)..i];
    // a negation, then a said or asked right before the verb: "never asked it to close"
    let said = ws[i.saturating_sub(4)..i]
        .iter()
        .rposition(|w| SAID.contains(&w.as_str()))
        .map(|m| i.saturating_sub(4) + m);
    // "you didn't close my chrome": the speaker says what was not done and wants it done, which
    // is a correction, not a negation of the request.
    let accuses = |n: usize| ws[n.saturating_sub(3)..n].iter().any(|w| w == "you");
    let start = i.saturating_sub(3);
    let direct = near
        .iter()
        .enumerate()
        .any(|(k, w)| NEG.contains(&w.as_str()) && !accuses(start + k));
    direct
        || said.is_some_and(|m| {
            ws[m.saturating_sub(3)..m]
                .iter()
                .any(|w| NEG.contains(&w.as_str()))
        })
}

fn has_anaphora(ws: &[String]) -> bool {
    ws.iter().any(|w| ANAPHORA.contains(&w.as_str()))
}

/// Whether the request names `target`, by its own name, a known alias or a close sound-alike.
pub(crate) fn mentions(ws: &[String], target: &str, apps: &AppIndex) -> bool {
    let own = words(target)
        .iter()
        .any(|w| w.chars().count() >= 4 && ws.iter().any(|x| x == w));
    if own {
        return true;
    }
    apps.names_for(target).iter().any(|n| {
        let p = Phrase::new(n);
        !p.words.is_empty() && best_span(ws, &p).is_some()
    })
}

fn describe(kind: Kind, call: &ToolCall) -> String {
    let app = app_of(call).unwrap_or("it");
    match kind {
        Kind::Quit => format!("Do you want me to quit {app}?"),
        Kind::Hide => format!("Do you want me to hide {app}?"),
        Kind::Window => match app_of(call) {
            Some(a) => format!("Do you want me to close the {a} window?"),
            None => "Do you want me to close the window?".into(),
        },
        Kind::Tab => "Do you want me to close that tab?".into(),
        Kind::Dock => format!("Do you want me to remove {app} from the Dock?"),
        Kind::Chord => "Do you want me to close that?".into(),
    }
}

/// Decide one call against the request text. Calls that are not destructive are always allowed.
pub(crate) fn check(request: &str, call: &ToolCall, apps: &AppIndex) -> Guard {
    let Some(k) = kind(call) else {
        return Guard::Allow;
    };
    let all = words(request);
    // A long ramble: only its last clause can be the request. "...the chain is not ready, the
    // planner and the decision should work together... what do you think about closing
    // this idea" must not close an app because "close" is somewhere in it.
    let ws: Vec<String> = if all.len() > LONG_UTTERANCE {
        all[all.len() - TAIL_WORDS..].to_vec()
    } else {
        all
    };
    let verbs = if k == Kind::Dock {
        REMOVE_VERBS
    } else {
        CLOSE_VERBS
    };
    // "Take Roomtalk off the dock", "I don't want Ledgerbird in the dock", "swap out Safari in
    // the dock": the Dock is named, and what should go from it.
    let off_the_dock = k == Kind::Dock
        && ws.iter().any(|w| w == "dock")
        && (ws
            .iter()
            .any(|w| matches!(w.as_str(), "off" | "out" | "away" | "rid" | "swap" | "gone"))
            || ws.windows(2).any(|p| {
                matches!(p[0].as_str(), "don't" | "dont" | "not" | "t")
                    && matches!(p[1].as_str(), "want" | "need")
            }));
    if !has_verb(&ws, verbs) && !off_the_dock {
        return Guard::Drop(describe(k, call));
    }
    // A verb is there. A call aimed at an app needs that app, or "this"/"it", in the request.
    if matches!(k, Kind::Quit | Kind::Hide | Kind::Window | Kind::Dock) {
        if let Some(app) = app_of(call) {
            if mentions(&ws, app, apps) || has_anaphora(&ws) {
                return Guard::Allow;
            }
            let others = apps.named_apps(request);
            return if others.is_empty() {
                Guard::Drop(describe(k, call))
            } else {
                Guard::Drop(format!(
                    "I heard {}, not {app}, so I left {app} alone.",
                    others.join(" and ")
                ))
            };
        }
    }
    Guard::Allow
}

/// Arguments that name the target of a destructive call.
const NAMING_ARGS: &[&str] = &["match", "title", "app", "name"];

/// The name a destructive call aims at, if it names one.
fn named_target(call: &ToolCall) -> Option<&str> {
    NAMING_ARGS.iter().find_map(|k| {
        call.arguments
            .get(*k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
    })
}

/// A destructive call that named its target and failed. Whatever the name meant, nothing else
/// may be closed in its place: a retry at an index, at "the first one" or at "the current" tab
/// acts on something the user never named (demo 15:01: "close the tab named New Tab" found no
/// such tab, then the replan closed tab 1, a music tab).
pub(crate) fn failed_named_destructive(
    steps: &[nf_planner::PriorStep],
) -> Option<&nf_planner::PriorStep> {
    steps
        .iter()
        .find(|s| !s.outcome.ok && kind(&s.call).is_some() && named_target(&s.call).is_some())
}

/// Remove from a retry plan every destructive call of a tool whose named call already failed in
/// this request. Returns how many were removed.
pub(crate) fn drop_retargeted(prior: &[nf_planner::PriorStep], calls: &mut Vec<ToolCall>) -> usize {
    let failed: Vec<&str> = prior
        .iter()
        .filter(|s| !s.outcome.ok && kind(&s.call).is_some() && named_target(&s.call).is_some())
        .map(|s| s.call.name.as_str())
        .collect();
    if failed.is_empty() {
        return 0;
    }
    let before = calls.len();
    calls.retain(|c| !(kind(c).is_some() && failed.contains(&c.name.as_str())));
    before - calls.len()
}

/// What to tell the user when a named destructive call failed and nothing was retried: what
/// failed, and that nothing else was touched.
pub(crate) fn no_fallback_message(step: &nf_planner::PriorStep) -> String {
    let what = match step.call.name.as_str() {
        "browser_tab_close" => "close that tab",
        "app_quit" => "quit that app",
        "app_hide" => "hide that app",
        "window_close" => "close that window",
        "dock_remove" => "remove that from the Dock",
        _ => "do that",
    };
    let name = named_target(&step.call).unwrap_or("it");
    format!(
        "I could not {what} (\"{name}\"): {} I did not touch anything else. Which one do you mean?",
        step.outcome.summary.trim_end_matches('.').to_string() + "."
    )
}

/// The host app the call would quit, hide or close a window of, if it is one of `host_apps`
/// (the apps the agent runs inside).
pub(crate) fn hits_host(call: &ToolCall, host_apps: &[String], apps: &AppIndex) -> Option<String> {
    if host_apps.is_empty() || !matches!(kind(call), Some(Kind::Quit | Kind::Hide | Kind::Window)) {
        return None;
    }
    let names = apps.names_for(app_of(call)?);
    host_apps
        .iter()
        .find(|h| {
            let hs = apps.names_for(h);
            names
                .iter()
                .any(|n| hs.iter().any(|m| m.eq_ignore_ascii_case(n)))
        })
        .cloned()
}

/// The apps the agent process runs inside: every `.app` bundle on its parent chain, plus the
/// terminal or editor named by the environment. Read only; no window is touched.
pub(crate) fn detect_host_apps() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |n: &str| {
        if !n.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(n)) {
            out.push(n.to_string());
        }
    };
    match std::env::var("TERM_PROGRAM").unwrap_or_default().as_str() {
        "vscode" => add("Visual Studio Code"),
        "Apple_Terminal" => add("Terminal"),
        "iTerm.app" => add("iTerm2"),
        "WezTerm" => add("WezTerm"),
        "ghostty" => add("Ghostty"),
        "Hyper" => add("Hyper"),
        _ => {}
    }
    if let Ok(id) = std::env::var("__CFBundleIdentifier") {
        let id = id.to_lowercase();
        for (frag, name) in [
            ("vscode", "Visual Studio Code"),
            ("com.apple.terminal", "Terminal"),
            ("iterm", "iTerm2"),
            ("wezterm", "WezTerm"),
            ("ghostty", "Ghostty"),
        ] {
            if id.contains(frag) {
                add(name);
            }
        }
    }
    #[cfg(unix)]
    {
        let mut pid = std::process::id();
        for _ in 0..24 {
            let o = std::process::Command::new("ps")
                .args(["-o", "ppid=,comm=", "-p", &pid.to_string()])
                .output();
            let Ok(o) = o else { break };
            let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let Some((pp, comm)) = s.split_once(char::is_whitespace) else {
                break;
            };
            if let Some(i) = comm.find(".app/") {
                if let Some(name) = comm[..i].rsplit('/').next() {
                    add(name);
                }
            }
            match pp.trim().parse::<u32>() {
                Ok(p) if p > 1 => pid = p,
                _ => break,
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_is_taken_off_the_dock_in_any_words() {
        let apps = AppIndex::new(["Roomtalk", "Ledgerbird", "Notes"]);
        let call = |a: &str| ToolCall::new("dock_remove", serde_json::json!({ "app": a }));
        for (t, a) in [
            ("Uh, take Roomtalk off the dock.", "Roomtalk"),
            (
                "I don't want, uh, Ledgerbird sitting in the dock.",
                "Ledgerbird",
            ),
        ] {
            assert_eq!(check(t, &call(a), &apps), Guard::Allow, "{t}");
        }
        assert!(matches!(
            check("Put Notes in the dock", &call("Notes"), &apps),
            Guard::Drop(_)
        ));
    }

    use serde_json::json;

    fn idx() -> AppIndex {
        AppIndex::new([
            "Visual Studio Code",
            "WhatsApp",
            "Messages",
            "Terminal",
            "Safari",
        ])
    }

    fn quit(app: &str) -> ToolCall {
        ToolCall::new("app_quit", json!({"app": app}))
    }

    fn ok(req: &str, c: &ToolCall) -> bool {
        check(req, c, &idx()) == Guard::Allow
    }

    #[test]
    fn a_long_ramble_needs_the_verb_and_the_target_in_its_last_clause() {
        let ramble = "First of all I would want to close the loop because the chain is not ready to make a demo sort of thing and even if I say so it does not have that much of idea so the planner and the decision should work together I guess in order to have a chain of actions or states in the future";
        assert!(!ok(ramble, &quit("WhatsApp")));
        let ask = "so the planner and the decision model should work together in order to have a chain of actions or states I guess and then could it please close WhatsApp now";
        assert!(ok(ask, &quit("WhatsApp")));
        // A short request is read whole.
        assert!(ok("close WhatsApp", &quit("WhatsApp")));
    }

    fn failed(call: ToolCall) -> nf_planner::PriorStep {
        nf_planner::PriorStep {
            call,
            outcome: nf_core_types::ToolOutcome::failure(
                nf_core_types::ErrorCode::NotFound,
                "no tab matches 'new tab'",
            ),
        }
    }

    #[test]
    fn a_named_close_that_failed_is_never_retried_at_another_target() {
        let prior = vec![failed(ToolCall::new(
            "browser_tab_close",
            json!({"match": "new tab"}),
        ))];
        assert!(failed_named_destructive(&prior).is_some());
        let mut retry = vec![
            ToolCall::new("browser_tab_close", json!({"index": 1})),
            ToolCall::new("browser_tab_close", json!({})),
            ToolCall::new("app_open", json!({"app": "Notes"})),
        ];
        assert_eq!(drop_retargeted(&prior, &mut retry), 2);
        assert_eq!(retry.len(), 1);
        let msg = no_fallback_message(&prior[0]);
        assert!(
            msg.contains("new tab") && msg.contains("did not touch anything else"),
            "{msg}"
        );
        // Other destructive tools and other apps follow the same rule.
        let q = vec![failed(quit("Zaptalk"))];
        let mut retry = vec![quit("Terminal"), ToolCall::new("window_close", json!({}))];
        assert_eq!(drop_retargeted(&q, &mut retry), 1);
        assert_eq!(retry[0].name, "window_close");
        // A failed call that named nothing, or a safe tool, does not block a retry.
        let plain = vec![failed(ToolCall::new("browser_tab_close", json!({})))];
        assert!(failed_named_destructive(&plain).is_none());
        let safe = vec![failed(ToolCall::new("app_open", json!({"app": "Reddit"})))];
        assert!(failed_named_destructive(&safe).is_none());
    }

    #[test]
    fn a_pointer_move_needs_a_word_that_asks_for_it() {
        let mv = ToolCall::new("ui_move", json!({"ref": "someone"}));
        assert!(is_unasked_move("From WhatsApp.", &mv));
        assert!(!is_unasked_move("hover over the profile icon", &mv));
        assert!(!is_unasked_move("move the mouse to the dock", &mv));
        let click = ToolCall::new("ui_click", json!({"ref": "e1"}));
        assert!(!is_unasked_move("From WhatsApp.", &click));
    }

    #[test]
    fn im_out_never_quits_the_editor() {
        // Demo v3: "I'm out." became app_quit {"app":"Code"}.
        for t in [
            "I'm out.",
            "I'm out of here",
            "I'm done",
            "okay I'm good",
            "get out",
            "I will be back",
        ] {
            let g = check(t, &quit("Code"), &idx());
            assert_eq!(g, Guard::Drop("Do you want me to quit Code?".into()), "{t}");
        }
    }

    #[test]
    fn a_verb_aimed_at_the_target_runs() {
        assert!(ok("close WhatsApp", &quit("WhatsApp")));
        assert!(ok("Uh I said could you close WhatsApp?", &quit("WhatsApp")));
        assert!(ok("quit VS Code", &quit("Code")));
        assert!(ok("close Visual Studio Code", &quit("Code")));
        assert!(ok("close VS Xcode", &quit("Code")));
        assert!(ok("please exit the Messages app", &quit("Messages")));
        assert!(ok("whatsapp band karo", &quit("WhatsApp")));
        assert!(ok("kill it", &quit("Code")));
        assert!(ok("shut this down", &quit("Code")));
        assert!(ok(
            "hide it",
            &ToolCall::new("app_hide", json!({"app": "Safari"}))
        ));
        assert!(ok("turn off Safari", &quit("Safari")));
        assert!(ok(
            "close this window",
            &ToolCall::new("window_close", json!({}))
        ));
    }

    #[test]
    fn a_verb_aimed_at_another_app_drops_the_call() {
        let g = check("close WhatsApp", &quit("Code"), &idx());
        let Guard::Drop(m) = g else { panic!("{g:?}") };
        assert!(m.contains("whatsapp") && m.contains("Code"), "{m}");
        assert!(!ok("quit Safari", &quit("Messages")));
    }

    #[test]
    fn other_destructive_calls_need_the_verb_too() {
        let tab = ToolCall::new("browser_tab_close", json!({}));
        assert!(!ok("I'm out", &tab));
        assert!(ok("close this tab", &tab));
        let win = ToolCall::new("window_close", json!({"app": "Safari"}));
        assert!(!ok("I'm done with Safari", &win));
        let dock = ToolCall::new("dock_remove", json!({"app": "Slack"}));
        assert!(!ok("open slack", &dock));
        assert!(ok("remove Slack from the dock", &dock));
        let chord = ToolCall::new("ui_key", json!({"chord": "cmd+q"}));
        assert!(!ok("I'm out", &chord));
        assert!(ok("quit this", &chord));
        assert!(ok("I'm out", &ToolCall::new("window_minimize", json!({}))));
        assert!(ok(
            "hello",
            &ToolCall::new("ui_key", json!({"chord": "enter"}))
        ));
    }

    #[test]
    fn the_host_app_is_found_by_any_of_its_names() {
        let host = vec!["Visual Studio Code".to_string()];
        assert!(hits_host(&quit("Code"), &host, &idx()).is_some());
        assert!(hits_host(&quit("Visual Studio Code"), &host, &idx()).is_some());
        assert!(hits_host(&quit("WhatsApp"), &host, &idx()).is_none());
        assert!(hits_host(&quit("Code"), &[], &idx()).is_none());
        let hide = ToolCall::new("app_hide", json!({"app": "code"}));
        assert!(hits_host(&hide, &host, &idx()).is_some());
        let minimize = ToolCall::new("window_minimize", json!({"app": "Code"}));
        assert!(hits_host(&minimize, &host, &idx()).is_none());
    }

    #[test]
    fn a_negated_close_is_not_a_request_to_close() {
        let apps = AppIndex::new(["WhatsApp", "Safari"]);
        let quit = ToolCall::new("app_quit", json!({"app": "WhatsApp"}));
        let chord = ToolCall::new("ui_key", json!({"chord": "cmd+q"}));
        for said in [
            "I never asked it to close. You'll now mate.",
            "I did not ask you to close WhatsApp",
            "don't close WhatsApp",
            "why can't it close WhatsApp",
            "I never wanted you to quit it",
        ] {
            assert!(
                matches!(check(said, &quit, &apps), Guard::Drop(_)),
                "{said}"
            );
            assert!(
                matches!(check(said, &chord, &apps), Guard::Drop(_)),
                "{said}"
            );
        }
        // a request after the negation, or none at all, still runs
        for said in [
            "you didn't close WhatsApp as I asked you to",
            "You did not quit WhatsApp",
            "I never asked it to close, but close WhatsApp now",
            "no, close WhatsApp",
            "please close WhatsApp",
            "could you quit WhatsApp",
        ] {
            assert_eq!(check(said, &quit, &apps), Guard::Allow, "{said}");
        }
    }
}
