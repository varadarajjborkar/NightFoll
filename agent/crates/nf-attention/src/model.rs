//! The attention view: one ranked list of what the user is looking at.
//!
//! Built per request from cheap reads (the executor's `attention_read`): the frontmost app and
//! its focused window, then the other windows that are visible on screen by z-order and visible
//! area, then (for names only) recently used, running and installed apps. The window that runs
//! NightFoll itself (the terminal in a demo) is visible but never the thing the user means by
//! "it" or "the browser", so it ranks after every other visible window.

use nf_core_types::is_browser;
use nf_screen::{parse_tree, Element};
use serde_json::Value;

/// A rectangle in screen points, top-left origin.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub w: f64,
    /// Height.
    pub h: f64,
}

impl Rect {
    /// The centre point.
    pub fn center(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// Whether the point is inside.
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }

    /// Area of the intersection with `o`.
    pub fn overlap(&self, o: &Rect) -> f64 {
        let w = (self.x + self.w).min(o.x + o.w) - self.x.max(o.x);
        let h = (self.y + self.h).min(o.y + o.h) - self.y.max(o.y);
        if w > 0.0 && h > 0.0 {
            w * h
        } else {
            0.0
        }
    }

    /// Area.
    pub fn area(&self) -> f64 {
        self.w.max(0.0) * self.h.max(0.0)
    }
}

/// Visible fraction of each window, front to back: the share of its area not covered by a window
/// in front of it. Rectangles are the window bounds; transparency is ignored. Exact for any
/// number of windows (area of a union by coordinate compression).
pub fn visible_fractions(rects: &[Rect]) -> Vec<f64> {
    let mut out = Vec::with_capacity(rects.len());
    for (i, r) in rects.iter().enumerate() {
        let area = r.area();
        if area <= 0.0 {
            out.push(0.0);
            continue;
        }
        let covers: Vec<Rect> = rects[..i]
            .iter()
            .filter_map(|c| {
                let x0 = r.x.max(c.x);
                let y0 = r.y.max(c.y);
                let x1 = (r.x + r.w).min(c.x + c.w);
                let y1 = (r.y + r.h).min(c.y + c.h);
                (x1 > x0 && y1 > y0).then_some(Rect {
                    x: x0,
                    y: y0,
                    w: x1 - x0,
                    h: y1 - y0,
                })
            })
            .collect();
        out.push(1.0 - union_area(&covers) / area);
    }
    out
}

fn union_area(rs: &[Rect]) -> f64 {
    if rs.is_empty() {
        return 0.0;
    }
    let mut xs: Vec<f64> = rs.iter().flat_map(|r| [r.x, r.x + r.w]).collect();
    xs.sort_by(|a, b| a.total_cmp(b));
    xs.dedup();
    let mut total = 0.0;
    for p in xs.windows(2) {
        let (x0, x1) = (p[0], p[1]);
        let mut spans: Vec<(f64, f64)> = rs
            .iter()
            .filter(|r| r.x <= x0 && r.x + r.w >= x1)
            .map(|r| (r.y, r.y + r.h))
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut covered = 0.0;
        let mut end = f64::MIN;
        for (a, b) in spans {
            let a = a.max(end);
            if b > a {
                covered += b - a;
                end = b;
            }
        }
        total += covered * (x1 - x0);
    }
    total
}

/// One window of the view.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WindowView {
    /// Window-server id.
    pub id: u64,
    /// Process id.
    pub pid: i64,
    /// App name.
    pub app: String,
    /// Window title (page title for a browser).
    pub title: String,
    /// Bounds on screen.
    pub bounds: Rect,
    /// Position in the window server's front-to-back order (0 is the top window).
    pub z: usize,
    /// Share of the area that is not covered, 0 to 1.
    pub visible: f64,
    /// The focused window of the frontmost app.
    pub front: bool,
    /// Minimised or hidden.
    pub minimized: bool,
    /// The window runs NightFoll itself.
    pub host: bool,
    /// Page address of a browser window, when the executor could read it.
    pub url: Option<String>,
    /// Elements read from the window (empty when the window was not read).
    pub elements: Vec<Element>,
}

impl WindowView {
    /// Whether the window can be seen at all.
    pub fn is_visible(&self) -> bool {
        !self.minimized && self.visible >= 0.08
    }

    /// Whether the app is a web browser.
    pub fn is_browser(&self) -> bool {
        is_browser(&self.app)
    }

    /// Visible area in square points.
    pub fn visible_area(&self) -> f64 {
        self.bounds.area() * self.visible
    }
}

/// What the executor reported: windows front to back plus the trees it read.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    /// Name of the frontmost app.
    pub front_app: String,
    /// Windows, front to back.
    pub windows: Vec<WindowView>,
}

fn num(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}

impl Snapshot {
    /// Parse the data of an `attention_read` result:
    /// `{"front": {"app", "pid"}, "windows": [{id, pid, app, title, x, y, w, h, visible, focused,
    /// minimized, url}], "trees": [{"window": id, "tree": "e1 Button ..."}]}`.
    pub fn from_value(v: &Value) -> Self {
        let front_app = v
            .pointer("/front/app")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut windows: Vec<WindowView> = v
            .get("windows")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .enumerate()
                    .map(|(z, w)| WindowView {
                        id: w.get("id").and_then(Value::as_u64).unwrap_or(z as u64),
                        pid: w.get("pid").and_then(Value::as_i64).unwrap_or(0),
                        app: w
                            .get("app")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        title: w
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        bounds: Rect {
                            x: num(w, "x"),
                            y: num(w, "y"),
                            w: num(w, "w"),
                            h: num(w, "h"),
                        },
                        z,
                        visible: w.get("visible").and_then(Value::as_f64).unwrap_or(1.0),
                        front: w.get("focused").and_then(Value::as_bool).unwrap_or(false),
                        minimized: w.get("minimized").and_then(Value::as_bool).unwrap_or(false),
                        host: false,
                        url: w
                            .get("url")
                            .and_then(Value::as_str)
                            .filter(|u| !u.is_empty())
                            .map(str::to_string),
                        elements: Vec::new(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        if let Some(trees) = v.get("trees").and_then(Value::as_array) {
            for t in trees {
                let id = t.get("window").and_then(Value::as_u64);
                let text = t.get("tree").and_then(Value::as_str).unwrap_or("");
                if let Some(w) = windows.iter_mut().find(|w| Some(w.id) == id) {
                    w.elements = parse_tree(text);
                }
            }
        }
        Self { front_app, windows }
    }
}

/// How an app name stands on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppState {
    /// An app with a visible window.
    Visible,
    /// Running, no visible window.
    Running,
    /// Installed, not running.
    Installed,
    /// Not known.
    Unknown,
}

/// Inputs that are not read from the screen.
#[derive(Debug, Clone, Default)]
pub struct Inputs {
    /// Apps that run NightFoll (the terminal).
    pub host_apps: Vec<String>,
    /// Apps acted on recently, newest first.
    pub recent: Vec<String>,
    /// Running app names.
    pub running: Vec<String>,
    /// Installed app names.
    pub installed: Vec<String>,
}

/// The ranked view.
#[derive(Debug, Clone, Default)]
pub struct Attention {
    pub(crate) front_app: String,
    pub(crate) windows: Vec<WindowView>,
    pub(crate) inputs: Inputs,
}

/// Whether the centre of `e` is inside `b`. An element with no frame, or a window whose bounds
/// were not read, passes: there is nothing to compare.
pub fn within(b: &Rect, e: &nf_screen::Element) -> bool {
    let Some((x, y, w, h)) = e.frame else {
        return true;
    };
    if b.w <= 0.0 || b.h <= 0.0 {
        return true;
    }
    let (cx, cy) = (x as f64 + w as f64 / 2.0, y as f64 + h as f64 / 2.0);
    cx >= b.x - 2.0 && cx <= b.x + b.w + 2.0 && cy >= b.y - 2.0 && cy <= b.y + b.h + 2.0
}

/// Whether two names mean the same app ("Chrome" and "Google Chrome").
pub fn same_app_name(a: &str, b: &str) -> bool {
    same_app(a, b)
}

fn same_app(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim().to_lowercase(), b.trim().to_lowercase());
    !a.is_empty()
        && (a == b
            || a.strip_prefix("google ") == Some(b.as_str())
            || b.strip_prefix("google ") == Some(a.as_str()))
}

impl Attention {
    /// Rank the windows of `snap`. Visible windows come first: the frontmost app's focused
    /// window (unless it is the host), then the rest by z-order with mostly hidden windows
    /// last; host windows follow, then everything that cannot be seen.
    pub fn build(snap: Snapshot, inputs: Inputs) -> Self {
        let mut windows = snap.windows;
        for w in &mut windows {
            w.host = inputs.host_apps.iter().any(|h| same_app(h, &w.app));
        }
        let front_app = snap.front_app;
        let key = |w: &WindowView| {
            let tier = if !w.is_visible() {
                3
            } else if w.host {
                2
            } else if w.front || (same_app(&w.app, &front_app) && w.z == 0) {
                0
            } else if w.visible < 0.25 {
                1
            } else {
                0
            };
            // The front window leads its tier; the rest keep z-order.
            let lead = usize::from(!(w.front && tier == 0));
            (tier, lead, w.z)
        };
        windows.sort_by_key(key);
        Self {
            front_app,
            windows,
            inputs,
        }
    }

    /// An empty view (nothing could be read).
    pub fn empty() -> Self {
        Self::default()
    }

    /// Whether any window is known.
    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    /// Name of the frontmost app.
    pub fn front_app(&self) -> &str {
        &self.front_app
    }

    /// All windows, best first.
    pub fn windows(&self) -> &[WindowView] {
        &self.windows
    }

    /// The visible windows that are not the host, best first.
    pub fn visible(&self) -> impl Iterator<Item = &WindowView> {
        self.windows.iter().filter(|w| w.is_visible() && !w.host)
    }

    /// The window the user means with "it", "this" or "here": the best visible window that is
    /// not the host. `None` when only the host (or nothing) is visible.
    pub fn attended(&self) -> Option<&WindowView> {
        let first = self.visible().next()?;
        Some(self.under_bubble(first).unwrap_or(first))
    }

    /// The window a small one of the same app lies on. A browser's "Restore pages?" is a window
    /// of its own; what the user looks at and means is still the page behind it.
    fn under_bubble(&self, small: &WindowView) -> Option<&WindowView> {
        let area = |r: &Rect| r.w * r.h;
        self.visible().find(|big| {
            big.id != small.id
                && big.pid == small.pid
                && area(&small.bounds) > 0.0
                && area(&small.bounds) * 4.0 < area(&big.bounds)
                && small.bounds.overlap(&big.bounds) > 0.6 * area(&small.bounds)
        })
    }

    /// The elements of the attended window, then those of the small windows that lie on it, each
    /// led by a `Dialog`, so that they can be named and closed and are not taken for the page.
    pub fn attended_elements(&self) -> Vec<nf_screen::Element> {
        let Some(main) = self.attended() else {
            return Vec::new();
        };
        let mut out = Self::elements_in(main);
        for w in self.visible().filter(|w| w.id != main.id) {
            if self.under_bubble(w).is_some_and(|m| m.id == main.id) {
                let mut els = Self::elements_in(w);
                if let Some(root) = els.first_mut() {
                    root.role = "Dialog".into();
                }
                out.extend(els);
            }
        }
        out
    }

    /// The elements of `w` that lie in its window. A tree can name things outside it (scrolled
    /// out of a page, or read from another window), and none of those may be pointed at.
    pub fn elements_in(w: &WindowView) -> Vec<nf_screen::Element> {
        w.elements
            .iter()
            .filter(|e| within(&w.bounds, e))
            .cloned()
            .collect()
    }

    /// The visible browser window to act on for "the browser" and "the tab".
    pub fn browser(&self) -> Option<&WindowView> {
        self.visible().find(|w| w.is_browser())
    }

    /// Whether the frontmost app is the host.
    pub fn front_is_host(&self) -> bool {
        self.inputs
            .host_apps
            .iter()
            .any(|h| same_app(h, &self.front_app))
    }

    /// How an app name stands: visible, running, installed or unknown (case folded).
    pub fn app_state(&self, name: &str) -> AppState {
        if self
            .windows
            .iter()
            .any(|w| w.is_visible() && same_app(&w.app, name))
        {
            AppState::Visible
        } else if self.inputs.running.iter().any(|r| same_app(r, name)) {
            AppState::Running
        } else if self.inputs.installed.iter().any(|r| same_app(r, name)) {
            AppState::Installed
        } else {
            AppState::Unknown
        }
    }

    /// Running app names.
    pub fn running(&self) -> &[String] {
        &self.inputs.running
    }

    /// Apps acted on recently, newest first.
    pub fn recent(&self) -> &[String] {
        &self.inputs.recent
    }

    /// Words worth biasing speech recognition and fuzzy matching towards: the visible labels,
    /// window titles and running app names, deduplicated, best window first.
    pub fn vocabulary(&self) -> Vec<String> {
        const MAX: usize = 160;
        let mut out: Vec<String> = Vec::new();
        let mut add = |s: &str| {
            let s = s.trim();
            if s.chars().count() < 2 || s.chars().count() > 40 {
                return;
            }
            if !out.iter().any(|o| o.eq_ignore_ascii_case(s)) && out.len() < MAX {
                out.push(s.to_string());
            }
        };
        for w in self.windows.iter().filter(|w| w.is_visible()) {
            add(&w.app);
            add(&w.title);
            for e in w.elements.iter().filter(|e| e.is_actionable()) {
                add(e.lead());
            }
        }
        for r in &self.inputs.running {
            add(r);
        }
        out
    }

    /// The `[attention]` block for the planner: front app, visible windows with their key
    /// visible labels. At most `max_chars` characters; empty when nothing is known.
    pub fn summary(&self, max_chars: usize) -> String {
        if self.windows.is_empty() {
            return String::new();
        }
        let mut s = String::from("[attention]\n");
        let attended = self.attended().map(|w| w.app.clone());
        s.push_str(&format!(
            "front: {}{}\n",
            self.front_app,
            if self.front_is_host() {
                " (runs NightFoll; the user means the other visible window)"
            } else {
                ""
            }
        ));
        if let Some(a) = attended {
            s.push_str(&format!("attended: {a}\n"));
        }
        for w in self.visible().take(3) {
            let labels: Vec<&str> = w
                .elements
                .iter()
                .filter(|e| e.is_actionable() && !e.is_text_input())
                .map(Element::lead)
                .filter(|l| !l.is_empty() && l.chars().count() <= 24)
                .take(8)
                .collect();
            let title: String = w.title.chars().take(50).collect();
            s.push_str(&format!("window: {} \"{}\"", w.app, title));
            if !labels.is_empty() {
                s.push_str(&format!(" shows {}", labels.join(", ")));
            }
            s.push('\n');
        }
        if s.chars().count() > max_chars {
            s = s.chars().take(max_chars.saturating_sub(1)).collect();
            s.push('\n');
        }
        s.trim_end().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn visible_fraction_is_exact_for_overlaps() {
        let f = visible_fractions(&[
            r(0.0, 0.0, 100.0, 100.0),
            r(0.0, 0.0, 100.0, 100.0),
            r(50.0, 0.0, 100.0, 100.0),
        ]);
        assert!((f[0] - 1.0).abs() < 1e-9);
        assert!(f[1] < 1e-9);
        assert!((f[2] - 0.5).abs() < 1e-9);
        // two windows in front that overlap each other cover the area once
        let f = visible_fractions(&[
            r(0.0, 0.0, 60.0, 100.0),
            r(40.0, 0.0, 60.0, 100.0),
            r(0.0, 0.0, 100.0, 100.0),
        ]);
        assert!(f[2] < 1e-9);
    }

    fn win(app: &str, title: &str, z: usize, visible: f64) -> Value {
        json!({"id": z + 1, "pid": 100 + z, "app": app, "title": title, "x": 0, "y": 0,
               "w": 1000, "h": 700, "visible": visible, "z": z})
    }

    #[test]
    fn a_front_window_keeps_its_place_with_no_tree_and_drops_what_lies_outside_it() {
        let snap = Snapshot::from_value(&json!({
            "front": {"app": "Google Chrome"},
            "windows": [
                {"id": 1, "pid": 1, "app": "Google Chrome", "title": "Choose", "x": 210, "y": 40, "w": 1020, "h": 760, "visible": 1.0, "focused": true},
                {"id": 2, "pid": 2, "app": "Code", "title": "project", "x": 0, "y": 30, "w": 1440, "h": 800, "visible": 0.3},
            ],
            "trees": [{"window": 2, "tree": "e20 Row \"project\" @60,119,120,22"}],
        }));
        let a = Attention::build(snap, Inputs::default());
        let w = a.attended().unwrap();
        assert_eq!(w.app, "Google Chrome");
        assert!(Attention::elements_in(w).is_empty());
        let mut chrome = w.clone();
        chrome.elements = nf_screen::parse_tree(
            "e1 Button \"Inside\" @300,300,100,40\ne2 Button \"Outside\" @60,119,120,22\ne3 Group \"nowhere\"",
        );
        let kept: Vec<String> = Attention::elements_in(&chrome)
            .into_iter()
            .map(|e| e.r#ref)
            .collect();
        assert_eq!(kept, ["e1", "e3"]);
    }

    #[test]
    fn a_small_window_of_the_same_app_does_not_hide_the_page_under_it() {
        let read = |pid: i64| {
            Attention::build(
                Snapshot::from_value(&json!({
                    "front": {"app": "Google Chrome"},
                    "windows": [
                        {"id": 1, "pid": pid, "app": "Google Chrome", "title": "Restore pages?", "x": 1054, "y": 125, "w": 320, "h": 238, "visible": 1.0, "focused": true},
                        {"id": 2, "pid": 7, "app": "Google Chrome", "title": "desk lamps", "x": 60, "y": 45, "w": 1320, "h": 755, "visible": 0.9},
                    ],
                    "trees": [
                        {"window": 1, "tree": "e1 Window \"Restore pages?\" @1054,125,320,238\n e2 Link \"usage statistics\" @1254,238,89,20"},
                        {"window": 2, "tree": "e9 WebArea \"desk lamps\" @60,188,1320,612\n e10 Link \"Best desk lamps\" @120,300,500,50"},
                    ],
                })),
                Inputs::default(),
            )
        };
        let a = read(7);
        assert_eq!(a.attended().unwrap().title, "desk lamps");
        let els = a.attended_elements();
        let refs: Vec<&str> = els.iter().map(|e| e.r#ref.as_str()).collect();
        assert_eq!(refs, ["e9", "e10", "e1", "e2"]);
        assert_eq!(els[2].role, "Dialog");
        // A small window of another app is its own.
        assert_eq!(read(8).attended().unwrap().title, "Restore pages?");
    }

    #[test]
    fn the_host_terminal_ranks_after_the_browser_behind_it() {
        let snap = Snapshot::from_value(&json!({
            "front": {"app": "Terminal"},
            "windows": [
                {"id": 1, "pid": 1, "app": "Terminal", "title": "nightfoll", "x": 0, "y": 0, "w": 600, "h": 400, "visible": 1.0, "focused": true},
                win("Comet", "YouTube", 1, 0.7),
                win("Notes", "Todo", 2, 0.05),
            ],
        }));
        let a = Attention::build(
            snap,
            Inputs {
                host_apps: vec!["Terminal".into()],
                ..Inputs::default()
            },
        );
        assert_eq!(a.front_app(), "Terminal");
        assert!(a.front_is_host());
        assert_eq!(a.attended().unwrap().app, "Comet");
        assert_eq!(a.browser().unwrap().app, "Comet");
        // Notes is hardly visible: not attended; Terminal is ranked but not attended.
        let order: Vec<&str> = a.windows().iter().map(|w| w.app.as_str()).collect();
        assert_eq!(order, ["Comet", "Terminal", "Notes"]);
    }

    #[test]
    fn the_front_window_leads_and_mostly_hidden_windows_trail() {
        let snap = Snapshot::from_value(&json!({
            "front": {"app": "Safari"},
            "windows": [
                win("Mail", "Inbox", 0, 0.1),
                {"id": 7, "pid": 7, "app": "Safari", "title": "News", "x": 0, "y": 0, "w": 800, "h": 600, "visible": 0.9, "focused": true, "z": 1},
                win("Notes", "A", 2, 0.6),
            ],
        }));
        let a = Attention::build(snap, Inputs::default());
        let order: Vec<&str> = a.windows().iter().map(|w| w.app.as_str()).collect();
        assert_eq!(order, ["Safari", "Notes", "Mail"]);
    }

    #[test]
    fn trees_attach_to_their_window_and_feed_the_vocabulary() {
        let snap = Snapshot::from_value(&json!({
            "front": {"app": "Google Chrome"},
            "windows": [{"id": 4, "pid": 4, "app": "Google Chrome", "title": "YouTube", "x": 0, "y": 0, "w": 900, "h": 600, "visible": 1.0, "focused": true, "url": "https://www.youtube.com/"}],
            "trees": [{"window": 4, "tree": "e1 Link \"Shorts\" @0,100,80,40\ne2 Link \"Subscriptions\" @0,150,80,40"}],
        }));
        let a = Attention::build(
            snap,
            Inputs {
                running: vec!["Google Chrome".into(), "Finder".into()],
                installed: vec!["Spotify".into()],
                ..Inputs::default()
            },
        );
        let v = a.vocabulary();
        for w in [
            "Google Chrome",
            "YouTube",
            "Shorts",
            "Subscriptions",
            "Finder",
        ] {
            assert!(v.iter().any(|x| x == w), "{w} in {v:?}");
        }
        assert_eq!(a.app_state("google chrome"), AppState::Visible);
        assert_eq!(a.app_state("Finder"), AppState::Running);
        assert_eq!(a.app_state("spotify"), AppState::Installed);
        assert_eq!(a.app_state("Zed"), AppState::Unknown);
        let s = a.summary(400);
        assert!(s.contains("Shorts") && s.starts_with("[attention]"), "{s}");
    }

    #[test]
    fn an_empty_read_gives_an_empty_view() {
        let a = Attention::build(Snapshot::from_value(&json!({})), Inputs::default());
        assert!(a.is_empty() && a.attended().is_none() && a.summary(300).is_empty());
    }
}
