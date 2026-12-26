//! Live context of the desktop, read once per request from a cache.
//!
//! The snapshot answers "what does this, that, it, the current app mean right
//! now". It is built from the executor's existing getters by a background
//! refresher, so reading it costs a lock and a clone, never an executor call.

use crate::ToolCall;

/// What kind of thing the last action touched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    /// An application (opened, focused, hidden).
    App,
    /// A browser tab.
    Tab,
    /// A window.
    Window,
    /// A web address.
    Url,
}

/// The thing the last action acted on, for "it", "that" and "the last one".
#[derive(Debug, Clone, PartialEq)]
pub struct LastTarget {
    /// Kind of target.
    pub kind: TargetKind,
    /// Its name (app name, tab title or URL).
    pub name: String,
    /// Seconds since the action ran.
    pub age_s: u32,
}

/// The last action, for "again" and "a little more".
#[derive(Debug, Clone, PartialEq)]
pub struct LastCall {
    /// The call that ran.
    pub call: ToolCall,
    /// Seconds since it ran.
    pub age_s: u32,
}

/// Context handed to the fast path and, as one line, to the planner.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ContextSnapshot {
    /// Frontmost application name.
    pub frontmost_app: Option<String>,
    /// Title of the front window.
    pub window_title: Option<String>,
    /// URL of the active tab when the front app is a browser.
    pub browser_url: Option<String>,
    /// Title of the active tab when the front app is a browser.
    pub tab_title: Option<String>,
    /// Selected text, when a cheap source exists (none by default).
    pub selected_text: Option<String>,
    /// Target of the last action.
    pub last_target: Option<LastTarget>,
    /// The last action.
    pub last_call: Option<LastCall>,
}

const BROWSERS: &[&str] = &[
    "safari",
    "chrome",
    "firefox",
    "edge",
    "brave",
    "arc",
    "comet",
    "chromium",
    "opera",
    "vivaldi",
    "orion",
    "zen",
    "helium",
    "librewolf",
    "waterfox",
    "floorp",
    "duckduckgo",
    "dia",
];

/// The browsers this computer named itself, in lower case.
static LEARNED: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

/// Remember which installed apps are browsers, as the computer says: a new one needs no list.
pub fn learn_browsers(names: impl IntoIterator<Item = String>) {
    let mut g = LEARNED.write().unwrap_or_else(|e| e.into_inner());
    for n in names {
        let n = n.trim().to_lowercase();
        if !n.is_empty() && !g.contains(&n) {
            g.push(n);
        }
    }
}

/// Whether the computer itself named `app` as a browser.
pub fn is_learned_browser(app: &str) -> bool {
    let app = app.trim().to_lowercase();
    LEARNED
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&app)
}

/// Whether `app` names a known web browser (macOS or Windows spelling).
pub fn is_browser(app: &str) -> bool {
    let l = app.to_lowercase();
    l.split(|c: char| !c.is_alphanumeric())
        .any(|w| BROWSERS.contains(&w))
        || is_learned_browser(app)
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n).collect();
        t.push_str("...");
        t
    }
}

impl ContextSnapshot {
    /// Whether the front app is a known browser.
    pub fn browser_in_front(&self) -> bool {
        self.frontmost_app.as_deref().is_some_and(is_browser)
    }

    /// One compact line for the planner prompt, or `None` when nothing is known.
    /// Window and tab titles are page text: the prompt labels them as data.
    pub fn compact_line(&self) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        if let Some(a) = &self.frontmost_app {
            parts.push(format!("front app {}", clip(a, 40)));
        }
        if let Some(t) = &self.window_title {
            if !t.is_empty() {
                parts.push(format!("window \"{}\"", clip(t, 60)));
            }
        }
        if let Some(u) = &self.browser_url {
            parts.push(format!("url {}", clip(u, 80)));
        }
        if let Some(t) = &self.tab_title {
            if !t.is_empty() && self.window_title.as_deref() != Some(t.as_str()) {
                parts.push(format!("tab \"{}\"", clip(t, 60)));
            }
        }
        if let Some(s) = &self.selected_text {
            if !s.is_empty() {
                parts.push(format!("selected \"{}\"", clip(s, 60)));
            }
        }
        if let Some(t) = &self.last_target {
            let k = match t.kind {
                TargetKind::App => "app",
                TargetKind::Tab => "tab",
                TargetKind::Window => "window",
                TargetKind::Url => "url",
            };
            parts.push(format!("last target {k} {}", clip(&t.name, 60)));
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join("; "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_the_computer_names_is_one() {
        assert!(is_browser("Helium"));
        assert!(!is_browser("Nebula Surf"));
        learn_browsers(["Nebula Surf".to_string()]);
        assert!(is_browser("nebula surf") && is_learned_browser("Nebula Surf"));
        assert!(!is_browser("Nebula"));
    }

    #[test]
    fn browser_names() {
        assert!(is_browser("Google Chrome"));
        assert!(is_browser("Microsoft Edge"));
        assert!(is_browser("firefox"));
        assert!(!is_browser("Notes"));
        assert!(!is_browser("Chromatic"));
    }

    #[test]
    fn compact_line_lists_known_fields_only() {
        assert_eq!(ContextSnapshot::default().compact_line(), None);
        let c = ContextSnapshot {
            frontmost_app: Some("Safari".into()),
            browser_url: Some("https://example.com/a".into()),
            tab_title: Some("Example".into()),
            last_target: Some(LastTarget {
                kind: TargetKind::App,
                name: "Notes".into(),
                age_s: 3,
            }),
            ..Default::default()
        };
        assert_eq!(
            c.compact_line().unwrap(),
            "front app Safari; url https://example.com/a; tab \"Example\"; last target app Notes"
        );
    }
}
