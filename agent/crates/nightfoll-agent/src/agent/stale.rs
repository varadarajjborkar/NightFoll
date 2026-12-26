//! A click that was refused because its ref expired is not asked of the planner again: the
//! agent remembers what the old ref was (role and label), reads the screen once, finds the same
//! thing in the new tree and clicks that. The 13:32 demo repeated a dead `e99` after a fresh read,
//! because the planner copied the ref it had been given before.
//!
//! The same holds inside one plan: a ref read before the plan opened an app, a window, a tab or an
//! address says nothing about the screen that came up, so it is found again there or not used.

use super::*;
use nf_screen::{Element, Pick, Target};

/// What an old ref stood for: its role and label when it was read.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Seen {
    pub role: String,
    pub label: String,
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// The ref of `old` in `fresh`: the same role and label when exactly one element has both, else
/// the same lead label, else the matcher's pick for the label's words. `None` when nothing fits
/// well enough or two things fit equally (then the planner decides).
pub(super) fn find_again(old: &Seen, fresh: &[Element]) -> Option<String> {
    let exact: Vec<&Element> = fresh
        .iter()
        .filter(|e| e.role == old.role && e.label == old.label)
        .collect();
    if let [e] = exact.as_slice() {
        return Some(e.r#ref.clone());
    }
    let lead = old
        .label
        .split(" | ")
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if lead.is_empty() {
        return None;
    }
    let same_lead: Vec<&Element> = fresh
        .iter()
        .filter(|e| e.is_actionable() && e.lead().trim().to_lowercase() == lead)
        .collect();
    let by_role: Vec<&&Element> = same_lead.iter().filter(|e| e.role == old.role).collect();
    match (by_role.as_slice(), same_lead.as_slice()) {
        ([e], _) => return Some(e.r#ref.clone()),
        ([], [e]) => return Some(e.r#ref.clone()),
        // two of the same name and role: which one is the planner's call (or a question)
        (_, [_, _, ..]) => return None,
        _ => {}
    }
    let t = Target {
        name: words(&lead),
        noun: None,
        quant: None,
    };
    match nf_screen::match_target(&t, fresh) {
        Pick::Ref { r#ref, .. } => Some(r#ref),
        _ => None,
    }
}

/// Whether the call brings another screen to the front.
fn opens(c: &ToolCall) -> bool {
    matches!(
        c.name.as_str(),
        "app_open"
            | "app_focus"
            | "window_focus"
            | "window_close"
            | "settings_open"
            | "browser_open_url"
            | "browser_tab_new"
            | "browser_tab_switch"
            | "browser_tab_close"
    ) || (c.name == "ui_key"
        && matches!(
            c.arguments.get("chord").and_then(Value::as_str),
            Some("cmd+t" | "cmd+n" | "cmd+tab" | "cmd+w" | "ctrl+t" | "ctrl+n" | "ctrl+w")
        ))
}

/// Whether the call opens or focuses a browser.
pub(super) fn opens_a_browser(c: &ToolCall) -> bool {
    matches!(c.name.as_str(), "app_open" | "app_focus")
        && c.arguments
            .get("app")
            .and_then(Value::as_str)
            .is_some_and(context::browser)
}

/// Whether the tree is a browser's: a page, or the bar its address is typed in.
pub(super) fn shows_a_page(els: &[Element]) -> bool {
    els.iter().any(|e| {
        let l = e.label.to_lowercase();
        e.role == "WebArea" || (e.is_text_input() && l.contains("address"))
    })
}

/// The keys of a call that point into a screen.
const POINTERS: [&str; 3] = ["ref", "from_ref", "to_ref"];

/// The element refs of a call ("e12"). A `screen:` description is read when it runs.
fn refs(c: &ToolCall) -> impl Iterator<Item = (&'static str, &str)> {
    POINTERS.iter().filter_map(|k| {
        let r = c.arguments.get(*k)?.as_str()?;
        let digits = r.strip_prefix('e')?;
        (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then_some((*k, r))
    })
}

/// The index of the first call that points at a screen (by ref or description) after a call that
/// brought another one up.
pub(super) fn first_after_opening(calls: &[ToolCall]) -> Option<usize> {
    let open = calls.iter().position(opens)?;
    calls[open + 1..]
        .iter()
        .position(|c| POINTERS.iter().any(|k| c.arguments.get(*k).is_some()))
        .map(|i| open + 1 + i)
}

impl Agent {
    /// What each ref of the calls stood for when it was read.
    pub(super) fn seen_in_plan(&self, calls: &[ToolCall]) -> Vec<(String, Seen)> {
        let mut all = self.px.shown();
        all.extend(self.px.last_elements());
        all.extend(self.att_elements());
        calls
            .iter()
            .flat_map(refs)
            .filter_map(|(_, r)| {
                all.iter().find(|e| e.r#ref == r).map(|e| {
                    let seen = Seen {
                        role: e.role.clone(),
                        label: e.label.clone(),
                    };
                    (r.to_string(), seen)
                })
            })
            .collect()
    }

    /// Point the calls at the screen that is up now: the same thing by role and name; a search
    /// box for a search, else its address. `false`: a thing is not there, and that was said.
    pub(super) async fn on_new_screen(
        &self,
        calls: &mut Vec<ToolCall>,
        seen: &[(String, Seen)],
        request: &str,
        opens_browser: bool,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> bool {
        if calls.iter().all(|c| refs(c).next().is_none()) {
            self.px_settle(cancel, rep, self.cfg.perception.settle_ms)
                .await;
            self.px.bump();
            return true;
        }
        self.px_settle(cancel, rep, self.cfg.perception.settle_ms)
            .await;
        self.px.bump();
        let fresh = self
            .px_elements(cancel, rep, None)
            .await
            .unwrap_or_default();
        rep.rules.push("ref_after_opening".into());
        for i in 0..calls.len() {
            // Up to the next call that opens something: what follows is read again after it.
            if opens(&calls[i]) {
                break;
            }
            let found: Vec<(&str, String)> =
                refs(&calls[i]).map(|(k, r)| (k, r.to_string())).collect();
            for (key, old) in found {
                let was = seen.iter().find(|(r, _)| *r == old).map(|(_, s)| s);
                let typed = calls
                    .get(i + 1)
                    .filter(|c| c.name == "ui_type")
                    .and_then(|c| c.arguments.get("text").and_then(Value::as_str))
                    .map(str::to_string);
                let query = typed.filter(|_| place::asks_to_search(request));
                let browser =
                    query.is_some() && (opens_browser || self.current_place(cancel).await.browser);
                let new = match &query {
                    // A browser's screen shows a page or an address bar: a box on anything
                    // else is not the box of what was opened.
                    Some(_) if browser && !shows_a_page(&fresh) => None,
                    Some(_) => nf_screen::page_search_box(&fresh).map(|j| fresh[j].r#ref.clone()),
                    None => was.and_then(|w| {
                        let same =
                            |e: &&Element| e.r#ref == old && e.role == w.role && e.label == w.label;
                        match fresh.iter().find(same) {
                            Some(_) => Some(old.clone()),
                            None => find_again(w, &fresh),
                        }
                    }),
                };
                match (new, query) {
                    (Some(r), _) => calls[i].arguments[key] = json!(r),
                    // No box on the new screen: the search goes by its address.
                    (None, Some(q)) if browser => {
                        calls.truncate(i);
                        let url = nf_screen::site_search_url("google", &q).unwrap_or_default();
                        calls.push(ToolCall::new("browser_open_url", json!({ "url": url })));
                        return true;
                    }
                    _ => {
                        let what = was
                            .map(|w| w.label.trim())
                            .filter(|l| !l.is_empty())
                            .map_or("that".to_string(), |l| format!("\"{l}\""));
                        let q = format!(
                            "I opened it, but I do not see {what} there, so I did not click it."
                        );
                        rep.route = Route::Reply;
                        rep.message = q.clone();
                        rep.reply = Some(q);
                        return false;
                    }
                }
            }
        }
        true
    }

    /// A click on a Send, Submit or Post button the utterance did not ask for (a send needs a
    /// send word in the current utterance, whatever draft the context holds).
    pub(super) fn is_unasked_send_click(&self, request: &str, call: &ToolCall) -> bool {
        if call.name != "ui_click" || super::guard::asks_to_send(request) {
            return false;
        }
        let Some(r) = call.arguments.get("ref").and_then(Value::as_str) else {
            return false;
        };
        let mut all = self.px.shown();
        all.extend(self.px.last_elements());
        all.extend(self.att_elements());
        all.iter()
            .find(|e| e.r#ref == r)
            .is_some_and(|e| super::guard::is_send_label(&e.label))
    }

    /// A press on the browser's own Reload, Back or Forward that nobody asked for: a page that is
    /// still loading looks empty, and loading it again helps nobody.
    pub(super) fn is_unasked_page_turn(&self, request: &str, call: &ToolCall) -> bool {
        if call.name != "ui_click" || asks_to_turn(request) {
            return false;
        }
        let Some(r) = call.arguments.get("ref").and_then(Value::as_str) else {
            return false;
        };
        let els = self.known_elements();
        // In a program that is no browser "Back" may be the step they mean.
        els.iter().any(nf_screen::is_address_field)
            && els
                .iter()
                .find(|e| e.r#ref == r)
                .is_some_and(|e| e.role == "Button" && turns_the_page(&e.label))
    }

    /// A press that would ring somebody up when nobody was to be called: "could we go on calls?" is
    /// about the list of calls. In a request about calls a control without a name is not pressed
    /// either: it may be the receiver.
    pub(super) fn is_unasked_ring(&self, request: &str, call: &ToolCall) -> bool {
        if call.name != "ui_click" || asks_to_ring(request) {
            return false;
        }
        let els = self.known_elements();
        let Some(e) = Self::guard_target(call, &els) else {
            return false;
        };
        let said = spoken_words(request);
        let label = spoken_words(e.lead());
        if label.is_empty() {
            return e.role == "Button" && said.iter().any(|w| w.starts_with("call"));
        }
        rings(&label) && !label.iter().all(|w| said.contains(w))
    }

    /// Whether the thing a call presses is called more than what was said ("notes.txt" for "Notes").
    pub(super) fn label_says_more(&self, call: &ToolCall, said: &str) -> bool {
        let split = |t: &str| -> Vec<String> {
            t.to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .map(str::to_string)
                .collect()
        };
        let r = call.arguments.get("ref").and_then(Value::as_str);
        let said = split(said);
        self.known_elements()
            .iter()
            .find(|e| Some(e.r#ref.as_str()) == r)
            .is_some_and(|e| split(e.lead()).iter().any(|w| !said.contains(w)))
    }

    /// Remember the app a request ended by opening.
    pub(super) fn note_opened(&self, rep: &RequestReport) {
        let name = rep
            .calls
            .last()
            .filter(|c| c.ok == Some(true))
            .and_then(|c| match c.tool.as_str() {
                "settings_open" if self.platform == Platform::MacOs => {
                    Some("System Settings".to_string())
                }
                "app_open" => Some(c.args.get("app")?.as_str()?.to_string()),
                _ => None,
            });
        *self.coming_up.lock().unwrap_or_else(|e| e.into_inner()) =
            name.map(|n| (std::time::Instant::now(), n));
    }

    /// The next request is about the app that was just opened: until its window is in front, the
    /// screen still shows the one before it.
    pub(super) async fn wait_for_the_opened(&self, cancel: &CancelToken) {
        let opened = self
            .coming_up
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let Some((_, name)) = opened.filter(|(at, _)| at.elapsed() < Duration::from_secs(4)) else {
            return;
        };
        if !self.cfg.perception.enabled || !self.cfg.context.enabled {
            return;
        }
        // An app that starts cold takes some seconds. Between two apps no app is in front.
        let mut nobody = 0;
        for i in 0..25 {
            let front = self.refresh_front(cancel).await.unwrap_or_default();
            nobody += usize::from(front.is_empty());
            if nobody > 8 {
                return;
            }
            if is_the_opened(&front, &name) {
                let mut waited = i > 0;
                // In front and still without a window: what would be read is the window behind it.
                for _ in 0..12 {
                    if self.has_a_window(&front, cancel).await || cancel.is_cancelled() {
                        break;
                    }
                    waited = true;
                    Self::nap(Duration::from_millis(200), cancel).await;
                }
                if waited {
                    // Its window comes a moment after its name.
                    Self::nap(Duration::from_millis(300), cancel).await;
                    self.px.bump();
                }
                return;
            }
            Self::nap(Duration::from_millis(200), cancel).await;
            if cancel.is_cancelled() {
                return;
            }
        }
    }

    /// Whether an app has a window that is not minimized. A list that cannot be read, or that holds
    /// no window of any app, says nothing, and that counts as yes.
    async fn has_a_window(&self, app: &str, cancel: &CancelToken) -> bool {
        let empty = |args: Value| async move {
            self.mcp
                .call_tool("window_list", args, Self::call_opts(cancel, 1500))
                .await
                .is_ok_and(|o| o.ok && no_window(&o.data))
        };
        !empty(json!({ "app": app })).await || empty(json!({})).await
    }

    /// Whether the request before this one opened an app, a few seconds ago: it may still be
    /// putting up its menus and its first window.
    pub(super) fn just_opened(&self) -> bool {
        self.coming_up
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() < Duration::from_secs(8))
    }

    /// What the refs of the failed calls stood for, from the last reads (the tree the planner or
    /// the screen route used, and the attention view). Taken before the tree is read again.
    pub(super) fn seen_refs(&self, steps: &[PriorStep]) -> Vec<(ToolCall, Option<Seen>)> {
        let px = self.px.shown();
        let all = self.px.last_elements();
        let att: Vec<Element> = self.att_elements();
        steps
            .iter()
            .filter(|s| Self::stale_ref(s))
            .map(|s| {
                let r = s.call.arguments.get("ref").and_then(Value::as_str);
                let hit = r.and_then(|r| {
                    px.iter()
                        .chain(all.iter())
                        .chain(att.iter())
                        .find(|e| e.r#ref == r)
                });
                (
                    s.call.clone(),
                    hit.map(|e| Seen {
                        role: e.role.clone(),
                        label: e.label.clone(),
                    }),
                )
            })
            .collect()
    }

    /// The same calls with refs found again in the fresh tree. `None` when any failed call has no
    /// remembered meaning or no unique match: the planner replans instead.
    pub(super) fn calls_for_fresh_tree(
        old: &[(ToolCall, Option<Seen>)],
        fresh: &[Element],
    ) -> Option<Vec<ToolCall>> {
        if old.is_empty() || fresh.is_empty() {
            return None;
        }
        let mut out = Vec::new();
        for (call, seen) in old {
            let seen = seen.as_ref()?;
            let r = find_again(seen, fresh)?;
            let mut c = call.clone();
            if let Some(o) = c.arguments.as_object_mut() {
                o.insert("ref".into(), json!(r));
            }
            out.push(c);
        }
        Some(out)
    }
}

/// Typing that follows a click on a text box is for that box, and says so: the executor then makes
/// sure the box has the keyboard. After a tab or return the words go elsewhere.
pub(super) fn name_the_box(calls: &mut [ToolCall], els: &[Element]) {
    let mut boxed: Option<String> = None;
    for c in calls.iter_mut() {
        let r = c.arguments.get("ref").and_then(Value::as_str);
        match c.name.as_str() {
            "ui_click" => {
                boxed = r
                    .filter(|r| els.iter().any(|e| e.r#ref == *r && e.is_text_input()))
                    .map(str::to_string);
            }
            "ui_type" if r.is_none() => {
                if let (Some(b), Some(o)) = (&boxed, c.arguments.as_object_mut()) {
                    o.insert("ref".into(), Value::String(b.clone()));
                }
            }
            "ui_key"
                if c.arguments
                    .get("chord")
                    .and_then(Value::as_str)
                    .is_some_and(|k| k.ends_with("+a")) => {}
            _ => boxed = None,
        }
    }
}

fn spoken_words(t: &str) -> Vec<String> {
    t.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// The names of buttons that start or take a call.
fn rings(label: &[String]) -> bool {
    let has = |l: &[&str]| label.iter().any(|w| l.contains(&w.as_str()));
    label.len() <= 4
        && (has(&["call", "dial", "facetime"])
            || label.len() == 1 && has(&["voice", "video", "audio", "ring", "join"])
            || has(&["join"]) && has(&["meeting", "now", "call"]))
}

/// Whether the words ask to call somebody or to take a call.
fn asks_to_ring(request: &str) -> bool {
    let w = spoken_words(request);
    w.iter().any(|x| {
        matches!(
            x.as_str(),
            "call" | "dial" | "ring" | "facetime" | "phone" | "answer" | "join" | "redial"
        )
    })
}

/// The buttons of a browser that leave or reload the page.
fn turns_the_page(label: &str) -> bool {
    let l = label.trim().to_lowercase();
    matches!(
        l.as_str(),
        "reload" | "reload this page" | "refresh" | "back" | "go back" | "forward" | "go forward"
    )
}

/// Whether the words ask to load again or to go to a page seen before.
fn asks_to_turn(request: &str) -> bool {
    request
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| {
            matches!(
                w,
                "reload"
                    | "refresh"
                    | "reloaded"
                    | "back"
                    | "forward"
                    | "previous"
                    | "return"
                    | "again"
                    | "undo"
                    | "before"
                    | "earlier"
                    | "last"
                    | "next"
                    | "leave"
                    | "arrow"
            )
        })
}

/// Whether a list of windows was read and holds none that is open.
fn no_window(data: &serde_json::Map<String, Value>) -> bool {
    data.get("windows")
        .and_then(Value::as_array)
        .is_some_and(|w| {
            w.iter()
                .all(|w| w.get("minimized").and_then(Value::as_bool) == Some(true))
        })
}

/// Whether the app in front is the one that was opened: "Google Chrome" for "chrome", "TextEdit"
/// for "text editor".
fn is_the_opened(front: &str, opened: &str) -> bool {
    let plain = |t: &str| -> String {
        t.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let (f, o) = (plain(front), plain(opened));
    !f.is_empty() && (f.contains(&o) || o.contains(&f))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_screen::parse_tree;

    // System Settings was in front for a second before its window came (26 Dec): the sidebar that
    // was read was the one of Finder.
    #[test]
    fn an_app_without_an_open_window_is_still_coming_up() {
        let list = |w: Value| no_window(json!({ "windows": w }).as_object().unwrap());
        assert!(list(json!([])));
        assert!(list(json!([{ "app": "Notes", "minimized": true }])));
        assert!(!list(json!([{ "app": "Notes", "minimized": false }])));
        assert!(!list(json!([{ "app": "Notes" }])));
        assert!(!no_window(&serde_json::Map::new()));
    }

    fn seen(role: &str, label: &str) -> Seen {
        Seen {
            role: role.into(),
            label: label.into(),
        }
    }

    #[test]
    fn the_app_that_was_opened_is_known_by_its_name() {
        for (front, opened) in [
            ("Google Chrome", "Chrome"),
            ("TextEdit", "text editor"),
            ("Code", "VS Code"),
            ("System Settings", "System Settings"),
        ] {
            assert!(is_the_opened(front, opened), "{front} {opened}");
        }
        assert!(!is_the_opened("Finder", "System Settings"));
        assert!(!is_the_opened("", "System Settings"));
    }

    #[test]
    fn typing_after_a_click_on_a_box_is_for_that_box() {
        let els = nf_screen::parse_tree(
            "e1 TextField \"Search\" @1,1,90,20\ne2 Button \"Go\" @1,40,90,20",
        );
        let mut c = vec![
            ToolCall::new("ui_click", json!({ "ref": "e1" })),
            ToolCall::new("ui_key", json!({ "chord": "cmd+a" })),
            ToolCall::new("ui_type", json!({ "text": "a" })),
            ToolCall::new("ui_key", json!({ "chord": "tab" })),
            ToolCall::new("ui_type", json!({ "text": "b" })),
        ];
        name_the_box(&mut c, &els);
        assert_eq!(c[2].arguments["ref"], "e1");
        assert!(c[4].arguments.get("ref").is_none());
        let mut c = vec![
            ToolCall::new("ui_click", json!({ "ref": "e2" })),
            ToolCall::new("ui_type", json!({ "text": "a" })),
        ];
        name_the_box(&mut c, &els);
        assert!(c[1].arguments.get("ref").is_none());
    }

    #[test]
    fn nobody_is_rung_up_unasked() {
        let l = spoken_words;
        for t in [
            "Voice",
            "Video call",
            "Start voice call",
            "Join now",
            "Call",
        ] {
            assert!(rings(&l(t)), "{t}");
        }
        for t in ["Calls", "Voice memos and notes", "Chats", "Video settings"] {
            assert!(!rings(&l(t)), "{t}");
        }
        assert!(!asks_to_ring("could we go on calls?"));
        assert!(asks_to_ring("call my family") && asks_to_ring("start a video call with Asha"));
    }

    #[test]
    fn the_page_is_loaded_again_only_when_it_was_asked() {
        assert!(turns_the_page("Reload") && turns_the_page("Back"));
        assert!(!turns_the_page("Backpacks") && !turns_the_page("Search"));
        assert!(!asks_to_turn(
            "open a new tab and search for noise cancelling headphones"
        ));
        for t in ["reload the page", "go back", "load it again please"] {
            assert!(asks_to_turn(t), "{t}");
        }
    }

    #[test]
    fn the_same_role_and_label_gets_its_new_ref() {
        let fresh = parse_tree(
            "e3 Button \"Share\" @0,0,10,10\n e7 Button \"Subscribe\" @0,20,10,10\n e8 Link \"Subscribe\" @0,40,10,10",
        );
        assert_eq!(
            find_again(&seen("Button", "Subscribe"), &fresh).as_deref(),
            Some("e7")
        );
        assert_eq!(
            find_again(&seen("Link", "Subscribe"), &fresh).as_deref(),
            Some("e8")
        );
    }

    #[test]
    fn a_renamed_role_still_finds_the_one_label() {
        let fresh = parse_tree("e2 Row \"Priya Sharma | ok | Yesterday\" @0,0,10,10");
        assert_eq!(
            find_again(&seen("Cell", "Priya Sharma | ok | Yesterday"), &fresh).as_deref(),
            Some("e2")
        );
    }

    #[test]
    fn a_plan_is_cut_before_the_first_pointer_after_an_opening() {
        let c = |n: &str, a: Value| ToolCall::new(n, a);
        let open = c("app_open", json!({ "app": "Notes" }));
        let click = c("ui_click", json!({ "ref": "e3" }));
        let typed = c("ui_type", json!({ "text": "milk" }));
        let plan = [open.clone(), typed.clone(), click.clone()];
        assert_eq!(first_after_opening(&plan), Some(2));
        let described = c("ui_click", json!({ "ref": "screen: New Note" }));
        assert_eq!(first_after_opening(&[open.clone(), described]), Some(1));
        assert_eq!(first_after_opening(&[click.clone(), open.clone()]), None);
        assert_eq!(first_after_opening(&[open, typed]), None);
    }

    #[test]
    fn nothing_or_two_equals_is_left_to_the_planner() {
        let fresh = parse_tree(
            "e1 Button \"Like\" @0,0,10,10\n e2 Button \"Like\" @0,20,10,10\n e3 Button \"Share\" @0,40,10,10",
        );
        assert_eq!(find_again(&seen("Button", "Like"), &fresh), None);
        assert_eq!(find_again(&seen("Button", "Download"), &fresh), None);
    }
}
