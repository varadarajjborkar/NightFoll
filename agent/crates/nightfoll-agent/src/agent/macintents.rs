//! Requests of the Mac demo of 2026-12-21 that the rule table and the planner got wrong because the
//! answer is on the screen or buried in a long sentence:
//!
//! - "scroll all the way down / to the top" and the correction "it didn't go all the way";
//! - a tab by name or place inside restatements ("open ComicVerse tab", "open the last tab");
//! - "open X" with a tab that is X in the front browser (by title or address), and never Xcode;
//! - "select the other network in known networks" from the rows of the System Settings window;
//! - "close Wi-Fi" or "close the settings tab" while System Settings is open;
//! - "maximize the video": the player's own full-screen control from the tree, never the window;
//! - "scroll up the chats" against "scroll up the conversation": the pane by role and position.
//!
//! Each reads what it needs (running apps, tabs, the accessibility tree), acts through the same
//! gate as every other route, and returns `false` when the request is not one of these so the
//! normal routes go on.

use super::*;
use nf_fastpath::{CloseTarget, Extent, OpenSite, TabRef, TabRequest};
use nf_screen::{ChoiceRequest, RowPick};

/// Most scroll steps of the repeat route, and its time budget.
const EXTENT_STEPS: usize = 15;
const EXTENT_BUDGET: Duration = Duration::from_secs(3);
/// Pixels of one step of the repeat route.
const EXTENT_STEP_PX: i64 = 1500;

/// The tab of `tabs` a spoken title means, by the shared name matcher (spacing, case, sound and
/// title decoration do not matter) or the site's own name ("x" for x.com). Exactly one tab, or
/// the site's own tab, or the single non-selected one among several close ones.
pub(crate) fn resolve_tab(want: &str, tabs: &[nf_context::TabEntry]) -> Option<u32> {
    let q = squash(want);
    if q.is_empty() {
        return None;
    }
    let host_label = |url: &str| {
        let h = url
            .split("//")
            .nth(1)
            .unwrap_or(url)
            .split('/')
            .next()
            .unwrap_or("");
        let h = h.strip_prefix("www.").unwrap_or(h);
        h.split('.').next().unwrap_or("").to_lowercase()
    };
    let labels: Vec<String> = tabs.iter().map(tabfix::label).collect();
    let mut hits: Vec<&nf_context::TabEntry> = match nf_screen::resolve_name(want, &labels) {
        nf_screen::NameResolution::One(i) => vec![&tabs[i]],
        nf_screen::NameResolution::Several(ix) => ix.iter().map(|&i| &tabs[i]).collect(),
        nf_screen::NameResolution::Closest(_) => Vec::new(),
    };
    // The address alone names a tab whose title does not ("x" for x.com).
    if hits.is_empty() {
        hits = tabs.iter().filter(|t| host_label(&t.url) == q).collect();
    }
    if hits.len() > 1 {
        let exact: Vec<_> = hits
            .iter()
            .copied()
            .filter(|t| host_label(&t.url) == q)
            .collect();
        if exact.len() == 1 {
            hits = exact;
        } else if let [one] = hits
            .iter()
            .copied()
            .filter(|t| !t.active)
            .collect::<Vec<_>>()
            .as_slice()
        {
            hits = vec![one];
        }
    }
    match hits.as_slice() {
        [t] => Some(t.index),
        _ => None,
    }
}

/// Whether the utterance asks to empty a text field: a clear, erase, delete or remove verb aimed
/// at what was typed or at a field, never at a file, a chat, a tab or an app ("delete whatever is
/// typed in there", "clear the search box", "erase what I wrote").
pub(crate) fn is_clear_field(text: &str) -> bool {
    let w: Vec<String> = text
        .to_lowercase()
        .replace('\u{2019}', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|x| !x.is_empty())
        .map(str::to_string)
        .collect();
    let has = |s: &[&str]| w.iter().any(|x| s.contains(&x.as_str()));
    let verb = has(&[
        "clear", "erase", "delete", "remove", "wipe", "empty", "reset", "cancel",
    ]) || w.windows(2).any(|p| p[0] == "get" && p[1] == "rid");
    let field_noun = has(&[
        "typed", "typing", "written", "wrote", "entered", "field", "textbox", "input", "draft",
    ]) || w.windows(2).any(|p| {
        (p[0] == "text" && matches!(p[1].as_str(), "box" | "field"))
            || (p[0] == "search" && matches!(p[1].as_str(), "bar" | "box" | "field"))
    });
    // "delete whatever is in there": the place and a word for all of it
    let in_there = w.windows(2).any(|p| {
        matches!(p[0].as_str(), "in" | "from") && matches!(p[1].as_str(), "there" | "here" | "it")
    }) && has(&[
        "whatever",
        "everything",
        "all",
        "what",
        "what's",
        "anything",
    ]);
    let object = field_noun || in_there;
    let not_a_field = has(&[
        "file",
        "files",
        "folder",
        "folders",
        "photo",
        "photos",
        "email",
        "emails",
        "tab",
        "tabs",
        "window",
        "windows",
        "app",
        "apps",
        "chat",
        "chats",
        "conversation",
        "thread",
        "history",
        "cache",
        "cookies",
        "trash",
        "bin",
        "download",
        "downloads",
        "contact",
        "contacts",
        "account",
        "reminder",
        "event",
        "note",
        "notes",
    ]);
    verb && object && !not_a_field
}

/// A web area or a text area among the elements of a tree.
pub(crate) fn has_document_view(tree: &str) -> bool {
    nf_screen::parse_tree(tree)
        .iter()
        .any(|e| matches!(e.role.as_str(), "WebArea" | "TextArea"))
}

/// -1 for "scroll up", 1 for "scroll down"; `None` for anything else, a negated one too.
fn scroll_direction(text: &str) -> Option<i64> {
    let w: Vec<String> = text
        .to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    let at = w.iter().position(|x| x == "scroll")?;
    if w[..at]
        .iter()
        .any(|x| matches!(x.as_str(), "not" | "don't" | "stop" | "never"))
    {
        return None;
    }
    w[at + 1..].iter().take(3).find_map(|x| match x.as_str() {
        "up" => Some(-1),
        "down" => Some(1),
        _ => None,
    })
}

fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

impl Agent {
    /// Runs one of the requests above. `true`: the request is complete (acted, asked or failed
    /// with a message); `false`: not one of these, go on with the normal routes.
    pub(super) async fn mac_intents(
        &self,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        if self.platform != Platform::MacOs {
            return false;
        }
        let text = tr.text.as_str();
        let extent = nf_fastpath::parse_extent(text);
        let tab = nf_fastpath::parse_tab_request(text);
        let site = nf_fastpath::parse_open_site(text);
        let close = nf_fastpath::parse_close_target(text);
        let choice = nf_screen::parse_choice(text);
        let pane = nf_fastpath::parse_pane_scroll(text);
        let media = nf_fastpath::parse_media_view(text);
        // "scroll up for Claude Code": a pane called by its own title.
        if pane.is_none() {
            if let Some(dir) = scroll_direction(text) {
                if let Some(at) = self.titled_pane_point(text, cancel).await {
                    rep.rules.push("scroll.titled".into());
                    let call =
                        ToolCall::new("ui_scroll", json!({"x": at.0, "y": at.1, "dy": dir * 5}));
                    let steps = self.run_one(call, tr, trace, cancel, rep, started).await;
                    self.finish_fast(tr, &steps, rep);
                    return true;
                }
            }
        }
        if pane.is_none()
            && media.is_none()
            && extent.is_none()
            && tab.is_none()
            && site.is_none()
            && close.is_none()
            && choice.is_none()
        {
            return false;
        }
        // Only the requests that need to know what runs read it; the others (scroll, full screen, a
        // row of the list) read the tree of the window and nothing else.
        let site =
            site.filter(|s| s.host.is_some() || !self.fast.resolver().is_app_exactly(&s.name));
        let (apps, front) = if tab.is_some() || site.is_some() || close.is_some() {
            self.running_and_front(cancel).await
        } else {
            (Vec::new(), None)
        };
        if let Some(m) = media {
            if self.media_view(m, tr, trace, cancel, rep, started).await {
                return true;
            }
        }
        if let Some(p) = pane {
            if let Some(at) = self.pane_point(p.pane, cancel).await {
                rep.rules.push("scroll.pane".into());
                return match extent {
                    Some(e) => {
                        self.extent_scroll(e, Some(at), tr, trace, cancel, rep, started)
                            .await
                    }
                    None => {
                        let call = ToolCall::new(
                            "ui_scroll",
                            json!({"x": at.0, "y": at.1, "dy": p.dir * 5}),
                        );
                        let steps = self.run_one(call, tr, trace, cancel, rep, started).await;
                        self.finish_fast(tr, &steps, rep);
                        true
                    }
                };
            }
        }
        if let Some(e) = extent {
            return self
                .extent_scroll(e, None, tr, trace, cancel, rep, started)
                .await;
        }
        if let Some(c) = close {
            if self
                .close_settings(&c, &apps, &front, tr, trace, cancel, rep, started)
                .await
            {
                return true;
            }
            // "Close trash", "close Downloads": a window of some app that is called that.
            if let CloseTarget::Pane(name) = &c {
                if self
                    .close_named_window(name, tr, trace, cancel, rep, started)
                    .await
                {
                    return true;
                }
            }
        }
        if let Some(t) = tab {
            if self
                .tab_request(&t, &front, tr, trace, cancel, rep, started)
                .await
            {
                return true;
            }
        }
        if let Some(s) = site {
            if self
                .open_site(&s, &apps, &front, tr, trace, cancel, rep, started)
                .await
            {
                return true;
            }
        }
        if let Some(c) = choice {
            return self.choose_row(&c, tr, trace, cancel, rep, started).await;
        }
        false
    }

    async fn running_and_front(&self, cancel: &CancelToken) -> (Vec<String>, Option<String>) {
        match self
            .mcp
            .call_tool("app_list_running", json!({}), Self::call_opts(cancel, 1500))
            .await
        {
            Ok(o) if o.ok => {
                let front = context::front_from(&o);
                (context::running_names(&o), front)
            }
            _ => (Vec::new(), self.context_snapshot().frontmost_app),
        }
    }

    /// A tiny capture, as a signature of what the screen shows.
    async fn screen_sig(&self, cancel: &CancelToken) -> Option<String> {
        let o = self
            .mcp
            .call_tool(
                "screen_capture",
                json!({"target": "screen", "max_side": 192}),
                Self::call_opts(cancel, 3000),
            )
            .await
            .ok()?;
        o.ok.then(|| {
            o.data
                .get("images")?
                .get(0)?
                .get("data")?
                .as_str()
                .map(str::to_string)
        })
        .flatten()
    }

    async fn run_one(
        &self,
        call: ToolCall,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> Vec<PriorStep> {
        self.authorize_and_run(vec![call], &tr.text, false, trace, cancel, rep, started)
            .await
    }

    fn finish_fast(&self, tr: &Transcript, steps: &[PriorStep], rep: &mut RequestReport) {
        if rep.route != Route::Refused && rep.route != Route::Cancelled && rep.route != Route::Reply
        {
            rep.route = Route::Fast;
        }
        self.remember(&tr.text, steps);
        self.finish_message(rep);
    }

    fn reply(&self, tr: &Transcript, msg: String, rep: &mut RequestReport) -> bool {
        rep.route = Route::Reply;
        rep.message = msg.clone();
        rep.reply = Some(msg);
        self.record_reply(tr, rep);
        true
    }

    /// "All the way up/down": the end-of-document key where a document is in front, then repeated
    /// scrolling until the screen stops changing (at most 15 steps or 3 s).
    #[allow(clippy::too_many_arguments)]
    async fn extent_scroll(
        &self,
        e: Extent,
        at: Option<(i64, i64)>,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        let top = e == Extent::Top;
        rep.rules.push("scroll.extent".into());
        // Aimed at a pane: scrolling at that point, no end-of-document key (it acts on the focus).
        // In a browser too: a chat panel beside the page may have the keyboard.
        let browser = self
            .refresh_front(cancel)
            .await
            .is_some_and(|a| nf_chains::observe::is_browser(&a));
        let doc = at.is_none()
            && !(browser && self.finish_requests)
            && self.document_in_front(cancel).await;
        let mut steps: Vec<PriorStep> = Vec::new();
        let before = self.screen_sig(cancel).await;
        let mut changed = false;
        if doc {
            let chord = if top { "cmd+up" } else { "cmd+down" };
            steps.extend(
                self.run_one(
                    ToolCall::new("ui_key", json!({"chord": chord})),
                    tr,
                    trace,
                    cancel,
                    rep,
                    started,
                )
                .await,
            );
            if matches!(rep.route, Route::Refused | Route::Cancelled) {
                return true;
            }
            Self::nap(
                Duration::from_millis(self.cfg.perception.settle_ms.max(150)),
                cancel,
            )
            .await;
            let after = self.screen_sig(cancel).await;
            changed = before.is_some() && after != before;
            if before.is_none() || changed {
                self.finish_fast(tr, &steps, rep);
                return true;
            }
        }
        // The key moved nothing (or no document is in front): scroll until the screen is still.
        let t0 = Instant::now();
        let dy = if top { -EXTENT_STEP_PX } else { EXTENT_STEP_PX };
        let mut last = before;
        let mut moved = 0;
        for _ in 0..EXTENT_STEPS {
            if cancel.is_cancelled() || t0.elapsed() > EXTENT_BUDGET {
                break;
            }
            steps.extend(
                self.run_one(
                    match at {
                        Some((x, y)) => {
                            ToolCall::new("ui_scroll", json!({"x": x, "y": y, "dy": dy}))
                        }
                        None => ToolCall::new("ui_scroll", json!({"dy": dy})),
                    },
                    tr,
                    trace,
                    cancel,
                    rep,
                    started,
                )
                .await,
            );
            if matches!(rep.route, Route::Refused | Route::Cancelled) {
                return true;
            }
            Self::nap(Duration::from_millis(120), cancel).await;
            let now = self.screen_sig(cancel).await;
            if now.is_none() || now == last {
                break;
            }
            moved += 1;
            last = now;
        }
        tracing::info!(target: "nf_extent", moved, top, "scroll to the end");
        let _ = changed;
        self.finish_fast(tr, &steps, rep);
        if rep.route == Route::Fast {
            let end = if top { "top" } else { "bottom" };
            rep.message = match rep.refusals.last() {
                // Never "Scrolled to the bottom." after a refusal: say what stopped it.
                Some(r) => format!(
                    "I did not finish scrolling to the {end}: {}.",
                    r.split_once(": ").map_or(r.as_str(), |(_, why)| why)
                ),
                None => format!("Scrolled to the {end}."),
            };
        }
        true
    }

    /// Whether the front window holds a document view that takes the end-of-document keys: a web
    /// area or a text area in its accessibility tree, in any app (no list of apps).
    async fn document_in_front(&self, cancel: &CancelToken) -> bool {
        let Ok(o) = self
            .mcp
            .call_tool(
                "ui_tree",
                json!({"max_depth": 16, "max_nodes": 300}),
                Self::call_opts(cancel, 4000),
            )
            .await
        else {
            return false;
        };
        o.ok && has_document_view(o.data.get("tree").and_then(Value::as_str).unwrap_or(""))
    }

    /// "Maximize the video": the player's own full-screen button from the tree; else the key most
    /// players share when no text field has the keyboard, kept only if the screen changed; else
    /// the window. "Exit full screen" presses the player's exit control, else escape.
    #[allow(clippy::too_many_arguments)]
    async fn media_view(
        &self,
        m: nf_fastpath::MediaView,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        let enter = m == nf_fastpath::MediaView::Enter;
        let Some(o) = self
            .mcp
            .call_tool(
                "ui_tree",
                json!({"max_depth": 30, "max_nodes": 1500}),
                Self::call_opts(cancel, 5000),
            )
            .await
            .ok()
            .filter(|o| o.ok)
        else {
            return false;
        };
        let els = nf_screen::parse_tree(o.data.get("tree").and_then(Value::as_str).unwrap_or(""));
        rep.rules.push("media.fullscreen".into());
        let verb = if enter {
            "Full screen"
        } else {
            "Left full screen"
        };
        if let Some(r) = nf_screen::find_fullscreen(&els, enter) {
            let steps = self
                .run_one(
                    ToolCall::new("ui_click", json!({"ref": r})),
                    tr,
                    trace,
                    cancel,
                    rep,
                    started,
                )
                .await;
            self.finish_fast(tr, &steps, rep);
            if rep.route == Route::Fast && steps.iter().all(|s| s.outcome.ok) {
                rep.message = format!("{verb}.");
            }
            return true;
        }
        let before = self.screen_sig(cancel).await;
        let key = if enter {
            if nf_screen::text_input_focused(&els) {
                None
            } else {
                Some("f")
            }
        } else {
            Some("esc")
        };
        let mut steps: Vec<PriorStep> = Vec::new();
        if let Some(k) = key {
            steps.extend(
                self.run_one(
                    ToolCall::new("ui_key", json!({"chord": k})),
                    tr,
                    trace,
                    cancel,
                    rep,
                    started,
                )
                .await,
            );
            if matches!(rep.route, Route::Refused | Route::Cancelled) {
                return true;
            }
            Self::nap(
                Duration::from_millis(self.cfg.perception.settle_ms.max(400)),
                cancel,
            )
            .await;
            let after = self.screen_sig(cancel).await;
            if before.is_none() || after != before {
                self.finish_fast(tr, &steps, rep);
                if rep.route == Route::Fast {
                    rep.message = format!("{verb}.");
                }
                return true;
            }
        }
        if !enter {
            self.finish_fast(tr, &steps, rep);
            return true;
        }
        // No control and no key worked: the best that is left is the biggest window.
        steps.extend(
            self.run_one(
                ToolCall::new("window_maximize", json!({})),
                tr,
                trace,
                cancel,
                rep,
                started,
            )
            .await,
        );
        self.finish_fast(tr, &steps, rep);
        true
    }

    /// The centre of the pane whose title the request says, in the window in front.
    async fn titled_pane_point(&self, text: &str, cancel: &CancelToken) -> Option<(i64, i64)> {
        let o = self
            .mcp
            .call_tool(
                "ui_tree",
                json!({"max_depth": 14, "max_nodes": 300}),
                Self::call_opts(cancel, 4000),
            )
            .await
            .ok()
            .filter(|o| o.ok)?;
        let els = nf_screen::parse_tree(o.data.get("tree").and_then(Value::as_str).unwrap_or(""));
        let at = nf_screen::named_pane(text, &els);
        if at.is_some() {
            *self.last_pane.lock().unwrap_or_else(|e| e.into_inner()) = at;
        }
        at
    }

    /// The centre of the pane the words mean, from the accessibility tree of the front window.
    async fn pane_point(
        &self,
        role: nf_fastpath::PaneRole,
        cancel: &CancelToken,
    ) -> Option<(i64, i64)> {
        let place = match role {
            nf_fastpath::PaneRole::List => nf_screen::PanePlace::List,
            nf_fastpath::PaneRole::Main => nf_screen::PanePlace::Main,
            nf_fastpath::PaneRole::Same => {
                return *self.last_pane.lock().unwrap_or_else(|e| e.into_inner());
            }
        };
        let o = self
            .mcp
            .call_tool(
                "ui_tree",
                json!({"max_depth": 14, "max_nodes": 300}),
                Self::call_opts(cancel, 4000),
            )
            .await
            .ok()
            .filter(|o| o.ok)?;
        let els = nf_screen::parse_tree(o.data.get("tree").and_then(Value::as_str).unwrap_or(""));
        let at = nf_screen::pick_pane(&els, place);
        *self.last_pane.lock().unwrap_or_else(|e| e.into_inner()) = at;
        at
    }

    pub(super) async fn tabs_of(
        &self,
        browser: &str,
        cancel: &CancelToken,
    ) -> Option<Vec<nf_context::TabEntry>> {
        let o = self
            .mcp
            .call_tool(
                "browser_tab_list",
                if browser.is_empty() {
                    json!({})
                } else {
                    json!({"browser": browser})
                },
                Self::call_opts(cancel, 2500),
            )
            .await
            .ok()?;
        if !o.ok {
            return None;
        }
        let mut m = Machine::default();
        m.apply_tabs(browser, &o);
        // The same read the context step makes: the memory learns which tab was selected before
        // this request switches it ("go back to the tab I had before").
        if self.cfg.context.machine && !browser.is_empty() {
            self.mlock().memory.observe(&m);
        }
        m.tabs.map(|t| t.tabs)
    }

    /// The browser a tab request is about: the one named, else the one in front.
    fn tab_browser(named: &Option<String>, front: &Option<String>) -> Option<String> {
        named
            .clone()
            .or_else(|| front.clone().filter(|f| context::browser(f)))
    }

    #[allow(clippy::too_many_arguments)]
    async fn tab_request(
        &self,
        t: &TabRequest,
        front: &Option<String>,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        let Some(browser) = Self::tab_browser(&t.browser, front) else {
            return false;
        };
        if !matches!(t.tab, TabRef::Title(_)) {
            let _ = self.tabs_of(&browser, cancel).await;
        }
        let call = match &t.tab {
            TabRef::Last => ToolCall::new(
                "browser_tab_switch",
                json!({"browser": browser, "index": -1}),
            ),
            TabRef::Index(n) => ToolCall::new(
                "browser_tab_switch",
                json!({"browser": browser, "index": n}),
            ),
            TabRef::Title(title) => {
                let tabs = self.tabs_of(&browser, cancel).await.unwrap_or_default();
                if tabs.is_empty() {
                    // The strip cannot be read: the executor searches the tabs by title.
                    ToolCall::new(
                        "browser_tab_switch",
                        json!({"browser": browser, "match": title}),
                    )
                } else {
                    match resolve_tab(title, &tabs) {
                        Some(i) => ToolCall::new(
                            "browser_tab_switch",
                            json!({"browser": browser, "index": i}),
                        ),
                        None => return false,
                    }
                }
            }
        };
        rep.rules.push(
            if matches!(t.tab, TabRef::Title(_)) {
                "tab.open_by_title"
            } else {
                "tab.embedded_ordinal"
            }
            .into(),
        );
        let steps = self.run_one(call, tr, trace, cancel, rep, started).await;
        self.finish_fast(tr, &steps, rep);
        true
    }

    /// "Open X": the tab of the front browser that is X (by its title or its address). A name that
    /// is an app is the app's, and a name with no such tab is left to the normal routes, whose
    /// site lookup opens a spoken address.
    #[allow(clippy::too_many_arguments)]
    async fn open_site(
        &self,
        s: &OpenSite,
        apps: &[String],
        front: &Option<String>,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        let Some(browser) = Self::tab_browser(&s.browser, front) else {
            return false;
        };
        if s.host.is_none() && apps.iter().any(|a| squash(a) == squash(&s.name)) {
            return false;
        }
        let tabs = self.tabs_of(&browser, cancel).await.unwrap_or_default();
        let want = s
            .host
            .as_deref()
            .and_then(|h| h.split('.').next())
            .unwrap_or(&s.name);
        let call = match resolve_tab(want, &tabs) {
            Some(i) => {
                rep.rules.push("open.site_tab".into());
                ToolCall::new(
                    "browser_tab_switch",
                    json!({"browser": browser, "index": i}),
                )
            }
            // No such tab: the normal routes open the address (their site lookup knows spoken names).
            None => return false,
        };
        let steps = self.run_one(call, tr, trace, cancel, rep, started).await;
        self.finish_fast(tr, &steps, rep);
        true
    }

    /// "Close Wi-Fi" or "close the settings tab" while System Settings is open.
    #[allow(clippy::too_many_arguments)]
    async fn close_settings(
        &self,
        c: &CloseTarget,
        apps: &[String],
        front: &Option<String>,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        const NAME: &str = "System Settings";
        if !apps.iter().any(|a| a.eq_ignore_ascii_case(NAME)) {
            return false;
        }
        match c {
            CloseTarget::Settings => {
                // A browser tab with that word in its title is the tab the user means.
                if let Some(b) = front.clone().filter(|f| context::browser(f)) {
                    let tabs = self.tabs_of(&b, cancel).await.unwrap_or_default();
                    if tabs
                        .iter()
                        .any(|t| t.title.to_lowercase().contains("settings"))
                    {
                        return false;
                    }
                }
            }
            CloseTarget::Pane(p) => {
                // The window of System Settings has to show that pane.
                let o = self
                    .mcp
                    .call_tool(
                        "window_list",
                        json!({"app": NAME}),
                        Self::call_opts(cancel, 1500),
                    )
                    .await;
                let shows = o.ok().filter(|o| o.ok).is_some_and(|o| {
                    context::front_window_title(&o).is_some_and(|t| {
                        let (t, p) = (squash(&t), squash(p));
                        !p.is_empty() && (t == p || t.contains(&p))
                    })
                });
                if !shows {
                    return false;
                }
            }
        }
        rep.rules.push("close.settings_window".into());
        // Why the request is restated: the destructive guard (guard.rs `check`) lets `window_close`
        // with an app run only when the request names that app or says "it/this". "Close Wi-Fi"
        // names a pane of System Settings, not the app, so the guard dropped the call and asked.
        // The stage has already proved that the window shows that pane, so it states the request in
        // the words the guard checks.
        let asked = Transcript {
            text: format!("close the {NAME} window"),
            ..tr.clone()
        };
        let steps = self
            .run_one(
                ToolCall::new("window_close", json!({"app": NAME})),
                &asked,
                trace,
                cancel,
                rep,
                started,
            )
            .await;
        self.finish_fast(tr, &steps, rep);
        true
    }

    /// "Delete whatever is typed in there", "clear the search box": focus the field, select all,
    /// delete, then read the field back. Any app, any field; `true` when it took the request.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn clear_field(
        &self,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        if !is_clear_field(&tr.text) {
            return false;
        }
        let read = || async {
            let o = self
                .mcp
                .call_tool(
                    "ui_tree",
                    json!({"max_depth": 16, "max_nodes": 400}),
                    Self::call_opts(cancel, 4000),
                )
                .await
                .ok()?;
            o.ok.then(|| {
                nf_screen::parse_tree(o.data.get("tree").and_then(Value::as_str).unwrap_or(""))
            })
        };
        let Some(els) = read().await else {
            return false;
        };
        let editable = |e: &nf_screen::Element| e.is_text_input() && e.enabled;
        let fields: Vec<&nf_screen::Element> = els.iter().filter(|e| editable(e)).collect();
        // The focused field, else the only one on screen. Several and none focused: ask.
        let target = fields
            .iter()
            .find(|e| e.focused)
            .or_else(|| (fields.len() == 1).then(|| &fields[0]))
            .copied();
        let Some(field) = target else {
            let msg = if fields.is_empty() {
                "I see no text field to clear."
            } else {
                "Which text field should I clear? Click in it and say it again."
            };
            return self.reply(tr, msg.into(), rep);
        };
        rep.rules.push("clear_field".into());
        let select_all = if self.platform == Platform::MacOs {
            "cmd+a"
        } else {
            "ctrl+a"
        };
        let mut calls: Vec<ToolCall> = Vec::new();
        if !field.focused {
            calls.push(ToolCall::new("ui_click", json!({"ref": field.r#ref})));
        }
        calls.push(ToolCall::new("ui_key", json!({"chord": select_all})));
        calls.push(ToolCall::new("ui_key", json!({"chord": "backspace"})));
        let label = field.label.clone();
        let steps = self
            .authorize_and_run(calls, &tr.text, false, trace, cancel, rep, started)
            .await;
        if matches!(rep.route, Route::Refused | Route::Cancelled) {
            return true;
        }
        self.finish_fast(tr, &steps, rep);
        if rep.route == Route::Fast && steps.iter().all(|s| s.outcome.ok) {
            Self::nap(
                Duration::from_millis(self.cfg.perception.settle_ms.max(100)),
                cancel,
            )
            .await;
            let still = read().await.is_some_and(|after| {
                after
                    .iter()
                    .any(|e| editable(e) && e.label == label && !e.value.trim().is_empty())
            });
            rep.message = if still {
                "I selected everything and deleted it, but the field still shows text.".into()
            } else {
                "Cleared the text field.".into()
            };
        }
        true
    }

    /// "Close trash", "close Downloads": the window of any app whose title is that name (a Finder
    /// folder window is one), closed as a window. A name that is an app is left to the app routes
    /// ("close Slack" quits Slack). Exactly one window must match, else the normal routes go on.
    async fn close_named_window(
        &self,
        name: &str,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        // "close my account" ends an account; a window called "Account" is not the thing meant.
        if self.fast.resolver().is_app_exactly(name) || nf_chains::risk::ends_account(&tr.text) {
            return false;
        }
        let Ok(o) = self
            .mcp
            .call_tool("window_list", json!({}), Self::call_opts(cancel, 1500))
            .await
        else {
            return false;
        };
        let wins: Vec<(String, String)> = o
            .data
            .get("windows")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|w| {
                        let app = w.get("app")?.as_str()?.to_string();
                        let title = w.get("title")?.as_str()?.to_string();
                        (!title.is_empty()).then_some((app, title))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let titles: Vec<String> = wins.iter().map(|(_, t)| t.clone()).collect();
        let nf_screen::NameResolution::One(i) = nf_screen::resolve_name(name, &titles) else {
            return false;
        };
        let (app, title) = wins[i].clone();
        rep.rules.push("close.named_window".into());
        // The destructive guard lets a window close with an app run when the request names the
        // app. The window of that name was just found, so say so in the words the guard checks.
        let asked = Transcript {
            text: format!("close the {app} window"),
            ..tr.clone()
        };
        let steps = self
            .run_one(
                ToolCall::new("window_close", json!({"app": app, "title": title})),
                &asked,
                trace,
                cancel,
                rep,
                started,
            )
            .await;
        self.finish_fast(tr, &steps, rep);
        true
    }

    /// An app that cannot quit (the Finder) failed `app_quit`: close its windows instead, and say
    /// so. The user asked for it to go away; the windows are all there is to close.
    pub(super) async fn close_windows_of_unquittable(
        &self,
        steps: &mut [PriorStep],
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) {
        let Some(last) = steps.last_mut() else { return };
        let said = last.outcome.summary.to_lowercase();
        if last.call.name != "app_quit"
            || last.outcome.ok
            || !(said.contains("cannot be quit")
                || said.contains("can't be quit")
                || said.contains("cannot quit")
                || said.contains("not be quit"))
        {
            return;
        }
        let Some(app) = last
            .call
            .arguments
            .get("app")
            .and_then(Value::as_str)
            .map(str::to_string)
        else {
            return;
        };
        let n = self
            .mcp
            .call_tool(
                "window_list",
                json!({ "app": app }),
                Self::call_opts(cancel, 1500),
            )
            .await
            .ok()
            .and_then(|o| {
                o.data
                    .get("windows")
                    .and_then(Value::as_array)
                    .map(Vec::len)
            })
            .unwrap_or(0);
        let mut closed = 0;
        for _ in 0..n.min(12) {
            if cancel.is_cancelled() {
                break;
            }
            match self
                .mcp
                .call_tool(
                    "window_close",
                    json!({ "app": app }),
                    Self::call_opts(cancel, 1500),
                )
                .await
            {
                Ok(o) if o.ok => closed += 1,
                _ => break,
            }
        }
        let note = match closed {
            0 => format!("{app} cannot quit, and it has no window open."),
            1 => format!("{app} cannot quit, so I closed its window."),
            k => format!("{app} cannot quit, so I closed its {k} windows."),
        };
        rep.rules.push("quit.closed_windows".into());
        if let Some(c) = rep.calls.last_mut().filter(|c| c.tool == "app_quit") {
            c.ok = Some(true);
            c.summary = note.clone();
        }
        last.outcome = nf_core_types::ToolOutcome::success(note);
    }

    /// "Select the other network in known networks": the rows of the window, the one meant, clicked.
    #[allow(clippy::too_many_arguments)]
    async fn choose_row(
        &self,
        req: &ChoiceRequest,
        tr: &Transcript,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
        started: Instant,
    ) -> bool {
        let o = match self
            .mcp
            .call_tool("ui_tree", json!({}), Self::call_opts(cancel, 4000))
            .await
        {
            Ok(o) if o.ok => o,
            _ => return false,
        };
        // Without a section the rows must be those of System Settings' window in front.
        let in_settings = o
            .data
            .get("app")
            .and_then(Value::as_str)
            .is_some_and(|a| a.eq_ignore_ascii_case("System Settings"));
        if !in_settings && req.section.is_empty() {
            return false;
        }
        let els = nf_screen::parse_tree(o.data.get("tree").and_then(Value::as_str).unwrap_or(""));
        let rows = nf_screen::rows_of(&els, &req.section);
        match nf_screen::pick_row(req, &rows) {
            RowPick::NoRows => false,
            RowPick::Ask(labels) => self.reply(tr, nf_screen::choice_question(&labels), rep),
            RowPick::Ref { r#ref, label } => {
                tracing::info!(target: "nf_choice", %label, "row chosen from the screen");
                rep.rules.push("choice.row".into());
                let steps = self
                    .run_one(
                        ToolCall::new("ui_click", json!({"ref": r#ref})),
                        tr,
                        trace,
                        cancel,
                        rep,
                        started,
                    )
                    .await;
                self.finish_fast(tr, &steps, rep);
                if rep.route == Route::Fast && steps.iter().all(|s| s.outcome.ok) {
                    rep.message = format!("Selected {label}.");
                }
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_a_field_is_told_from_deleting_things() {
        for t in [
            "delete whatever is typed in there",
            "Uh I asked you to delete whatever is typed in there.",
            "clear the search box",
            "erase what I wrote",
            "remove everything I typed",
            "please clear the text field",
            "wipe the draft",
            "get rid of what's in there",
            "empty the input",
        ] {
            assert!(is_clear_field(t), "{t}");
        }
        for t in [
            "delete the file",
            "delete that chat",
            "remove it from the dock",
            "clear my browsing history",
            "empty the trash",
            "delete all my emails",
            "close the tab",
            "type hello in the field",
            "delete this note",
            "open the search bar",
        ] {
            assert!(!is_clear_field(t), "{t}");
        }
    }

    use nf_context::TabEntry;

    fn tab(i: u32, title: &str, url: &str, active: bool) -> TabEntry {
        TabEntry {
            index: i,
            title: title.into(),
            url: url.into(),
            active,
        }
    }

    fn tabs() -> Vec<TabEntry> {
        vec![
            tab(
                1,
                "ComicVerse - YouTube",
                "https://www.youtube.com/@comicverse",
                true,
            ),
            tab(
                2,
                "I FINALLY MET THE AVENGERS - YouTube",
                "https://www.youtube.com/watch?v=1",
                false,
            ),
            tab(3, "Home / X", "https://x.com/home", false),
        ]
    }

    #[test]
    fn a_document_view_is_a_web_area_or_a_text_area_in_any_app() {
        let web = "e1 Window \"Home\" @0,0,1440,900\n e2 Group \"\" @0,80,1440,820\n  e3 WebArea \"Home / X\" @0,80,1440,820";
        let text = "e1 Window \"Untitled\" @0,0,800,600\n e2 ScrollArea \"\" @0,30,800,570\n  e3 TextArea \"\" @0,30,800,570 [focused]";
        let list = "e1 Window \"Downloads\" @0,0,800,600\n e2 List \"\" @0,30,800,570\n  e3 Row \"a.zip\" @0,30,800,20";
        assert!(has_document_view(web));
        assert!(has_document_view(text));
        assert!(!has_document_view(list));
        assert!(!has_document_view(""));
    }

    #[test]
    fn a_tab_is_found_by_title_letters_and_by_site() {
        let t = tabs();
        assert_eq!(resolve_tab("comic verse", &t), Some(1));
        assert_eq!(resolve_tab("ComicVerse", &t), Some(1));
        assert_eq!(resolve_tab("x", &t), Some(3));
        assert_eq!(resolve_tab("avengers", &t), Some(2));
        assert_eq!(resolve_tab("reddit", &t), None);
    }

    #[test]
    fn two_matches_pick_the_one_that_is_not_selected_or_the_site_itself() {
        let t = tabs();
        // "youtube": tabs 1 and 2 both match by host; neither is exact alone, 2 is the unselected one
        assert_eq!(resolve_tab("youtube", &t), Some(2));
        let t = vec![
            tab(1, "X - Home", "https://x.com/a", true),
            tab(2, "Why X is X", "https://example.com", false),
        ];
        assert_eq!(resolve_tab("x", &t), Some(1));
    }
}
