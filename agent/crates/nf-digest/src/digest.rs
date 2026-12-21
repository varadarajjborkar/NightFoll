//! The screen digest: a few hundred tokens that say what is on the screen in terms any app
//! shares (regions, lists with their row counts, tabs, fields, dialogs, focus, what just
//! happened), built from the executor's `ui_tree` text alone. Nothing here knows an app or a site:
//! regions come from the window geometry, lists from columns of alike elements, and the kind of
//! each control from its role and from the generic affordance classifier of `nf-screen`.

use crate::ids::{IdEntry, IdMemory};
use nf_screen::{classify, parse_tree, Affordance, Element};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::time::Instant;

/// Characters per token, the estimate the other prompt blocks use.
const CHARS_PER_TOKEN: f64 = 3.4;

/// Estimated tokens of `s`.
pub fn est_tokens(s: &str) -> usize {
    (s.chars().count() as f64 / CHARS_PER_TOKEN).ceil() as usize
}

/// A tab of the front browser window (from `browser_tab_list`).
#[derive(Debug, Clone, PartialEq)]
pub struct TabInfo {
    /// Index to pass to `browser_tab_switch` (1-based, as the context block shows it).
    pub index: usize,
    /// Tab title.
    pub title: String,
    /// The active tab.
    pub active: bool,
}

/// One earlier action of this request or the last ones, with its outcome.
#[derive(Debug, Clone, PartialEq)]
pub struct Fact {
    /// The call, short (`ui_click{"ref":"l3"}`).
    pub call: String,
    /// Whether it worked.
    pub ok: bool,
    /// The executor's one-line summary.
    pub note: String,
}

/// What the digest is built from.
#[derive(Debug, Clone, Default)]
pub struct DigestInput<'a> {
    /// The `tree` text of a `ui_tree` result (Mac, Windows or phone).
    pub tree: &'a str,
    /// Front app, if known.
    pub front_app: Option<&'a str>,
    /// Focused window title, if known.
    pub window_title: Option<&'a str>,
    /// The user's words: rows and controls they name are listed first.
    pub request: &'a str,
    /// How old the tree is, in milliseconds.
    pub tree_age_ms: Option<u64>,
    /// Tabs of the front browser window, when known.
    pub tabs: &'a [TabInfo],
    /// Windows or banners that wait for a choice.
    pub waiting: &'a [String],
    /// The last few actions, oldest first.
    pub recent: &'a [Fact],
    /// Screen size (the phone has no window element).
    pub screen: Option<(i64, i64)>,
}

/// Limits of the digest.
#[derive(Debug, Clone, PartialEq)]
pub struct DigestOpts {
    /// Hard cap in estimated tokens.
    pub budget_tokens: usize,
    /// Add a one-line legend of the ids (for a planner that was not trained with the digest).
    pub legend: bool,
}

impl Default for DigestOpts {
    fn default() -> Self {
        Self {
            budget_tokens: 600,
            legend: false,
        }
    }
}

/// The legend line.
pub const LEGEND: &str = "ids: pass one as the ref of ui_click or ui_type (l list row, t tab, b button, f field, c toggle, d dialog button, m menu item); to type, give the field id. Use an id only for what the request names or points at; * only marks what is selected, it is not a reason to click. A request that names nothing here (again, yes, okay, that one, with no earlier action to repeat) is not about these ids: reply or ask what is meant. If two or more fit the request equally, or there is nothing to act on, ask one short question instead of guessing.";

/// Added when the request names a tab on the screen.
pub const TAB_LEGEND: &str = "[named]: the request names that tab (said by sound, spacing and case do not matter). Switch to it or close it with browser_tab_switch or browser_tab_close (index: its t number, or match: its title; browser stays empty unless a browser is named), never app_open, app_quit or browser_open_url for that name.";

/// The digest and what it cost.
#[derive(Debug, Clone, Default)]
pub struct Digest {
    /// Text for the planner prompt; empty when there is nothing to say.
    pub text: String,
    /// Estimated tokens of `text`.
    pub tokens: usize,
    /// Microseconds spent building it from the parsed text.
    pub build_us: u64,
    /// Elements in the tree.
    pub elements: usize,
    /// Elements that got an id.
    pub cited: usize,
    /// Which shrink level fit the budget (0 is the fullest).
    pub level: usize,
    /// The ids in the text and the refs they mean now.
    pub entries: Vec<IdEntry>,
    /// What the screen means for the choice of tools.
    pub hints: crate::retrieve::ScreenHints,
}

impl Digest {
    /// The entry an id names, if it is in this digest.
    pub fn resolve(&self, id: &str) -> Option<&IdEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Replace a digest id in a tool call's `ref` argument by the executor ref it names.
    /// Returns whether something was replaced. Anything that is not a digest id is left alone.
    pub fn rewrite_ref(&self, args: &mut serde_json::Value) -> bool {
        let Some(r) = args.get("ref").and_then(|v| v.as_str()) else {
            return false;
        };
        let Some(e) = self.resolve(r.trim()) else {
            return false;
        };
        let new = e.r#ref.clone();
        args["ref"] = serde_json::Value::String(new);
        true
    }
}

/// Builds digests and keeps the ids stable between them.
#[derive(Debug, Clone, Default)]
pub struct Digester {
    mem: IdMemory,
    /// Limits.
    pub opts: DigestOpts,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Tab,
    Field,
    Toggle,
    Button,
    Row,
    Bubble,
    Menu,
    Text,
    Other,
}

type Rect = (i64, i64, i64, i64);

/// (rows shown, controls shown, label length) per shrink level.
const LEVELS: [(usize, usize, usize); 5] =
    [(8, 12, 44), (6, 8, 36), (4, 6, 30), (3, 4, 24), (2, 2, 18)];

const STOP: &[&str] = &[
    "the", "a", "an", "to", "of", "on", "in", "and", "please", "can", "you", "could", "named",
    "called", "that", "this", "one", "go", "open", "click", "press", "tap", "select", "choose",
    "pick", "any", "some", "for", "with", "it", "switch", "then", "other", "my", "me", "is", "at",
    "up", "down", "close", "scroll", "hit", "show", "turn",
];

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn request_words(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in words(s) {
        if !STOP.contains(&w.as_str()) && !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

/// Words of the request that a label shares (a word of four or more letters also matches a
/// longer label word that starts with it).
fn overlap(label: &str, req: &[String]) -> usize {
    let lw = words(label);
    req.iter()
        .filter(|r| {
            lw.iter()
                .any(|l| l == *r || (r.chars().count() >= 4 && l.starts_with(r.as_str())))
        })
        .count()
}

/// One line, no quotes or control characters, clipped.
fn clean(s: &str, max: usize) -> String {
    let mut out = String::new();
    let mut sp = true;
    for c in s.chars() {
        let c = match c {
            '"' => '\'',
            c if c.is_control() => ' ',
            c => c,
        };
        if c == ' ' {
            if sp {
                continue;
            }
            sp = true;
        } else {
            sp = false;
        }
        out.push(c);
    }
    let out = out.trim().to_string();
    if out.chars().count() > max {
        let mut t: String = out.chars().take(max.saturating_sub(3)).collect();
        t.push_str("...");
        t
    } else {
        out
    }
}

fn is_overlay_role(e: &Element) -> bool {
    matches!(
        e.role.as_str(),
        "Sheet" | "Dialog" | "Alert" | "Popover" | "Menu" | "Drawer" | "Window"
    )
}

fn kind_of(e: &Element, aff: Affordance) -> Kind {
    match aff {
        Affordance::Tab => return Kind::Tab,
        Affordance::MessageBubble => return Kind::Bubble,
        Affordance::ChatRow | Affordance::ListRow => return Kind::Row,
        Affordance::MenuAction(_) => return Kind::Menu,
        Affordance::SearchField | Affordance::MessageComposer => return Kind::Field,
        Affordance::SendButton
        | Affordance::ToolbarButton
        | Affordance::DialogButton
        | Affordance::Reaction => return Kind::Button,
        Affordance::Unknown => {}
    }
    match e.role.as_str() {
        "Tab" | "TabItem" => Kind::Tab,
        "TextField" | "TextArea" | "SearchField" | "ComboBox" | "Edit" => Kind::Field,
        "CheckBox" | "Switch" | "RadioButton" | "PopUpButton" | "Slider" | "DisclosureTriangle" => {
            Kind::Toggle
        }
        "Row" | "Cell" | "ListItem" => Kind::Row,
        "Button" | "Link" | "Hyperlink" | "MenuButton" | "SplitButton" | "ToolbarButton"
        | "Image" => Kind::Button,
        "MenuItem" => Kind::Menu,
        "StaticText" | "Text" => Kind::Text,
        _ => Kind::Other,
    }
}

fn overlap_area(a: Rect, b: Rect) -> i64 {
    let w = (a.0 + a.2).min(b.0 + b.2) - a.0.max(b.0);
    let h = (a.1 + a.3).min(b.1 + b.3) - a.1.max(b.1);
    if w > 0 && h > 0 {
        w * h
    } else {
        0
    }
}

fn contains(outer: Rect, inner: Rect) -> bool {
    inner.0 >= outer.0 - 2
        && inner.1 >= outer.1 - 2
        && inner.0 + inner.2 <= outer.0 + outer.2 + 2
        && inner.1 + inner.3 <= outer.1 + outer.3 + 2
}

fn window_rect(els: &[Element], screen: Option<(i64, i64)>) -> Option<Rect> {
    if let Some(f) = els
        .iter()
        .find(|e| e.role == "Window" && e.frame.is_some_and(|f| f.2 > 100 && f.3 > 100))
        .and_then(|e| e.frame)
    {
        return Some(f);
    }
    if let Some((w, h)) = screen {
        return Some((0, 0, w, h));
    }
    let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for f in els.iter().filter_map(|e| e.frame) {
        x0 = x0.min(f.0);
        y0 = y0.min(f.1);
        x1 = x1.max(f.0 + f.2);
        y1 = y1.max(f.1 + f.3);
    }
    (x1 > x0 && y1 > y0).then_some((x0, y0, x1 - x0, y1 - y0))
}

struct Cluster {
    x: i64,
    w: i64,
    members: Vec<usize>,
}

/// Group elements that stand in one column: same left edge and about the same width.
fn columns(els: &[Element], idxs: &[usize]) -> Vec<Cluster> {
    let mut out: Vec<Cluster> = Vec::new();
    for &i in idxs {
        let Some(f) = els[i].frame else { continue };
        match out
            .iter_mut()
            .find(|c| (f.0 - c.x).abs() <= 10 && (f.2 - c.w).abs() <= (c.w / 4).max(24))
        {
            Some(c) => c.members.push(i),
            None => out.push(Cluster {
                x: f.0,
                w: f.2,
                members: vec![i],
            }),
        }
    }
    out
}

/// Where a printed element sits.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Zone {
    Toolbar,
    Side,
    Main,
}

struct Ctx<'a> {
    els: &'a [Element],
    win: Option<Rect>,
    req: Vec<String>,
}

impl Ctx<'_> {
    fn on_screen(&self, e: &Element) -> bool {
        match (self.win, e.frame) {
            (Some(w), Some(f)) => overlap_area(w, f) > 0,
            _ => true,
        }
    }

    fn is_toolbar(&self, e: &Element) -> bool {
        let (Some(w), Some(f)) = (self.win, e.frame) else {
            return false;
        };
        f.1 + f.3 / 2 < w.1 + (w.3 / 14).max(64)
    }
}

struct Render<'a> {
    mem: IdMemory,
    seen: HashMap<String, usize>,
    entries: Vec<IdEntry>,
    els: &'a [Element],
}

impl Render<'_> {
    fn id(&mut self, prefix: char, idx: usize, key_label: &str) -> String {
        let e = &self.els[idx];
        let occ = self
            .seen
            .entry(format!("{prefix}|{}|{}", e.role, key_label))
            .or_insert(0);
        let key = format!("{}|{}|{}", e.role, key_label.to_lowercase(), occ);
        *occ += 1;
        let id = self.mem.id_for(prefix, &key);
        self.entries.push(IdEntry {
            id: id.clone(),
            r#ref: e.r#ref.clone(),
            role: e.role.clone(),
            label: e.label.clone(),
        });
        id
    }
}

fn field_state(e: &Element) -> String {
    let secret = {
        let l = e.label.to_lowercase();
        l.contains("password") || l.contains("passcode") || l.contains("secret")
    };
    if secret {
        return "hidden".into();
    }
    if e.value.trim().is_empty() {
        "empty".into()
    } else {
        format!("text \"{}\"", clean(&e.value, 24))
    }
}

fn spaced(s: String) -> String {
    if s.is_empty() {
        s
    } else {
        format!(" {s}")
    }
}

fn toggle_state(e: &Element) -> String {
    match e.role.as_str() {
        "PopUpButton" | "Slider" | "ComboBox" => {
            if e.value.trim().is_empty() {
                String::new()
            } else {
                format!("= {}", clean(&e.value, 20))
            }
        }
        _ => {
            let on = e.selected
                || e.checked
                || matches!(
                    e.value.trim().to_lowercase().as_str(),
                    "1" | "true" | "on" | "yes"
                );
            if on { "on" } else { "off" }.to_string()
        }
    }
}

impl Digester {
    /// New builder with the default limits.
    pub fn new() -> Self {
        Self::default()
    }

    /// Build the digest of `input`.
    pub fn build(&mut self, input: &DigestInput<'_>) -> Digest {
        let t0 = Instant::now();
        let els = parse_tree(input.tree);
        self.build_from(els, input, t0)
    }

    /// Build the digest from elements that are already parsed (`input.tree` is not read; the
    /// scrollable flags of the raw text are then unknown).
    pub fn build_elements(&mut self, els: Vec<Element>, input: &DigestInput<'_>) -> Digest {
        self.build_from(els, input, Instant::now())
    }

    fn build_from(&mut self, els: Vec<Element>, input: &DigestInput<'_>, t0: Instant) -> Digest {
        if els.is_empty() && input.tabs.is_empty() && input.recent.is_empty() {
            return Digest::default();
        }
        self.mem.for_app(input.front_app.unwrap_or(""));
        let an = classify(&els);
        let cx = Ctx {
            els: &els,
            win: window_rect(&els, input.screen),
            req: request_words(input.request),
        };
        let scrollable: HashSet<usize> = input
            .tree
            .lines()
            .enumerate()
            .filter(|(_, l)| l.trim_end().ends_with("scrollable]") || l.contains("scrollable"))
            .map(|(i, _)| i)
            .collect();
        let model = Model::new(&cx, &an, &scrollable);
        let mut best: Option<(String, Render, usize)> = None;
        for (level, &(rows, controls, label)) in LEVELS.iter().enumerate() {
            let mut r = Render {
                mem: self.mem.clone(),
                seen: HashMap::new(),
                entries: Vec::new(),
                els: &els,
            };
            let text = model.render(&mut r, input, rows, controls, label);
            let fits = est_tokens(&text) <= self.opts.budget_tokens;
            best = Some((text, r, level));
            if fits {
                break;
            }
        }
        let (mut text, r, level) = best.expect("at least one level");
        let cap = (self.opts.budget_tokens as f64 * CHARS_PER_TOKEN) as usize;
        if text.chars().count() > cap {
            text = text.chars().take(cap).collect();
        }
        self.mem = r.mem.clone();
        let mut text = text.trim_end().to_string();
        if self.opts.legend && !r.entries.is_empty() {
            text.push('\n');
            text.push_str(LEGEND);
        }
        if self.opts.legend && text.contains(" [named]") {
            text.push('\n');
            text.push_str(TAB_LEGEND);
        }
        let has = |p: char| r.entries.iter().any(|e| e.id.starts_with(p));
        let hints = crate::retrieve::ScreenHints {
            screen: true,
            tabs: !input.tabs.is_empty() || has('t'),
            overlay: text.contains(" is open") || text.contains("menu open:"),
            fields: has('f'),
            lists: has('l'),
            more_rows: text.contains(" on screen"),
        };
        Digest {
            hints,
            tokens: est_tokens(&text),
            build_us: t0.elapsed().as_micros() as u64,
            elements: els.len(),
            cited: r.entries.len(),
            level,
            entries: r.entries,
            text,
        }
    }
}

/// The elements sorted into what the digest talks about.
struct Model<'a> {
    cx: &'a Ctx<'a>,
    an: &'a nf_screen::Analysis,
    /// Per element: the overlay it sits in.
    overlay_of: Vec<Option<usize>>,
    overlays: Vec<usize>,
    kinds: Vec<Kind>,
    /// Lists found: (zone, member element indices).
    lists: Vec<(Zone, Vec<usize>)>,
    /// Elements inside a row (sub-actions of a row).
    in_row: HashSet<usize>,
    in_list: HashSet<usize>,
    /// Right edge of the leftmost column of a wide window: what is left of it is a sidebar.
    side_edge: Option<i64>,
    scrollable: &'a HashSet<usize>,
}

impl<'a> Model<'a> {
    fn new(cx: &'a Ctx<'a>, an: &'a nf_screen::Analysis, scrollable: &'a HashSet<usize>) -> Self {
        let els = cx.els;
        let mut overlay_of = vec![None; els.len()];
        let mut overlays = Vec::new();
        let mut cur: Option<(usize, usize)> = None;
        for (i, e) in els.iter().enumerate() {
            if let Some((o, d)) = cur {
                if e.depth > d {
                    overlay_of[i] = Some(o);
                    continue;
                }
                cur = None;
            }
            if i > 0 && is_overlay_role(e) {
                overlays.push(i);
                overlay_of[i] = Some(i);
                cur = Some((i, e.depth));
            }
        }
        // A small window of its own with a row of dialog buttons is a dialog.
        if overlays.is_empty()
            && an.of(Affordance::DialogButton).len() >= 2
            && cx.win.is_some_and(|w| w.2 * w.3 <= 600_000)
        {
            overlays.push(0);
            for o in overlay_of.iter_mut().skip(1) {
                *o = Some(0);
            }
        }
        let kinds: Vec<Kind> = els
            .iter()
            .enumerate()
            .map(|(i, e)| kind_of(e, an.aff(i)))
            .collect();
        // Outermost labelled rows.
        let row_idx: Vec<usize> = (0..els.len())
            .filter(|&i| {
                kinds[i] == Kind::Row
                    && overlay_of[i].is_none()
                    && !els[i].label.trim().is_empty()
                    && els[i].frame.is_some_and(|f| f.2 > 0 && f.3 > 0)
            })
            .collect();
        let rects: Vec<(usize, Rect)> = row_idx
            .iter()
            .filter_map(|&i| els[i].frame.map(|f| (i, f)))
            .collect();
        let outer: Vec<usize> = rects
            .iter()
            .filter(|(i, f)| {
                !rects.iter().any(|(j, g)| {
                    j != i && *j < *i && contains(*g, *f) && els[*j].depth < els[*i].depth
                })
            })
            .map(|(i, _)| *i)
            .collect();
        let mut in_row = HashSet::new();
        // A message bubble holds its own author, time and action buttons.
        for (b, e) in els.iter().enumerate() {
            if kinds[b] == Kind::Bubble && overlay_of[b].is_none() {
                for (j, c) in els.iter().enumerate().skip(b + 1) {
                    if c.depth <= e.depth {
                        break;
                    }
                    in_row.insert(j);
                }
            }
        }
        for &r in &outer {
            let d = els[r].depth;
            for (j, e) in els.iter().enumerate().skip(r + 1) {
                if e.depth <= d {
                    break;
                }
                in_row.insert(j);
            }
        }
        let mut lists: Vec<(Zone, Vec<usize>)> = Vec::new();
        let mut in_list = HashSet::new();
        for c in columns(els, &outer) {
            if c.members.len() >= 2 {
                in_list.extend(c.members.iter().copied());
                lists.push((Zone::Main, c.members));
            }
        }
        // Columns of buttons or links that are not inside a row (a sidebar of channels, a feed).
        let btn: Vec<usize> = (0..els.len())
            .filter(|&i| {
                matches!(kinds[i], Kind::Button)
                    && matches!(els[i].role.as_str(), "Link" | "Hyperlink" | "Button")
                    && overlay_of[i].is_none()
                    && !in_row.contains(&i)
                    && !els[i].label.trim().is_empty()
                    && els[i]
                        .frame
                        .is_some_and(|f| f.2 > 40 && f.3 > 0 && f.3 < 90)
                    && !cx.is_toolbar(&els[i])
            })
            .collect();
        for c in columns(els, &btn) {
            let ys: HashSet<i64> = c
                .members
                .iter()
                .filter_map(|&i| els[i].frame.map(|f| f.1 / 6))
                .collect();
            let labels: HashSet<String> = c
                .members
                .iter()
                .map(|&i| els[i].label.to_lowercase())
                .collect();
            if c.members.len() >= 4 && ys.len() >= 4 && labels.len() >= 3 {
                in_list.extend(c.members.iter().copied());
                lists.push((Zone::Main, c.members));
            }
        }
        lists.sort_by_key(|(_, m)| m[0]);
        // The sidebar: the leftmost list when it lies in the left part of a wide window.
        let right = |m: &[usize]| {
            m.iter()
                .filter_map(|&i| els[i].frame.map(|f| f.0 + f.2))
                .max()
        };
        let side_edge = cx.win.filter(|w| w.2 > w.3 && w.2 > 700).and_then(|w| {
            let first = lists
                .iter()
                .min_by_key(|(_, m)| els[m[0]].frame.map_or(0, |f| f.0))?;
            let r = right(&first.1)?;
            (r <= w.0 + w.2 * 45 / 100 && lists.len() + 1 > 1).then_some(r)
        });
        if let Some(edge) = side_edge {
            for (z, m) in lists.iter_mut() {
                if right(m).is_some_and(|r| r <= edge + 8) {
                    *z = Zone::Side;
                }
            }
        }
        Self {
            cx,
            an,
            overlay_of,
            overlays,
            kinds,
            lists,
            in_row,
            in_list,
            side_edge,
            scrollable,
        }
    }

    fn zone(&self, e: &Element) -> Zone {
        if self.cx.is_toolbar(e) {
            return Zone::Toolbar;
        }
        match (self.side_edge, e.frame) {
            (Some(edge), Some(f)) if f.0 + f.2 <= edge + 8 => Zone::Side,
            _ => Zone::Main,
        }
    }

    fn rank(&self, i: usize) -> (usize, bool) {
        let e = &self.cx.els[i];
        (overlap(&e.label, &self.cx.req), e.selected)
    }

    fn render(
        &self,
        r: &mut Render<'_>,
        input: &DigestInput<'_>,
        max_rows: usize,
        max_controls: usize,
        max_label: usize,
    ) -> String {
        let els = self.cx.els;
        let mut out = String::from("[screen]\n");
        let mut head = String::new();
        if let Some(a) = input.front_app.filter(|a| !a.is_empty()) {
            let _ = write!(head, "app: {}", clean(a, 40));
        }
        if let Some(t) = input.window_title.filter(|t| !t.is_empty()) {
            let _ = write!(head, "  window: \"{}\"", clean(t, 70));
        }
        if let Some(ms) = input.tree_age_ms.filter(|m| *m > 15_000) {
            let _ = write!(
                head,
                "  (tree {} s old: observe again before acting)",
                ms / 1000
            );
        }
        if !head.is_empty() {
            let _ = writeln!(out, "{}", head.trim_start());
        }
        for w in input.waiting.iter().take(2) {
            let _ = writeln!(out, "waiting: {} needs a choice", clean(w, 60));
        }
        // Overlays first: a dialog or menu blocks the rest.
        for &o in self
            .overlays
            .iter()
            .rev()
            .take(2)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            self.overlay_line(r, &mut out, o, max_label);
        }
        // Tabs.
        let tab_idx: Vec<usize> = (0..els.len())
            .filter(|&i| {
                self.kinds[i] == Kind::Tab
                    && self.overlay_of[i].is_none()
                    && els[i].frame.is_none_or(|f| f.2 > 0)
            })
            .collect();
        if !input.tabs.is_empty() {
            let mut parts = Vec::new();
            let app = input.front_app.unwrap_or("");
            let titles: Vec<String> = input
                .tabs
                .iter()
                .map(|t| crate::mention::clean_title(&t.title, app))
                .collect();
            let named = |i: usize| crate::mention::mentions(input.request, &titles[i]);
            let mut tabs: Vec<(usize, &crate::digest::TabInfo)> =
                input.tabs.iter().enumerate().collect();
            tabs.sort_by_key(|(i, t)| {
                std::cmp::Reverse((named(*i), overlap(&t.title, &self.cx.req), t.active))
            });
            tabs.truncate(max_rows + 2);
            tabs.sort_by_key(|(_, t)| t.index);
            for (i, t) in tabs {
                parts.push(format!(
                    "t{} \"{}\"{}{}",
                    t.index,
                    clean(&titles[i], max_label),
                    if t.active { " *" } else { "" },
                    if named(i) { " [named]" } else { "" }
                ));
            }
            let more = input.tabs.len().saturating_sub(parts.len());
            let _ = writeln!(
                out,
                "tabs ({}): {}{}",
                input.tabs.len(),
                parts.join(", "),
                if more > 0 {
                    format!(", +{more} more")
                } else {
                    String::new()
                }
            );
        } else if !tab_idx.is_empty() {
            let mut shown: Vec<usize> = tab_idx.clone();
            shown.sort_by_key(|&i| std::cmp::Reverse(self.rank(i)));
            shown.truncate(max_rows + 2);
            shown.sort_unstable();
            let parts: Vec<String> = shown
                .iter()
                .map(|&i| {
                    let id = r.id('t', i, &els[i].label);
                    format!(
                        "{id} \"{}\"{}{}",
                        clean(&els[i].label, max_label),
                        if els[i].selected { " *" } else { "" },
                        if crate::mention::mentions(input.request, &els[i].label) {
                            " [named]"
                        } else {
                            ""
                        }
                    )
                })
                .collect();
            let _ = writeln!(out, "tabs ({}): {}", tab_idx.len(), parts.join(", "));
        }
        // Controls by zone.
        let mut bottom: Vec<usize> = self.bottom_bar();
        bottom.sort_unstable();
        let bottom_set: HashSet<usize> = bottom.iter().copied().collect();
        let ctl = |i: usize| -> bool {
            self.overlay_of[i].is_none()
                && !self.in_row.contains(&i)
                && !self.in_list.contains(&i)
                && !bottom_set.contains(&i)
                && els[i].enabled
                && !els[i].label.trim().is_empty()
                && els[i].frame.is_none_or(|f| f.2 > 0 && f.3 > 0)
                && self.cx.on_screen(&els[i])
        };
        let mut zone_lines: Vec<(Zone, Vec<usize>)> = Vec::new();
        for z in [Zone::Toolbar, Zone::Side, Zone::Main] {
            let mut v: Vec<usize> = (0..els.len())
                .filter(|&i| {
                    matches!(self.kinds[i], Kind::Button | Kind::Field | Kind::Toggle)
                        && ctl(i)
                        && self.zone(&els[i]) == z
                })
                .collect();
            v = dedup_labels(els, v);
            if !v.is_empty() {
                zone_lines.push((z, v));
            }
        }
        for (z, v) in &zone_lines {
            if *z == Zone::Toolbar {
                self.controls_line(r, &mut out, "toolbar", v, max_controls, max_label);
            }
        }
        // Lists.
        for (z, members) in &self.lists {
            self.list_line(r, &mut out, *z, members, max_rows, max_label);
        }
        // Messages of an open conversation.
        let msgs: Vec<usize> = (0..els.len())
            .filter(|&i| self.kinds[i] == Kind::Bubble && self.overlay_of[i].is_none())
            .collect();
        if let Some(&last) = msgs.last() {
            let _ = writeln!(
                out,
                "messages: {}, last: {}",
                msgs.len(),
                clean(&els[last].label, max_label + 16)
            );
        }
        for (z, v) in &zone_lines {
            match z {
                Zone::Side => {
                    self.controls_line(r, &mut out, "sidebar controls", v, max_controls, max_label)
                }
                Zone::Main => {
                    self.controls_line(r, &mut out, "controls", v, max_controls, max_label)
                }
                _ => {}
            }
        }
        if !bottom.is_empty() {
            let parts: Vec<String> = bottom
                .iter()
                .map(|&i| {
                    let id = r.id('b', i, &els[i].label);
                    format!(
                        "{id} {}{}",
                        clean(&els[i].label, max_label),
                        if els[i].selected { " *" } else { "" }
                    )
                })
                .collect();
            let _ = writeln!(out, "bottom bar: {}", parts.join(", "));
        }
        // Focus.
        if let Some(i) = (0..els.len()).find(|&i| els[i].focused && self.overlay_of[i].is_none()) {
            let known = r
                .entries
                .iter()
                .find(|e| e.r#ref == els[i].r#ref)
                .map(|e| e.id.clone());
            match known {
                Some(id) => {
                    let _ = writeln!(out, "focus: {id}");
                }
                None if !els[i].label.is_empty() => {
                    let _ = writeln!(
                        out,
                        "focus: {} \"{}\"",
                        els[i].role,
                        clean(&els[i].label, max_label)
                    );
                }
                None => {}
            }
        }
        if input.recent.is_empty() {
            out.push_str("did: nothing yet (so a request to try again, repeat or undo has nothing to refer to: ask)\n");
        }
        for f in input
            .recent
            .iter()
            .rev()
            .take(3)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            let _ = writeln!(
                out,
                "did: {} -> {}{}",
                clean(&f.call, 60),
                if f.ok { "ok" } else { "failed" },
                if f.note.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", clean(&f.note, 50))
                }
            );
        }
        out
    }

    fn bottom_bar(&self) -> Vec<usize> {
        let els = self.cx.els;
        let Some(w) = self.cx.win else {
            return Vec::new();
        };
        let low = w.1 + w.3 * 9 / 10;
        let cands: Vec<usize> = (0..els.len())
            .filter(|&i| {
                matches!(self.kinds[i], Kind::Button | Kind::Tab | Kind::Toggle)
                    && self.overlay_of[i].is_none()
                    && els[i].enabled
                    && !els[i].label.is_empty()
                    && els[i].frame.is_some_and(|f| {
                        f.1 + f.3 / 2 >= low
                            && f.1 + f.3 / 2 <= w.1 + w.3
                            && f.2 > 0
                            && f.2 < w.2 / 2
                    })
            })
            .collect();
        let Some(&lowest) = cands
            .iter()
            .max_by_key(|&&i| els[i].frame.map_or(0, |f| f.1 + f.3 / 2))
        else {
            return Vec::new();
        };
        let ly = els[lowest].frame.map_or(0, |f| f.1 + f.3 / 2);
        let tol = (w.3 / 60).max(8);
        let row: Vec<usize> = cands
            .into_iter()
            .filter(|&i| {
                els[i]
                    .frame
                    .is_some_and(|f| (f.1 + f.3 / 2 - ly).abs() <= tol)
            })
            .collect();
        if row.len() >= 3 && row.len() <= 8 {
            row
        } else {
            Vec::new()
        }
    }

    fn controls_line(
        &self,
        r: &mut Render<'_>,
        out: &mut String,
        title: &str,
        v: &[usize],
        max: usize,
        max_label: usize,
    ) {
        let els = self.cx.els;
        let mut shown: Vec<usize> = v.to_vec();
        shown.sort_by_key(|&i| std::cmp::Reverse((self.rank(i).0, self.kinds[i] == Kind::Field)));
        shown.truncate(max);
        shown.sort_unstable();
        let mut parts = Vec::new();
        for &i in &shown {
            let e = &els[i];
            let (prefix, extra) = match self.kinds[i] {
                Kind::Field => {
                    let tag = match self.an.aff(i) {
                        Affordance::SearchField => "search, ",
                        Affordance::MessageComposer => "composer, ",
                        _ => "",
                    };
                    ('f', format!(" [{tag}{}]", field_state(e)))
                }
                Kind::Toggle => ('c', spaced(toggle_state(e))),
                _ => (
                    'b',
                    if e.selected {
                        " *".to_string()
                    } else {
                        String::new()
                    },
                ),
            };
            let id = r.id(prefix, i, &e.label);
            parts.push(format!("{id} \"{}\"{extra}", clean(&e.label, max_label)));
        }
        let more = v.len().saturating_sub(shown.len());
        let _ = writeln!(
            out,
            "{title}: {}{}",
            parts.join(", "),
            if more > 0 {
                format!(", +{more} more")
            } else {
                String::new()
            }
        );
    }

    fn list_line(
        &self,
        r: &mut Render<'_>,
        out: &mut String,
        zone: Zone,
        members: &[usize],
        max_rows: usize,
        max_label: usize,
    ) {
        let els = self.cx.els;
        let total = members.len();
        let on: Vec<usize> = members
            .iter()
            .copied()
            .filter(|&i| self.cx.on_screen(&els[i]))
            .collect();
        let mut pick: Vec<usize> = on.clone();
        if pick.is_empty() {
            pick = members.to_vec();
        }
        // Selected rows and rows the request names first, then the top of the list.
        let mut order: Vec<usize> = pick.clone();
        order.sort_by_key(|&i| std::cmp::Reverse(self.rank(i)));
        let mut chosen: Vec<usize> = order.iter().copied().take(max_rows).collect();
        // Keep a few rows of the top so the list is recognisable even when nothing matched.
        if self.rank(order[0]) == (0, false) {
            chosen = pick.iter().copied().take(max_rows).collect();
        }
        chosen.sort_unstable();
        let name = match zone {
            Zone::Side => "sidebar list",
            _ => "list",
        };
        let mut head = format!("{name}: {total} rows");
        if on.len() != total {
            let _ = write!(head, ", {} on screen", on.len());
        }
        if members.iter().any(|&m| self.is_in_scrollable(m)) {
            head.push_str(", scrollable");
        }
        // Actions inside the first shown row (reply, like, more).
        let actions = self.row_actions(&chosen);
        if !actions.is_empty() {
            let _ = write!(head, ", each row has: {}", actions.join("/"));
        }
        let mut parts = Vec::new();
        for &i in &chosen {
            let e = &els[i];
            let id = r.id('l', i, e.lead());
            // Buttons inside the row that the request names ("reply to the second comment").
            let mut inner = String::new();
            for (j, c) in els.iter().enumerate().skip(i + 1) {
                if c.depth <= e.depth {
                    break;
                }
                if matches!(c.role.as_str(), "Button" | "MenuButton")
                    && !c.label.is_empty()
                    && overlap(&c.label, &self.cx.req) > 0
                    && inner.matches(',').count() < 2
                {
                    let first: String = c
                        .label
                        .split_whitespace()
                        .take(2)
                        .collect::<Vec<_>>()
                        .join(" ");
                    let bid = r.id('b', j, &c.label);
                    let _ = write!(inner, "{} {bid}, ", clean(&first, 18));
                }
            }
            let inner = inner.trim_end_matches(", ");
            parts.push(format!(
                "{id} \"{}\"{}{}",
                clean(&e.label, max_label),
                if e.selected { " *" } else { "" },
                if inner.is_empty() {
                    String::new()
                } else {
                    format!(" [{inner}]")
                }
            ));
        }
        let more = pick.len().saturating_sub(chosen.len());
        let _ = writeln!(
            out,
            "{head}: {}{}",
            parts.join(", "),
            if more > 0 {
                format!(", +{more} more")
            } else {
                String::new()
            }
        );
    }

    fn is_in_scrollable(&self, i: usize) -> bool {
        let els = self.cx.els;
        let Some(f) = els[i].frame else { return false };
        self.scrollable.iter().any(|&s| {
            s < i
                && els
                    .iter()
                    .find(|e| e.index == s)
                    .and_then(|e| e.frame)
                    .is_some_and(|sf| contains(sf, f))
        })
    }

    /// What each row offers: the first words of the buttons inside it, kept when a second row
    /// has the same (a list of comments: Like, Reply; a list of mails: Archive).
    fn row_actions(&self, rows: &[usize]) -> Vec<String> {
        let els = self.cx.els;
        let per_row: Vec<Vec<String>> = rows
            .iter()
            .take(3)
            .map(|&row| {
                let d = els[row].depth;
                let mut v: Vec<String> = Vec::new();
                for e in els.iter().skip(row + 1) {
                    if e.depth <= d {
                        break;
                    }
                    if matches!(e.role.as_str(), "Button" | "MenuButton") {
                        if let Some(w) = e.label.split_whitespace().next() {
                            let w = clean(w, 14);
                            if w.chars().count() >= 2 && !v.contains(&w) {
                                v.push(w);
                            }
                        }
                    }
                }
                v
            })
            .collect();
        let Some(first) = per_row.first() else {
            return Vec::new();
        };
        first
            .iter()
            .filter(|w| per_row.len() < 2 || per_row[1..].iter().any(|o| o.contains(w)))
            .take(4)
            .cloned()
            .collect()
    }

    fn overlay_line(&self, r: &mut Render<'_>, out: &mut String, o: usize, max_label: usize) {
        let els = self.cx.els;
        let inside: Vec<usize> = (0..els.len())
            .filter(|&i| i != o && self.overlay_of[i] == Some(o))
            .collect();
        let is_menu = els[o].role == "Menu"
            || inside
                .iter()
                .filter(|&&i| self.kinds[i] == Kind::Menu)
                .count()
                >= 2;
        if is_menu {
            let mut items: Vec<usize> = inside
                .iter()
                .copied()
                .filter(|&i| self.kinds[i] == Kind::Menu && !els[i].label.is_empty())
                .collect();
            items.sort_by_key(|&i| std::cmp::Reverse(self.rank(i).0));
            items.truncate(10);
            items.sort_unstable();
            let parts: Vec<String> = items
                .iter()
                .map(|&i| {
                    format!(
                        "{} {}",
                        r.id('m', i, &els[i].label),
                        clean(&els[i].label, max_label)
                    )
                })
                .collect();
            let _ = writeln!(out, "menu open: {}", parts.join(", "));
            return;
        }
        let mut texts: Vec<String> = Vec::new();
        for &i in &inside {
            if self.kinds[i] == Kind::Text && !els[i].label.trim().is_empty() && texts.len() < 2 {
                texts.push(format!("\"{}\"", clean(&els[i].label, 60)));
            }
        }
        let mut parts = Vec::new();
        for &i in &inside {
            if !matches!(self.kinds[i], Kind::Button | Kind::Field | Kind::Toggle)
                || els[i].label.is_empty()
            {
                continue;
            }
            if parts.len() >= 8 {
                break;
            }
            let (p, extra) = match self.kinds[i] {
                Kind::Field => ('f', format!(" [{}]", field_state(&els[i]))),
                Kind::Toggle => ('c', spaced(toggle_state(&els[i]))),
                _ => ('d', String::new()),
            };
            let id = r.id(p, i, &els[i].label);
            parts.push(format!("{id} {}{extra}", clean(&els[i].label, max_label)));
        }
        let title = if els[o].label.is_empty() {
            els[o].role.to_lowercase()
        } else {
            format!(
                "{} \"{}\"",
                els[o].role.to_lowercase(),
                clean(&els[o].label, 50)
            )
        };
        let mut line = format!("{title} is open");
        if !texts.is_empty() {
            let _ = write!(line, ", says {}", texts.join(" "));
        }
        if !parts.is_empty() {
            let _ = write!(line, ": {}", parts.join(", "));
        }
        let _ = writeln!(out, "{line}");
    }
}

/// Keep the first of elements that share a role and label (a toolbar repeats its buttons in the
/// tree for each size class on some toolkits).
fn dedup_labels(els: &[Element], v: Vec<usize>) -> Vec<usize> {
    let mut seen = HashSet::new();
    v.into_iter()
        .filter(|&i| seen.insert(format!("{}|{}", els[i].role, els[i].label.to_lowercase())))
        .collect()
}
