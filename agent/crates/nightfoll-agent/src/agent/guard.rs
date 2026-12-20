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
        if !verbs.contains(&w.as_str()) {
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
    if !has_verb(&ws, verbs) {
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
}
