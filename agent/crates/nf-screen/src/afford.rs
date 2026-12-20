//! Generic affordances: what an accessibility element is for, from its role, label, placeholder,
//! position and neighbours, not from the app it belongs to.
//!
//! The idea (user, 2026-12-20): if a person can see that something is a search bar or a message
//! bar, so can a program that looks at the same cues. Each affordance has a short list of
//! features with fixed weights; the score is their sum, and an element below the bar of every
//! affordance stays [`Affordance::Unknown`]. Every decision carries the features that fired
//! (`why`), so a wrong guess can be read and fixed.

use crate::text::{emoji_key, is_emoji_label, is_separator, is_status, is_time};
use crate::tree::Element;
use std::collections::HashMap;
use std::fmt::Write;

/// What a menu or hover action does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MenuAction {
    /// Reply to the message.
    Reply,
    /// React to the message (opens a reaction bar or picker).
    React,
    /// Copy the message.
    Copy,
    /// Forward or share it.
    Forward,
    /// Delete it.
    Delete,
    /// Some other menu entry.
    Other,
}

/// What an element is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Affordance {
    /// Nothing recognised.
    Unknown,
    /// A box to type a search into.
    SearchField,
    /// The box a message, reply or mail body is typed into.
    MessageComposer,
    /// The button that sends what is in the composer.
    SendButton,
    /// A conversation, thread or mail in a list (name, preview, time).
    ChatRow,
    /// A row of some other list (files, tracks, settings).
    ListRow,
    /// One message of an open conversation.
    MessageBubble,
    /// An entry of a context menu, or a hover action of a message.
    MenuAction(MenuAction),
    /// A reaction: an emoji button or a named reaction (Heart, Thumbs Up).
    Reaction,
    /// A tab of a tab strip.
    Tab,
    /// A button of a toolbar or title bar.
    ToolbarButton,
    /// A button of a dialog or sheet.
    DialogButton,
}

impl Affordance {
    /// Stable snake_case name for logs, fixtures and prompts.
    pub fn name(self) -> &'static str {
        match self {
            Affordance::Unknown => "unknown",
            Affordance::SearchField => "search_field",
            Affordance::MessageComposer => "message_composer",
            Affordance::SendButton => "send_button",
            Affordance::ChatRow => "chat_row",
            Affordance::ListRow => "list_row",
            Affordance::MessageBubble => "message_bubble",
            Affordance::MenuAction(MenuAction::Reply) => "menu_reply",
            Affordance::MenuAction(MenuAction::React) => "menu_react",
            Affordance::MenuAction(MenuAction::Copy) => "menu_copy",
            Affordance::MenuAction(MenuAction::Forward) => "menu_forward",
            Affordance::MenuAction(MenuAction::Delete) => "menu_delete",
            Affordance::MenuAction(MenuAction::Other) => "menu_other",
            Affordance::Reaction => "reaction",
            Affordance::Tab => "tab",
            Affordance::ToolbarButton => "toolbar_button",
            Affordance::DialogButton => "dialog_button",
        }
    }

    /// Inverse of [`Affordance::name`].
    pub fn from_name(s: &str) -> Option<Self> {
        ALL.iter().copied().find(|a| a.name() == s)
    }
}

/// Every affordance.
pub const ALL: &[Affordance] = &[
    Affordance::Unknown,
    Affordance::SearchField,
    Affordance::MessageComposer,
    Affordance::SendButton,
    Affordance::ChatRow,
    Affordance::ListRow,
    Affordance::MessageBubble,
    Affordance::MenuAction(MenuAction::Reply),
    Affordance::MenuAction(MenuAction::React),
    Affordance::MenuAction(MenuAction::Copy),
    Affordance::MenuAction(MenuAction::Forward),
    Affordance::MenuAction(MenuAction::Delete),
    Affordance::MenuAction(MenuAction::Other),
    Affordance::Reaction,
    Affordance::Tab,
    Affordance::ToolbarButton,
    Affordance::DialogButton,
];

/// The verdict for one element.
#[derive(Debug, Clone, PartialEq)]
pub struct Classified {
    /// Index into the element slice.
    pub idx: usize,
    /// What it is for.
    pub aff: Affordance,
    /// Sum of the features that fired, 0 to about 1.
    pub score: f32,
    /// The features that fired, comma separated.
    pub why: String,
}

type Rect = (i64, i64, i64, i64);

/// The classified elements and the layout facts found on the way.
#[derive(Debug, Clone)]
pub struct Analysis {
    /// One entry per element, same order (unknown ones included).
    pub items: Vec<Classified>,
    /// The window the elements sit in.
    pub win: Option<Rect>,
    /// Index of the main message composer, when there is one.
    pub composer: Option<usize>,
    /// Horizontal range of the open conversation (from the composer), when there is one.
    pub conv_x: Option<(i64, i64)>,
}

impl Analysis {
    /// Indices of elements with this affordance, in tree order.
    pub fn of(&self, a: Affordance) -> Vec<usize> {
        self.items
            .iter()
            .filter(|c| c.aff == a)
            .map(|c| c.idx)
            .collect()
    }

    /// Indices of menu actions of any kind.
    pub fn menu_items(&self) -> Vec<usize> {
        self.items
            .iter()
            .filter(|c| matches!(c.aff, Affordance::MenuAction(_)))
            .map(|c| c.idx)
            .collect()
    }

    /// Affordance of element `idx`.
    pub fn aff(&self, idx: usize) -> Affordance {
        self.items.get(idx).map_or(Affordance::Unknown, |c| c.aff)
    }
}

const TEXT_INPUT: &[&str] = &["TextField", "TextArea", "Edit", "ComboBox", "SearchField"];
const COMPOSER_CUES: &[&str] = &[
    "type a message",
    "write a message",
    "send a message",
    "type your message",
    "enter a message",
    "message",
    "imessage",
    "text message",
    "reply",
    "compose",
    "say something",
    "add a comment",
    "type here",
    "write something",
];
const SEARCH_CUES: &[&str] = &[
    "search",
    "find",
    "filter",
    "look up",
    "what do you want to play",
];
const SEND_EXACT: &[&str] = &[
    "send",
    "send message",
    "send now",
    "send reply",
    "send email",
    "send mail",
    "post",
    "submit",
    "send it",
];
const ROW_ROLES: &[&str] = &["Row", "Cell", "ListItem", "TreeItem", "OutlineRow", "Group"];
const BUBBLE_ROLES: &[&str] = &[
    "Row",
    "Cell",
    "ListItem",
    "Group",
    "StaticText",
    "Text",
    "Article",
];
const WINDOW_CONTROLS: &[&str] = &["close", "minimize", "minimise", "zoom", "full screen"];

/// The browser's address box: it takes searches too, but it is not the page's search.
fn is_address_bar(l: &str) -> bool {
    [
        "address",
        "url",
        "website",
        "search or type",
        "search or enter",
        "search with",
    ]
    .iter()
    .any(|q| l.contains(q))
}

fn lower(s: &str) -> String {
    s.to_lowercase().replace('\u{2026}', "...")
}

/// The action a label names, when it names one.
pub(crate) fn menu_action_of(label: &str) -> Option<MenuAction> {
    let l = lower(label);
    let l = l.trim().trim_end_matches("...").trim();
    let a = match l {
        "reply"
        | "reply in thread"
        | "reply to message"
        | "reply privately"
        | "quote reply"
        | "reply to this message"
        | "reply to thread"
        | "reply to" => MenuAction::Reply,
        "react"
        | "add reaction"
        | "react to message"
        | "tapback"
        | "reactions"
        | "add a reaction"
        | "react with emoji"
        | "add reaction to message" => MenuAction::React,
        "copy" | "copy text" | "copy message" | "copy message text" => MenuAction::Copy,
        "forward" | "forward message" | "share" | "share message" | "forward to" => {
            MenuAction::Forward
        }
        "delete"
        | "delete message"
        | "delete for me"
        | "delete for everyone"
        | "delete for everybody"
        | "remove message" => MenuAction::Delete,
        _ => return None,
    };
    Some(a)
}

struct Ctx<'a> {
    els: &'a [Element],
    parent: Vec<Option<usize>>,
    win: Rect,
    dialog_like: bool,
}

impl Ctx<'_> {
    fn has_ancestor(&self, i: usize, roles: &[&str]) -> bool {
        let mut p = self.parent[i];
        while let Some(j) = p {
            if roles.contains(&self.els[j].role.as_str()) {
                return true;
            }
            p = self.parent[j];
        }
        false
    }

    /// "Forward" next to a "Back" button is navigation, not message forwarding.
    fn is_navigation(&self, i: usize) -> bool {
        self.els.iter().enumerate().any(|(j, e)| {
            j != i
                && self.parent[j] == self.parent[i]
                && e.label.trim().eq_ignore_ascii_case("back")
        })
    }

    /// Some ancestor is labelled like a reaction or emoji picker.
    fn in_picker(&self, i: usize) -> bool {
        let mut p = self.parent[i];
        while let Some(j) = p {
            let l = self.els[j].label.to_lowercase();
            if l.contains("emoji") || l.contains("reaction") || l.contains("picker") {
                return true;
            }
            p = self.parent[j];
        }
        false
    }

    /// Centre of the element as fractions of the window, and its size as fractions.
    fn rel(&self, f: Rect) -> (f64, f64, f64, f64) {
        let (wx, wy, ww, wh) = self.win;
        let (ww, wh) = (ww.max(1) as f64, wh.max(1) as f64);
        (
            (f.0 as f64 + f.2 as f64 / 2.0 - wx as f64) / ww,
            (f.1 as f64 + f.3 as f64 / 2.0 - wy as f64) / wh,
            f.2 as f64 / ww,
            f.3 as f64 / wh,
        )
    }
}

fn parents(els: &[Element]) -> Vec<Option<usize>> {
    let mut stack: Vec<usize> = Vec::new();
    let mut out = Vec::with_capacity(els.len());
    for (i, e) in els.iter().enumerate() {
        while let Some(&t) = stack.last() {
            if els[t].depth >= e.depth {
                stack.pop();
            } else {
                break;
            }
        }
        out.push(stack.last().copied());
        stack.push(i);
    }
    out
}

fn window_rect(els: &[Element]) -> Rect {
    let area = |f: &Rect| f.2.max(0) * f.3.max(0);
    let w = els
        .iter()
        .filter(|e| matches!(e.role.as_str(), "Window" | "Sheet" | "Dialog"))
        .filter_map(|e| e.frame)
        .max_by_key(area);
    if let Some(w) = w {
        if w.2 > 0 && w.3 > 0 {
            return w;
        }
    }
    let mut it = els.iter().filter_map(|e| e.frame).filter(|f| f.2 > 0);
    let Some(first) = it.next() else {
        return (0, 0, 1, 1);
    };
    let (mut x0, mut y0, mut x1, mut y1) = (first.0, first.1, first.0 + first.2, first.1 + first.3);
    for f in it {
        x0 = x0.min(f.0);
        y0 = y0.min(f.1);
        x1 = x1.max(f.0 + f.2);
        y1 = y1.max(f.1 + f.3);
    }
    (x0, y0, (x1 - x0).max(1), (y1 - y0).max(1))
}

/// Add a feature to a score and its reasons.
fn feat(s: &mut f32, why: &mut Vec<&'static str>, w: f32, name: &'static str) {
    *s += w;
    why.push(name);
}

type Verdict = (f32, Vec<&'static str>);

fn composer_score(c: &Ctx, i: usize) -> Verdict {
    let e = &c.els[i];
    let (mut s, mut why) = (0.0, Vec::new());
    if !TEXT_INPUT.contains(&e.role.as_str()) || e.role == "SearchField" {
        return (0.0, why);
    }
    let Some(f) = e.frame else { return (0.0, why) };
    let l = lower(&e.label);
    feat(&mut s, &mut why, 0.25, "text_input");
    if COMPOSER_CUES.iter().any(|q| l.contains(q)) {
        feat(&mut s, &mut why, 0.45, "label~message");
    }
    if SEARCH_CUES.iter().any(|q| l.contains(q)) || is_address_bar(&l) {
        feat(&mut s, &mut why, -0.7, "label~search");
    }
    let (_, ry, rw, rh) = c.rel(f);
    if ry > 0.8 {
        feat(&mut s, &mut why, 0.25, "bottom");
    } else if ry > 0.65 {
        feat(&mut s, &mut why, 0.1, "low");
    }
    if rw > 0.25 {
        feat(&mut s, &mut why, 0.1, "wide");
    }
    if rh < 0.2 {
        feat(&mut s, &mut why, 0.05, "short");
    }
    if e.focused {
        feat(&mut s, &mut why, 0.05, "focused");
    }
    (s, why)
}

fn search_score(c: &Ctx, i: usize) -> Verdict {
    let e = &c.els[i];
    let (mut s, mut why) = (0.0, Vec::new());
    if !TEXT_INPUT.contains(&e.role.as_str()) {
        return (0.0, why);
    }
    let l = lower(&e.label);
    if e.role == "SearchField" {
        feat(&mut s, &mut why, 0.7, "role=SearchField");
    }
    if SEARCH_CUES.iter().any(|q| l.contains(q)) {
        feat(&mut s, &mut why, 0.55, "label~search");
    }
    if is_address_bar(&l) {
        feat(&mut s, &mut why, -0.8, "address_bar");
    }
    if COMPOSER_CUES.iter().any(|q| l.contains(q)) && !l.contains("search") {
        feat(&mut s, &mut why, -0.5, "label~message");
    }
    if let Some(f) = e.frame {
        let (_, ry, _, _) = c.rel(f);
        if ry < 0.2 && s > 0.0 {
            feat(&mut s, &mut why, 0.1, "top");
        }
    }
    (s, why)
}

fn menu_score(c: &Ctx, i: usize) -> (Verdict, MenuAction) {
    let e = &c.els[i];
    let (mut s, mut why) = (0.0, Vec::new());
    let act = menu_action_of(&e.label);
    let in_menu = c.has_ancestor(i, &["Menu", "PopUpMenu", "Popover", "MenuBar"]);
    match e.role.as_str() {
        "MenuItem" | "MenuBarItem" => {
            feat(&mut s, &mut why, 0.6, "role=MenuItem");
            if act.is_some() {
                feat(&mut s, &mut why, 0.3, "label=action");
            }
            if in_menu {
                feat(&mut s, &mut why, 0.1, "in_menu");
            }
        }
        "Button" | "ToolbarButton" | "Link" | "Image" | "ListItem" if act.is_some() => {
            if act == Some(MenuAction::Forward) && c.is_navigation(i) {
                return ((0.0, why), MenuAction::Other);
            }
            feat(&mut s, &mut why, 0.9, "label=action");
        }
        _ => {}
    }
    ((s, why), act.unwrap_or(MenuAction::Other))
}

fn reaction_score(c: &Ctx, i: usize) -> Verdict {
    let e = &c.els[i];
    let (mut s, mut why) = (0.0, Vec::new());
    if !matches!(
        e.role.as_str(),
        "Button" | "MenuItem" | "Image" | "Link" | "ToolbarButton" | "RadioButton"
    ) {
        return (s, why);
    }
    if is_emoji_label(&e.label) {
        feat(&mut s, &mut why, 0.8, "label=emoji");
    } else if e.label.chars().count() <= 22 && emoji_key(&e.label).is_some() {
        feat(&mut s, &mut why, 0.5, "label=reaction_name");
        if e.role == "MenuItem"
            || c.has_ancestor(i, &["Menu", "PopUpMenu", "Popover"])
            || c.in_picker(i)
        {
            feat(&mut s, &mut why, 0.25, "in_popup");
        }
    }
    (s, why)
}

fn tab_score(c: &Ctx, i: usize) -> Verdict {
    let e = &c.els[i];
    let (mut s, mut why) = (0.0, Vec::new());
    match e.role.as_str() {
        "Tab" | "TabItem" => feat(&mut s, &mut why, 0.9, "role=Tab"),
        "RadioButton" | "Button" if c.has_ancestor(i, &["TabGroup", "TabBar"]) => {
            feat(&mut s, &mut why, 0.8, "in_tabgroup");
        }
        _ => {}
    }
    (s, why)
}

fn toolbar_score(c: &Ctx, i: usize) -> Verdict {
    let e = &c.els[i];
    let (mut s, mut why) = (0.0, Vec::new());
    if e.label.trim().is_empty() && e.role != "ToolbarButton" {
        return (s, why);
    }
    match e.role.as_str() {
        "ToolbarButton" => feat(&mut s, &mut why, 0.85, "role=ToolbarButton"),
        "Button" | "PopUpButton" | "MenuButton" | "SplitButton" | "CheckBox" | "Image"
            if c.has_ancestor(i, &["Toolbar"]) =>
        {
            feat(&mut s, &mut why, 0.85, "in_toolbar");
        }
        "Button" | "PopUpButton" | "MenuButton" | "SplitButton" => {
            if let Some(f) = e.frame {
                let (_, ry, _, _) = c.rel(f);
                let l = lower(&e.label);
                let wide_ok =
                    f.2 <= 160 || (f.2 <= 480 && (l.contains("search") || l.contains("find")));
                if ry < 0.1 && f.3 <= 64 && wide_ok && !c.dialog_like {
                    feat(&mut s, &mut why, 0.62, "top_band");
                }
            }
        }
        _ => {}
    }
    (s, why)
}

fn dialog_score(c: &Ctx, i: usize) -> Verdict {
    let e = &c.els[i];
    let (mut s, mut why) = (0.0, Vec::new());
    if e.role != "Button" || e.label.trim().is_empty() {
        return (s, why);
    }
    let l = lower(&e.label);
    if c.has_ancestor(i, &["Sheet", "Dialog", "Alert", "AlertSheet"]) {
        feat(&mut s, &mut why, 0.95, "in_dialog");
    } else if c.dialog_like && !WINDOW_CONTROLS.contains(&l.as_str()) {
        if let Some(f) = e.frame {
            let (_, ry, _, _) = c.rel(f);
            if ry > 0.4 {
                feat(&mut s, &mut why, 0.95, "small_window");
            }
        }
    }
    (s, why)
}

fn send_score(c: &Ctx, i: usize, composer: Option<usize>) -> Verdict {
    let e = &c.els[i];
    let (mut s, mut why) = (0.0, Vec::new());
    if !matches!(
        e.role.as_str(),
        "Button" | "ToolbarButton" | "Image" | "Link" | "SplitButton"
    ) {
        return (s, why);
    }
    let l = lower(&e.label);
    // "Send (Cmd+Enter)", "Send \u{2318}\u{21a9}": a shortcut hint after the word is the word.
    let l = l.split(['(', '\u{2318}', '\u{21a9}']).next().unwrap_or("");
    let l = l.trim().trim_end_matches("...");
    if SEND_EXACT.contains(&l) {
        feat(&mut s, &mut why, 0.9, "label=send");
    } else if l.starts_with("send ")
        && l.split_whitespace().count() <= 3
        && ![
            "feedback", "file", "photo", "gif", "money", "later", "to ", "sticker",
        ]
        .iter()
        .any(|w| l.contains(w))
    {
        feat(&mut s, &mut why, 0.45, "label~send");
    }
    if s == 0.0 {
        return (s, why);
    }
    let Some(f) = e.frame else { return (s, why) };
    if let Some(ci) = composer {
        if let Some(cf) = c.els[ci].frame {
            let cy = f.1 + f.3 / 2;
            let ccy = cf.1 + cf.3 / 2;
            let near = (cy - ccy).abs() <= cf.3.max(f.3);
            let right = f.0 + f.2 / 2 >= cf.0 + cf.2 / 2;
            if near && right {
                feat(&mut s, &mut why, 0.2, "right_of_composer");
            }
        }
    } else {
        let (_, ry, _, _) = c.rel(f);
        if ry < 0.15 {
            feat(&mut s, &mut why, 0.15, "top");
        }
    }
    (s, why)
}

struct Best {
    aff: Affordance,
    score: f32,
    why: Vec<&'static str>,
}

fn offer(best: &mut Best, aff: Affordance, v: Verdict, bar: f32) {
    if v.0 >= bar && v.0 > best.score + 1e-6 {
        *best = Best {
            aff,
            score: v.0,
            why: v.1,
        };
    }
}

fn contains(outer: Rect, inner: Rect) -> bool {
    outer.0 <= inner.0
        && outer.1 <= inner.1
        && outer.0 + outer.2 >= inner.0 + inner.2
        && outer.1 + outer.3 >= inner.1 + inner.3
}

/// Whether the segments of a row label look like a conversation entry: a name, a preview
/// and a time.
fn chat_structure(label: &str) -> bool {
    let segs: Vec<&str> = label.split(" | ").map(str::trim).collect();
    segs.len() >= 2 && segs.iter().skip(1).any(|s| is_time(s))
}

fn looks_like_file(lead: &str) -> bool {
    match lead.rsplit_once('.') {
        Some((stem, ext)) => {
            !stem.is_empty()
                && (1..=5).contains(&ext.len())
                && ext.chars().all(char::is_alphanumeric)
        }
        None => false,
    }
}

/// Classify every element of one `ui_tree`.
pub fn classify(els: &[Element]) -> Analysis {
    let win = window_rect(els);
    let c = Ctx {
        els,
        parent: parents(els),
        win,
        dialog_like: win.2 <= 620 && win.3 <= 460 && els.iter().any(|e| e.role == "Window"),
    };
    let mut best: Vec<Best> = els
        .iter()
        .map(|_| Best {
            aff: Affordance::Unknown,
            score: 0.0,
            why: Vec::new(),
        })
        .collect();
    // Pass A: judged by the element and its ancestors alone.
    for (i, b) in best.iter_mut().enumerate() {
        offer(b, Affordance::SearchField, search_score(&c, i), 0.55);
        offer(b, Affordance::MessageComposer, composer_score(&c, i), 0.55);
        let (v, act) = menu_score(&c, i);
        offer(b, Affordance::MenuAction(act), v, 0.6);
        offer(b, Affordance::Reaction, reaction_score(&c, i), 0.6);
        offer(b, Affordance::Tab, tab_score(&c, i), 0.6);
        offer(b, Affordance::ToolbarButton, toolbar_score(&c, i), 0.6);
        offer(b, Affordance::DialogButton, dialog_score(&c, i), 0.6);
    }
    // The main composer: the best scored, the widest on a tie.
    let composer = (0..els.len())
        .filter(|&i| best[i].aff == Affordance::MessageComposer)
        .max_by(|&a, &b| {
            let w = |i: usize| els[i].frame.map_or(0, |f| f.2);
            best[a]
                .score
                .partial_cmp(&best[b].score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(w(a).cmp(&w(b)))
        });
    // Pass B: needs the composer.
    for (i, b) in best.iter_mut().enumerate() {
        offer(b, Affordance::SendButton, send_score(&c, i, composer), 0.6);
    }
    // The conversation column follows the composer.
    let comp_frame = composer.and_then(|i| els[i].frame);
    let conv_x = comp_frame.map(|f| {
        let slack = (win.2 as f64 * 0.08) as i64;
        (f.0 - slack, f.0 + f.2 + slack / 2)
    });
    let top_band = win.1 + (win.3 as f64 * 0.12) as i64;
    // Pass C: rows and bubbles.
    let mut stack_count: HashMap<(Option<usize>, i64, i64), usize> = HashMap::new();
    for (i, e) in els.iter().enumerate() {
        if ROW_ROLES.contains(&e.role.as_str()) && !e.label.trim().is_empty() {
            if let Some(f) = e.frame {
                *stack_count
                    .entry((c.parent[i], f.0 / 8, f.2 / 8))
                    .or_default() += 1;
            }
        }
    }
    let mut bubble_idx: Vec<usize> = Vec::new();
    for (i, e) in els.iter().enumerate() {
        if best[i].aff != Affordance::Unknown || e.label.trim().is_empty() {
            continue;
        }
        let Some(f) = e.frame else { continue };
        if f.2 <= 0 || f.3 <= 0 {
            continue;
        }
        let cx = f.0 + f.2 / 2;
        let cy = f.1 + f.3 / 2;
        let in_conv = match (conv_x, comp_frame) {
            (Some((x0, x1)), Some(cf)) => cx >= x0 && cx <= x1 && cy < cf.1 && cy > top_band,
            _ => false,
        };
        if in_conv && BUBBLE_ROLES.contains(&e.role.as_str()) {
            let mut s = 0.45;
            let mut why = vec!["in_conversation"];
            if is_separator(&e.label) || is_status(&e.label) || is_emoji_label(&e.label) {
                continue;
            }
            if c.win == f {
                continue;
            }
            match e.role.as_str() {
                "Row" | "Cell" | "Group" | "ListItem" => feat(&mut s, &mut why, 0.15, "role=Row"),
                _ => feat(&mut s, &mut why, 0.1, "role=Text"),
            }
            let b = crate::bubble::parse_bubble(&e.label);
            if e.role == "Group" && b.time.is_none() && b.sender.is_none() && !b.mine {
                continue;
            }
            if b.time.is_some() {
                feat(&mut s, &mut why, 0.2, "time");
            }
            if b.sender.is_some() || b.mine {
                feat(&mut s, &mut why, 0.1, "sender");
            }
            if f.2 >= 50 {
                feat(&mut s, &mut why, 0.05, "wide_enough");
            }
            if e.label.trim().chars().count() >= 2 {
                feat(&mut s, &mut why, 0.05, "has_text");
            }
            if s >= 0.6 {
                best[i] = Best {
                    aff: Affordance::MessageBubble,
                    score: s,
                    why,
                };
                bubble_idx.push(i);
            }
            continue;
        }
        if ROW_ROLES.contains(&e.role.as_str()) {
            let lead = e.lead();
            let chat = chat_structure(&e.label) && !looks_like_file(lead);
            let stacked = stack_count
                .get(&(c.parent[i], f.0 / 8, f.2 / 8))
                .copied()
                .unwrap_or(0);
            let group = e.role == "Group";
            let mut s = if group { 0.0 } else { 0.3 };
            let mut why = vec![if group { "role=Group" } else { "role=Row" }];
            if stacked >= 2 {
                feat(&mut s, &mut why, 0.25, "stacked");
            }
            if chat {
                feat(&mut s, &mut why, 0.35, "name_preview_time");
                if cx < c.win.0 + c.win.2 / 2 {
                    feat(&mut s, &mut why, 0.1, "left");
                }
            }
            if group && !(chat && stacked >= 2) {
                continue;
            }
            if chat && s >= 0.6 {
                best[i] = Best {
                    aff: Affordance::ChatRow,
                    score: s,
                    why,
                };
            } else if !chat && s >= 0.55 {
                best[i] = Best {
                    aff: Affordance::ListRow,
                    score: s,
                    why,
                };
            }
        }
    }
    // A plain line of text is a message only where other messages carry a time or a sender.
    let strong = |i: usize| {
        let b = crate::bubble::parse_bubble(&els[i].label);
        b.time.is_some() || b.sender.is_some() || b.mine
    };
    if !bubble_idx.iter().any(|&i| strong(i)) {
        for &i in &bubble_idx {
            best[i] = Best {
                aff: Affordance::Unknown,
                score: 0.0,
                why: vec!["no_message_list"],
            };
        }
        bubble_idx.clear();
    }
    // A text child of a bubble is part of that bubble.
    for &j in &bubble_idx {
        let Some(fj) = els[j].frame else { continue };
        let lj = lower(&els[j].label);
        let area = |f: Rect| f.2 * f.3;
        let nested = bubble_idx.iter().any(|&i| {
            i != j
                && els[i].frame.is_some_and(|fi| {
                    area(fi) > area(fj) && contains(fi, fj) && lower(&els[i].label).contains(&lj)
                })
        });
        if nested {
            best[j] = Best {
                aff: Affordance::Unknown,
                score: 0.0,
                why: vec!["part_of_bubble"],
            };
        }
    }
    let items = best
        .into_iter()
        .enumerate()
        .map(|(idx, b)| Classified {
            idx,
            aff: b.aff,
            score: b.score,
            why: b.why.join(","),
        })
        .collect();
    Analysis {
        items,
        win: Some(win),
        composer,
        conv_x,
    }
}

fn action_name(a: MenuAction) -> &'static str {
    match a {
        MenuAction::Reply => "reply",
        MenuAction::React => "react",
        MenuAction::Copy => "copy",
        MenuAction::Forward => "forward",
        MenuAction::Delete => "delete",
        MenuAction::Other => "other",
    }
}

/// The compact line of the `[screen]` block that points at the controls the generic skills use:
/// `ui: search e3 | composer e12 | send e13 | chats 4 (e3..e6) | messages 6 (last e30) |
/// menu: reply e41, react e42 | dialog: OK e5, Cancel e6`. Empty when nothing was recognised.
pub fn controls_line(els: &[Element], an: &Analysis) -> String {
    let mut parts: Vec<String> = Vec::new();
    let first = |a: Affordance| an.of(a).first().map(|&i| els[i].r#ref.clone());
    if let Some(r) = first(Affordance::SearchField) {
        parts.push(format!("search {r}"));
    }
    if let Some(i) = an.composer {
        parts.push(format!("composer {}", els[i].r#ref));
    }
    if let Some(r) = first(Affordance::SendButton) {
        parts.push(format!("send {r}"));
    }
    let chats = an.of(Affordance::ChatRow);
    if !chats.is_empty() {
        parts.push(format!(
            "chats {} ({}..{})",
            chats.len(),
            els[chats[0]].r#ref,
            els[chats[chats.len() - 1]].r#ref
        ));
    }
    let msgs = an.of(Affordance::MessageBubble);
    if let Some(&last) = msgs.last() {
        parts.push(format!(
            "messages {} (last {})",
            msgs.len(),
            els[last].r#ref
        ));
    }
    let mut menu = String::new();
    for i in an.menu_items() {
        let Affordance::MenuAction(a) = an.aff(i) else {
            continue;
        };
        if a == MenuAction::Other {
            continue;
        }
        if !menu.is_empty() {
            menu.push_str(", ");
        }
        let _ = write!(menu, "{} {}", action_name(a), els[i].r#ref);
    }
    if !menu.is_empty() {
        parts.push(format!("menu: {menu}"));
    }
    let reactions = an.of(Affordance::Reaction);
    if !reactions.is_empty() {
        parts.push(format!("reactions {}", reactions.len()));
    }
    let dlg: Vec<String> = an
        .of(Affordance::DialogButton)
        .into_iter()
        .take(4)
        .map(|i| {
            format!(
                "{} {}",
                crate::render::clean(&els[i].label, 16),
                els[i].r#ref
            )
        })
        .collect();
    if !dlg.is_empty() {
        parts.push(format!("dialog: {}", dlg.join(", ")));
    }
    if parts.is_empty() {
        return String::new();
    }
    format!("ui: {}", parts.join(" | "))
}
