//! Tab names the user said, matched to the tabs that are open.
//!
//! A spoken tab name ("chat GPT", "new tab", "the GitHub") differs from the tab title by
//! spacing, case, sound and the decoration Comet and others append (" - Memory usage - 231 MB").
//! Before a tab call that names its tab runs, the name is resolved here against the open tabs
//! with the shared name matcher of `nf-screen`: one clear match becomes that tab's index; two
//! close matches are a question; a name nothing matches lists the closest tabs and asks. A tab
//! that closes (or switches) is never "the first one" or "the current one" because the name did
//! not match: the executor only ever sees an index this module verified.

use nf_context::TabEntry;
use nf_core_types::ToolCall;
use nf_screen::{resolve_name, NameResolution};
use serde_json::{json, Value};

/// Whether `call` is a tab call that names its tab and has no index yet.
pub(crate) fn names_a_tab(call: &ToolCall) -> bool {
    matches!(
        call.name.as_str(),
        "browser_tab_close" | "browser_tab_switch"
    ) && call.arguments.get("index").is_none()
        && call
            .arguments
            .get("match")
            .and_then(Value::as_str)
            .is_some_and(|m| !m.trim().is_empty())
}

/// Whether any call needs its tab name resolved.
pub(crate) fn needs(calls: &[ToolCall]) -> bool {
    calls.iter().any(names_a_tab)
}

/// The browser a call names, if any.
pub(crate) fn browser_of(call: &ToolCall) -> Option<&str> {
    call.arguments
        .get("browser")
        .and_then(Value::as_str)
        .filter(|b| !b.trim().is_empty())
}

/// The text a tab is matched by: its title and its host, so "reddit" finds a tab whose title is
/// the thread and whose address is reddit.com.
pub(crate) fn label(t: &TabEntry) -> String {
    let title = nf_screen::strip_decoration(&t.title);
    let host = t
        .url
        .split("//")
        .nth(1)
        .unwrap_or("")
        .split('/')
        .next()
        .unwrap_or("")
        .trim_start_matches("www.");
    if host.is_empty() {
        title
    } else {
        format!("{title} - {host}")
    }
}

fn names(tabs: &[TabEntry], ix: &[usize]) -> String {
    let t: Vec<String> = ix
        .iter()
        .map(|&i| format!("\"{}\"", nf_screen::strip_decoration(&tabs[i].title)))
        .collect();
    match t.as_slice() {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} or {b}"),
        [init @ .., last] => format!("{} or {last}", init.join(", ")),
    }
}

/// What to say when the spoken name fits no tab, or two.
pub(crate) fn question(
    spoken: &str,
    verb: &str,
    res: &NameResolution,
    tabs: &[TabEntry],
) -> String {
    match res {
        NameResolution::One(_) => String::new(),
        NameResolution::Several(ix) => {
            format!("Which tab do you mean: {}?", names(tabs, ix))
        }
        NameResolution::Closest(ix) if ix.is_empty() => {
            format!("No open tab is named \"{spoken}\", so I did not {verb} any. Which tab do you mean?")
        }
        NameResolution::Closest(ix) => format!(
            "No open tab is named \"{spoken}\". Did you mean {}? I did not {verb} anything.",
            names(tabs, ix)
        ),
    }
}

/// Resolve the tab name of one call against `tabs`. `Ok(true)`: the call now holds the tab's
/// index. `Err` is the question to ask; the call is left as it was.
pub(crate) fn resolve_call(call: &mut ToolCall, tabs: &[TabEntry]) -> Result<bool, String> {
    if !names_a_tab(call) || tabs.is_empty() {
        return Ok(false);
    }
    let spoken = call.arguments["match"].as_str().unwrap_or("").to_string();
    let labels: Vec<String> = tabs.iter().map(label).collect();
    let res = resolve_name(&spoken, &labels);
    match res {
        NameResolution::One(i) => {
            if let Some(o) = call.arguments.as_object_mut() {
                o.remove("match");
                o.insert("index".into(), json!(tabs[i].index));
            }
            Ok(true)
        }
        _ => {
            let verb = if call.name == "browser_tab_close" {
                "close"
            } else {
                "switch to"
            };
            Err(question(&spoken, verb, &res, tabs))
        }
    }
}

/// Close several tabs by index from the right: closing one shifts the tabs after it.
pub(crate) fn order_closes(calls: &mut [ToolCall]) {
    let at: Vec<usize> = calls
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            c.name == "browser_tab_close"
                && c.arguments
                    .get("index")
                    .and_then(Value::as_i64)
                    .is_some_and(|i| i > 0)
        })
        .map(|(i, _)| i)
        .collect();
    if at.len() < 2 {
        return;
    }
    let mut args: Vec<Value> = at.iter().map(|&i| calls[i].arguments.clone()).collect();
    args.sort_by_key(|a| std::cmp::Reverse(a["index"].as_i64().unwrap_or(0)));
    for (&i, a) in at.iter().zip(args) {
        calls[i].arguments = a;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(index: u32, title: &str, url: &str) -> TabEntry {
        TabEntry {
            index,
            title: title.into(),
            url: url.into(),
            active: false,
        }
    }

    fn comet() -> Vec<TabEntry> {
        vec![
            tab(
                1,
                "YouTube Music - Memory usage - 280 MB",
                "https://music.youtube.com/",
            ),
            tab(2, "ChatGPT - Memory usage - 190 MB", "https://chatgpt.com/"),
            tab(
                3,
                "Reddit - The heart of the internet - Memory usage - 120 MB",
                "https://www.reddit.com/",
            ),
            tab(
                4,
                "Kaggle: The World's AI Proving Ground - Memory usage - 231 MB",
                "https://www.kaggle.com/",
            ),
        ]
    }

    fn close(m: &str) -> ToolCall {
        ToolCall::new("browser_tab_close", json!({"match": m}))
    }

    #[test]
    fn spoken_variants_resolve_to_the_one_tab_by_index() {
        for said in ["chat GPT", "Chat GPT", "chatgpt", "CHAT gpt"] {
            let mut c = close(said);
            let r = resolve_call(&mut c, &comet());
            assert_eq!(r, Ok(true), "{said}");
            assert_eq!(c.arguments["index"], 2, "{said}");
            assert!(c.arguments.get("match").is_none());
        }
        let mut c = ToolCall::new(
            "browser_tab_switch",
            json!({"browser": "Comet", "match": "reddit"}),
        );
        assert_eq!(resolve_call(&mut c, &comet()), Ok(true));
        assert_eq!(c.arguments["index"], 3);
        assert_eq!(c.arguments["browser"], "Comet");
        // Another app's tab strip: Safari titles carry no decoration.
        let safari = vec![
            tab(1, "Inbox (3) - Gmail", "https://mail.google.com/"),
            tab(2, "Docs", "https://docs.google.com/"),
        ];
        let mut c = close("gmail");
        assert_eq!(resolve_call(&mut c, &safari), Ok(true));
        assert_eq!(c.arguments["index"], 1);
    }

    #[test]
    fn a_name_no_tab_has_never_closes_another_tab() {
        let mut c = close("new tab");
        let q = resolve_call(&mut c, &comet()).unwrap_err();
        assert!(
            q.contains("No open tab") && q.contains("did not close"),
            "{q}"
        );
        assert_eq!(c.arguments["match"], "new tab");
        assert!(c.arguments.get("index").is_none());
        // A near miss lists the closest tabs by name.
        let mut c = close("music player");
        let q = resolve_call(&mut c, &comet()).unwrap_err();
        assert!(q.contains("YouTube Music"), "{q}");
    }

    #[test]
    fn two_close_tabs_are_a_question() {
        let mut tabs = comet();
        tabs.push(tab(
            5,
            "Kaggle: Notebooks - Memory usage - 90 MB",
            "https://www.kaggle.com/code",
        ));
        let mut c = close("kaggle");
        let q = resolve_call(&mut c, &tabs).unwrap_err();
        assert!(q.starts_with("Which tab do you mean"), "{q}");
        assert!(q.contains("Notebooks") && q.contains("World's AI"), "{q}");
    }

    #[test]
    fn calls_without_a_name_or_with_an_index_are_left_alone() {
        let mut a = ToolCall::new("browser_tab_close", json!({}));
        assert_eq!(resolve_call(&mut a, &comet()), Ok(false));
        let mut b = ToolCall::new("browser_tab_close", json!({"index": 2}));
        assert_eq!(resolve_call(&mut b, &comet()), Ok(false));
        // An unreadable strip: nothing to verify against, the call is unchanged.
        let mut c = close("chat gpt");
        assert_eq!(resolve_call(&mut c, &[]), Ok(false));
        assert!(!needs(&[a, b]));
    }

    #[test]
    fn several_closes_run_from_the_right() {
        let mut calls = vec![
            ToolCall::new("browser_tab_close", json!({"index": 2})),
            ToolCall::new("app_open", json!({"app": "Notes"})),
            ToolCall::new("browser_tab_close", json!({"index": 4})),
        ];
        order_closes(&mut calls);
        assert_eq!(calls[0].arguments["index"], 4);
        assert_eq!(calls[2].arguments["index"], 2);
        assert_eq!(calls[1].name, "app_open");
    }
}
