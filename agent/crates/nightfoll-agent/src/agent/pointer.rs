//! `screen:<description>` refs. The planner names a target it cannot know the position of
//! (`from_ref: "screen:the volume slider knob"`); the agent finds it on the screen before the
//! safety gate and the executor see the call. Contract: `docs/design/pointer-grounding.md`.
//!
//! A ref is resolved from the accessibility elements of the window when one fits well (plain
//! clicks, scroll areas, hover targets), otherwise by the grounder on one screenshot shared by
//! every ref of the plan, with the role-prefixed instruction the grounder was trained on. A ref
//! that cannot be resolved becomes a short question and nothing runs.

use super::*;
use crate::report::PointerResolution;
use nf_screen::{match_target, parse_target, Element, Pick};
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
            if description(t).is_some() || is_element_ref(t) {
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

fn center(e: &Element) -> Option<(f64, f64)> {
    e.frame
        .map(|(x, y, w, h)| (x as f64 + w as f64 / 2.0, y as f64 + h as f64 / 2.0))
}

impl Agent {
    /// Replace every `screen:` ref of `calls` with a screen point (or an accessibility ref)
    /// before the plan reaches the safety gate. One capture serves all refs. `Err` carries the
    /// short question to ask the user; `calls` is then not to be run. Plans without a `screen:`
    /// ref return at once and cost nothing.
    pub(super) async fn resolve_screen_refs(
        &self,
        calls: &mut [ToolCall],
        trace: &Trace,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Result<Vec<Note>, String> {
        let rewritten = describe_unknown_refs(calls);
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
            });
        };
        let mut found: Vec<Option<Found>> = slots.iter().map(|_| None).collect();
        // 1. An element of the window that matches well: exact, and no grounder call.
        if self.cfg.perception.enabled && slots.iter().any(|s| s.role.may_use_element()) {
            let t = Instant::now();
            let els = self
                .px_elements(cancel, rep, Some(Duration::from_secs(10)))
                .await
                .unwrap_or_default();
            for (i, s) in slots.iter().enumerate() {
                if !s.role.may_use_element() || els.is_empty() {
                    continue;
                }
                let Some(target) = parse_target(&format!("click {}", s.desc), false) else {
                    continue;
                };
                if let Pick::Ref { r#ref, .. } = match_target(&target, &els) {
                    let at = els.iter().find(|e| e.r#ref == r#ref).and_then(center);
                    log(
                        rep,
                        s,
                        &calls[s.call].name,
                        at,
                        "ax",
                        None,
                        t.elapsed().as_secs_f64() * 1000.0,
                    );
                    found[i] = Some(Found::Element(r#ref));
                }
            }
        }
        // 2. The grounder, on one screenshot.
        let mut shot: Option<Shot> = None;
        for (i, s) in slots.iter().enumerate() {
            if found[i].is_some() {
                continue;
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
                    Ok(sh) => shot = Some(sh),
                    Err(why) => {
                        log(rep, s, &tool, None, "unresolved", Some(why), ms(t));
                        return Err(s.role.question(&s.desc));
                    }
                }
            }
            let Some(sh) = shot.as_ref() else {
                return Err(s.role.question(&s.desc));
            };
            let t = Instant::now();
            match self
                .ground_in(sh, trace, &s.role.instruction(&s.desc))
                .await
            {
                Ok((g, w, h)) => {
                    let (px, py) = (g.point.x, g.point.y);
                    let inside = px.is_finite()
                        && py.is_finite()
                        && (0.0..=f64::from(w)).contains(&px)
                        && (0.0..=f64::from(h)).contains(&py);
                    if !inside {
                        let why =
                            format!("the point {px:.0},{py:.0} is outside the {w}x{h} capture");
                        log(rep, s, &tool, None, "unresolved", Some(why), ms(t));
                        return Err(s.role.question(&s.desc));
                    }
                    let (x, y) = sh.to_screen(g.point);
                    log(rep, s, &tool, Some((x, y)), "grounder", None, ms(t));
                    found[i] = Some(Found::Point(x, y));
                }
                Err(why) => {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, args: Value) -> ToolCall {
        ToolCall::new(name, args)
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
}
