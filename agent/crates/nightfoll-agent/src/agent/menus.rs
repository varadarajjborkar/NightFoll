//! The menu bar of the app in front as a place to look. "Show the sidebar", "make me a copy of
//! this document", "back to the normal size" name no control on the screen; the app lists them in
//! its menus (View > Show Sidebar, File > Duplicate, View > Actual Size). The titles are read
//! without opening anything.

use super::*;

/// How long a read of the menus holds. Titles change with the state ("Show", "Hide Sidebar").
const TTL: Duration = Duration::from_secs(20);
/// Menus that hold pages, windows or system things, not commands of the app.
const SKIPPED: &[&str] = &[
    "apple",
    "history",
    "bookmarks",
    "window",
    "help",
    "services",
    "tab",
];
/// Commands other routes do better, and words that name no command.
const PLAIN: &[&str] = &[
    "open", "close", "quit", "copy", "paste", "cut", "find", "search", "select", "minimize", "all",
    "about", "the", "this", "that", "it", "my", "me", "a", "an", "as", "in", "on", "to", "of",
    "for", "and", "so", "can", "could", "you", "please", "i", "is", "with", "from", "again", "uh",
    "um", "okay", "ok", "now", "just", "file", "window", "want", "need", "app", "menu", "up",
    "too", "much", "make",
];
/// What people say for a command, and the word on its menu item.
const MEANS: &[(&str, &str)] = &[
    ("copy", "duplicate"),
    ("normal", "actual"),
    ("original", "actual"),
    ("regular", "actual"),
    ("bigger", "in"),
    ("larger", "in"),
    ("smaller", "out"),
    ("pdf", "export"),
    ("preferences", "settings"),
];

/// The menus of one app, as paths from the menu bar down.
#[derive(Default)]
pub(super) struct Menus {
    app: String,
    at: Option<Instant>,
    paths: Vec<Vec<String>>,
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// The items a request may mean, best first: those that share a telling word with it, or a word
/// people use for it.
pub(super) fn fitting<'a>(
    said: &str,
    paths: &'a [Vec<String>],
    most: usize,
) -> Vec<&'a Vec<String>> {
    let said = words(said);
    let mut hits: Vec<(usize, &Vec<String>)> = paths
        .iter()
        .filter_map(|p| {
            let leaf = words(p.last()?);
            let n = said
                .iter()
                .filter(|w| {
                    let own = !PLAIN.contains(&w.as_str()) && leaf.contains(w);
                    let meant = MEANS.iter().any(|(s, m)| {
                        s == w
                            && leaf.iter().any(|l| l == m)
                            && (*m != "in" && *m != "out" || leaf.iter().any(|l| l == "zoom"))
                    });
                    own || meant
                })
                .count();
            (n > 0).then_some((n, p))
        })
        .collect();
    hits.sort_by_key(|(n, p)| (std::cmp::Reverse(*n), p.last().map_or(0, String::len)));
    hits.into_iter().take(most).map(|(_, p)| p).collect()
}

/// The one item whose whole title was said, and nothing else: "save it", "show the sidebar".
fn exact<'a>(said: &str, paths: &'a [Vec<String>]) -> Option<&'a Vec<String>> {
    const LOOSE: &[&str] = &[
        "the", "this", "that", "it", "my", "me", "a", "an", "please", "can", "could", "you", "uh",
        "um", "okay", "ok", "now", "just", "so", "and", "yeah", "document",
    ];
    let core: Vec<String> = words(said)
        .into_iter()
        .filter(|w| !LOOSE.contains(&w.as_str()))
        .collect();
    if core.is_empty() || (core.len() == 1 && PLAIN.contains(&core[0].as_str())) {
        return None;
    }
    let mut hits = paths.iter().filter(|p| {
        p.last().is_some_and(|l| {
            words(l)
                .into_iter()
                .filter(|w| !LOOSE.contains(&w.as_str()))
                .eq(core.iter().cloned())
        })
    });
    let one = hits.next()?;
    hits.next().is_none().then_some(one)
}

impl Agent {
    /// The commands in the menus of the app in front, or nothing for a browser, whose menus hold
    /// what the browser tools already do.
    pub(super) async fn app_menus(&self, cancel: &CancelToken) -> Vec<Vec<String>> {
        if self.platform != Platform::MacOs || !self.finish_requests {
            return Vec::new();
        }
        // Read now: the first request of a session, or one after a switch, knows no front app yet.
        let app = self
            .refresh_front(cancel)
            .await
            .or_else(|| self.context_snapshot().frontmost_app)
            .unwrap_or_default();
        if app.is_empty() || nf_chains::observe::is_browser(&app) {
            return Vec::new();
        }
        {
            let g = self.menus.lock().unwrap_or_else(|e| e.into_inner());
            if g.app == app && g.at.is_some_and(|t| t.elapsed() < TTL) {
                return g.paths.clone();
            }
        }
        let read = |path: Vec<String>| async move {
            let args = if path.is_empty() {
                json!({})
            } else {
                json!({ "path": path })
            };
            let o = self
                .mcp
                .call_tool("menu_list", args, Self::call_opts(cancel, 800))
                .await
                .ok()?;
            o.ok.then(|| {
                let can: Option<Vec<&str>> = o
                    .data
                    .get("enabled")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).collect());
                o.data
                    .get("items")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter(|t| can.as_ref().is_none_or(|c| c.contains(t)))
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
        };
        let mut paths = Vec::new();
        for top in read(Vec::new()).await.unwrap_or_default() {
            let low = top.to_lowercase();
            if SKIPPED.contains(&low.as_str()) || low == app.to_lowercase() || cancel.is_cancelled()
            {
                continue;
            }
            for item in read(vec![top.clone()]).await.unwrap_or_default() {
                let item = item.trim_end_matches(['\u{2026}', '.']).trim().to_string();
                if !item.is_empty() && paths.len() < 120 {
                    paths.push(vec![top.clone(), item]);
                }
            }
        }
        let mut g = self.menus.lock().unwrap_or_else(|e| e.into_inner());
        *g = Menus {
            app,
            at: Some(Instant::now()),
            paths: paths.clone(),
        };
        paths
    }

    /// Something ran: "Show Sidebar" may now read "Hide Sidebar".
    pub(super) fn menus_changed(&self) {
        self.menus.lock().unwrap_or_else(|e| e.into_inner()).at = None;
    }

    /// "Save it", "show the sidebar" where the app has exactly that command.
    pub(super) async fn menu_command(
        &self,
        tr: &Transcript,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Vec<ToolCall>> {
        if words(&tr.text).len() > 9 || !nf_chains::gate::has_request(&tr.text) {
            return None;
        }
        let paths = self.app_menus(cancel).await;
        let p = exact(&tr.text, &paths)?;
        rep.rules.push("menu_command".into());
        Some(vec![ToolCall::new("menu_select", json!({ "path": p }))])
    }

    /// A thing described for the pointing model that is a command of the app's menus.
    pub(super) async fn menus_for_refs(
        &self,
        calls: &mut [ToolCall],
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) {
        let paths = self.app_menus(cancel).await;
        for c in calls.iter_mut().filter(|c| c.name == "ui_click") {
            let Some(d) = c
                .arguments
                .get("ref")
                .and_then(Value::as_str)
                .and_then(|r| r.strip_prefix("screen:"))
            else {
                continue;
            };
            let d: Vec<String> = words(d)
                .into_iter()
                .filter(|w| {
                    !["button", "link", "icon", "option", "control", "toggle"].contains(&w.as_str())
                })
                .collect();
            if let Some(p) = exact(&d.join(" "), &paths) {
                rep.rules.push("menu_command".into());
                *c = ToolCall::new("menu_select", json!({ "path": p }));
            }
        }
    }

    /// The line the planner reads when the menus hold something that fits the request.
    pub(super) async fn menu_line(&self, said: &str, cancel: &CancelToken) -> Option<String> {
        let paths = self.app_menus(cancel).await;
        let fit = fitting(said, &paths, 5);
        (!fit.is_empty()).then(|| {
            let items: Vec<String> = fit.iter().map(|p| p.join(" > ")).collect();
            format!(
                "commands in the app's menus that may fit (menu_select): {}",
                items.join("; ")
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> Vec<Vec<String>> {
        [
            "File>Save",
            "File>Duplicate",
            "File>Export as PDF",
            "View>Zoom In",
            "View>Actual Size",
            "View>Show Sidebar",
            "View>Show Word Count",
        ]
        .iter()
        .map(|p| p.split('>').map(str::to_string).collect())
        .collect()
    }

    #[test]
    fn a_command_is_found_by_its_title_or_by_what_people_say() {
        let p = paths();
        let top = |s: &str| fitting(s, &p, 1).first().map(|x| x[1].clone());
        assert_eq!(
            top("make me a copy of this document").as_deref(),
            Some("Duplicate")
        );
        assert_eq!(
            top("Go back to the normal size").as_deref(),
            Some("Actual Size")
        );
        assert_eq!(
            top("Turn on the word count, I need to stay under two thousand").as_deref(),
            Some("Show Word Count")
        );
        assert_eq!(top("open the invoice"), None);
    }

    #[test]
    fn only_a_whole_title_runs_at_once() {
        let p = paths();
        assert_eq!(exact("Save it.", &p).unwrap()[1], "Save");
        assert_eq!(exact("Show the sidebar.", &p).unwrap()[1], "Show Sidebar");
        assert!(exact("Save it as draft two", &p).is_none());
        assert!(exact("Turn on the word count", &p).is_none());
    }
}
