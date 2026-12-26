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
    /// The ones that are greyed out.
    grey: Vec<Vec<String>>,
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

/// The one command of the menus with exactly the title of a control: the same act by another way.
/// A control that takes something away or sends it has to be pressed itself or not at all.
fn same_as<'a>(label: &str, paths: &'a [Vec<String>]) -> Option<&'a Vec<String>> {
    let title = |t: &str| {
        t.trim()
            .trim_end_matches(['\u{2026}', '.'])
            .trim()
            .to_lowercase()
    };
    let label = title(label);
    if label.is_empty() || nf_screen::is_risky(&label) {
        return None;
    }
    let mut hits = paths
        .iter()
        .filter(|p| p.last().is_some_and(|l| title(l) == label));
    let one = hits.next()?;
    hits.next().is_none().then_some(one)
}

/// "Hide the sidebar" where the menu, last read before it was shown, still says "Show Sidebar": the
/// command with its title turned round. The executor reads the title again from the open menu.
fn turned(said: &str, paths: &[Vec<String>]) -> Option<Vec<String>> {
    let w = words(said);
    let (from, to) = [("Show", "Hide"), ("Hide", "Show")]
        .into_iter()
        .find(|(_, to)| w.iter().any(|x| x == &to.to_lowercase()))?;
    let other: Vec<Vec<String>> = paths
        .iter()
        .filter_map(|p| {
            let leaf = p.last()?.strip_prefix(from)?;
            let mut p = p.clone();
            *p.last_mut()? = format!("{to}{leaf}");
            Some(p)
        })
        .collect();
    exact(said, &other).cloned()
}

/// "Make a new document", "start a new note": the one command of the menus that makes it.
fn new_one<'a>(said: &str, paths: &'a [Vec<String>]) -> Option<&'a Vec<String>> {
    const ASKS: &[&str] = &[
        "make", "create", "start", "open", "give", "add", "me", "a", "an", "the", "please", "can",
        "could", "would", "you", "uh", "um", "okay", "ok", "now", "just", "so", "and", "yeah", "i",
        "want", "need", "to", "for", "blank", "empty", "another", "here", "one",
    ];
    let w = words(said);
    let made = w.iter().any(|x| {
        matches!(
            x.as_str(),
            "make" | "create" | "start" | "open" | "give" | "add" | "want" | "need"
        )
    });
    let what: Vec<&str> = w
        .iter()
        .map(String::as_str)
        .filter(|x| !ASKS.contains(x))
        .collect();
    let thing = match what.as_slice() {
        ["new", thing @ ..] if made && thing.len() <= 2 => thing,
        _ => return None,
    };
    let only = |want: &[&str]| {
        let mut hits = paths
            .iter()
            .filter(|p| p.last().is_some_and(|l| words(l) == want));
        hits.next().filter(|_| hits.next().is_none())
    };
    let named: Vec<&str> = std::iter::once("new")
        .chain(thing.iter().copied())
        .collect();
    let plain = matches!(thing, [] | ["document" | "doc" | "file" | "page"]);
    only(&named).or_else(|| {
        plain
            .then(|| only(&["new"]).or_else(|| only(&["new", "document"])))
            .flatten()
    })
}

/// "Go to the applications folder", "click on the desktop folder": the place as the Go menu of the
/// file manager lists it, also when its side bar is hidden.
fn folder<'a>(said: &str, paths: &'a [Vec<String>]) -> Option<&'a Vec<String>> {
    const ASKS: &[&str] = &[
        "go", "to", "open", "show", "click", "select", "switch", "take", "me", "on", "the", "my",
        "a", "please", "can", "could", "would", "you", "uh", "um", "okay", "ok", "now", "just",
        "so", "and", "yeah", "up", "i", "want", "in", "into",
    ];
    let w = words(said);
    if !w.iter().any(|x| x == "folder") {
        return None;
    }
    let what: Vec<String> = w
        .into_iter()
        .filter(|x| x != "folder" && !ASKS.contains(&x.as_str()))
        .collect();
    let mut hits = paths.iter().filter(|p| {
        p.first().is_some_and(|m| m.eq_ignore_ascii_case("go"))
            && p.last().is_some_and(|l| words(l) == what)
    });
    hits.next().filter(|_| !what.is_empty())
}

/// The rule that answers for a command that cannot be chosen now.
pub(super) const GREYED: &str = "menu_greyed_out";

/// Whether this step chose a menu command and found it greyed out.
pub(super) fn was_grey(s: &PriorStep) -> bool {
    s.call.name == "menu_select"
        && !s.outcome.ok
        && s.outcome
            .error
            .as_ref()
            .is_some_and(|e| e.message.contains("is greyed out"))
}

/// The selected line of a list that still bears the name it was made with: "New Note | No
/// additional text".
fn is_the_new_one(title: &str, e: &nf_screen::Element) -> bool {
    let (t, l) = (words(title), words(&e.label));
    e.selected && matches!(e.role.as_str(), "Row" | "Cell") && l.starts_with(&t)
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
                    .map(|t| (t.to_string(), can.as_ref().is_none_or(|c| c.contains(&t))))
                    .collect::<Vec<_>>()
            })
        };
        let mut paths = Vec::new();
        let mut grey = Vec::new();
        for (top, _) in read(Vec::new()).await.unwrap_or_default() {
            let low = top.to_lowercase();
            if SKIPPED.contains(&low.as_str()) || low == app.to_lowercase() || cancel.is_cancelled()
            {
                continue;
            }
            for (item, can) in read(vec![top.clone()]).await.unwrap_or_default() {
                let item = item.trim_end_matches(['\u{2026}', '.']).trim().to_string();
                let list = if can { &mut paths } else { &mut grey };
                if !item.is_empty() && list.len() < 120 {
                    list.push(vec![top.clone(), item]);
                }
            }
        }
        let mut g = self.menus.lock().unwrap_or_else(|e| e.into_inner());
        *g = Menus {
            app,
            // An app that is still starting has no menus yet: they are read again next time.
            at: (paths.len() > 5).then(Instant::now),
            paths: paths.clone(),
            grey,
        };
        paths
    }

    /// Take the command of the menu when a control can not be pressed. Off until it is measured.
    pub fn set_by_the_menu(&mut self, on: bool) {
        self.by_the_menu = on;
    }

    /// A press that did not go through (covered, too small, off the screen), as the command of the
    /// same name in the menus of the app. macOS runs it without the pointer, as its key would.
    pub(super) async fn same_by_the_menu(
        &self,
        steps: &[PriorStep],
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<ToolCall> {
        let last = steps.last()?;
        if !self.by_the_menu || last.call.name != "ui_click" || last.outcome.is_uncertain() {
            return None;
        }
        let plain = last
            .call
            .arguments
            .as_object()
            .is_some_and(|a| a.keys().all(|k| k == "ref"));
        let label = rep
            .calls
            .last()
            .filter(|c| c.ok == Some(false))?
            .on
            .clone()?;
        if !plain {
            return None;
        }
        let paths = self.app_menus(cancel).await;
        let path = same_as(&label, &paths)?;
        rep.rules.push("by_the_menu".into());
        Some(ToolCall::new("menu_select", json!({ "path": path })))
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
        // "Send this" with a message box in view is the button beside it. The command of the menu
        // may be there and do nothing.
        let sends = self
            .compose_plan(tr)
            .is_some_and(|p| matches!(p.steps.as_slice(), [nf_screen::Skill::Send { .. }]));
        if sends && self.has_message_box(cancel, rep).await {
            return None;
        }
        let menu_like = words(&tr.text)
            .iter()
            .any(|w| matches!(w.as_str(), "new" | "show" | "hide" | "save"));
        let mut tries = 0;
        let p = loop {
            let paths = self.app_menus(cancel).await;
            let p = exact(&tr.text, &paths)
                .or_else(|| new_one(&tr.text, &paths))
                .or_else(|| folder(&tr.text, &paths))
                .cloned()
                .or_else(|| turned(&tr.text, &paths));
            // An app that was opened a moment ago has no menus yet, or not all of them.
            let front = self.context_snapshot().frontmost_app.unwrap_or_default();
            let wait = paths.len() <= 5 || self.just_opened();
            if p.is_some()
                || !menu_like
                || !wait
                || tries == 4
                || front.is_empty()
                || nf_chains::observe::is_browser(&front)
                || cancel.is_cancelled()
            {
                break p;
            }
            tries += 1;
            Self::nap(Duration::from_millis(500), cancel).await;
            self.menus_changed();
        };
        let Some(p) = p else {
            self.greyed_out(tr, cancel, rep).await;
            return None;
        };
        rep.rules.push("menu_command".into());
        Some(vec![ToolCall::new("menu_select", json!({ "path": p }))])
    }

    /// "Make a new note" where the app offers no new note now: that is said. Any other button would
    /// make something else ("Add Folder", trial of 26 Dec).
    pub(super) async fn greyed_out(
        &self,
        tr: &Transcript,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) {
        let hit = {
            let g = self.menus.lock().unwrap_or_else(|e| e.into_inner());
            new_one(&tr.text, &g.grey).and_then(|p| Some((p.last()?.clone(), g.app.clone())))
        };
        let Some((title, app)) = hit else { return };
        let els = self.fresh_screen(cancel, rep).await;
        let said = if els.iter().any(|e| is_the_new_one(&title, e)) {
            format!("An empty \"{title}\" is open already.")
        } else {
            format!("\"{title}\" is greyed out in {app} now.")
        };
        rep.rules.push(GREYED.into());
        rep.route = Route::Reply;
        rep.message.clone_from(&said);
        rep.reply = Some(said);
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
    fn a_control_is_found_again_as_the_command_of_the_same_name_only() {
        let p: Vec<Vec<String>> = [
            ["View", "Zoom In"],
            ["View", "Show Sidebar"],
            ["Format", "Bold"],
            ["Edit", "Copy"],
            ["Style", "Copy"],
            ["File", "Delete"],
        ]
        .iter()
        .map(|x| x.iter().map(|s| (*s).to_string()).collect())
        .collect();
        assert_eq!(same_as("Zoom In", &p), Some(&p[0]));
        assert_eq!(same_as(" bold\u{2026}", &p), Some(&p[2]));
        for l in ["Zoom", "", "Copy", "Delete"] {
            assert_eq!(same_as(l, &p), None, "{l}");
        }
    }

    #[test]
    fn only_a_whole_title_runs_at_once() {
        let p = paths();
        assert_eq!(exact("Save it.", &p).unwrap()[1], "Save");
        assert_eq!(exact("Show the sidebar.", &p).unwrap()[1], "Show Sidebar");
        assert!(exact("Save it as draft two", &p).is_none());
        assert!(exact("Turn on the word count", &p).is_none());
    }

    fn listed(items: &[&str]) -> Vec<Vec<String>> {
        items
            .iter()
            .map(|p| p.split('>').map(str::to_string).collect())
            .collect()
    }

    #[test]
    fn a_new_one_is_the_command_that_makes_it() {
        let edit = listed(&["File>New", "File>Open", "File>Save"]);
        assert_eq!(new_one("make a new document", &edit).unwrap()[1], "New");
        assert_eq!(
            new_one("could you create a new file please", &edit).unwrap()[1],
            "New"
        );
        assert!(new_one("make a new folder", &edit).is_none());
        assert!(new_one("make a new document called Budget", &edit).is_none());
        assert!(new_one("what is new here", &edit).is_none());
        let files = listed(&[
            "File>New Finder Window",
            "File>New Folder",
            "Go>Applications",
        ]);
        assert_eq!(
            new_one("create a new folder", &files).unwrap()[1],
            "New Folder"
        );
        assert!(new_one("make a new document", &files).is_none());
    }

    #[test]
    fn a_new_note_that_is_open_already_is_known_by_its_line() {
        let els = nf_screen::parse_tree(concat!(
            "e16 Row \"New Note | No additional text | Wednesday\" @219,553,183,56 [selected]\n",
            "e24 Row \"New Note | No additional text | Tuesday\" @219,609,183,56\n",
            "e32 Row \"milk and bread | No additional text\" @219,665,183,56 [selected]\n",
            "e40 Button \"New Note\" @436,451,45,52 [selected]\n",
        ));
        let is: Vec<bool> = els.iter().map(|e| is_the_new_one("New Note", e)).collect();
        assert_eq!(is, [true, false, false, false]);
    }

    #[test]
    fn a_title_that_switches_is_known_by_its_other_half() {
        let p = listed(&[
            "View>Show Sidebar",
            "View>Show Path Bar",
            "Finder>Hide Finder",
        ]);
        assert_eq!(
            turned("hide the sidebar", &p).unwrap(),
            ["View", "Hide Sidebar"]
        );
        assert!(turned("hide it", &p).is_none());
        assert!(turned("hide the ruler", &p).is_none());
        assert!(turned("show the sidebar", &p).is_none());
    }

    #[test]
    fn a_folder_is_found_without_the_side_bar() {
        let p = listed(&[
            "Go>Applications",
            "Go>Documents",
            "Go>Desktop",
            "File>New Folder",
        ]);
        let go = |s: &str| folder(s, &p).map(|x| x[1].clone());
        assert_eq!(
            go("go to the applications folder").as_deref(),
            Some("Applications")
        );
        assert_eq!(
            go("click on the desktop folder").as_deref(),
            Some("Desktop")
        );
        assert_eq!(go("go to the holiday folder"), None);
        assert_eq!(go("delete the documents folder"), None);
        assert_eq!(go("go to the desktop"), None);
    }
}
