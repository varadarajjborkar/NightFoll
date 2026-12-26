//! `screen:<description>` refs. The planner names a target it cannot know the position of
//! (`from_ref: "screen:the volume slider knob"`); the agent finds it on the screen before the
//! safety gate and the executor see the call. Contract: `docs/design/pointer-grounding.md`.
//!
//! A ref is resolved from the accessibility elements of the window when one fits well (plain
//! clicks, scroll areas, hover targets), otherwise by the grounder on one screenshot shared by
//! every ref of the plan, with the role-prefixed instruction the grounder was trained on. A ref
//! that cannot be resolved becomes a short question and nothing runs.

use super::elsewhere::is_place_ref;
use super::*;
use crate::report::PointerResolution;
use nf_screen::{
    cascade, centre, check_grounded, describe as describe_request, describe_area, is_vague,
    label_fit, match_target, off_capture, parse_target, vet_point, Check, Element, Pick, Vet,
};
use serde_json::Value;

const PREFIX: &str = "screen:";

/// What a ref points at; it selects the grounder instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    DragStart,
    DragEnd,
    ScrollArea,
    HoverTarget,
    Click,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Role::DragStart => "drag_start",
            Role::DragEnd => "drag_end",
            Role::ScrollArea => "scroll_area",
            Role::HoverTarget => "hover_target",
            Role::Click => "click",
        }
    }

    /// The grounder instruction (after the usual localisation prompt). A click is the plain
    /// instruction, unchanged.
    fn instruction(self, desc: &str) -> String {
        match self {
            Role::DragStart => format!("Start point of the drag: {desc}"),
            Role::DragEnd => format!("End point of the drag: {desc}"),
            Role::ScrollArea => format!("Scroll area: {desc}"),
            Role::HoverTarget => format!("Hover target: {desc}"),
            Role::Click => desc.to_string(),
        }
    }

    /// The question when this point cannot be found.
    fn question(self, desc: &str) -> String {
        let what = match self {
            Role::DragStart => "where to start the drag",
            Role::DragEnd => "where to end the drag",
            Role::ScrollArea => "where to scroll",
            Role::HoverTarget => "what to hover over",
            Role::Click => "what to click",
        };
        format!("I could not find \"{desc}\" on the screen. Can you tell me {what}?")
    }

    /// Whether an accessibility element may stand in for the point. Both ends of a drag are
    /// points inside one element (a slider knob, a text span), so the element centre is wrong.
    fn may_use_element(self) -> bool {
        matches!(self, Role::ScrollArea | Role::HoverTarget | Role::Click)
    }
}

/// The ref argument of a pointer tool that may hold a `screen:` ref, with the arguments that
/// take its place.
fn role_of(tool: &str, key: &str) -> Option<(Role, &'static str, &'static str)> {
    match (tool, key) {
        ("ui_drag", "from_ref") => Some((Role::DragStart, "from_x", "from_y")),
        ("ui_drag", "to_ref") => Some((Role::DragEnd, "to_x", "to_y")),
        ("ui_scroll", "ref") => Some((Role::ScrollArea, "x", "y")),
        ("ui_move", "ref") => Some((Role::HoverTarget, "x", "y")),
        ("ui_click", "ref") => Some((Role::Click, "x", "y")),
        _ => None,
    }
}

const REF_KEYS: [&str; 3] = ["ref", "from_ref", "to_ref"];

/// Whether `s` has the shape of a `ui_tree` ref on every platform: `e` and a number.
fn is_element_ref(s: &str) -> bool {
    s.strip_prefix('e')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Words that name the whole window or page, not a spot in it: a scroll with such a ref scrolls
/// the window in front (the executor aims at its centre) and needs no grounding.
fn is_whole_window(t: &str) -> bool {
    let l = t.trim().to_lowercase();
    if l.strip_prefix('#')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    {
        return true;
    }
    matches!(
        l.as_str(),
        "window"
            | "the window"
            | "screen"
            | "the screen"
            | "page"
            | "the page"
            | "this"
            | "it"
            | "here"
            | "content"
            | "main"
            | "main window"
            | "front window"
            | "frontmost window"
            | "current window"
            | "active window"
            | "the active window"
            | "the current window"
            | "the main window"
            | "the frontmost window"
            | "feed"
            | "the feed"
    )
}

/// A planner that cannot see the tree sometimes writes a name where a ref belongs
/// (`{"ref": "window"}`, `{"ref": "#1"}`): the executor would fail it as an unknown ref. On the
/// pointer tools such a ref is taken as the description of the target, that is as
/// `screen:<text>`, and then resolved like any other. Real refs (`e12`) and refs that already
/// carry the prefix are left alone. Returns how many refs were rewritten.
pub(super) fn describe_unknown_refs(calls: &mut [ToolCall]) -> usize {
    let mut n = 0;
    for c in calls.iter_mut() {
        let tool = c.name.clone();
        let Some(args) = c.arguments.as_object_mut() else {
            continue;
        };
        for key in REF_KEYS {
            if role_of(&tool, key).is_none() {
                continue;
            }
            let Some(text) = args.get(key).and_then(Value::as_str) else {
                continue;
            };
            let t = text.trim();
            if description(t).is_some() || is_element_ref(t) || is_place_ref(t) {
                continue;
            }
            if tool == "ui_scroll" && key == "ref" && is_whole_window(t) {
                args.remove(key);
                n += 1;
                continue;
            }
            args.insert(key.to_string(), Value::String(format!("{PREFIX}{t}")));
            n += 1;
        }
    }
    n
}

/// A `screen:` description that carries more than the target (the planner copied the rest of the
/// sentence: "show more? I want it expanded. Yeah", "clear in the recent posts because I do not
/// want those") is cut at the sentence end and before a reason clause. The cut is by sentence
/// structure, so it holds for any label and any app.
pub(super) fn trim_descriptions(calls: &mut [ToolCall]) -> usize {
    let mut n = 0;
    for c in calls.iter_mut() {
        let tool = c.name.clone();
        for key in REF_KEYS {
            if role_of(&tool, key).is_none() {
                continue;
            }
            let Some(raw) = c.arguments.get(key).and_then(Value::as_str) else {
                continue;
            };
            let Some(d) = description(raw) else { continue };
            let t = nf_screen::trim_label(d);
            if t.is_empty() || t == d {
                continue;
            }
            if let Some(a) = c.arguments.as_object_mut() {
                a.insert(key.to_string(), Value::String(format!("{PREFIX}{t}")));
                n += 1;
            }
        }
    }
    n
}

/// The description of a `screen:` ref, `None` for any other string.
fn description(value: &str) -> Option<&str> {
    let v = value.trim();
    let head = v.get(..7)?;
    head.eq_ignore_ascii_case("screen:").then(|| v[7..].trim())
}

/// One `screen:` ref found in a plan.
#[derive(Debug, Clone)]
pub(super) struct Slot {
    call: usize,
    role: Role,
    key: &'static str,
    x_key: &'static str,
    y_key: &'static str,
    raw: String,
    desc: String,
}

/// Every `screen:` ref of the plan, in call order. A ref on a call that has no pointer role for
/// it (`ui_type` with `screen:...`) is an `Err` with the call's tool name: it can never run.
fn find_slots(calls: &[ToolCall]) -> Result<Vec<Slot>, String> {
    let mut out = Vec::new();
    for (i, c) in calls.iter().enumerate() {
        for key in REF_KEYS {
            let Some(raw) = c.arguments.get(key).and_then(Value::as_str) else {
                continue;
            };
            let Some(desc) = description(raw) else {
                continue;
            };
            let Some((role, x_key, y_key)) = role_of(&c.name, key) else {
                return Err(c.name.clone());
            };
            out.push(Slot {
                call: i,
                role,
                key,
                x_key,
                y_key,
                raw: raw.to_string(),
                desc: desc.to_string(),
            });
        }
    }
    Ok(out)
}

/// Replace a `screen:` description that names nothing (`screen:#1`, `screen:ok`, `screen:it`)
/// by the target taken from the request, or drop it (a scroll then uses the window in front)
/// or ask. The grounder is never sent a description it cannot use.
fn fix_vague(calls: &mut [ToolCall], request: &str) -> Result<usize, String> {
    let mut n = 0;
    for c in calls.iter_mut() {
        let tool = c.name.clone();
        for key in REF_KEYS {
            if role_of(&tool, key).is_none() {
                continue;
            }
            let Some(raw) = c.arguments.get(key).and_then(Value::as_str) else {
                continue;
            };
            let Some(d) = description(raw) else {
                continue;
            };
            // "the chat button" for "chat from work version": the planner kept the kind and lost
            // the name; the name from the request is what tells the option from its siblings.
            let named = (tool != "ui_scroll" && nf_screen::names_only_a_kind(d))
                .then(|| nf_screen::named_option(request))
                .flatten();
            if !is_vague(d) && named.is_none() {
                continue;
            }
            let better = if named.is_some() {
                named
            } else if tool == "ui_scroll" {
                describe_area(request)
            } else {
                describe_request(request)
            };
            let Some(args) = c.arguments.as_object_mut() else {
                continue;
            };
            match better {
                Some(b) => {
                    args.insert(key.to_string(), Value::String(format!("{PREFIX}{b}")));
                }
                None if tool == "ui_scroll" => {
                    args.remove(key);
                }
                None => return Err("I am not sure what to point at. What is it called?".into()),
            }
            n += 1;
        }
    }
    Ok(n)
}

/// The coordinate pairs a pointer call can carry, with the ref key that would replace each.
fn coord_slots(tool: &str) -> &'static [(&'static str, &'static str, &'static str, Role)] {
    match tool {
        "ui_click" => &[("ref", "x", "y", Role::Click)],
        "ui_move" => &[("ref", "x", "y", Role::HoverTarget)],
        "ui_scroll" => &[("ref", "x", "y", Role::ScrollArea)],
        "ui_drag" => &[
            ("from_ref", "from_x", "from_y", Role::DragStart),
            ("to_ref", "to_x", "to_y", Role::DragEnd),
        ],
        _ => &[],
    }
}

/// The planner never sees frames, so raw `x`,`y` in its pointer calls are guesses (demo logs of
/// 2026-12-20). Each pair is kept only when the user said the numbers, snapped to the element it
/// falls in when the planner was shown that element and its label fits the request, and
/// otherwise replaced by `screen:<what the user named>` for the resolver (or dropped for a scroll
/// that named nothing). With nothing to look for the answer is a question, never a click.
pub(super) fn vet_planner_points(
    calls: &mut [ToolCall],
    request: &str,
    shown: &[Element],
    rep: &mut RequestReport,
) -> Result<usize, String> {
    let mut n = 0;
    for c in calls.iter_mut() {
        let tool = c.name.clone();
        for &(ref_key, xk, yk, role) in coord_slots(&tool) {
            let Some(args) = c.arguments.as_object_mut() else {
                continue;
            };
            let (Some(x), Some(y)) = (
                args.get(xk).and_then(Value::as_f64),
                args.get(yk).and_then(Value::as_f64),
            ) else {
                continue;
            };
            if args.get(ref_key).is_some_and(|r| r.is_string()) {
                continue;
            }
            let verdict = vet_point(&tool, request, x, y, shown);
            let (check, desc) = match &verdict {
                Vet::Keep => ("kept", String::new()),
                Vet::Snap(r) => ("snap", r.clone()),
                Vet::Describe(d) => ("describe", d.clone()),
                Vet::Drop => ("drop", String::new()),
                Vet::Ask => ("ask", String::new()),
            };
            rep.pointer.push(PointerResolution {
                tool: tool.clone(),
                reference: desc,
                role: role.name().to_string(),
                point: Some((x.round() as i64, y.round() as i64)),
                source: "planner_guard".into(),
                why: None,
                ms: 0.0,
                check: Some(check.into()),
                distance: None,
                verify_ms: 0.0,
            });
            tracing::info!(target: "nf_pointer", tool = %tool, check, "planner coordinates vetted");
            match verdict {
                Vet::Keep => {}
                Vet::Snap(r) => {
                    args.remove(xk);
                    args.remove(yk);
                    args.insert(ref_key.to_string(), Value::String(r));
                    n += 1;
                }
                Vet::Describe(d) => {
                    args.remove(xk);
                    args.remove(yk);
                    args.insert(ref_key.to_string(), Value::String(format!("{PREFIX}{d}")));
                    n += 1;
                }
                Vet::Drop => {
                    args.remove(xk);
                    args.remove(yk);
                    n += 1;
                }
                Vet::Ask => {
                    return Err(
                        "I am not sure where to point. Which one do you mean? Say its name.".into(),
                    );
                }
            }
        }
    }
    Ok(n)
}

/// What the grounder was asked and what it is for.
pub(super) struct Query<'a> {
    pub request: &'a str,
    pub tool: &'a str,
    pub role: Role,
    pub desc: &'a str,
    pub instruction: &'a str,
    /// The stop of the request this is for.
    pub cancel: &'a CancelToken,
}

/// A grounded and checked point.
pub(super) struct Located {
    pub grounded: Grounded,
    pub screen: (f64, f64),
    /// `ax`, `zoom` or `off`.
    pub check: &'static str,
    pub distance: Option<f64>,
    pub verify_ms: f64,
}

/// Why no point came out: `Unsure` carries the question for the user (nothing is clicked),
/// `Failed` the reason a model or the capture did not answer.
pub(super) enum Miss {
    Unsure(String),
    Failed(String),
}

#[derive(Default)]
struct Trail {
    first_px: Option<(f64, f64)>,
    first_screen: Option<(f64, f64)>,
    second_screen: Option<(f64, f64)>,
    distance: Option<f64>,
    confirmed: Option<String>,
    chosen: Option<(f64, f64)>,
    reason: String,
    ground_ms: f64,
    verify_ms: f64,
    image_px: (u32, u32),
    conf: Option<f64>,
    second_px: Option<(f64, f64)>,
    /// A question that no evidence can answer (the window is on another display).
    no_rescue: bool,
    /// The cascade step that resolved the point.
    step: Option<&'static str>,
}

fn unsure(desc: &str) -> String {
    format!("I am not sure which one is \"{desc}\". Can you tell me more, or where it is?")
}

/// What a ref became.
enum Found {
    /// An accessibility ref of the window.
    Element(String),
    /// A screen point.
    Point(f64, f64),
}

fn apply(call: &mut ToolCall, slot: &Slot, found: &Found) {
    let Some(args) = call.arguments.as_object_mut() else {
        return;
    };
    match found {
        Found::Element(r) => {
            args.insert(slot.key.to_string(), Value::String(r.clone()));
        }
        Found::Point(x, y) => {
            args.remove(slot.key);
            args.insert(slot.x_key.to_string(), json!(x));
            args.insert(slot.y_key.to_string(), json!(y));
        }
    }
}

/// "Drag the volume slider" for the safety log and the refusal text of a resolved call.
fn describe(tool: &str, slots: &[&Slot]) -> String {
    let d = |r: Role| slots.iter().find(|s| s.role == r).map(|s| s.desc.as_str());
    match tool {
        "ui_drag" => match (d(Role::DragStart), d(Role::DragEnd)) {
            (Some(a), Some(b)) if a != b => format!("Drag {a} to {b}"),
            (Some(a), _) | (None, Some(a)) => format!("Drag {a}"),
            _ => "Drag".into(),
        },
        "ui_scroll" => format!("Scroll {}", d(Role::ScrollArea).unwrap_or("the screen")),
        "ui_move" => format!("Hover over {}", d(Role::HoverTarget).unwrap_or("a point")),
        _ => format!("Click {}", d(Role::Click).unwrap_or("a point")),
    }
}

/// The note kept for a resolved call: the call as it will run and what it was asked as.
pub(super) type Note = (ToolCall, String);

/// The note of `call` (compared by tool and arguments), or the generic description.
pub(super) fn said(notes: &[Note], call: &ToolCall) -> Option<String> {
    notes
        .iter()
        .find(|(c, _)| c.name == call.name && c.arguments == call.arguments)
        .map(|(_, d)| d.clone())
}

/// The menu bar or Dock call the words "click <desc>" name, if the rules know one.
fn outside_call(fast: &FastPath, desc: &str) -> Option<ToolCall> {
    let said = format!("click {}", desc.trim());
    let Decision::Match(m) = fast.decide(&said, &ContextSnapshot::default()) else {
        return None;
    };
    let [call] = m.calls.as_slice() else {
        return None;
    };
    let named = matches!(call.name.as_str(), "menu_select" | "menubar_click")
        || (call.name == "app_open" && outside_windows(desc));
    named.then(|| call.clone())
}

/// Whether the request is about the menu bar, the Dock or the desktop, which are in no window.
fn outside_windows(request: &str) -> bool {
    let r = request.to_lowercase();
    [
        "menu bar",
        "menubar",
        "apple menu",
        "apple logo",
        "dock",
        "desktop",
    ]
    .iter()
    .any(|p| r.contains(p))
}

fn in_window(app: &str, title: &str, noun: Option<&str>, target: &str) -> String {
    let title: String = title.chars().take(80).collect();
    let noun = noun.unwrap_or("thing");
    let window = if title.is_empty() {
        format!("In the {app} window")
    } else {
        format!("In the {app} window \"{title}\"")
    };
    format!("{window}, the {noun} the user means by: {target}")
}

/// A window smaller than this on a side is a panel: what is around it is needed to know it.
const SMALL_WINDOW: i64 = 160;
/// How far down the title of a window reaches, in points.
const TITLE_BAR: i64 = 40;

/// Half of each side of `region` round `at`, kept inside it. Nothing when the point lies outside.
fn part_round(at: (f64, f64), region: (f64, f64, f64, f64)) -> Option<(f64, f64, f64, f64)> {
    let (x, y, w, h) = region;
    let (pw, ph) = (w / 2.0, h / 2.0);
    let inside = (x..=x + w).contains(&at.0) && (y..=y + h).contains(&at.1);
    inside.then(|| {
        (
            (at.0 - pw / 2.0).clamp(x, x + w - pw),
            (at.1 - ph / 2.0).clamp(y, y + h - ph),
            pw,
            ph,
        )
    })
}

impl Agent {
    /// Ground `q` on `shot` and check the point before anything clicks it. Order of trust: an
    /// accessibility element under the point whose label fits the description confirms it (no
    /// extra model call, and the click moves to the element centre); otherwise a second grounder
    /// pass on a crop must land within `[pointer] agree` of the first, else the answer is a
    /// question. A window on another display than the capture is a question too. Writes a debug
    /// record when `[pointer] record` is on.
    pub(super) async fn locate(
        &self,
        shot: &Shot,
        trace: &Trace,
        q: &Query<'_>,
        els: &[Element],
    ) -> Result<Located, Miss> {
        // The grounder is told which window the thing is in: measured on real screens it places
        // the point far better than the words alone.
        let told = self.told_the_window(q);
        let q = &Query {
            instruction: &told,
            ..*q
        };
        let mut trail = Trail::default();
        let res = self.locate_inner(shot, trace, q, els, &mut trail).await;
        let res = match res {
            Err(miss) => self.rescue(shot, trace, q, els, &mut trail, miss).await,
            ok => ok,
        };
        // A point on the user's own words, printed somewhere on the screen, is no target.
        let res = match res {
            Ok(l) if self.on_echo(l.screen.0, l.screen.1) => {
                trail.reason = "the point is on text that repeats the request".into();
                trail.chosen = None;
                Err(Miss::Unsure(unsure(q.desc)))
            }
            other => other,
        };
        if self.cfg.pointer.record {
            self.record_pointing(shot, trace, q, els, &trail, &res);
        }
        res
    }

    /// A plain click described as a menu bar or Dock thing ("on the Apple logo", "Safari in the
    /// dock"), as the call that presses it by name.
    fn outside_window_call(&self, call: &ToolCall) -> Option<ToolCall> {
        if call.name != "ui_click" || call.arguments.as_object()?.len() != 1 {
            return None;
        }
        let desc = call.arguments.get("ref")?.as_str()?.strip_prefix(PREFIX)?;
        outside_call(&self.fast, desc)
    }

    /// The grounder target of a click with the window it is in (arm H3-w3 of
    /// `evals/realscreen`). Other roles, and things outside every window, keep the plain words.
    fn told_the_window(&self, q: &Query<'_>) -> String {
        let (app, title) = self.att_window().unwrap_or_else(|| self.px.front());
        if !matches!(q.role, Role::Click) || app.is_empty() || outside_windows(q.request) {
            return q.instruction.to_string();
        }
        let noun = nf_screen::parse_target(q.request, false).and_then(|t| t.noun);
        in_window(&app, &title, noun.as_deref(), q.instruction)
    }

    /// The window in front with all its pixels, for a press in it: what lies in other windows can
    /// not be taken for it, and the picture holds more of what can. Nothing with the switch off,
    /// for the menu bar and the Dock, or when the window is not known or not on the main display.
    pub(super) async fn window_alone(
        &self,
        els: &[Element],
        request: &str,
        trace: &Trace,
        cancel: &CancelToken,
    ) -> Option<Shot> {
        if !self.cfg.pointer.window || outside_windows(request) {
            return None;
        }
        let (x, y, w, h) = els.iter().find(|e| e.role == "Window")?.frame?;
        if w < SMALL_WINDOW || h < SMALL_WINDOW {
            return None;
        }
        let g = trace.stage("capture");
        let args = json!({"x": x, "y": y, "w": w, "h": h});
        let o = self
            .mcp
            .call_tool("screen_sharp", args, Self::call_opts(cancel, 3000))
            .await;
        g.finish();
        let shot = Self::shot_of(o).ok()?;
        // Half of it on another display: the whole picture is the better one.
        let (_, _, sw, sh) = shot.region()?;
        (sw * sh > 0.9 * (w * h) as f64).then_some(shot)
    }

    /// Where the one line of text stands that says just what is to be pressed.
    pub(super) async fn read_off(
        &self,
        desc: &str,
        els: &[Element],
        cancel: &CancelToken,
    ) -> Option<(f64, f64)> {
        let name = nf_screen::name_in(desc)?;
        let o = match self
            .mcp
            .call_tool("screen_text", json!({}), Self::call_opts(cancel, 1800))
            .await
        {
            Ok(o) if o.ok => o,
            Ok(o) => {
                tracing::info!(target: "nf_pointer", step = "read", why = %o.summary, "the reader gave nothing");
                return None;
            }
            Err(e) => {
                tracing::info!(target: "nf_pointer", step = "read", why = %e, "the reader failed");
                return None;
            }
        };
        // The title of the window names no button.
        let title = els.iter().find(|e| e.role == "Window").and_then(|e| {
            let (_, y, _, _) = e.frame?;
            Some((nf_screen::name_in(&format!("\"{}\"", e.label))?, y))
        });
        let is_title = |l: &nf_screen::SeenLine| {
            title.as_ref().is_some_and(|(t, y)| {
                l.frame.1 < y + TITLE_BAR
                    && nf_screen::name_in(&format!("\"{}\"", l.text)).as_ref() == Some(t)
            })
        };
        let lines: Vec<nf_screen::SeenLine> = o
            .data
            .get("lines")?
            .as_array()?
            .iter()
            .filter_map(|l| {
                let n = |k: &str| l.get(k).and_then(Value::as_i64);
                Some(nf_screen::SeenLine {
                    text: l.get("text")?.as_str()?.to_string(),
                    frame: (n("x")?, n("y")?, n("w")?, n("h")?),
                })
            })
            .filter(|l| !is_title(l))
            .collect();
        let Some(line) = nf_screen::line_saying(&name, &lines) else {
            tracing::info!(target: "nf_pointer", step = "read", name = %name, lines = lines.len(), "no one line says it");
            return None;
        };
        let (x, y, w, h) = line.frame;
        let at = ((x + w / 2) as f64, (y + h / 2) as f64);
        // The user's own words, printed somewhere, are no button.
        let echo = self.on_echo(at.0, at.1);
        tracing::info!(target: "nf_pointer", step = "read", name = %name, x = at.0, y = at.1, echo, "a line says it");
        (!echo).then_some(at)
    }

    async fn locate_inner(
        &self,
        shot: &Shot,
        trace: &Trace,
        q: &Query<'_>,
        els: &[Element],
        trail: &mut Trail,
    ) -> Result<Located, Miss> {
        let pc = &self.cfg.pointer;
        if let Some(region) = shot.region() {
            if !els.is_empty() && off_capture(els, region) {
                trail.reason = "the attended window is on another display".into();
                trail.no_rescue = true;
                return Err(Miss::Unsure(
                    "That window is on another display than the one I can see. Can you bring it to the main screen?".into(),
                ));
            }
        }
        let t = Instant::now();
        let (g, w, h) = self
            .ground_in(shot, trace, q.instruction)
            .await
            .map_err(|e| {
                trail.reason = e.clone();
                Miss::Failed(e)
            })?;
        let ground_ms = t.elapsed().as_secs_f64() * 1000.0;
        trail.ground_ms = ground_ms;
        trail.image_px = (w, h);
        let (px, py) = (g.point.x, g.point.y);
        trail.first_px = Some((px, py));
        let inside = px.is_finite()
            && py.is_finite()
            && (0.0..=f64::from(w)).contains(&px)
            && (0.0..=f64::from(h)).contains(&py);
        if !inside {
            trail.reason = format!("the point {px:.0},{py:.0} is outside the {w}x{h} capture");
            return Err(Miss::Failed(trail.reason.clone()));
        }
        let (x, y) = shot.to_screen(g.point);
        trail.first_screen = Some((x, y));
        trail.conf = g.confidence;
        let mut out = Located {
            grounded: g,
            screen: (x, y),
            check: "off",
            distance: None,
            verify_ms: 0.0,
        };
        if !pc.verify {
            trail.chosen = Some(out.screen);
            return Ok(out);
        }
        if let Check::Confirmed(r) = check_grounded(q.desc, x, y, els) {
            trail.confirmed = Some(r.clone());
            out.check = "ax";
            let at = els.iter().find(|e| e.r#ref == r).and_then(centre);
            if let (true, Some((cx, cy))) = (q.role.may_use_element(), at) {
                out.screen = (cx.round(), cy.round());
            }
            trail.chosen = Some(out.screen);
            return Ok(out);
        }
        // Second pass or not, a first pass the model itself was not sure of is not a click.
        if let Some(c) = out.grounded.confidence {
            if pc.min_conf > 0.0 && c < f64::from(pc.min_conf) {
                trail.reason = format!(
                    "the grounder was not sure of the point (confidence {c:.2}, minimum {:.2})",
                    pc.min_conf
                );
                return Err(Miss::Unsure(unsure(q.desc)));
            }
        }
        // A very confident first pass needs no second opinion: the second pass never vetoed a
        // wrong point above this level in the calibration (docs/design/pointer-precision.md 2c).
        if let Some(c) = out.grounded.confidence {
            if pc.skip_verify_conf > 0.0 && c >= f64::from(pc.skip_verify_conf) {
                out.check = "conf";
                trail.chosen = Some(out.screen);
                return Ok(out);
            }
        }
        let t = Instant::now();
        let first = out.grounded.point;
        let v = self
            .grounder
            .verify_encoded(&shot.bytes, q.instruction, first, pc.agree)
            .await
            .map_err(|e| {
                trail.reason = format!("the second pass failed: {e}");
                Miss::Failed(format!("The grounder check failed: {e}"))
            })?;
        out.verify_ms = t.elapsed().as_secs_f64() * 1000.0;
        trail.verify_ms = out.verify_ms;
        trail.distance = Some(v.distance);
        trail.second_screen = Some(shot.to_screen(v.second));
        trail.second_px = Some((v.second.x, v.second.y));
        out.distance = Some(v.distance);
        if !v.agree {
            trail.reason = format!(
                "the two passes are {:.1} percent of the diagonal apart",
                v.distance * 100.0
            );
            return Err(Miss::Unsure(unsure(q.desc)));
        }
        out.check = "zoom";
        trail.chosen = Some(out.screen);
        Ok(out)
    }

    /// What the machine holds that can tell which of several things the user meant: the people,
    /// element, app and list the conversation just dealt with, and the front app and window.
    fn cascade_names(&self) -> Vec<String> {
        let mut v = self
            .ents
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .names(unix_now());
        let (app, title) = self.px.front();
        v.extend([app, title].into_iter().filter(|s| !s.is_empty()));
        v
    }

    /// The mandatory self-resolution cascade (`docs/design/pointer-precision.md` section 2b).
    /// Every pointer route reaches here through [`Agent::locate`] when a point was not confident
    /// (or no point came out): the evidence of the window, its text, the conversation and
    /// elimination are tried, then a vote of zoomed passes, and only when all fail is the user
    /// asked, with a question that names what was found. A step resolves only on its own unique
    /// evidence; a risky action (`is_risky`) is still confirmed after it resolved.
    async fn rescue(
        &self,
        shot: &Shot,
        trace: &Trace,
        q: &Query<'_>,
        els: &[Element],
        trail: &mut Trail,
        miss: Miss,
    ) -> Result<Located, Miss> {
        let pc = &self.cfg.pointer;
        if !pc.cascade || trail.no_rescue || q.desc.trim().is_empty() {
            return Err(miss);
        }
        let started = Instant::now();
        let base_reason = trail.reason.clone();
        let points: Vec<(f64, f64)> = [trail.first_screen, trail.second_screen]
            .into_iter()
            .flatten()
            .collect();
        let names = self.cascade_names();
        let ev = cascade::Evidence {
            desc: q.desc,
            els,
            region: shot.region(),
            points: &points,
            ctx: &names,
            rules: cascade::Rules::default(),
        };
        let mut hit: Option<(cascade::Step, (f64, f64), String, String)> =
            cascade::resolve(&ev).map(|h| (h.step, h.point, h.label, h.role));
        if hit.is_none() {
            hit = if pc.sharp {
                self.sharp_look(shot, trace, q, trail).await
            } else {
                self.vote(shot, trace, q, &ev, trail).await
            };
        }
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        let Some((step, point, label, role)) = hit else {
            let a = cascade::ask(&ev);
            tracing::info!(target: "nf_pointer", step = "ask", choices = a.choices.len(), "cascade found nothing to click");
            trail.step = Some("ask");
            trail.reason = format!("{base_reason}; cascade: nothing resolved, asked");
            self.remember_choices(&a);
            return Err(if a.choices.is_empty() && matches!(miss, Miss::Failed(_)) {
                miss
            } else {
                Miss::Unsure(a.question)
            });
        };
        tracing::info!(target: "nf_pointer", step = step.name(), ms, "cascade resolved the point");
        trail.step = Some(step.name());
        if nf_screen::is_risky(q.request) {
            trail.reason = format!(
                "{base_reason}; cascade {} resolved, risky: asked",
                step.name()
            );
            let at = cascade::position(point, shot.region());
            let what = if label.is_empty() {
                "a place".to_string()
            } else {
                format!("the \"{label}\" {}", role.to_lowercase())
            };
            return Err(Miss::Unsure(format!(
                "For \"{}\" I found {what} {at}. This one cannot be undone, so tell me yes by naming it.",
                q.desc
            )));
        }
        trail.reason = format!("{base_reason}; cascade {} resolved", step.name());
        trail.chosen = Some(point);
        let px = shot.to_px(point);
        let first = trail
            .first_px
            .map_or(px, |(x, y)| nf_grounder::Point { x, y });
        Ok(Located {
            grounded: Grounded {
                point: px,
                first,
                window: None,
                passes: 0,
                zoom_used: false,
                elapsed: started.elapsed(),
                confidence: trail.conf,
            },
            screen: point,
            check: match step {
                cascade::Step::Ax => "cascade:ax",
                cascade::Step::Text => "cascade:text",
                cascade::Step::Context => "cascade:context",
                cascade::Step::Eliminate => "cascade:eliminate",
                cascade::Step::Vote => "cascade:vote",
                cascade::Step::Sharp => "cascade:sharp",
            },
            distance: trail.distance,
            verify_ms: trail.verify_ms + ms,
        })
    }

    /// In place of the vote: the part of the screen round the first point, half of each side, with
    /// every pixel the display has. Its point counts when it lies as near to the first as a second
    /// pass has to and the model is as sure of it as a click needs. A crop of the ordinary picture
    /// shows nothing new; this one does.
    async fn sharp_look(
        &self,
        shot: &Shot,
        trace: &Trace,
        q: &Query<'_>,
        trail: &mut Trail,
    ) -> Option<(cascade::Step, (f64, f64), String, String)> {
        let pc = &self.cfg.pointer;
        let first = trail.first_screen?;
        let region = shot.region()?;
        let part = part_round(first, region)?;
        let g = trace.stage("grounder");
        // "Stop" ends this look at once, and what it saw no longer counts.
        let seen = tokio::select! {
            biased;
            () = q.cancel.cancelled() => None,
            seen = self.sharp_point(q, part) => seen,
        };
        g.finish();
        let (p, conf) = seen?;
        let far = (p.0 - first.0).hypot(p.1 - first.1) / region.2.hypot(region.3).max(1.0);
        tracing::info!(target: "nf_pointer", ?conf, far, "sharp look");
        trail.second_screen = Some(p);
        trail.distance = Some(far);
        let sure = conf.is_some_and(|c| c >= f64::from(pc.min_conf));
        (sure && far <= f64::from(pc.agree)).then(|| {
            (
                cascade::Step::Sharp,
                p,
                q.desc.to_string(),
                "place".to_string(),
            )
        })
    }

    async fn sharp_point(
        &self,
        q: &Query<'_>,
        part: (f64, f64, f64, f64),
    ) -> Option<((f64, f64), Option<f64>)> {
        let args = json!({"x": part.0, "y": part.1, "w": part.2, "h": part.3});
        let o = self
            .mcp
            .call_tool("screen_sharp", args, Self::call_opts(q.cancel, 3000))
            .await;
        let sharp = Self::shot_of(o).ok()?;
        let (p, conf) = self
            .grounder
            .look_encoded(&sharp.bytes, q.instruction)
            .await
            .ok()?;
        Some((sharp.to_screen(p), conf))
    }

    /// Step 5: re-ground on zoomed crops at several scales around the first-pass point (and the
    /// second-pass point when there is one); the first and second pass count as votes. The
    /// largest group within `agree` of the image diagonal that holds `vote_min` passes and more
    /// than half of all of them is the point, and an element that fits must hold it
    /// (`cascade::by_vote`). The model calls are the only cost of the cascade.
    async fn vote(
        &self,
        shot: &Shot,
        trace: &Trace,
        q: &Query<'_>,
        ev: &cascade::Evidence<'_>,
        trail: &mut Trail,
    ) -> Option<(cascade::Step, (f64, f64), String, String)> {
        let pc = &self.cfg.pointer;
        let first = trail.first_px?;
        let (w, h) = trail.image_px;
        if !(0.0..=f64::from(w)).contains(&first.0) || !(0.0..=f64::from(h)).contains(&first.1) {
            return None;
        }
        if !pc.vote || pc.vote_scales.is_empty() {
            return None;
        }
        let at = |p: (f64, f64)| nf_grounder::Point { x: p.0, y: p.1 };
        // the second pass already is the crop of the zoom size around the first point
        let zoom = self.grounder.zoom().fraction;
        let mut crops: Vec<(nf_grounder::Point, f32)> = pc
            .vote_scales
            .iter()
            .filter(|f| trail.second_px.is_none() || (**f - zoom).abs() > 1e-3)
            .map(|f| (at(first), *f))
            .collect();
        let mut votes = vec![first];
        if let Some(s) = trail.second_px {
            votes.push(s);
            crops.extend(pc.vote_scales.iter().map(|f| (at(s), *f)));
        }
        let g = trace.stage("grounder");
        // The passes run one after the other (the host serves one request at a time), so stop as
        // soon as the outcome is fixed: the best group can no longer reach the vote, or already
        // holds the majority of every pass that could still come. The decision is the same as
        // after all passes; only the passes that could not change it are not asked.
        let tol =
            f64::from(pc.agree) * f64::from(trail.image_px.0).hypot(f64::from(trail.image_px.1));
        let min = pc.vote_min as usize;
        let seed = votes.clone();
        let planned = crops.len();
        let more = self
            .grounder
            .vote_encoded_until(&shot.bytes, q.instruction, &crops, |got, asked| {
                let pts: Vec<(f64, f64)> = seed
                    .iter()
                    .copied()
                    .chain(got.iter().map(|p| (p.x, p.y)))
                    .collect();
                vote_decided(&pts, planned - asked, tol, min)
            })
            .await;
        g.finish();
        votes.extend(more.ok()?.into_iter().map(|p| (p.x, p.y)));
        let diag = f64::from(trail.image_px.0).hypot(f64::from(trail.image_px.1));
        let (c, n) = cascade::vote(&votes, f64::from(pc.agree) * diag, pc.vote_min as usize)?;
        tracing::info!(target: "nf_pointer", votes = votes.len(), agreeing = n, "vote");
        let p = shot.to_screen(nf_grounder::Point { x: c.0, y: c.1 });
        // agreeing passes alone are right about four times in five where the grounder was
        // unsure: an element that fits the description must hold the voted point
        let h = cascade::by_vote(ev, p)?;
        Some((h.step, h.point, h.label, h.role))
    }

    /// Keep the choices of a question so "the second one" answers it (elements only: a place
    /// with no element has no name to repeat).
    fn remember_choices(&self, a: &cascade::Ask) {
        let items: Vec<nf_context::entities::Item> = a
            .choices
            .iter()
            .filter(|c| c.r#ref.is_some() && !c.label.is_empty())
            .map(|c| nf_context::entities::Item {
                label: c.label.clone(),
                r#ref: c.r#ref.clone(),
            })
            .collect();
        if items.len() == a.choices.len() {
            self.ents
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .set_list(unix_now(), self.px.epoch(), items);
        }
    }

    fn record_pointing(
        &self,
        shot: &Shot,
        trace: &Trace,
        q: &Query<'_>,
        els: &[Element],
        t: &Trail,
        res: &Result<Located, Miss>,
    ) {
        let Some(root) = pointrec::dir(&self.cfg.pointer.record_dir) else {
            return;
        };
        let mut cands: Vec<(u32, &Element)> = els
            .iter()
            .map(|e| (label_fit(q.desc, e), e))
            .filter(|(f, _)| *f > 0)
            .collect();
        cands.sort_by_key(|a| std::cmp::Reverse(a.0));
        let candidates = cands
            .iter()
            .take(8)
            .map(|(f, e)| {
                json!({"ref": e.r#ref, "role": e.role, "label": e.label.chars().take(60).collect::<String>(),
                       "frame": e.frame.map(|(x, y, w, h)| json!([x, y, w, h])), "fit": f})
            })
            .collect();
        let elements = els
            .iter()
            .take(300)
            .map(|e| {
                json!([
                    e.role,
                    e.label.chars().take(60).collect::<String>(),
                    e.frame.map(|(x, y, w, h)| json!([x, y, w, h]))
                ])
            })
            .collect();
        let decision = match res {
            Ok(_) => "click",
            Err(Miss::Unsure(_)) => "ask",
            Err(Miss::Failed(_)) => "failed",
        };
        let image = nf_grounder::downscale_jpeg(&shot.bytes, self.cfg.pointer.record_max_side);
        let tid = trace.id().to_string();
        pointrec::save(
            &root,
            &pointrec::Rec {
                trace: &tid,
                request: q.request,
                desc: q.desc,
                instruction: q.instruction,
                tool: q.tool,
                role: q.role.name(),
                image,
                image_px: t.image_px,
                region: shot.region(),
                first_px: t.first_px,
                first_screen: t.first_screen,
                second_screen: t.second_screen,
                distance: t.distance,
                agree_limit: f64::from(self.cfg.pointer.agree),
                min_conf: f64::from(self.cfg.pointer.min_conf),
                conf: t.conf,
                verify_on: self.cfg.pointer.verify,
                confirmed: t.confirmed.clone(),
                chosen: t.chosen,
                decision,
                reason: &t.reason,
                step: t.step,
                ground_ms: t.ground_ms,
                verify_ms: t.verify_ms,
                candidates,
                elements,
            },
            unix_now(),
        );
    }

    /// Replace every `screen:` ref of `calls` with a screen point (or an accessibility ref)
    /// before the plan reaches the safety gate. One capture serves all refs. `Err` carries the
    /// short question to ask the user; `calls` is then not to be run. Plans without a `screen:`
    /// ref return at once and cost nothing.
    pub(super) async fn resolve_screen_refs(
        &self,
        calls: &mut [ToolCall],
        request: &str,
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Result<Vec<Note>, String> {
        let rewritten = describe_unknown_refs(calls) + trim_descriptions(calls);
        let rewritten = rewritten + fix_vague(calls, request)?;
        // What is in no window (the menu bar, the Dock) is found by its name, not in pixels.
        for call in calls.iter_mut() {
            if let Some(known) = self.outside_window_call(call) {
                *call = known;
            }
        }
        if rewritten > 0 {
            tracing::info!(
                target: "nf_pointer",
                rewritten,
                "refs that are not element refs taken as descriptions"
            );
        }
        let slots = match find_slots(calls) {
            Ok(s) => s,
            Err(tool) => {
                return Err(format!(
                    "I cannot point {} at something on the screen. What should I do?",
                    tool.replace('_', " ")
                ));
            }
        };
        if slots.is_empty() {
            return Ok(Vec::new());
        }
        let log = |rep: &mut RequestReport,
                   s: &Slot,
                   tool: &str,
                   point: Option<(f64, f64)>,
                   source: &str,
                   why: Option<String>,
                   ms: f64| {
            tracing::info!(
                target: "nf_pointer",
                tool,
                role = s.role.name(),
                source,
                point = ?point,
                "screen ref resolved"
            );
            rep.pointer.push(PointerResolution {
                tool: tool.to_string(),
                reference: s.raw.clone(),
                role: s.role.name().to_string(),
                point: point.map(|(x, y)| (x.round() as i64, y.round() as i64)),
                source: source.to_string(),
                why,
                ms,
                check: None,
                distance: None,
                verify_ms: 0.0,
            });
        };
        let mut found: Vec<Option<Found>> = slots.iter().map(|_| None).collect();
        // The elements of the window serve the exact match (step 1) and the check of a grounder
        // point (step 2), so they are read once.
        let els: Vec<Element> = if self.cfg.perception.enabled {
            self.px_elements(cancel, rep, Some(Duration::from_secs(10)))
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        // 1. An element of the window that matches well: exact, and no grounder call.
        let t0 = Instant::now();
        for (i, s) in slots.iter().enumerate() {
            if !s.role.may_use_element() || els.is_empty() {
                continue;
            }
            let Some(target) = parse_target(&format!("click {}", s.desc), false) else {
                continue;
            };
            // the page's own elements first: its search box, not the browser's address bar
            let mut pick = match nf_screen::page_first(request, &els) {
                Some(page) => match_target(&target, &page),
                None => Pick::None,
            };
            if pick == Pick::None {
                pick = match_target(&target, &els);
            }
            if let Pick::Ref { r#ref, .. } = pick {
                let at = els.iter().find(|e| e.r#ref == r#ref).and_then(centre);
                log(
                    rep,
                    s,
                    &calls[s.call].name,
                    at,
                    "ax",
                    None,
                    t0.elapsed().as_secs_f64() * 1000.0,
                );
                found[i] = Some(Found::Element(r#ref));
            }
        }
        // 2. The grounder, on one screenshot, checked before use.
        // A scroll of a pane the words place ("the panel on the right") needs no pointing model.
        for (i, s) in slots.iter().enumerate() {
            if found[i].is_none() && calls[s.call].name == "ui_scroll" {
                if let Some((x, y)) = nf_screen::named_pane(request, &els)
                    .or_else(|| nf_screen::side_point(request, &els))
                {
                    let at = (x as f64, y as f64);
                    log(rep, s, "ui_scroll", Some(at), "ax", None, 0.0);
                    found[i] = Some(Found::Point(at.0, at.1));
                }
            }
        }
        let mut shot: Option<Shot> = None;
        let mut alone: Option<Option<Shot>> = None;
        for (i, s) in slots.iter().enumerate() {
            if found[i].is_some() {
                continue;
            }
            // A thing of the Dock, the desktop or the menu bar is not in the picture of the window.
            if s.role.may_use_element() {
                let t = Instant::now();
                if let Some(e) = self.described_elsewhere(&s.desc, false, cancel).await {
                    let ms = t.elapsed().as_secs_f64() * 1000.0;
                    log(rep, s, &calls[s.call].name, None, "place", None, ms);
                    found[i] = Some(Found::Element(e.r#ref));
                    continue;
                }
            }
            let tool = calls[s.call].name.clone();
            let t = Instant::now();
            let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
            if cancel.is_cancelled() {
                return Err(String::new());
            }
            if s.desc.is_empty() {
                let why = "the ref has no description".to_string();
                log(rep, s, &tool, None, "unresolved", Some(why), 0.0);
                return Err(s.role.question(&s.desc));
            }
            if shot.is_none() {
                match self.capture_shot(trace, cancel).await {
                    Ok(sh) => shot = Some(self.shot_for_window(sh, &els, trace, cancel).await),
                    Err(why) => {
                        log(rep, s, &tool, None, "unresolved", Some(why), ms(t));
                        return Err(s.role.question(&s.desc));
                    }
                }
            }
            // A press is looked for in its window alone. Drags and scrolls may leave it.
            if matches!(s.role, Role::Click) && alone.is_none() {
                alone = Some(self.window_alone(&els, request, trace, cancel).await);
            }
            let window = alone.as_ref().filter(|_| matches!(s.role, Role::Click));
            let Some(sh) = window.and_then(Option::as_ref).or(shot.as_ref()) else {
                return Err(s.role.question(&s.desc));
            };
            let t = Instant::now();
            let instruction = s.role.instruction(&s.desc);
            let q = Query {
                request,
                tool: &tool,
                role: s.role,
                desc: &s.desc,
                instruction: &instruction,
                cancel,
            };
            // Its words may be plain to read while accessibility knows nothing of it. Both look at
            // once: a line that says just that is there first, and the pointing model is let go.
            let by_text = self.cfg.pointer.read && s.role.may_use_element() && tool == "ui_click";
            let mut hit = {
                let reading = async {
                    if by_text {
                        self.read_off(&s.desc, &els, cancel).await
                    } else {
                        None
                    }
                };
                let pointing = self.locate(sh, trace, &q, &els);
                tokio::pin!(reading, pointing);
                let read = tokio::select! {
                    biased;
                    r = &mut reading => Ok(r),
                    p = &mut pointing => Err(p),
                };
                match read {
                    Ok(Some((x, y))) => {
                        rep.rules.push("read_off_the_screen".into());
                        log(rep, s, &tool, Some((x, y)), "text", None, ms(t));
                        found[i] = Some(Found::Point(x, y));
                        continue;
                    }
                    Ok(None) => pointing.await,
                    Err(p) => {
                        if by_text {
                            tracing::info!(target: "nf_pointer", step = "read", "the pointing model answered before the reader");
                        }
                        p
                    }
                }
            };
            // Stopped while it looked: no question about it either.
            if hit.is_err() && cancel.is_cancelled() {
                return Err(String::new());
            }
            // Nothing there on the left: people say left for right now and then.
            if let (true, Some(other)) = (hit.is_err(), whichone::mirrored(&s.desc)) {
                let instruction = s.role.instruction(&other);
                let q = Query {
                    desc: &other,
                    instruction: &instruction,
                    ..q
                };
                let again = self.locate(sh, trace, &q, &els).await;
                if again.is_ok() {
                    rep.rules.push("other_side".into());
                    hit = again;
                }
            }
            // Not in the window: an app, an icon or a file of that very name elsewhere.
            if hit.is_err() && s.role.may_use_element() {
                if let Some(e) = self.described_elsewhere(&s.desc, true, cancel).await {
                    log(rep, s, &tool, None, "place", None, ms(t));
                    found[i] = Some(Found::Element(e.r#ref));
                    continue;
                }
            }
            match hit {
                Ok(l) => {
                    let (x, y) = l.screen;
                    log(rep, s, &tool, Some((x, y)), "grounder", None, ms(t));
                    if let Some(p) = rep.pointer.last_mut() {
                        p.check = Some(l.check.to_string());
                        p.distance = l.distance;
                        p.verify_ms = l.verify_ms;
                    }
                    found[i] = Some(Found::Point(x, y));
                }
                Err(Miss::Unsure(question)) => {
                    log(
                        rep,
                        s,
                        &tool,
                        None,
                        "unresolved",
                        Some(question.clone()),
                        ms(t),
                    );
                    return Err(question);
                }
                Err(Miss::Failed(why)) => {
                    log(rep, s, &tool, None, "unresolved", Some(why), ms(t));
                    return Err(s.role.question(&s.desc));
                }
            }
        }
        // 3. All refs resolved: rewrite the calls.
        let mut notes = Vec::new();
        for (s, f) in slots.iter().zip(&found) {
            if let Some(f) = f {
                apply(&mut calls[s.call], s, f);
            }
        }
        let mut done: Vec<usize> = slots.iter().map(|s| s.call).collect();
        done.dedup();
        for i in done {
            let mine: Vec<&Slot> = slots.iter().filter(|s| s.call == i).collect();
            notes.push((calls[i].clone(), describe(&calls[i].name, &mine)));
        }
        Ok(notes)
    }
}

/// True when `left` more passes cannot change whether [`cascade::vote`] resolves: the best group of
/// `points` (within `tol`) cannot reach `min` and a majority even if every pass left joined it, or
/// it already holds both.
pub(super) fn vote_decided(points: &[(f64, f64)], left: usize, tol: f64, min: usize) -> bool {
    let best = points
        .iter()
        .map(|p| {
            points
                .iter()
                .filter(|q| (q.0 - p.0).hypot(q.1 - p.1) <= tol)
                .count()
        })
        .max()
        .unwrap_or(0);
    let total = points.len() + left;
    let need = min.max(total / 2 + 1);
    best + left < need || (best >= min && best * 2 > total)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_vote_stops_when_the_rest_cannot_change_it() {
        let tol = 10.0;
        let a = (100.0, 100.0);
        let far = |x: f64| (x, 500.0);
        // first plus three crops, three of four must agree (min 3): one crop in, nothing is decided
        assert!(!vote_decided(&[a, a], 2, tol, 3));
        // two crops agree with the first: three of four is fixed
        assert!(vote_decided(&[a, a, a], 1, tol, 3));
        // two crops disagree with the first and each other: three can no longer meet
        assert!(vote_decided(&[a, far(300.0), far(700.0)], 1, tol, 3));
        // one disagrees: still possible
        assert!(!vote_decided(&[a, a, far(300.0)], 1, tol, 3));
        // nothing left to ask
        assert!(vote_decided(&[a, a, far(300.0)], 0, tol, 3));
        // with the second pass in the votes (five points when all asked)
        assert!(!vote_decided(&[a, a], 3, tol, 3));
        assert!(
            vote_decided(&[a, a, a], 2, tol, 3),
            "three of five is a majority already"
        );
        assert!(!vote_decided(&[a, a, far(300.0)], 2, tol, 3));
    }

    #[test]
    fn stopping_early_never_changes_the_vote() {
        // every ordered list of agree/disagree answers: the decision after all passes equals the
        // decision at the stop
        let tol = 10.0;
        for mask in 0u32..(1 << 5) {
            let all: Vec<(f64, f64)> = std::iter::once((0.0, 0.0))
                .chain((0..5).map(|i| {
                    if mask >> i & 1 == 1 {
                        (0.0, 0.0)
                    } else {
                        (100.0 * (i + 1) as f64, 700.0)
                    }
                }))
                .collect();
            let full = nf_screen::cascade::vote(&all, tol, 3).is_some();
            for k in 1..=5 {
                let so_far = &all[..=k];
                if vote_decided(so_far, 5 - k, tol, 3) {
                    assert_eq!(
                        nf_screen::cascade::vote(so_far, tol, 3).is_some(),
                        full,
                        "mask {mask:05b} stopped after {k}"
                    );
                    break;
                }
            }
        }
    }

    use super::*;

    fn call(name: &str, args: Value) -> ToolCall {
        ToolCall::new(name, args)
    }

    #[test]
    fn a_menu_bar_description_needs_no_pixels() {
        let fast =
            FastPath::new(&nf_config::FastPathConfig::default()).with_platform(Platform::MacOs);
        let name = |d: &str| outside_call(&fast, d).map(|c| c.name);
        assert_eq!(name("on the Apple logo").as_deref(), Some("menu_select"));
        assert_eq!(name("the battery icon").as_deref(), Some("menubar_click"));
        assert_eq!(name("the blue Send button"), None);
    }

    #[test]
    fn only_the_screen_prefix_is_a_description() {
        assert_eq!(
            description("screen:the volume knob"),
            Some("the volume knob")
        );
        assert_eq!(description("  Screen: the knob "), Some("the knob"));
        assert_eq!(description("screen:"), Some(""));
        assert_eq!(description("e12"), None);
        assert_eq!(description("screenshot of it"), None);
        assert_eq!(description("é"), None);
    }

    #[test]
    fn invented_refs_become_descriptions_and_real_refs_stay() {
        let mut calls = vec![
            call("ui_move", json!({"ref": "window"})),
            call("ui_scroll", json!({"ref": "the sidebar", "dy": 3})),
            call("ui_scroll", json!({"ref": "#1", "dy": 10})),
            call("ui_scroll", json!({"ref": "window", "dy": 10})),
            call("ui_click", json!({"ref": "e12"})),
            call("ui_click", json!({"ref": "screen:the link"})),
            call("ui_drag", json!({"from_ref": "the knob", "to_ref": "e3"})),
            call("ui_type", json!({"ref": "the box", "text": "x"})),
            call("ui_click", json!({"x": 1, "y": 2})),
        ];
        assert_eq!(describe_unknown_refs(&mut calls), 5);
        let refs: Vec<Value> = calls.iter().map(|c| c.arguments.clone()).collect();
        assert_eq!(refs[0], json!({"ref": "screen:window"}));
        assert_eq!(refs[1], json!({"ref": "screen:the sidebar", "dy": 3}));
        // demo v3: `#1` and `window` on a scroll mean the window in front: no ref at all
        assert_eq!(refs[2], json!({"dy": 10}));
        assert_eq!(refs[3], json!({"dy": 10}));
        assert_eq!(refs[4], json!({"ref": "e12"}));
        assert_eq!(refs[5], json!({"ref": "screen:the link"}));
        assert_eq!(
            refs[6],
            json!({"from_ref": "screen:the knob", "to_ref": "e3"})
        );
        // only the pointer tools are touched
        assert_eq!(refs[7], json!({"ref": "the box", "text": "x"}));
        assert_eq!(refs[8], json!({"x": 1, "y": 2}));
        assert!(is_element_ref("e7") && !is_element_ref("e") && !is_element_ref("e7a"));
    }

    #[test]
    fn roles_get_the_trained_instruction() {
        assert_eq!(
            Role::DragStart.instruction("the knob"),
            "Start point of the drag: the knob"
        );
        assert_eq!(
            Role::DragEnd.instruction("the knob"),
            "End point of the drag: the knob"
        );
        assert_eq!(
            Role::ScrollArea.instruction("the list"),
            "Scroll area: the list"
        );
        assert_eq!(
            Role::HoverTarget.instruction("the menu"),
            "Hover target: the menu"
        );
        assert_eq!(Role::Click.instruction("the Docs link"), "the Docs link");
    }

    #[test]
    fn slots_are_found_per_tool_and_key() {
        let calls = vec![
            call(
                "ui_drag",
                json!({"from_ref": "screen:the knob", "to_ref": "screen:the knob", "button": "left"}),
            ),
            call("ui_scroll", json!({"ref": "e4", "dy": 5})),
            call(
                "ui_move",
                json!({"ref": "screen:the avatar", "hold_ms": 800}),
            ),
        ];
        let s = find_slots(&calls).unwrap();
        let got: Vec<(usize, Role)> = s.iter().map(|s| (s.call, s.role)).collect();
        assert_eq!(
            got,
            [
                (0, Role::DragStart),
                (0, Role::DragEnd),
                (2, Role::HoverTarget)
            ]
        );
        // a ref from ui_tree is left alone
        assert!(find_slots(&[call("ui_click", json!({"ref": "e1"}))])
            .unwrap()
            .is_empty());
    }

    #[test]
    fn a_screen_ref_on_a_tool_without_a_pointer_role_is_refused() {
        let calls = vec![call(
            "ui_type",
            json!({"ref": "screen:the box", "text": "x"}),
        )];
        assert_eq!(find_slots(&calls).unwrap_err(), "ui_type");
    }

    #[test]
    fn a_point_replaces_the_ref_and_never_sits_beside_it() {
        let mut c = call(
            "ui_drag",
            json!({"from_ref": "screen:a", "to_ref": "screen:a", "from_x": 1}),
        );
        let s = find_slots(std::slice::from_ref(&c)).unwrap();
        apply(&mut c, &s[0], &Found::Point(10.0, 20.0));
        apply(&mut c, &s[1], &Found::Point(30.0, 40.0));
        assert_eq!(
            c.arguments,
            json!({"from_x": 10.0, "from_y": 20.0, "to_x": 30.0, "to_y": 40.0})
        );
    }

    #[test]
    fn an_element_replaces_the_description_in_place() {
        let mut c = call("ui_scroll", json!({"ref": "screen:the list", "dy": 5}));
        let s = find_slots(std::slice::from_ref(&c)).unwrap();
        apply(&mut c, &s[0], &Found::Element("e9".into()));
        assert_eq!(c.arguments, json!({"ref": "e9", "dy": 5}));
    }

    #[test]
    fn the_description_reads_as_the_request() {
        let c = call(
            "ui_drag",
            json!({"from_ref": "screen:the volume slider", "to_ref": "screen:the volume slider"}),
        );
        let s = find_slots(std::slice::from_ref(&c)).unwrap();
        let refs: Vec<&Slot> = s.iter().collect();
        assert_eq!(describe("ui_drag", &refs), "Drag the volume slider");
    }

    /// The cascade is mandatory because the grounder is reachable from the pointer code only
    /// through `locate`: any other file that calls `ground_in` or `verify_encoded` is a route
    /// that could click an unchecked point. The board's corner finder is the one allowed use (it
    /// looks for a region, not a click target).
    #[test]
    fn no_route_reaches_the_grounder_except_through_locate() {
        let files = [
            ("agent.rs", include_str!("../agent.rs")),
            ("attention.rs", include_str!("attention.rs")),
            ("chain.rs", include_str!("chain.rs")),
            ("guard.rs", include_str!("guard.rs")),
            ("history.rs", include_str!("history.rs")),
            ("perception.rs", include_str!("perception.rs")),
            ("repair.rs", include_str!("repair.rs")),
            ("skills.rs", include_str!("skills.rs")),
            ("tone.rs", include_str!("tone.rs")),
            ("vocab.rs", include_str!("vocab.rs")),
            ("appfix.rs", include_str!("appfix.rs")),
        ];
        for (name, src) in files {
            for call in [
                ".ground_in(",
                ".verify_encoded(",
                ".ground_encoded(",
                ".vote_encoded(",
            ] {
                // `ground_in` itself (agent.rs) wraps the one `ground_encoded` call
                let allowed = usize::from(name == "agent.rs" && call == ".ground_encoded(");
                let n = src.matches(call).count();
                assert_eq!(
                    n, allowed,
                    "{name} calls the grounder directly ({call}); use Agent::locate"
                );
            }
        }
        // the one definition and its one use in the vision click path
        let agent = include_str!("../agent.rs");
        assert_eq!(agent.matches("self.locate(").count(), 1);
        assert!(include_str!("board.rs").matches(".ground_in(").count() <= 1);
        // every route that clicks a described target ends in vision_click or resolve_screen_refs
        assert!(include_str!("perception.rs").contains(".vision_click("));
        assert!(include_str!("skills.rs").contains(".vision_click("));
    }

    #[test]
    fn a_description_stops_at_the_sentence_end_and_at_a_reason() {
        for (said, want) in [
            (
                "screen:show more? I want to ex I want it expanded. Yeah",
                "show more",
            ),
            (
                "screen:clear in the recent posts because I don't want those",
                "clear in the recent posts",
            ),
            (
                "screen:the play button since I can't hear it",
                "the play button",
            ),
            ("screen:archive as I do not need them", "archive"),
            ("screen:Save as", "Save as"),
            ("screen:settings.json tab", "settings.json tab"),
        ] {
            let mut calls = vec![call("ui_click", json!({ "ref": said }))];
            trim_descriptions(&mut calls);
            assert_eq!(
                calls[0].arguments["ref"],
                format!("screen:{want}"),
                "{said}"
            );
        }
    }
}
