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
use nf_screen::{
    resolve_in_context, NameCandidate as Candidate, NameContext, NameDecision as Decision,
    NameKind as Kind,
};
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
#[cfg(test)]
pub(crate) fn resolve(spoken: &str, running: &[String], apps: &AppIndex) -> Resolved {
    resolve_front(spoken, running, apps, None)
}

/// [`resolve`] knowing which app is in front: of two names that fit equally, the one in front.
pub(crate) fn resolve_front(
    spoken: &str,
    running: &[String],
    apps: &AppIndex,
    front: Option<&str>,
) -> Resolved {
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
        [] => by_name(spoken, running, front),
        [(_, a)] => Resolved::Use((*a).clone()),
        [(s0, a), (s1, b), ..] if s0 - s1 < CLOSE => Resolved::Ask((*a).clone(), (*b).clone()),
        [(_, a), ..] => Resolved::Use((*a).clone()),
    }
}

/// The shared name matcher over the running apps: initials, short forms, counters and sounds the
/// alias table does not know. The app in front breaks a tie.
fn by_name(spoken: &str, running: &[String], front: Option<&str>) -> Resolved {
    let cands: Vec<Candidate> = running
        .iter()
        .map(|r| {
            let mut c = Candidate::new(r.as_str(), Kind::App);
            c.frontmost = front.is_some_and(|f| sq(f) == sq(r));
            c
        })
        .collect();
    match resolve_in_context(spoken, &cands, &NameContext { want: Kind::App }) {
        Decision::Act(r) => Resolved::Use(running[r.index].clone()),
        Decision::Ask(rs) if rs.len() >= 2 => {
            Resolved::Ask(running[rs[0].index].clone(), running[rs[1].index].clone())
        }
        _ => Resolved::Keep,
    }
}

/// An installed or running app that the spoken name means though the index does not know it as
/// said: the shared matcher over every installed name, the running ones first in context.
fn app_by_name(spoken: &str, running: &[String], apps: &AppIndex) -> Option<String> {
    let mut names: Vec<String> = running.to_vec();
    for n in apps.installed_names() {
        if !names.iter().any(|r| sq(r) == sq(&n)) {
            names.push(n);
        }
    }
    let cands: Vec<Candidate> = names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let mut c = Candidate::new(n.as_str(), Kind::App);
            c.visible = i < running.len();
            c
        })
        .collect();
    match resolve_in_context(spoken, &cands, &NameContext { want: Kind::App }) {
        Decision::Act(r) => Some(names[r.index].clone()),
        _ => None,
    }
}

/// Whether any call has an app argument to resolve.
pub(crate) fn needs(calls: &[ToolCall]) -> bool {
    calls
        .iter()
        .any(|c| APP_TOOLS.contains(&c.name.as_str()) && c.arguments.get("app").is_some())
}

/// Whether `spoken` is an app: running, or one the alias table or the install list knows.
fn is_app(spoken: &str, running: &[String], apps: &AppIndex) -> bool {
    running.iter().any(|r| sq(r) == sq(spoken)) || apps.resolve(spoken, true).is_some()
}

/// Resolve the `app` argument of every app and window call. `Err` is the question to ask.
/// With `browser` (a browser is in front or running), a quit or close of a name that is no app at
/// all is a tab: "close the GitHub" means the tab titled GitHub, not an app named GitHub.
pub(crate) fn fix_calls(
    calls: &mut [ToolCall],
    running: &[String],
    apps: &AppIndex,
    browser: bool,
    front: Option<&str>,
) -> Result<usize, String> {
    let mut n = 0;
    for c in calls.iter_mut() {
        if !APP_TOOLS.contains(&c.name.as_str()) {
            continue;
        }
        let Some(spoken) = c.arguments.get("app").and_then(Value::as_str) else {
            continue;
        };
        let spoken = spoken.to_string();
        let spoken = spoken.as_str();
        if browser
            && matches!(c.name.as_str(), "app_quit" | "window_close")
            && !spoken.trim().is_empty()
            && !is_app(spoken, running, apps)
            && matches!(resolve_front(spoken, running, apps, front), Resolved::Keep)
        {
            *c = ToolCall::new("browser_tab_close", serde_json::json!({ "match": spoken }));
            n += 1;
            continue;
        }
        match resolve_front(spoken, running, apps, front) {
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

/// Endings that make a dotted word a web address.
const ENDINGS: &[&str] = &[
    "com", "org", "net", "io", "app", "dev", "ai", "in", "co", "garden", "me", "edu", "gov",
];

/// "ledgerly.app" said as it is written: an address, whatever its ending looks like.
pub(crate) fn is_address(spoken: &str) -> bool {
    !spoken.contains(char::is_whitespace)
        && spoken.rsplit_once('.').is_some_and(|(name, end)| {
            !name.is_empty() && ENDINGS.contains(&end.to_lowercase().as_str())
        })
}

/// Whether a call opens a web address or a site everyone knows: no row of a list is meant by it.
pub(crate) fn opens_a_site(calls: &[ToolCall]) -> bool {
    calls.iter().filter(|c| c.name == "app_open").any(|c| {
        c.arguments
            .get("app")
            .and_then(Value::as_str)
            .is_some_and(|a| is_address(a) || nf_fastpath::lookup_site(a, true).is_some())
    })
}

/// Whether a call opens a name that no installed or running app answers to. These calls would
/// fail with "not found" and cost a planner round; with a browser up they open the site instead.
pub(crate) fn opens_unknown(calls: &[ToolCall], apps: &AppIndex) -> bool {
    calls.iter().any(|c| unknown_open(c, &[], apps).is_some())
}

fn unknown_open<'a>(c: &'a ToolCall, running: &[String], apps: &AppIndex) -> Option<&'a str> {
    if c.name != "app_open" {
        return None;
    }
    let spoken = c.arguments.get("app").and_then(Value::as_str)?.trim();
    // A dotted address is an app only when an installed one is called by its stem.
    let known = if is_address(spoken) {
        let stem = spoken.rsplit_once('.').map_or("", |(n, _)| n);
        apps.installed_names()
            .iter()
            .chain(running)
            .any(|n| sq(n) == sq(spoken) || sq(n) == sq(stem))
    } else {
        is_app(spoken, running, apps)
    };
    (!spoken.is_empty() && !known).then_some(spoken)
}

/// A name no index entry knows, but that an installed or running app answers to by sound,
/// initials or a short form, opens that app. Runs before the site fallback.
pub(crate) fn fix_open_names(calls: &mut [ToolCall], running: &[String], apps: &AppIndex) -> usize {
    let mut n = 0;
    for c in calls.iter_mut() {
        let Some(spoken) = unknown_open(c, running, apps).map(str::to_string) else {
            continue;
        };
        if let Some(name) = app_by_name(&spoken, running, apps) {
            if let Some(o) = c.arguments.as_object_mut() {
                o.insert("app".into(), Value::String(name));
                n += 1;
            }
        }
    }
    n
}

/// A name that is no app, opened while a browser runs, is a site: open it in one step on its
/// own domain when one is known, else on a first-hit search. Never a made-up address.
pub(crate) fn open_as_sites(calls: &mut [ToolCall], running: &[String], apps: &AppIndex) -> usize {
    let browser = running.iter().any(|r| nf_core_types::is_browser(r));
    let mut n = 0;
    for c in calls.iter_mut() {
        let Some(spoken) = unknown_open(c, running, apps).map(str::to_string) else {
            continue;
        };
        // An address opens in the browser of the Mac also when none runs yet; a bare name does not.
        if !browser && !is_address(&spoken) {
            continue;
        }
        *c = site_call(&spoken, c.arguments.get("browser"));
        n += 1;
    }
    n
}

fn site_call(spoken: &str, browser: Option<&Value>) -> ToolCall {
    let site = nf_fastpath::lookup_site(spoken, true).map(|h| h.domain);
    let url = if is_address(spoken) {
        format!("https://{}", spoken.to_lowercase())
    } else {
        crate::machine_ctx::make_offer(&crate::machine_ctx::title_case(spoken), site.as_deref(), 0)
            .site_url
    };
    let mut args = serde_json::json!({ "url": url });
    if let (Some(b), Some(o)) = (browser, args.as_object_mut()) {
        o.insert("browser".into(), b.clone());
    }
    ToolCall::new("browser_open_url", args)
}

/// Schemes a page address may carry as is.
const PLAIN_SCHEMES: &[&str] = &["http", "https", "file", "mailto", "tel"];

/// A planner address of the form `<scheme>://<site name>` where the scheme is invented
/// (`comet://chatGPT`) and the rest is a site the lookup knows becomes that site's own address.
pub(crate) fn fix_schemes(calls: &mut [ToolCall]) -> usize {
    let mut n = 0;
    for c in calls.iter_mut().filter(|c| c.name == "browser_open_url") {
        let Some(url) = c.arguments.get("url").and_then(Value::as_str) else {
            continue;
        };
        let Some((scheme, rest)) = url.split_once("://") else {
            continue;
        };
        if PLAIN_SCHEMES.contains(&scheme.to_lowercase().as_str()) {
            continue;
        }
        let name = rest.trim_end_matches('/');
        if name.contains('.') || name.contains('/') {
            continue;
        }
        let Some(hit) = nf_fastpath::lookup_site(name, true) else {
            continue;
        };
        if let Some(o) = c.arguments.as_object_mut() {
            o.insert(
                "url".into(),
                Value::String(format!("https://{}", hit.domain)),
            );
            n += 1;
        }
    }
    n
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
    fn a_said_address_opens_as_a_site() {
        let mut calls = vec![ToolCall::new("app_open", json!({"app": "ledgerly.app"}))];
        assert!(opens_unknown(&calls, &idx()));
        assert!(opens_a_site(&calls));
        let r = running(&["Google Chrome", "Finder"]);
        assert_eq!(fix_open_names(&mut calls, &r, &idx()), 0);
        assert_eq!(open_as_sites(&mut calls, &r, &idx()), 1);
        assert_eq!(calls[0].arguments["url"], "https://ledgerly.app");
        // No browser runs yet: the address is one all the same, a bare name is not.
        let r = running(&["Finder"]);
        let mut calls = vec![ToolCall::new("app_open", json!({"app": "ledgerly.app"}))];
        assert_eq!(open_as_sites(&mut calls, &r, &idx()), 1);
        let mut calls = vec![ToolCall::new("app_open", json!({"app": "Ledgerly"}))];
        assert_eq!(open_as_sites(&mut calls, &r, &idx()), 0);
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
    fn closing_a_name_that_is_no_app_closes_the_tab_when_a_browser_is_there() {
        let r = running(&["Comet", "Terminal"]);
        for (said, tool) in [
            ("GitHub", "app_quit"),
            ("YouTube", "app_quit"),
            ("Stack Overflow", "window_close"),
        ] {
            let mut calls = vec![ToolCall::new(tool, json!({"app": said}))];
            assert_eq!(
                fix_calls(&mut calls, &r, &idx(), true, None),
                Ok(1),
                "{said}"
            );
            assert_eq!(calls[0].name, "browser_tab_close");
            assert_eq!(calls[0].arguments["match"], said);
        }
        // a running app, an installed app, or no browser: the call stays
        for (said, browser) in [("Terminal", true), ("WhatsApp", true), ("GitHub", false)] {
            let mut calls = vec![ToolCall::new("app_quit", json!({"app": said}))];
            fix_calls(&mut calls, &r, &idx(), browser, None).unwrap();
            assert_eq!(calls[0].name, "app_quit", "{said}");
        }
    }

    #[test]
    fn fix_calls_rewrites_app_and_window_tools_only() {
        let r = running(&["Code"]);
        let mut calls = vec![
            ToolCall::new("window_minimize", json!({"app": "VS Xcode"})),
            ToolCall::new("app_open", json!({"app": "VS Xcode"})),
            ToolCall::new("window_maximize", json!({})),
        ];
        assert_eq!(fix_calls(&mut calls, &r, &idx(), false, None), Ok(1));
        assert_eq!(calls[0].arguments["app"], "Code");
        assert_eq!(calls[1].arguments["app"], "VS Xcode");
    }

    #[test]
    fn a_name_that_is_no_app_opens_as_a_site_when_a_browser_runs() {
        let r = running(&["Comet", "Terminal"]);
        for (said, want) in [
            ("Reddit", "https://reddit.com"),
            ("kaggle", "https://kaggle.com"),
            ("Hacker News", ""),
        ] {
            let mut calls = vec![ToolCall::new("app_open", json!({"app": said}))];
            assert!(opens_unknown(&calls, &idx()), "{said}");
            assert_eq!(open_as_sites(&mut calls, &r, &idx()), 1, "{said}");
            assert_eq!(calls[0].name, "browser_open_url", "{said}");
            let url = calls[0].arguments["url"].as_str().unwrap();
            if want.is_empty() {
                assert!(url.starts_with("https://duckduckgo.com/?q="), "{url}");
            } else {
                assert_eq!(url, want, "{said}");
            }
        }
        // installed and running apps stay app opens
        for said in ["WhatsApp", "Terminal", "Visual Studio Code"] {
            let mut calls = vec![ToolCall::new("app_open", json!({"app": said}))];
            assert_eq!(open_as_sites(&mut calls, &r, &idx()), 0, "{said}");
            assert_eq!(calls[0].name, "app_open");
        }
    }

    #[test]
    fn an_invented_scheme_becomes_the_sites_own_address() {
        let mut calls = vec![
            ToolCall::new("browser_open_url", json!({"url": "comet://chatGPT"})),
            ToolCall::new("browser_open_url", json!({"url": "https://example.org/a"})),
            ToolCall::new("browser_open_url", json!({"url": "arc://youtube"})),
        ];
        assert_eq!(fix_schemes(&mut calls), 2);
        assert_eq!(calls[0].arguments["url"], "https://chatgpt.com");
        assert_eq!(calls[1].arguments["url"], "https://example.org/a");
        assert_eq!(calls[2].arguments["url"], "https://youtube.com");
    }

    #[test]
    fn the_shared_matcher_finds_running_and_installed_apps_by_initials_and_short_forms() {
        let apps = AppIndex::new(["Microsoft Excel", "Adobe Premiere Pro", "Notes", "Comet"]);
        let r = running(&["Microsoft Excel", "Notes", "Comet"]);
        // a window call on a name the alias table does not know
        let mut calls = vec![ToolCall::new("window_minimize", json!({"app": "ms excel"}))];
        assert_eq!(fix_calls(&mut calls, &r, &apps, false, None), Ok(1));
        assert_eq!(calls[0].arguments["app"], "Microsoft Excel");
        // an open of an installed app that is not running
        let mut calls = vec![ToolCall::new("app_open", json!({"app": "adobe pp"}))];
        assert_eq!(fix_open_names(&mut calls, &r, &apps), 1);
        assert_eq!(calls[0].arguments["app"], "Adobe Premiere Pro");
        // nothing like it anywhere: stays, and becomes a site when a browser runs
        let mut calls = vec![ToolCall::new("app_open", json!({"app": "Hacker News"}))];
        assert_eq!(fix_open_names(&mut calls, &r, &apps), 0);
        assert_eq!(open_as_sites(&mut calls, &r, &apps), 1);
    }

    #[test]
    fn the_app_in_front_separates_two_windows_of_one_name() {
        let r = running(&["Pages Draft", "Pages Notes"]);
        let apps = AppIndex::new(["Pages"]);
        let none = resolve_front("pages", &r, &apps, None);
        let front = resolve_front("pages", &r, &apps, Some("Pages Notes"));
        assert!(matches!(none, Resolved::Ask(..)), "{none:?}");
        assert_eq!(front, Resolved::Use("Pages Notes".into()));
    }
}
