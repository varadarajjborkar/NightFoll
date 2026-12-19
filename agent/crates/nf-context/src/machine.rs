//! The machine buckets: what is installed, running, open and on screen.
//!
//! Every field is built from read-only sources: the executor getters
//! `app_list_running`, `window_list` and `browser_tab_list`, a read of the
//! application folders, and (optionally) the names of the newest files in the
//! user's Downloads, Desktop and Documents folders. Nothing here holds window
//! contents: only titles, which the executors already return.

use nf_core_types::{is_browser, ToolOutcome};
use serde_json::Value;

/// One window of an application.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WinEntry {
    /// Window title (page text, treated as data).
    pub title: String,
    /// Display index the window is on, when the executor says.
    pub display: Option<u32>,
    /// Minimised.
    pub minimized: bool,
    /// The focused window of the front app.
    pub focused: bool,
}

/// A running application with its windows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppEntry {
    /// Application name.
    pub name: String,
    /// The frontmost application.
    pub frontmost: bool,
    /// Hidden (Cmd-H on macOS).
    pub hidden: bool,
    /// Number of separate running instances (processes) with this name.
    pub instances: u32,
    /// Windows, front to back as the executor lists them.
    pub windows: Vec<WinEntry>,
}

/// One browser tab.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TabEntry {
    /// 1-based position in the window.
    pub index: u32,
    /// Tab title.
    pub title: String,
    /// Address.
    pub url: String,
    /// The selected tab.
    pub active: bool,
}

/// Tabs of the front browser window.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TabsBucket {
    /// Browser name.
    pub browser: String,
    /// Tabs left to right.
    pub tabs: Vec<TabEntry>,
}

/// A recently changed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentFile {
    /// File name without its folder.
    pub name: String,
    /// Folder it is in (`Downloads`, `Desktop`, `Documents`).
    pub folder: String,
    /// Seconds since it was modified.
    pub age_s: u64,
}

/// What changed in the installed-app list since the previous scan.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InventorySummary {
    /// Number of installed apps now.
    pub count: usize,
    /// Installed since the previous scan.
    pub added: Vec<String>,
    /// Gone since the previous scan.
    pub removed: Vec<String>,
    /// No earlier scan existed (nothing to diff against).
    pub first_scan: bool,
}

/// All buckets, as of one refresh.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Machine {
    /// Running apps, front app first.
    pub apps: Vec<AppEntry>,
    /// Tabs of the front browser window.
    pub tabs: Option<TabsBucket>,
    /// Number of displays seen (highest window display index plus one).
    pub displays: Option<u32>,
    /// Installed-app summary.
    pub inventory: Option<InventorySummary>,
    /// Newest files.
    pub files: Vec<RecentFile>,
}

impl Machine {
    /// The frontmost app.
    pub fn front(&self) -> Option<&AppEntry> {
        self.apps.iter().find(|a| a.frontmost)
    }

    /// A running app by case-insensitive name.
    pub fn app(&self, name: &str) -> Option<&AppEntry> {
        self.apps
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(name.trim()))
    }

    /// Whether any bucket has content.
    pub fn is_empty(&self) -> bool {
        self.apps.is_empty()
            && self.tabs.is_none()
            && self.inventory.is_none()
            && self.files.is_empty()
    }

    /// Fold a `window_list` outcome into the app entries. Windows of apps
    /// that `app_list_running` did not list are added as apps (Windows lists
    /// processes without windows differently).
    pub fn apply_windows(&mut self, o: &ToolOutcome) {
        let Some(ws) = o.data.get("windows").and_then(Value::as_array) else {
            return;
        };
        for a in &mut self.apps {
            a.windows.clear();
        }
        let mut max_display: Option<u32> = None;
        for w in ws {
            let app = w.get("app").and_then(Value::as_str).unwrap_or("").trim();
            if app.is_empty() {
                continue;
            }
            let title = w
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let display = w
                .get("display")
                .and_then(Value::as_u64)
                .map(|d| d.min(64) as u32);
            if let Some(d) = display {
                max_display = Some(max_display.map_or(d, |m| m.max(d)));
            }
            let minimized = w.get("minimized").and_then(Value::as_bool).unwrap_or(false)
                || w.get("state").and_then(Value::as_str) == Some("minimized");
            let focused = w.get("focused").and_then(Value::as_bool).unwrap_or(false)
                || w.get("frontmost").and_then(Value::as_bool).unwrap_or(false);
            let entry = WinEntry {
                title,
                display,
                minimized,
                focused,
            };
            match self
                .apps
                .iter_mut()
                .find(|a| a.name.eq_ignore_ascii_case(app))
            {
                Some(a) => a.windows.push(entry),
                None => self.apps.push(AppEntry {
                    name: app.to_string(),
                    instances: 1,
                    windows: vec![entry],
                    ..Default::default()
                }),
            }
        }
        // Display indices may start at 0 or 1; the count is the span.
        self.displays = max_display.map(|m| if m == 0 { 1 } else { m });
    }

    /// Fold a `browser_tab_list` outcome in. Accepts the real shape (objects
    /// with `index`, `title`, `url`, `active`) and bare title strings.
    pub fn apply_tabs(&mut self, browser: &str, o: &ToolOutcome) {
        let Some(ts) = o.data.get("tabs").and_then(Value::as_array) else {
            return;
        };
        let mut tabs = Vec::new();
        for (i, t) in ts.iter().enumerate() {
            let e = match t {
                Value::String(s) => TabEntry {
                    index: i as u32 + 1,
                    title: s.clone(),
                    ..Default::default()
                },
                Value::Object(m) => TabEntry {
                    index: m
                        .get("index")
                        .and_then(Value::as_u64)
                        .map_or(i as u32 + 1, |x| x as u32),
                    title: m
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    url: m
                        .get("url")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    active: m.get("active").and_then(Value::as_bool).unwrap_or(false),
                },
                _ => continue,
            };
            tabs.push(e);
        }
        self.tabs = Some(TabsBucket {
            browser: browser.to_string(),
            tabs,
        });
    }
}

/// Apps from an `app_list_running` outcome, the front app first. Two entries
/// with the same name become one app with `instances` 2.
pub fn apps_from_running(o: &ToolOutcome) -> Vec<AppEntry> {
    let mut out: Vec<AppEntry> = Vec::new();
    let Some(list) = o.data.get("apps").and_then(Value::as_array) else {
        return out;
    };
    let front_name = o.data.get("frontmost").and_then(Value::as_str);
    for a in list {
        let Some(name) = a.get("name").and_then(Value::as_str) else {
            continue;
        };
        let frontmost = a.get("frontmost").and_then(Value::as_bool).unwrap_or(false);
        let hidden = a.get("hidden").and_then(Value::as_bool).unwrap_or(false);
        match out.iter_mut().find(|x| x.name.eq_ignore_ascii_case(name)) {
            Some(x) => {
                x.instances += 1;
                x.frontmost |= frontmost;
                x.hidden &= hidden;
            }
            None => out.push(AppEntry {
                name: name.to_string(),
                frontmost,
                hidden,
                instances: 1,
                windows: Vec::new(),
            }),
        }
    }
    if !out.iter().any(|a| a.frontmost) {
        if let Some(f) = front_name.filter(|f| *f != "none") {
            if let Some(a) = out.iter_mut().find(|a| a.name.eq_ignore_ascii_case(f)) {
                a.frontmost = true;
            }
        }
    }
    out.sort_by_key(|a| !a.frontmost);
    out
}

/// Whether `app` is a browser (the tab bucket applies).
pub fn is_browser_name(app: &str) -> bool {
    is_browser(app)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn outcome(key: &str, v: Value) -> ToolOutcome {
        let mut o = ToolOutcome::success("x");
        o.data.insert(key.into(), v);
        o
    }

    #[test]
    fn running_apps_merge_instances_and_put_front_first() {
        let o = outcome(
            "apps",
            json!([
                {"name": "Notes", "frontmost": false, "hidden": true},
                {"name": "Chrome", "frontmost": true},
                {"name": "Chrome", "frontmost": false}
            ]),
        );
        let apps = apps_from_running(&o);
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].name, "Chrome");
        assert_eq!(apps[0].instances, 2);
        assert!(apps[1].hidden);
    }

    #[test]
    fn windows_attach_to_apps_in_both_executor_shapes() {
        let mut m = Machine {
            apps: apps_from_running(&outcome(
                "apps",
                json!([{"name": "Safari", "frontmost": true}]),
            )),
            ..Default::default()
        };
        m.apply_windows(&outcome(
            "windows",
            json!([
                {"app": "Safari", "title": "Inbox", "display": 1, "focused": true},
                {"app": "Safari", "title": "Docs", "display": 2, "minimized": true},
                {"app": "Notes", "title": "Todo", "display": 1, "state": "minimized", "frontmost": false}
            ]),
        ));
        let s = m.app("safari").unwrap();
        assert_eq!(s.windows.len(), 2);
        assert!(s.windows[0].focused && s.windows[1].minimized);
        assert!(m.app("Notes").unwrap().windows[0].minimized);
        assert_eq!(m.displays, Some(2));
    }

    #[test]
    fn tabs_accept_objects_and_strings() {
        let mut m = Machine::default();
        m.apply_tabs(
            "Safari",
            &outcome(
                "tabs",
                json!([{"index": 1, "title": "A", "url": "https://a.com", "active": false},
                       {"index": 2, "title": "B", "url": "https://b.com", "active": true}]),
            ),
        );
        let t = m.tabs.clone().unwrap();
        assert_eq!(t.tabs.len(), 2);
        assert!(t.tabs[1].active);
        m.apply_tabs("Safari", &outcome("tabs", json!(["X", "Y"])));
        assert_eq!(m.tabs.unwrap().tabs[1].title, "Y");
    }
}
