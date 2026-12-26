//! What the host can read about the screen, as typed facts, and how it reads them.
//!
//! A fact the executor could not read is `None`, never a guess: a postcondition over an unread
//! fact is `unknown`, not a pass. Facts come from the tools the executor already has
//! (`app_list_running`, `window_list`, `browser_tab_list`, `ui_tree`) through a [`ToolRunner`].

use async_trait::async_trait;
use nf_core_types::{ToolCall, ToolOutcome};
use nf_screen::{parse_tree, Element};
use serde_json::{json, Value};

/// Runs one tool and returns its outcome. The agent implements it over its MCP client; the
/// simulator in [`crate::sim`] implements it for tests and the unit-action evals.
#[async_trait]
pub trait ToolRunner: Send + Sync {
    /// Run `call`.
    async fn run(&self, call: &ToolCall) -> ToolOutcome;

    /// Wait for the screen to settle after an action. The default does not wait (the simulator
    /// has nothing to wait for); the agent sleeps.
    async fn settle(&self, _ms: u64) {}
}

/// A dialog, sheet or alert on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Modal {
    /// Its role (`Sheet`, `Dialog`, `Alert`, `AlertSheet`).
    pub role: String,
    /// Its title or first label.
    pub title: String,
    /// Static text inside it.
    pub text: String,
    /// Buttons inside it: `(ref, label)`.
    pub buttons: Vec<(String, String)>,
}

/// Facts read from the screen at one moment. `None` means not readable.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Observation {
    /// The frontmost app.
    pub front_app: Option<String>,
    /// Title of the front window.
    pub window_title: Option<String>,
    /// Address of the page in the front browser tab.
    pub url: Option<String>,
    /// Number of tabs of the front browser.
    pub tab_count: Option<usize>,
    /// Index (0-based) of the active tab.
    pub active_tab: Option<usize>,
    /// Accessibility elements of the front window.
    pub elements: Option<Vec<Element>>,
    /// Running apps.
    pub running: Option<Vec<String>>,
    /// Number of windows of the front app.
    pub window_count: Option<usize>,
    /// Answers of read-only getters (`audio_get_volume`, ...), by tool name; a getter that failed
    /// is absent.
    pub readings: Vec<(String, Value)>,
}

/// Role, label, value and frame of one element, without its ref.
type ElementSig = (String, String, String, Option<(i64, i64, i64, i64)>);

const MODAL_ROLES: &[&str] = &["Sheet", "Dialog", "Alert", "AlertSheet", "SystemDialog"];

/// Lowercase alphanumeric form of a name, for comparisons.
pub fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

impl Observation {
    /// The dialogs, sheets and alerts in the tree.
    pub fn modals(&self) -> Option<Vec<Modal>> {
        let els = self.elements.as_ref()?;
        let mut out = Vec::new();
        for (i, e) in els.iter().enumerate() {
            if !MODAL_ROLES.contains(&e.role.as_str()) {
                continue;
            }
            let mut m = Modal {
                role: e.role.clone(),
                title: e.label.clone(),
                text: String::new(),
                buttons: Vec::new(),
            };
            for k in els[i + 1..].iter().take_while(|k| k.depth > e.depth) {
                match k.role.as_str() {
                    "Button" if !k.label.is_empty() => {
                        m.buttons.push((k.r#ref.clone(), k.label.clone()));
                    }
                    "StaticText" if !k.label.is_empty() => {
                        if !m.text.is_empty() {
                            m.text.push(' ');
                        }
                        m.text.push_str(&k.label);
                    }
                    _ => {}
                }
            }
            if m.title.is_empty() {
                m.title = m.text.clone();
            }
            out.push(m);
        }
        Some(out)
    }

    /// The text field that has keyboard focus, when there is one.
    pub fn focused_field(&self) -> Option<&Element> {
        self.elements
            .as_ref()?
            .iter()
            .find(|e| e.focused && (e.is_text_input() || e.role.to_lowercase().contains("secure")))
    }

    /// Whether the focused field hides its content (a password field).
    pub fn field_is_secret(&self) -> bool {
        self.focused_field()
            .is_some_and(|e| e.role.to_lowercase().contains("secure"))
    }

    /// The name at the top of the open chat: a heading, else the window title of Messages, else
    /// the topmost label of the right-hand pane.
    pub fn chat_header(&self) -> Option<String> {
        let els = self.elements.as_ref()?;
        if let Some(h) = els
            .iter()
            .find(|e| e.role == "Heading" && !e.label.trim().is_empty())
        {
            return Some(h.lead().to_string());
        }
        if self
            .front_app
            .as_deref()
            .is_some_and(|a| norm(a) == "messages")
        {
            if let Some(t) = &self.window_title {
                return Some(t.clone());
            }
        }
        let right = els
            .iter()
            .filter_map(|e| e.frame.map(|f| f.0 + f.2))
            .max()?;
        let left = els.iter().filter_map(|e| e.frame.map(|f| f.0)).min()?;
        let pane_x = left + (right - left) / 3;
        els.iter()
            .filter(|e| {
                matches!(e.role.as_str(), "StaticText" | "Button" | "Group")
                    && !e.label.trim().is_empty()
            })
            .filter_map(|e| e.frame.map(|f| (f, e)))
            .filter(|(f, _)| f.0 >= pane_x)
            .min_by_key(|(f, _)| (f.1, f.0))
            .map(|(_, e)| e.lead().to_string())
    }

    /// A flat signature of the elements, without refs, for "did anything change".
    fn element_sig(&self) -> Option<Vec<ElementSig>> {
        self.elements.as_ref().map(|v| {
            v.iter()
                .map(|e| (e.role.clone(), e.label.clone(), e.value.clone(), e.frame))
                .collect()
        })
    }

    /// Whether the two observations show the same screen over the facts both have. `None` when
    /// they share no fact (nothing to compare).
    pub fn same_as(&self, other: &Observation) -> Option<bool> {
        let mut compared = false;
        let mut same = true;
        let mut cmp = |a: bool, b: bool, equal: bool| {
            if a && b {
                compared = true;
                same &= equal;
            }
        };
        cmp(
            self.front_app.is_some(),
            other.front_app.is_some(),
            self.front_app == other.front_app,
        );
        cmp(
            self.window_title.is_some(),
            other.window_title.is_some(),
            self.window_title == other.window_title,
        );
        cmp(
            self.url.is_some(),
            other.url.is_some(),
            self.url == other.url,
        );
        cmp(
            self.tab_count.is_some(),
            other.tab_count.is_some(),
            self.tab_count == other.tab_count,
        );
        cmp(
            self.active_tab.is_some(),
            other.active_tab.is_some(),
            self.active_tab == other.active_tab,
        );
        cmp(
            self.window_count.is_some(),
            other.window_count.is_some(),
            self.window_count == other.window_count,
        );
        cmp(
            self.elements.is_some(),
            other.elements.is_some(),
            self.element_sig() == other.element_sig(),
        );
        compared.then_some(same)
    }

    /// Whether the state the user would call "something happened" differs, ignoring content that
    /// only moved or refreshed: the front app, the window and its frame, the page, the tabs, the
    /// dialogs and the element with keyboard focus. `None` when no fact is shared.
    pub fn state_differs(&self, other: &Observation) -> Option<bool> {
        let mut compared = false;
        let mut differs = false;
        let mut cmp = |a: bool, b: bool, equal: bool| {
            if a && b {
                compared = true;
                differs |= !equal;
            }
        };
        cmp(
            self.front_app.is_some(),
            other.front_app.is_some(),
            self.front_app == other.front_app,
        );
        cmp(
            self.window_title.is_some(),
            other.window_title.is_some(),
            self.window_title == other.window_title,
        );
        cmp(
            self.window_count.is_some(),
            other.window_count.is_some(),
            self.window_count == other.window_count,
        );
        cmp(
            self.url.is_some(),
            other.url.is_some(),
            self.url == other.url,
        );
        cmp(
            self.tab_count.is_some(),
            other.tab_count.is_some(),
            self.tab_count == other.tab_count,
        );
        cmp(
            self.active_tab.is_some(),
            other.active_tab.is_some(),
            self.active_tab == other.active_tab,
        );
        if let (Some(a), Some(b)) = (&self.elements, &other.elements) {
            compared = true;
            let root = |v: &[Element]| v.first().and_then(|e| e.frame);
            let focus = |v: &[Element]| {
                v.iter()
                    .find(|e| e.focused)
                    .map(|e| (e.role.clone(), e.label.clone(), e.value.clone()))
            };
            let modals = |o: &Observation| {
                o.modals()
                    .map(|m| m.iter().map(|x| x.title.clone()).collect::<Vec<_>>())
            };
            differs |= root(a) != root(b) || focus(a) != focus(b) || modals(self) != modals(other);
        }
        compared.then_some(differs)
    }

    /// True when no fact could be read at all.
    pub fn is_blind(&self) -> bool {
        self.front_app.is_none()
            && self.window_title.is_none()
            && self.url.is_none()
            && self.tab_count.is_none()
            && self.elements.is_none()
    }

    /// Fold an `app_list_running` result in.
    pub fn absorb_apps(&mut self, o: &ToolOutcome) {
        if !o.ok {
            return;
        }
        if let Some(apps) = o.data.get("apps").and_then(Value::as_array) {
            let names: Vec<String> = apps
                .iter()
                .filter_map(|a| a.get("name").and_then(Value::as_str).map(str::to_string))
                .collect();
            self.running = Some(names);
            if let Some(f) = apps
                .iter()
                .find(|a| a.get("frontmost").and_then(Value::as_bool) == Some(true))
                .and_then(|a| a.get("name").and_then(Value::as_str))
            {
                self.front_app = Some(f.to_string());
            }
        }
        if self.front_app.is_none() {
            if let Some(f) = o.data.get("frontmost").and_then(Value::as_str) {
                if f != "none" {
                    self.front_app = Some(f.to_string());
                }
            }
        }
    }

    /// Fold a `window_list` result for the front app in.
    pub fn absorb_windows(&mut self, o: &ToolOutcome) {
        if !o.ok {
            return;
        }
        let Some(ws) = o.data.get("windows").and_then(Value::as_array) else {
            return;
        };
        self.window_count = Some(ws.len());
        let pick = ws
            .iter()
            .find(|w| w.get("focused").and_then(Value::as_bool) == Some(true))
            .or_else(|| ws.first());
        if let Some(t) = pick.and_then(|w| w.get("title").and_then(Value::as_str)) {
            self.window_title = Some(t.to_string());
        }
    }

    /// Fold a `browser_tab_list` result in.
    pub fn absorb_tabs(&mut self, o: &ToolOutcome) {
        if !o.ok {
            return;
        }
        let Some(tabs) = o.data.get("tabs").and_then(Value::as_array) else {
            return;
        };
        self.tab_count = Some(tabs.len());
        if let Some((i, t)) = tabs
            .iter()
            .enumerate()
            .find(|(_, t)| t.get("active").and_then(Value::as_bool) == Some(true))
        {
            self.active_tab = Some(i);
            if let Some(u) = t
                .get("url")
                .and_then(Value::as_str)
                .filter(|u| !u.is_empty())
            {
                self.url = Some(u.to_string());
            }
        }
    }

    /// Fold the answer of a getter in.
    pub fn absorb_reading(&mut self, tool: &str, o: &ToolOutcome) {
        if o.ok {
            self.readings.retain(|(t, _)| t != tool);
            self.readings
                .push((tool.to_string(), Value::Object(o.data.clone())));
        }
    }

    /// The field `key` of the last answer of getter `tool`.
    pub fn reading(&self, tool: &str, key: &str) -> Option<&Value> {
        self.readings
            .iter()
            .find(|(t, _)| t == tool)
            .and_then(|(_, v)| v.get(key))
    }

    /// Fold a `ui_tree` result in.
    pub fn absorb_tree(&mut self, o: &ToolOutcome) {
        if !o.ok {
            return;
        }
        if let Some(t) = o.data.get("tree").and_then(Value::as_str) {
            self.elements = Some(parse_tree(t));
        }
    }
}

/// Which facts to read. The app list and the front window title are always read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Want {
    /// Read the accessibility tree (the slow read).
    pub tree: bool,
    /// Read the browser tabs when the front app is a browser.
    pub tabs: bool,
}

impl Want {
    /// Everything.
    pub const ALL: Want = Want {
        tree: true,
        tabs: true,
    };
    /// Only the cheap reads.
    pub const CHEAP: Want = Want {
        tree: false,
        tabs: false,
    };
}

/// Apps that have tabs the executor can list.
pub fn is_browser(app: &str) -> bool {
    matches!(
        norm(app).as_str(),
        "safari"
            | "googlechrome"
            | "chrome"
            | "comet"
            | "cometbrowser"
            | "arc"
            | "dia"
            | "firefox"
            | "brave"
            | "bravebrowser"
            | "microsoftedge"
            | "edge"
            | "chromium"
            | "opera"
            | "vivaldi"
            | "helium"
            | "zen"
            | "zenbrowser"
            | "orion"
            | "librewolf"
            | "waterfox"
            | "floorp"
            | "duckduckgo"
    ) || nf_core_types::is_learned_browser(app)
}

/// Reads an [`Observation`] with a [`ToolRunner`].
pub struct Probe<'a, R: ToolRunner + ?Sized> {
    runner: &'a R,
}

impl<'a, R: ToolRunner + ?Sized> Probe<'a, R> {
    /// A probe over `runner`.
    pub fn new(runner: &'a R) -> Self {
        Self { runner }
    }

    /// Read the facts asked for.
    pub async fn observe(&self, want: Want) -> Observation {
        self.observe_with(want, &[]).await
    }

    /// Read the facts asked for, and the answers of these read-only getters.
    pub async fn observe_with(&self, want: Want, reads: &[ToolCall]) -> Observation {
        let mut o = Observation::default();
        for g in reads {
            let r = self.runner.run(g).await;
            o.absorb_reading(&g.name, &r);
        }
        o.absorb_apps(
            &self
                .runner
                .run(&ToolCall::new("app_list_running", json!({})))
                .await,
        );
        if let Some(front) = o.front_app.clone() {
            let w = self
                .runner
                .run(&ToolCall::new("window_list", json!({ "app": front })))
                .await;
            o.absorb_windows(&w);
            if want.tabs && is_browser(&front) {
                let t = self
                    .runner
                    .run(&ToolCall::new(
                        "browser_tab_list",
                        json!({ "browser": front }),
                    ))
                    .await;
                o.absorb_tabs(&t);
            }
        }
        if want.tree {
            let t = self
                .runner
                .run(&ToolCall::new("ui_tree", json!({ "max_nodes": 400 })))
                .await;
            o.absorb_tree(&t);
        }
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obs_with(tree: &str) -> Observation {
        Observation {
            elements: Some(parse_tree(tree)),
            ..Default::default()
        }
    }

    #[test]
    fn modals_collect_their_buttons_and_text() {
        let o = obs_with(
            "e1 Window \"Notes\"\n e2 Sheet \"Save changes?\"\n  e3 StaticText \"Your changes will be lost\"\n  e4 Button \"Cancel\"\n  e5 Button \"Delete\"\ne6 Button \"Outside\"",
        );
        let m = o.modals().unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].buttons.len(), 2);
        assert_eq!(m[0].buttons[0].1, "Cancel");
        assert!(m[0].text.contains("lost"));
    }

    #[test]
    fn unreadable_tree_has_no_modal_list() {
        assert!(Observation::default().modals().is_none());
    }

    #[test]
    fn chat_header_prefers_a_heading_then_the_right_pane() {
        let o = obs_with("e1 Heading \"Alex Rao | online\"\ne2 StaticText \"x\" @0,0,10,10");
        assert_eq!(o.chat_header().as_deref(), Some("Alex Rao"));
        let o = obs_with(
            "e1 StaticText \"Chats\" @0,10,100,20\ne2 StaticText \"Me\" @400,12,80,20\ne3 StaticText \"hello\" @400,300,80,20\ne4 StaticText \"Anu\" @0,100,100,20\ne5 Group @900,0,10,10",
        );
        assert_eq!(o.chat_header().as_deref(), Some("Me"));
    }

    #[test]
    fn same_as_compares_only_shared_facts() {
        let a = Observation {
            front_app: Some("Safari".into()),
            ..Default::default()
        };
        let b = Observation {
            front_app: Some("Safari".into()),
            tab_count: Some(3),
            ..Default::default()
        };
        assert_eq!(a.same_as(&b), Some(true));
        let c = Observation {
            tab_count: Some(2),
            ..Default::default()
        };
        assert_eq!(a.same_as(&c), None);
        assert_eq!(b.same_as(&c), Some(false));
    }

    #[test]
    fn tab_list_gives_count_active_and_url() {
        let mut o = Observation::default();
        let mut out = ToolOutcome::success("2 tabs");
        out.data.insert(
            "tabs".into(),
            json!([{"index":1,"title":"a","url":"","active":false},{"index":2,"title":"b","url":"https://x.com/a","active":true}]),
        );
        o.absorb_tabs(&out);
        assert_eq!(
            (o.tab_count, o.active_tab, o.url.as_deref()),
            (Some(2), Some(1), Some("https://x.com/a"))
        );
    }
}
