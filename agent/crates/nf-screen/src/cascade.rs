//! The self-resolution cascade: what a pointer action does with a target it is not sure of
//! before it asks the user anything.
//!
//! A grounder point that fails the confidence or agreement rule (`docs/design/pointer-precision.md`
//! section 2a) used to be a question. The questions are mostly answerable from what the machine
//! already holds, so every unsure point now goes through these steps, cheapest first, and only a
//! step whose own evidence is unique resolves:
//!
//! 1. `ax`: one element of the attended window answers to the description (title, label, role
//!    words, sound-alikes) and it lies near a point the grounder gave.
//! 2. `text`: one piece of static text in the window carries the description and a clickable
//!    element holds it (the row, the button around the words) and the grounder pointed near it.
//! 3. `context`: two or more elements fit; the people, elements, apps and lists the user just
//!    dealt with name exactly one of them.
//! 4. `eliminate`: of several that fit, all but one are disabled, off the screen or covered by a
//!    sheet, menu or dialog.
//! 5. `vote` (model calls, run by the agent, [`vote`], checked by [`by_vote`]): zoomed crops at
//!    several scales around the candidate points; a clear majority of the answers that lands in an
//!    element that fits the description is a click.
//! 6. [`ask`]: a specific choice built from what was found, never an open "where?".
//!
//! Steps 1 to 4 are pure and live here, so the offline evaluation (`examples/cascade_eval.rs`)
//! runs exactly the code the agent runs. Nothing here logs labels.

use crate::aim::{centre, label_fit};
use crate::names::{same_word, topic_words, words};
use crate::tree::Element;

/// A fit at which one element is taken to answer to the description.
pub const FIT: u32 = 60;
/// A fit at which an element is still worth naming in a question.
pub const WEAK: u32 = 40;

/// The step that resolved a target (or `Ask` when none did).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// One accessibility element answers to the description.
    Ax,
    /// One piece of text on the screen carries it.
    Text,
    /// The recent conversation names exactly one of several.
    Context,
    /// All but one of several are disabled, off screen or covered.
    Eliminate,
    /// A majority of zoomed re-grounding passes agree.
    Vote,
    /// A look at the sharp part of the screen agrees with the first one and is sure.
    Sharp,
}

impl Step {
    /// The name written to the report and the debug record.
    pub fn name(self) -> &'static str {
        match self {
            Step::Ax => "ax",
            Step::Text => "text",
            Step::Context => "context",
            Step::Eliminate => "eliminate",
            Step::Vote => "vote",
            Step::Sharp => "sharp",
        }
    }
}

/// Tunable evidence rules; the default is what the agent runs.
#[derive(Debug, Clone, Copy)]
pub struct Rules {
    /// Radius of "near a grounder point", as a share of the region diagonal.
    pub near: f64,
    /// Accept a unique exact label match even when no grounder point is near it.
    pub exact_anywhere: bool,
    /// Accept a unique text match even when no grounder point is near it.
    pub text_anywhere: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            near: 0.12,
            exact_anywhere: false,
            text_anywhere: false,
        }
    }
}

/// What the cascade knows when a point is not confident.
#[derive(Debug, Clone)]
pub struct Evidence<'a> {
    /// What the user named (`describe` of the request).
    pub desc: &'a str,
    /// The elements of the attended window.
    pub els: &'a [Element],
    /// The captured region `(x, y, w, h)` in screen units, when known.
    pub region: Option<(f64, f64, f64, f64)>,
    /// The points the grounder gave (first pass, second pass), in screen units.
    pub points: &'a [(f64, f64)],
    /// Names the conversation holds: people, the last element, the app, the list in view.
    pub ctx: &'a [String],
    /// The evidence rules.
    pub rules: Rules,
}

/// A resolved target.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    /// The step that resolved it.
    pub step: Step,
    /// The element to click, as a `ui_tree` ref.
    pub r#ref: String,
    /// Its centre in screen units.
    pub point: (f64, f64),
    /// Its label lead, for the confirmation of a risky action.
    pub label: String,
    /// The role of the element.
    pub role: String,
}

/// One thing a question can name.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// What to say ("the Send button at the bottom right").
    pub spoken: String,
    /// The label to remember for "the second one".
    pub label: String,
    /// The element, when the choice is one.
    pub r#ref: Option<String>,
    /// Where it is, in screen units.
    pub point: (f64, f64),
}

/// The question when nothing resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    /// The sentence to say.
    pub question: String,
    /// The things it names, in the order said.
    pub choices: Vec<Choice>,
}

type Frame = (i64, i64, i64, i64);

/// An element that fits the description.
#[derive(Debug, Clone)]
struct Cand<'a> {
    e: &'a Element,
    fit: u32,
    exact: bool,
}

fn frame_of(e: &Element) -> Option<Frame> {
    e.frame.filter(|f| f.2 > 0 && f.3 > 0)
}

fn area(f: Frame) -> i64 {
    f.2 * f.3
}

fn inside(f: Frame, p: (f64, f64)) -> bool {
    p.0 >= f.0 as f64 && p.0 <= (f.0 + f.2) as f64 && p.1 >= f.1 as f64 && p.1 <= (f.1 + f.3) as f64
}

fn dist_to(f: Frame, p: (f64, f64)) -> f64 {
    let dx = (f.0 as f64 - p.0).max(p.0 - (f.0 + f.2) as f64).max(0.0);
    let dy = (f.1 as f64 - p.1).max(p.1 - (f.1 + f.3) as f64).max(0.0);
    dx.hypot(dy)
}

/// Whether two elements are one thing: one holds the centre of the other.
fn same_place(a: Frame, b: Frame) -> bool {
    let c = |f: Frame| (f.0 as f64 + f.2 as f64 / 2.0, f.1 as f64 + f.3 as f64 / 2.0);
    inside(a, c(b)) || inside(b, c(a))
}

/// Words of a label that say what kind of thing it is, not which.
const KINDS: &[&str] = &[
    "button", "icon", "link", "tab", "menu", "item", "option", "field", "box", "checkbox", "row",
];

fn core_words(s: &str) -> Vec<String> {
    words(s)
        .into_iter()
        .filter(|w| !KINDS.contains(&w.as_str()))
        .collect()
}

/// The description and the label name the same thing, word for word (order and kind words aside).
fn exact_label(desc: &str, e: &Element) -> bool {
    let d = topic_words(desc)
        .into_iter()
        .filter(|w| !KINDS.contains(&w.as_str()))
        .collect::<Vec<_>>();
    let l = core_words(e.lead());
    !d.is_empty()
        && d.len() == l.len()
        && d.iter().all(|a| l.iter().any(|b| same_word(a, b)))
        && l.iter().all(|b| d.iter().any(|a| same_word(a, b)))
}

fn cand<'a>(desc: &str, e: &'a Element) -> Option<Cand<'a>> {
    frame_of(e)?;
    if e.label.trim().is_empty() {
        return None;
    }
    let fit = label_fit(desc, e);
    (fit >= WEAK).then(|| Cand {
        e,
        fit,
        exact: exact_label(desc, e),
    })
}

/// Collapse candidates that are one thing (a row and the button inside it): the best fit stays,
/// the smaller element on a tie.
fn dedupe(mut v: Vec<Cand<'_>>) -> Vec<Cand<'_>> {
    v.sort_by_key(|c| {
        (
            std::cmp::Reverse(c.fit),
            std::cmp::Reverse(c.exact),
            c.e.frame.map_or(i64::MAX, area),
        )
    });
    let mut kept: Vec<Cand<'_>> = Vec::new();
    for c in v {
        let f = c.e.frame.unwrap_or((0, 0, 0, 0));
        if kept
            .iter()
            .all(|k| !same_place(k.e.frame.unwrap_or((0, 0, 0, 0)), f))
        {
            kept.push(c);
        }
    }
    kept
}

/// The clickable elements that fit the description, enabled or not, on or off the screen.
fn clickables<'a>(desc: &str, els: &'a [Element]) -> Vec<Cand<'a>> {
    dedupe(
        els.iter()
            .filter(|e| e.is_clickable_kind())
            .filter_map(|e| cand(desc, e))
            .collect(),
    )
}

fn texts_of<'a>(desc: &str, els: &'a [Element]) -> Vec<Cand<'a>> {
    dedupe(
        els.iter()
            .filter(|e| {
                matches!(e.role.as_str(), "StaticText" | "Text" | "Heading" | "Label")
                    || !e.is_clickable_kind()
                        && matches!(e.role.as_str(), "Group" | "Cell" | "Other")
            })
            .filter_map(|e| cand(desc, e))
            .collect(),
    )
}

fn near_any(f: Frame, points: &[(f64, f64)], radius: f64) -> bool {
    points.iter().any(|p| dist_to(f, *p) <= radius)
}

/// The region the question speaks of: the capture, else the box around every element.
fn span(ev: &Evidence<'_>) -> Option<(f64, f64, f64, f64)> {
    ev.region.or_else(|| {
        let mut b: Option<(f64, f64, f64, f64)> = None;
        let boxes = ev
            .els
            .iter()
            .filter_map(frame_of)
            .map(|f| {
                (
                    f.0 as f64,
                    f.1 as f64,
                    (f.0 + f.2) as f64,
                    (f.1 + f.3) as f64,
                )
            })
            .chain(ev.points.iter().map(|p| (p.0, p.1, p.0, p.1)));
        for (x0, y0, x1, y1) in boxes {
            b = Some(match b {
                None => (x0, y0, x1, y1),
                Some(c) => (c.0.min(x0), c.1.min(y0), c.2.max(x1), c.3.max(y1)),
            });
        }
        b.map(|(x0, y0, x1, y1)| (x0, y0, x1 - x0, y1 - y0))
    })
}

fn radius(ev: &Evidence<'_>) -> f64 {
    let diag = match ev.region {
        Some((_, _, w, h)) => w.hypot(h),
        None => {
            let (mut x1, mut y1) = (0.0_f64, 0.0_f64);
            for f in ev.els.iter().filter_map(frame_of) {
                x1 = x1.max((f.0 + f.2) as f64);
                y1 = y1.max((f.1 + f.3) as f64);
            }
            x1.hypot(y1)
        }
    };
    diag * ev.rules.near
}

fn hit(step: Step, e: &Element) -> Option<Hit> {
    let (x, y) = centre(e)?;
    Some(Hit {
        step,
        r#ref: e.r#ref.clone(),
        point: (x.round(), y.round()),
        label: e.lead().to_string(),
        role: e.role.clone(),
    })
}

/// Step 1: exactly one element of the window answers to the description.
pub fn by_ax(ev: &Evidence<'_>) -> Option<Hit> {
    let all = clickables(ev.desc, ev.els);
    let strong: Vec<&Cand<'_>> = all.iter().filter(|c| c.fit >= FIT).collect();
    let r = radius(ev);
    let near = |c: &Cand<'_>| c.e.frame.is_some_and(|f| near_any(f, ev.points, r));
    let pick = match strong.as_slice() {
        [one] => Some(*one),
        _ => {
            let exact: Vec<&&Cand<'_>> = strong.iter().filter(|c| c.exact).collect();
            match exact.as_slice() {
                [one] => Some(**one),
                _ => None,
            }
        }
    }?;
    // a weaker neighbour (fit 40 to 59) does not block a unique strong one
    if !pick.e.enabled {
        return None;
    }
    if !(near(pick) || (pick.exact && ev.rules.exact_anywhere)) {
        return None;
    }
    hit(Step::Ax, pick.e)
}

/// Step 2: exactly one piece of text carries the description and something clickable holds it.
pub fn by_text(ev: &Evidence<'_>) -> Option<Hit> {
    let ts = texts_of(ev.desc, ev.els);
    let strong: Vec<&Cand<'_>> = ts.iter().filter(|c| c.fit >= FIT).collect();
    let [t] = strong.as_slice() else {
        return None;
    };
    // text that a clickable element already answers to belongs to step 1, not here
    let tf = frame_of(t.e)?;
    let c = (
        tf.0 as f64 + tf.2 as f64 / 2.0,
        tf.1 as f64 + tf.3 as f64 / 2.0,
    );
    let holder = ev
        .els
        .iter()
        .filter(|e| e.enabled && e.is_clickable_kind())
        .filter_map(|e| frame_of(e).map(|f| (e, f)))
        .filter(|(_, f)| inside(*f, c) && area(*f) <= area(tf).saturating_mul(40).max(40_000))
        .min_by_key(|(_, f)| area(*f));
    let r = radius(ev);
    let near = near_any(tf, ev.points, r);
    if !(near || ev.rules.text_anywhere) {
        return None;
    }
    match holder {
        Some((e, _)) => hit(Step::Text, e),
        // bare text with nothing clickable around it is not a target
        None => None,
    }
}

fn is_ancestor(a: &Element, e: &Element, els: &[Element]) -> bool {
    if a.index >= e.index {
        return false;
    }
    els.iter()
        .filter(|x| x.index > a.index && x.index < e.index)
        .all(|x| x.depth > a.depth)
        && e.depth > a.depth
}

const OVERLAYS: &[&str] = &["Sheet", "Dialog", "Popover", "Menu", "Alert", "Drawer"];

fn occluded(e: &Element, els: &[Element]) -> bool {
    let Some(f) = frame_of(e) else {
        return false;
    };
    let c = (f.0 as f64 + f.2 as f64 / 2.0, f.1 as f64 + f.3 as f64 / 2.0);
    els.iter().any(|o| {
        o.index != e.index
            && OVERLAYS.contains(&o.role.as_str())
            && frame_of(o).is_some_and(|of| inside(of, c))
            && !is_ancestor(o, e, els)
    })
}

fn off_region(e: &Element, region: Option<(f64, f64, f64, f64)>) -> bool {
    let (Some((rx, ry, rw, rh)), Some(f)) = (region, frame_of(e)) else {
        return false;
    };
    let (cx, cy) = (f.0 as f64 + f.2 as f64 / 2.0, f.1 as f64 + f.3 as f64 / 2.0);
    !(cx >= rx && cx <= rx + rw && cy >= ry && cy <= ry + rh)
}

fn strong_of<'a>(ev: &Evidence<'a>) -> Vec<Cand<'a>> {
    clickables(ev.desc, ev.els)
        .into_iter()
        .filter(|c| c.fit >= FIT)
        .collect()
}

/// Step 3: several elements fit and the conversation names exactly one of them.
pub fn by_context(ev: &Evidence<'_>) -> Option<Hit> {
    let strong = strong_of(ev);
    if strong.len() < 2 || ev.ctx.is_empty() {
        return None;
    }
    let skip = topic_words(ev.desc);
    let hints: Vec<String> = ev
        .ctx
        .iter()
        .flat_map(|c| words(c))
        .filter(|w| w.chars().count() >= 3 && !skip.iter().any(|s| same_word(s, w)))
        .collect();
    if hints.is_empty() {
        return None;
    }
    let named: Vec<&Cand<'_>> = strong
        .iter()
        .filter(|c| {
            let lw = words(&c.e.label);
            hints.iter().any(|h| lw.iter().any(|w| same_word(h, w)))
        })
        .collect();
    match named.as_slice() {
        [one] if one.e.enabled => hit(Step::Context, one.e),
        _ => None,
    }
}

/// Step 4: several elements fit and all but one are disabled, off the screen or covered.
pub fn by_elimination(ev: &Evidence<'_>) -> Option<Hit> {
    let strong = strong_of(ev);
    if strong.len() < 2 {
        return None;
    }
    let live: Vec<&Cand<'_>> = strong
        .iter()
        .filter(|c| c.e.enabled && !off_region(c.e, ev.region) && !occluded(c.e, ev.els))
        .collect();
    match live.as_slice() {
        [one] => hit(Step::Eliminate, one.e),
        _ => None,
    }
}

/// Step 5, the check of a vote: the point the zoomed passes agreed on is a click only when an
/// enabled clickable element that fits the description (at least [`WEAK`]) holds it. Passes that
/// agree are not enough alone: where the grounder was unsure they agree on a wrong place about one
/// time in five (`docs/design/pointer-precision.md` section 2b).
pub fn by_vote(ev: &Evidence<'_>, point: (f64, f64)) -> Option<Hit> {
    let all = clickables(ev.desc, ev.els);
    let holders: Vec<&Cand<'_>> = all
        .iter()
        .filter(|c| c.fit >= FIT && c.e.enabled && c.e.frame.is_some_and(|f| inside(f, point)))
        .filter(|c| !occluded(c.e, ev.els))
        .collect();
    let best = holders
        .into_iter()
        .min_by_key(|c| c.e.frame.map_or(i64::MAX, area))?;
    hit(Step::Vote, best.e)
}

/// Steps 1 to 4, in order. The first whose evidence is unique wins; `None` means every step
/// fell through (the agent then votes with the model, then asks).
pub fn resolve(ev: &Evidence<'_>) -> Option<Hit> {
    by_ax(ev)
        .or_else(|| by_text(ev))
        .or_else(|| by_context(ev))
        .or_else(|| by_elimination(ev))
}

/// Step 5, the vote: the largest group of `points` that lie within `tol` of each other, as its
/// centre and size, when it holds at least `min` points and more than half of all of them.
pub fn vote(points: &[(f64, f64)], tol: f64, min: usize) -> Option<((f64, f64), usize)> {
    let mut best: Option<((f64, f64), usize)> = None;
    for p in points {
        let group: Vec<&(f64, f64)> = points
            .iter()
            .filter(|q| (q.0 - p.0).hypot(q.1 - p.1) <= tol)
            .collect();
        if group.len() >= min
            && group.len() * 2 > points.len()
            && best.is_none_or(|(_, n)| group.len() > n)
        {
            let n = group.len() as f64;
            let c = (
                group.iter().map(|q| q.0).sum::<f64>() / n,
                group.iter().map(|q| q.1).sum::<f64>() / n,
            );
            best = Some((c, group.len()));
        }
    }
    best
}

fn role_word(role: &str) -> &'static str {
    match role {
        "Button" | "ToolbarButton" | "SplitButton" | "MenuButton" | "PopUpButton" => "button",
        "MenuItem" => "menu item",
        "Link" | "Hyperlink" => "link",
        "Tab" | "TabItem" => "tab",
        "CheckBox" => "checkbox",
        "RadioButton" => "radio button",
        "Switch" => "switch",
        "TextField" | "TextArea" | "SearchField" | "ComboBox" | "Edit" => "field",
        "Row" | "ListItem" | "Cell" => "row",
        "Image" => "icon",
        _ => "",
    }
}

/// Where a point lies in the region, in words ("at the bottom right").
pub fn position(p: (f64, f64), region: Option<(f64, f64, f64, f64)>) -> String {
    let Some((x, y, w, h)) = region.filter(|r| r.2 > 0.0 && r.3 > 0.0) else {
        return String::new();
    };
    let (u, v) = ((p.0 - x) / w, (p.1 - y) / h);
    let col = if u < 0.34 {
        "left"
    } else if u > 0.66 {
        "right"
    } else {
        ""
    };
    let row = if v < 0.34 {
        "top"
    } else if v > 0.66 {
        "bottom"
    } else {
        ""
    };
    match (row, col) {
        ("", "") => "in the middle".into(),
        ("", c) => format!("on the {c}"),
        (r, "") => format!("at the {r}"),
        (r, c) => format!("at the {r} {c}"),
    }
}

fn name_of(e: &Element) -> String {
    let lead = e.lead();
    let l: String = lead.chars().take(40).collect();
    let role = role_word(&e.role);
    if role.is_empty() || l.to_lowercase().contains(role) {
        format!("the \"{l}\"")
    } else {
        format!("the {l} {role}")
    }
}

/// The element a grounder point is in or next to (a label to name it by), within `r`.
fn nearest(els: &[Element], p: (f64, f64), r: f64) -> Option<&Element> {
    els.iter()
        .filter(|e| !e.label.trim().is_empty() && e.is_clickable_kind() && e.enabled)
        .filter_map(|e| frame_of(e).map(|f| (e, dist_to(f, p), area(f))))
        .filter(|(_, d, _)| *d <= r)
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.cmp(&b.2)))
        .map(|(e, _, _)| e)
}

fn push_choice(
    choices: &mut Vec<Choice>,
    spoken: String,
    label: String,
    r: Option<String>,
    point: (f64, f64),
) {
    let new = choices
        .iter()
        .all(|c| (c.point.0 - point.0).hypot(c.point.1 - point.1) > 4.0);
    if new {
        choices.push(Choice {
            spoken,
            label,
            r#ref: r,
            point,
        });
    }
}

/// The question for a target nothing resolved: it names up to three candidates, from the
/// elements that fit the description and the places the grounder pointed at, with where each
/// is. With no candidate at all it still names the one place the grounder chose.
pub fn ask(ev: &Evidence<'_>) -> Ask {
    let mut choices: Vec<Choice> = Vec::new();
    let region = span(ev);
    let live = |c: &&Cand<'_>| c.e.enabled && !off_region(c.e, ev.region) && !occluded(c.e, ev.els);
    let mut cs = clickables(ev.desc, ev.els);
    cs.sort_by_key(|c| std::cmp::Reverse((c.fit, c.exact)));
    for c in cs.iter().filter(live).take(3) {
        if let Some(p) = centre(c.e) {
            let at = position(p, region);
            let spoken = if at.is_empty() {
                name_of(c.e)
            } else {
                format!("{} {at}", name_of(c.e))
            };
            push_choice(
                &mut choices,
                spoken,
                c.e.lead().to_string(),
                Some(c.e.r#ref.clone()),
                p,
            );
        }
    }
    let r = radius(ev);
    for p in ev.points {
        if choices.len() >= 3 {
            break;
        }
        // a place with no element is nothing a person can answer about
        if let Some(e) = nearest(ev.els, *p, r) {
            let c = centre(e).unwrap_or(*p);
            let at = position(c, region);
            let spoken = if at.is_empty() {
                name_of(e)
            } else {
                format!("{} {at}", name_of(e))
            };
            push_choice(
                &mut choices,
                spoken,
                e.lead().to_string(),
                Some(e.r#ref.clone()),
                c,
            );
        }
    }
    // two things named alike are told apart by their order on the screen
    let mut said: Vec<String> = choices.iter().map(|c| c.spoken.clone()).collect();
    for i in 0..said.len() {
        if said.iter().filter(|s| **s == said[i]).count() > 1 {
            let n = said[..i].iter().filter(|s| **s == said[i]).count();
            let ord = ["first", "second", "third"][n.min(2)];
            said[i] = said[i].replacen("the ", &format!("the {ord} "), 1);
        }
    }
    for (c, s) in choices.iter_mut().zip(&said) {
        c.spoken.clone_from(s);
    }
    let d = ev.desc;
    let question = match said.as_slice() {
        [] => {
            format!("I could not tell which one \"{d}\" is. Can you say its name, or where it is?")
        }
        [a] => format!("Do you mean {a} for \"{d}\"?"),
        [a, b] => format!("For \"{d}\", do you mean {a} or {b}?"),
        [a, b, c, ..] => format!("For \"{d}\", do you mean {a}, {b} or {c}?"),
    };
    Ask { question, choices }
}

/// What to say in place of a question of [`ask`] that offers one thing which has no word in common
/// with what was named: "the purple download button" is not the typeface button, it is not there.
pub fn not_there(text: &str) -> Option<String> {
    let (offer, rest) = text
        .strip_prefix("Do you mean the ")?
        .split_once(" for \"")?;
    let named = rest.strip_suffix("\"?")?;
    // A stray letter names nothing: no offer can fit it.
    if named.trim().chars().count() < 3 {
        return Some("I do not see that here.".into());
    }
    const LOOSE: &[&str] = &[
        "the", "a", "an", "button", "link", "icon", "field", "at", "top", "bottom", "left",
        "right", "middle", "in", "on", "of", "my", "this", "that", "red", "blue", "green",
        "yellow", "purple", "orange", "pink", "black", "white", "gray", "grey", "big", "small",
        "page", "window", "one",
    ];
    let words = |s: &str| -> Vec<String> {
        s.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() > 1 && !LOOSE.contains(w))
            .map(str::to_string)
            .collect()
    };
    let (o, n) = (words(offer), words(named));
    let near = |a: &str, b: &str| {
        a == b || (a.len() > 3 && b.len() > 3 && (a.starts_with(&b[..4]) || b.starts_with(&a[..4])))
    };
    if n.is_empty() || n.len() > 4 || o.iter().any(|a| n.iter().any(|b| near(a, b))) {
        return None;
    }
    Some(format!("I do not see {named} here."))
}

/// Whether `text` is a question of [`ask`]: the thing was not found, rather than found twice.
pub fn is_unsure_question(text: &str) -> bool {
    text.starts_with("I could not tell which one \"")
        || text.starts_with("Do you mean the ")
        || (text.starts_with("For \"") && text.contains("\", do you mean "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thing_that_is_not_there_is_not_offered_as_another() {
        assert_eq!(
            not_there("Do you mean the bold checkbox at the top left for \"t\"?").as_deref(),
            Some("I do not see that here.")
        );
        assert_eq!(
            not_there("Do you mean the typeface button at the top left for \"the purple download button\"?").as_deref(),
            Some("I do not see the purple download button here.")
        );
        assert!(not_there(
            "Do you mean the Downloads link at the top for \"the download button\"?"
        )
        .is_none());
        assert!(not_there("Which one do you mean?").is_none());
    }

    use crate::tree::parse_tree;

    const REGION: Option<(f64, f64, f64, f64)> = Some((0.0, 0.0, 1000.0, 800.0));

    fn ev<'a>(
        desc: &'a str,
        els: &'a [Element],
        points: &'a [(f64, f64)],
        ctx: &'a [String],
    ) -> Evidence<'a> {
        Evidence {
            desc,
            els,
            region: REGION,
            points,
            ctx,
            rules: Rules::default(),
        }
    }

    #[test]
    fn a_unique_label_near_the_grounder_point_resolves_in_step_ax() {
        let els = parse_tree(
            "e1 Button \"Save\" @100,700,80,30\ne2 Button \"Cancel\" @200,700,80,30\ne3 Button \"Share\" @300,700,80,30",
        );
        let h = resolve(&ev("the Save button", &els, &[(150.0, 640.0)], &[])).unwrap();
        assert_eq!(
            (h.step, h.r#ref.as_str(), h.point),
            (Step::Ax, "e1", (140.0, 715.0))
        );
        // far from every grounder point and not allowed anywhere: falls through
        assert!(resolve(&ev("the Save button", &els, &[(900.0, 100.0)], &[])).is_none());
        // no grounder point at all (the grounder failed): the same rule, no near
        assert!(resolve(&ev("the Save button", &els, &[], &[])).is_none());
        let mut e = ev("the Save button", &els, &[], &[]);
        e.rules.exact_anywhere = true;
        assert_eq!(resolve(&e).unwrap().r#ref, "e1");
    }

    #[test]
    fn two_that_fit_are_not_resolved_by_ax() {
        let els = parse_tree(
            "e1 Button \"Send\" @100,700,80,30\ne2 MenuItem \"Send later\" @400,100,120,24",
        );
        // exact label wins over the longer one when the grounder is near it
        let h = by_ax(&ev("Send", &els, &[(140.0, 700.0)], &[])).unwrap();
        assert_eq!(h.r#ref, "e1");
        // a point near neither: nothing
        assert!(by_ax(&ev("Send", &els, &[(800.0, 400.0)], &[])).is_none());
        // two exact twins: never step ax
        let twins =
            parse_tree("e1 Button \"Send\" @100,700,80,30\ne2 Button \"Send\" @400,100,80,30");
        assert!(by_ax(&ev("Send", &twins, &[(140.0, 700.0)], &[])).is_none());
    }

    #[test]
    fn text_on_the_screen_leads_to_the_row_that_holds_it() {
        let els = parse_tree(
            "e1 Row \"\" @0,100,300,60\ne2 StaticText \"Daily reading\" @20,120,120,20\ne3 StaticText \"Weekly\" @20,220,100,20",
        );
        // a row without a label is not a clickable kind, and bare text is not a target
        assert!(by_text(&ev(
            "the Daily reading section",
            &els,
            &[(80.0, 130.0)],
            &[]
        ))
        .is_none());
        let els = parse_tree(
            "e1 Row \"x\" @0,100,300,60\ne2 StaticText \"Daily reading\" @20,120,120,20",
        );
        let h = by_text(&ev("Daily reading", &els, &[(80.0, 130.0)], &[])).unwrap();
        assert_eq!(h.r#ref, "e1");
        assert!(by_text(&ev("Daily reading", &els, &[(900.0, 700.0)], &[])).is_none());
    }

    #[test]
    fn the_conversation_picks_between_two_people() {
        let els = parse_tree(
            "e1 Row \"Aryan Bains | see you\" @0,100,300,60\ne2 Row \"Aryan Rao | ok\" @0,200,300,60",
        );
        let none: Vec<String> = Vec::new();
        assert!(resolve(&ev("Aryan", &els, &[], &none)).is_none());
        let ctx = vec!["Aryan Rao".to_string()];
        let h = by_context(&ev("Aryan", &els, &[], &ctx)).unwrap();
        assert_eq!((h.step, h.r#ref.as_str()), (Step::Context, "e2"));
        // a hint that names both, or neither, decides nothing
        let both = vec!["Aryan Bains".to_string(), "Aryan Rao".to_string()];
        assert!(by_context(&ev("Aryan", &els, &[], &both)).is_none());
        let other = vec!["Safari".to_string()];
        assert!(by_context(&ev("Aryan", &els, &[], &other)).is_none());
    }

    #[test]
    fn disabled_offscreen_and_covered_candidates_are_dropped() {
        let els = parse_tree(
            "e1 Button \"Send\" @100,700,80,30 [disabled]\ne2 Button \"Send\" @300,700,80,30\ne3 Button \"Send\" @5000,5000,80,30",
        );
        // the disabled twin and the off-screen twin go; e2 is the one
        let h = by_elimination(&ev("Send", &els, &[], &[])).unwrap();
        assert_eq!((h.step, h.r#ref.as_str()), (Step::Eliminate, "e2"));
        // a sheet over one of two
        let els = parse_tree(
            "e1 Window \"W\" @0,0,1000,800\n  e2 Button \"Delete\" @100,700,80,30\n  e3 Sheet \"S\" @50,600,300,150\n    e4 Button \"Delete\" @600,60,80,30\n  e5 Button \"Delete\" @700,500,80,30",
        );
        let _ = els;
        let els = parse_tree(
            "e1 Button \"Delete\" @100,700,80,30\ne2 Sheet \"S\" @50,650,300,140\ne3 Button \"Delete\" @600,100,80,30",
        );
        let h = by_elimination(&ev("Delete", &els, &[], &[])).unwrap();
        assert_eq!(h.r#ref, "e3");
        // two live ones stay a question
        let two =
            parse_tree("e1 Button \"Send\" @100,700,80,30\ne2 Button \"Send\" @300,700,80,30");
        assert!(by_elimination(&ev("Send", &two, &[], &[])).is_none());
    }

    #[test]
    fn a_sheets_own_buttons_are_not_covered_by_it() {
        let els = parse_tree(
            "e1 Sheet \"S\" @50,650,300,140\n  e2 Button \"Delete\" @100,700,80,30\ne3 Button \"Delete\" @600,700,80,30\ne4 Sheet \"T\" @550,650,300,140",
        );
        // e2 is inside sheet e1 (its ancestor), e3 is under sheet e4: e2 is the live one
        let h = by_elimination(&ev("Delete", &els, &[], &[])).unwrap();
        assert_eq!(h.r#ref, "e2");
    }

    #[test]
    fn a_vote_needs_a_clear_majority() {
        let pts = [
            (100.0, 100.0),
            (102.0, 101.0),
            (99.0, 98.0),
            (400.0, 300.0),
            (101.0, 100.0),
        ];
        let (c, n) = vote(&pts, 8.0, 3).unwrap();
        assert_eq!(n, 4);
        assert!((c.0 - 100.5).abs() < 1.0);
        let split = [
            (100.0, 100.0),
            (400.0, 300.0),
            (100.0, 102.0),
            (400.0, 301.0),
        ];
        assert!(vote(&split, 8.0, 2).is_none());
        assert!(vote(&pts[..2], 8.0, 3).is_none());
        assert!(vote(&[], 8.0, 1).is_none());
    }

    #[test]
    fn the_question_names_what_was_found_and_never_asks_where() {
        let els = parse_tree(
            "e1 Button \"Send\" @800,740,80,30\ne2 MenuItem \"Send later\" @400,20,120,24",
        );
        let a = ask(&ev("Send", &els, &[(840.0, 755.0)], &[]));
        assert_eq!(a.choices.len(), 2);
        assert_eq!(
            a.question,
            "For \"Send\", do you mean the Send button at the bottom right or the Send later menu item at the top?"
        );
        // a point with no element near it is still named, by where it is
        let a = ask(&ev(
            "the red thing",
            &[],
            &[(100.0, 100.0), (900.0, 700.0)],
            &[],
        ));
        assert!(a.choices.is_empty());
        assert!(a.question.contains("could not tell which one"));
        assert!(!a.question.contains("spot"));
        // nothing at all: still a choice of regions, not an open "where?"
        let a = ask(&ev("it", &[], &[], &[]));
        assert!(a.choices.is_empty());
        assert!(a.question.contains("name, or where it is"));
    }

    #[test]
    fn positions_are_nine_cells() {
        let r = REGION;
        assert_eq!(position((10.0, 10.0), r), "at the top left");
        assert_eq!(position((500.0, 10.0), r), "at the top");
        assert_eq!(position((990.0, 400.0), r), "on the right");
        assert_eq!(position((500.0, 400.0), r), "in the middle");
        assert_eq!(position((500.0, 400.0), None), "");
    }

    #[test]
    fn a_vote_needs_an_element_that_fits_to_hold_the_point() {
        let els = parse_tree(
            "e1 Link \"Docs\" @300,100,100,100\ne2 Link \"Docs\" @700,600,60,20\ne3 Button \"Other\" @0,0,50,50",
        );
        let h = by_vote(&ev("the Docs link", &els, &[], &[]), (350.0, 150.0)).unwrap();
        assert_eq!((h.step, h.r#ref.as_str()), (Step::Vote, "e1"));
        // a point in an element that does not fit, or in no element: not a click
        assert!(by_vote(&ev("the Docs link", &els, &[], &[]), (20.0, 20.0)).is_none());
        assert!(by_vote(&ev("the Docs link", &els, &[], &[]), (500.0, 400.0)).is_none());
        let off = parse_tree("e1 Link \"Docs\" @300,100,100,100 [disabled]");
        assert!(by_vote(&ev("the Docs link", &off, &[], &[]), (350.0, 150.0)).is_none());
    }
}
