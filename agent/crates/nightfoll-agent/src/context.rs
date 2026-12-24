//! The live context cache: front app, window title, browser tab and the last
//! action, kept ready so a request reads it without calling the executor.
//!
//! Sources are the executor's existing read-only getters (`app_list_running`,
//! `window_list`, `browser_tab_list`); nothing new is asked of either
//! executor. A refresh is bounded by short timeouts and never blocks the
//! request longer than the front-app call.

use nf_core_types::{
    is_browser, ContextSnapshot, LastCall, LastTarget, TargetKind, ToolCall, ToolOutcome,
};
use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Default)]
struct Inner {
    front: Option<(String, Instant)>,
    rich: Option<(Rich, Instant)>,
    last_call: Option<(ToolCall, Instant)>,
    last_target: Option<(TargetKind, String, Instant)>,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub(crate) struct Rich {
    pub window_title: Option<String>,
    pub browser_url: Option<String>,
    pub tab_title: Option<String>,
}

/// Cached context.
#[derive(Default)]
pub(crate) struct ContextCache {
    inner: Mutex<Inner>,
}

impl ContextCache {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Store the front app.
    pub fn set_front(&self, app: Option<String>) {
        let mut g = self.lock();
        let changed = g.front.as_ref().map(|f| &f.0) != app.as_ref();
        g.front = app.map(|a| (a, Instant::now()));
        if changed {
            g.rich = None;
        }
    }

    /// Store window and tab details.
    pub fn set_rich(&self, r: Rich) {
        self.lock().rich = Some((r, Instant::now()));
    }

    /// Record what ran, for "again", "it" and "the last one".
    pub fn record(&self, call: &ToolCall) {
        let mut g = self.lock();
        let now = Instant::now();
        if let Some((kind, name)) = target_of(call) {
            g.last_target = Some((kind, name, now));
        }
        g.last_call = Some((call.clone(), now));
    }

    /// Snapshot of everything still fresh enough.
    pub fn snapshot(&self, max_age: Duration, rich_max_age: Duration) -> ContextSnapshot {
        let g = self.lock();
        let mut s = ContextSnapshot::default();
        if let Some((a, t)) = &g.front {
            if t.elapsed() <= max_age {
                s.frontmost_app = Some(a.clone());
            }
        }
        if let Some((r, t)) = &g.rich {
            if t.elapsed() <= rich_max_age {
                s.window_title = r.window_title.clone();
                s.browser_url = r.browser_url.clone();
                s.tab_title = r.tab_title.clone();
            }
        }
        if let Some((k, n, t)) = &g.last_target {
            s.last_target = Some(LastTarget {
                kind: *k,
                name: n.clone(),
                age_s: t.elapsed().as_secs().min(u64::from(u32::MAX)) as u32,
            });
        }
        if let Some((c, t)) = &g.last_call {
            s.last_call = Some(LastCall {
                call: c.clone(),
                age_s: t.elapsed().as_secs().min(u64::from(u32::MAX)) as u32,
            });
        }
        s
    }
}

/// The thing a call acted on, when it acted on one.
fn target_of(call: &ToolCall) -> Option<(TargetKind, String)> {
    let a = &call.arguments;
    let s = |k: &str| a.get(k).and_then(Value::as_str).map(str::to_string);
    match call.name.as_str() {
        "app_open" | "app_focus" | "app_hide" => s("app").map(|n| (TargetKind::App, n)),
        "browser_open_url" | "browser_tab_new" => s("url").map(|n| (TargetKind::Url, n)),
        "browser_tab_switch" | "browser_tab_close" => s("match").map(|n| (TargetKind::Tab, n)),
        "window_focus" | "window_minimize" | "window_maximize" => {
            s("app").map(|n| (TargetKind::Window, n))
        }
        _ => None,
    }
}

/// Front app from an `app_list_running` outcome.
pub(crate) fn front_from(o: &ToolOutcome) -> Option<String> {
    if let Some(f) = o.data.get("frontmost").and_then(Value::as_str) {
        return (f != "none").then(|| nf_screen::without_marks(f).into_owned());
    }
    o.data.get("apps")?.as_array()?.iter().find_map(|a| {
        (a.get("frontmost").and_then(Value::as_bool) == Some(true))
            .then(|| {
                a.get("name")
                    .and_then(Value::as_str)
                    .map(|n| nf_screen::without_marks(n).into_owned())
            })
            .flatten()
    })
}

/// All running app names from an `app_list_running` outcome.
pub(crate) fn running_names(o: &ToolOutcome) -> Vec<String> {
    o.data
        .get("apps")
        .and_then(Value::as_array)
        .map(|v| {
            v.iter()
                .filter_map(|a| {
                    a.get("name")
                        .and_then(Value::as_str)
                        .map(|n| nf_screen::without_marks(n).into_owned())
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Active tab (title, url) from a `browser_tab_list` outcome.
pub(crate) fn active_tab(o: &ToolOutcome) -> Option<(String, String)> {
    o.data.get("tabs")?.as_array()?.iter().find_map(|t| {
        (t.get("active").and_then(Value::as_bool) == Some(true)).then(|| {
            (
                t.get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                t.get("url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            )
        })
    })
}

/// Title of the focused (else first) window from a `window_list` outcome.
pub(crate) fn front_window_title(o: &ToolOutcome) -> Option<String> {
    let w = o.data.get("windows")?.as_array()?;
    let pick = w
        .iter()
        .find(|x| x.get("focused").and_then(Value::as_bool) == Some(true))
        .or_else(|| w.first())?;
    pick.get("title")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

/// Whether `app` is a browser (re-exported for the agent).
pub(crate) fn browser(app: &str) -> bool {
    is_browser(app)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn snapshot_respects_age_and_records_targets() {
        let c = ContextCache::default();
        assert_eq!(
            c.snapshot(Duration::from_secs(3), Duration::from_secs(20)),
            ContextSnapshot::default()
        );
        c.set_front(Some("Safari".into()));
        c.record(&ToolCall::new("app_open", json!({"app": "Notes"})));
        let s = c.snapshot(Duration::from_secs(3), Duration::from_secs(20));
        assert_eq!(s.frontmost_app.as_deref(), Some("Safari"));
        assert_eq!(
            s.last_target.as_ref().map(|t| t.name.as_str()),
            Some("Notes")
        );
        assert_eq!(
            s.last_call.as_ref().map(|t| t.call.name.as_str()),
            Some("app_open")
        );
        // zero max age: the front app is stale, the last target stays
        let s = c.snapshot(Duration::ZERO, Duration::ZERO);
        std::thread::sleep(Duration::from_millis(2));
        let s2 = c.snapshot(Duration::ZERO, Duration::ZERO);
        assert!(s2.frontmost_app.is_none() && s.last_target.is_some());
    }

    #[test]
    fn parses_getters() {
        let mut o = ToolOutcome::success("x");
        o.data.insert(
            "tabs".into(),
            json!([{"title": "A", "url": "https://a", "active": false}, {"title": "B", "url": "https://b", "active": true}]),
        );
        assert_eq!(active_tab(&o), Some(("B".into(), "https://b".into())));
        let mut o = ToolOutcome::success("x");
        o.data.insert(
            "windows".into(),
            json!([{"title": "", "focused": false}, {"title": "Doc", "focused": true}]),
        );
        assert_eq!(front_window_title(&o).as_deref(), Some("Doc"));
    }
}
