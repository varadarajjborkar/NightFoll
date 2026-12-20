//! App names the user said, matched to the apps that are running.
//!
//! Speech turns "VS Code" into "VS Xcode" and the executor's own matcher then fails with "no
//! running application matches" (demo v3). Before an app or window call runs, its `app` argument
//! is resolved here against the running apps first, with the alias table and the sound-alike
//! matcher of `nf-fuzzy`. A clear winner replaces the argument; two close candidates are a
//! question; no match leaves the call as it is.

use nf_core_types::ToolCall;
use nf_fastpath::AppIndex;
use nf_fuzzy::{score_phrase, Phrase};
use serde_json::Value;

/// Tools whose `app` argument names an application.
const APP_TOOLS: &[&str] = &[
    "app_quit",
    "app_focus",
    "app_hide",
    "window_list",
    "window_focus",
    "window_close",
    "window_minimize",
    "window_maximize",
];

/// Two candidates this close are a question.
const CLOSE: u32 = 6;

/// A score below this is no match.
const MIN: u32 = 70;

/// What to do with one spoken name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Resolved {
    /// The name is already a running app, or nothing matches: leave the call alone.
    Keep,
    /// Use this running app's name.
    Use(String),
    /// Two apps fit about equally.
    Ask(String, String),
}

fn sq(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Resolve `spoken` against the names of running apps.
pub(crate) fn resolve(spoken: &str, running: &[String], apps: &AppIndex) -> Resolved {
    let spoken = spoken.trim();
    if spoken.is_empty() || running.iter().any(|r| sq(r) == sq(spoken)) {
        return Resolved::Keep;
    }
    let sp = Phrase::new(spoken);
    // The canonical name the alias table gives the spoken words, if any.
    let canon = apps.resolve(spoken, true).map(|h| h.name);
    let mut scored: Vec<(u32, &String)> = running
        .iter()
        .filter_map(|r| {
            let names = apps.names_for(r);
            let mut best = names
                .iter()
                .filter_map(|n| score_phrase(&sp, &Phrase::new(n)))
                .max();
            if let Some(c) = &canon {
                if names.iter().any(|n| sq(n) == sq(c)) {
                    best = best.max(Some(90));
                }
            }
            best.filter(|s| *s >= MIN).map(|s| (s, r))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    match scored.as_slice() {
        [] => Resolved::Keep,
        [(_, a)] => Resolved::Use((*a).clone()),
        [(s0, a), (s1, b), ..] if s0 - s1 < CLOSE => Resolved::Ask((*a).clone(), (*b).clone()),
        [(_, a), ..] => Resolved::Use((*a).clone()),
    }
}

/// Whether any call has an app argument to resolve.
pub(crate) fn needs(calls: &[ToolCall]) -> bool {
    calls
        .iter()
        .any(|c| APP_TOOLS.contains(&c.name.as_str()) && c.arguments.get("app").is_some())
}

/// Resolve the `app` argument of every app and window call. `Err` is the question to ask.
pub(crate) fn fix_calls(
    calls: &mut [ToolCall],
    running: &[String],
    apps: &AppIndex,
) -> Result<usize, String> {
    let mut n = 0;
    for c in calls.iter_mut() {
        if !APP_TOOLS.contains(&c.name.as_str()) {
            continue;
        }
        let Some(spoken) = c.arguments.get("app").and_then(Value::as_str) else {
            continue;
        };
        match resolve(spoken, running, apps) {
            Resolved::Keep => {}
            Resolved::Use(name) => {
                if let Some(o) = c.arguments.as_object_mut() {
                    o.insert("app".into(), Value::String(name));
                    n += 1;
                }
            }
            Resolved::Ask(a, b) => return Err(format!("Do you mean {a} or {b}?")),
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn idx() -> AppIndex {
        AppIndex::new([
            "Visual Studio Code",
            "Xcode",
            "WhatsApp",
            "Terminal",
            "Comet",
        ])
    }

    fn running(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn sound_alikes_of_vs_code_find_the_running_editor() {
        let r = running(&["Code", "Terminal", "Finder"]);
        for said in [
            "VS Xcode",
            "VS Code",
            "vscode",
            "Visual Studio Code",
            "V S Code",
            "visual studio",
            "Code",
        ] {
            let got = resolve(said, &r, &idx());
            assert!(
                matches!(got, Resolved::Keep | Resolved::Use(_)),
                "{said}: {got:?}"
            );
            if let Resolved::Use(n) = got {
                assert_eq!(n, "Code", "{said}");
            } else {
                assert_eq!(said, "Code");
            }
        }
    }

    #[test]
    fn a_name_that_is_running_is_left_alone_and_unknown_names_too() {
        let r = running(&["Code", "Terminal"]);
        assert_eq!(resolve("terminal", &r, &idx()), Resolved::Keep);
        assert_eq!(resolve("Zaptalk", &r, &idx()), Resolved::Keep);
        assert_eq!(resolve("", &r, &idx()), Resolved::Keep);
    }

    #[test]
    fn running_apps_win_and_two_close_ones_are_a_question() {
        // Code and Xcode both run: "VS Xcode" is still the editor, "Xcode" the IDE.
        let r = running(&["Code", "Xcode"]);
        assert_eq!(
            resolve("VS Xcode", &r, &idx()),
            Resolved::Use("Code".into())
        );
        assert_eq!(resolve("Xcode", &r, &idx()), Resolved::Keep);
        // Two apps with the same sound.
        let r = running(&["Slack Helper", "Slack Helpar"]);
        let got = resolve("Slack Helpr", &r, &AppIndex::new(["Slack"]));
        assert!(matches!(got, Resolved::Ask(..)), "{got:?}");
    }

    #[test]
    fn fix_calls_rewrites_app_and_window_tools_only() {
        let r = running(&["Code"]);
        let mut calls = vec![
            ToolCall::new("window_minimize", json!({"app": "VS Xcode"})),
            ToolCall::new("app_open", json!({"app": "VS Xcode"})),
            ToolCall::new("window_maximize", json!({})),
        ];
        assert_eq!(fix_calls(&mut calls, &r, &idx()), Ok(1));
        assert_eq!(calls[0].arguments["app"], "Code");
        assert_eq!(calls[1].arguments["app"], "VS Xcode");
    }
}
