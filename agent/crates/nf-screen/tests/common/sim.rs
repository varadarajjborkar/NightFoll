#![allow(dead_code, missing_docs)]
//! A tiny app simulator for the skill tests: screens are fixtures, clicks and typing move
//! between them by rule, and every call is logged. No real screen is touched.

use nf_screen::{parse_tree, ActResult, Do, Element, Next, Runner, Scene, SendHow, Skill};
use serde_json::Value;
use std::collections::BTreeMap;

use super::elements;

/// A click, key or move that changes the screen.
pub struct Rule {
    pub screen: &'static str,
    pub tool: &'static str,
    /// Substring of the target element's label (or of the typed text for `ui_type`).
    pub label: &'static str,
    /// `right`, or "" for any.
    pub button: &'static str,
    pub to: &'static str,
}

pub fn rule(
    screen: &'static str,
    tool: &'static str,
    label: &'static str,
    button: &'static str,
    to: &'static str,
) -> Rule {
    Rule {
        screen,
        tool,
        label,
        button,
        to,
    }
}

pub struct Sim {
    pub app: String,
    pub screens: BTreeMap<&'static str, Vec<Element>>,
    pub cur: &'static str,
    pub rules: Vec<Rule>,
    /// Every executed call: tool and arguments.
    pub log: Vec<(String, Value)>,
    /// Messages that were sent.
    pub sent: Vec<String>,
    /// Screens to jump to when the grounder is asked for something (by instruction substring).
    pub vision: Vec<(&'static str, &'static str)>,
}

impl Sim {
    pub fn new(app: &str, start: &'static str, names: &[&'static str], rules: Vec<Rule>) -> Self {
        Self {
            app: app.into(),
            screens: names.iter().map(|n| (*n, elements(n))).collect(),
            cur: start,
            rules,
            log: Vec::new(),
            sent: Vec::new(),
            vision: Vec::new(),
        }
    }

    pub fn scene(&self) -> Scene {
        Scene::new(self.screens[self.cur].clone(), &self.app, "")
    }

    fn find(&self, r: &str) -> Option<usize> {
        self.screens[self.cur].iter().position(|e| e.r#ref == r)
    }

    fn go(&mut self, to: &'static str) {
        assert!(self.screens.contains_key(to), "no screen {to}");
        self.cur = to;
    }

    pub fn apply(&mut self, tool: &str, args: &Value) -> ActResult {
        self.log.push((tool.to_string(), args.clone()));
        let ok = |s: &str| ActResult {
            ok: true,
            summary: s.into(),
        };
        match tool {
            "ui_click" | "ui_move" => {
                let Some(r) = args.get("ref").and_then(Value::as_str) else {
                    return ok("point");
                };
                let Some(i) = self.find(r) else {
                    return ActResult {
                        ok: false,
                        summary: format!("unknown element ref '{r}'"),
                    };
                };
                let label = self.screens[self.cur][i].label.clone();
                let button = args.get("button").and_then(Value::as_str).unwrap_or("");
                let tool_name = if tool == "ui_move" {
                    "ui_move"
                } else {
                    "ui_click"
                };
                let hit = self
                    .rules
                    .iter()
                    .find(|x| {
                        x.screen == self.cur
                            && x.tool == tool_name
                            && label.contains(x.label)
                            && (x.button.is_empty() || x.button == button)
                    })
                    .map(|x| x.to);
                if let Some(to) = hit {
                    self.go(to);
                } else if tool == "ui_click" {
                    let e = &mut self.screens.get_mut(self.cur).unwrap()[i];
                    if e.is_text_input() {
                        e.focused = true;
                    }
                }
                ok("clicked")
            }
            "ui_type" => {
                let text = args["text"].as_str().unwrap_or("").to_string();
                let target = match args.get("ref").and_then(Value::as_str) {
                    Some(r) => match self.find(r) {
                        Some(i) => i,
                        None => {
                            return ActResult {
                                ok: false,
                                summary: "unknown ref".into(),
                            }
                        }
                    },
                    None => match self.screens[self.cur]
                        .iter()
                        .position(|e| e.focused && e.is_text_input())
                    {
                        Some(i) => i,
                        None => {
                            return ActResult {
                                ok: false,
                                summary: "nothing is focused".into(),
                            }
                        }
                    },
                };
                let label = self.screens[self.cur][target].label.clone();
                {
                    let e = &mut self.screens.get_mut(self.cur).unwrap()[target];
                    e.focused = true;
                    e.value = format!("{}{}", e.value, text);
                }
                let hit = self
                    .rules
                    .iter()
                    .find(|x| {
                        x.screen == self.cur
                            && x.tool == "ui_type"
                            && label.contains(x.label)
                            && text.to_lowercase().contains(&x.button.to_lowercase())
                    })
                    .map(|x| x.to);
                if let Some(to) = hit {
                    // The typed value follows the field into the next screen.
                    let v = text.clone();
                    self.go(to);
                    if let Some(f) = self
                        .screens
                        .get_mut(to)
                        .unwrap()
                        .iter_mut()
                        .find(|e| e.is_text_input() && e.label == label)
                    {
                        f.value = v;
                    }
                }
                ok("typed")
            }
            "ui_key" => {
                let chord = args["chord"].as_str().unwrap_or("");
                if chord == "enter" || chord == "return" {
                    self.deliver();
                }
                let hit = self
                    .rules
                    .iter()
                    .find(|x| x.screen == self.cur && x.tool == "ui_key" && x.label == chord)
                    .map(|x| x.to);
                if let Some(to) = hit {
                    self.go(to);
                }
                ok("pressed")
            }
            _ => ok("ok"),
        }
    }

    /// The send step: a click on the send button or Enter in the composer.
    fn deliver(&mut self) {
        let scene = self.scene();
        if let Some(c) = scene.composer() {
            let v = self.screens[self.cur][c].value.clone();
            if !v.trim().is_empty() {
                self.sent.push(v);
                self.screens.get_mut(self.cur).unwrap()[c].value.clear();
            }
        }
    }

    /// A click on the message box focuses it.
    pub fn focus_message_box(&mut self) {
        if let Some(e) = self
            .screens
            .get_mut(self.cur)
            .unwrap()
            .iter_mut()
            .find(|e| e.is_text_input() && e.label.to_lowercase().contains("message"))
        {
            e.focused = true;
        }
    }

    pub fn press_send(&mut self, how: &SendHow) {
        match how {
            SendHow::Button(r) => {
                self.log
                    .push(("ui_click".into(), serde_json::json!({ "ref": r })));
            }
            SendHow::Enter => self
                .log
                .push(("ui_key".into(), serde_json::json!({ "chord": "enter" }))),
        }
        self.deliver();
    }
}

#[derive(Debug, PartialEq)]
pub enum End {
    Done(String),
    Ask(String),
    Fail(String),
    Decline,
}

pub struct Run {
    pub end: End,
    pub tools: Vec<String>,
    /// `(chat, text, auto_ok, doubt)` of each send request, and whether it was let through.
    pub send_requests: Vec<(String, String, bool, String)>,
    pub visions: Vec<String>,
    pub draft: Option<nf_screen::Draft>,
}

/// Run `skills` in order against `sim`. A send request goes through only when `allow_send`.
pub fn run(sim: &mut Sim, skills: Vec<Skill>, allow_send: bool) -> Run {
    let mut out = Run {
        end: End::Done(String::new()),
        tools: Vec::new(),
        send_requests: Vec::new(),
        visions: Vec::new(),
        draft: None,
    };
    for skill in skills {
        let expect = out.draft.clone();
        let mut runner = Runner::new(skill, "cmd", expect).explicit_box();
        let mut last: Option<ActResult> = None;
        let mut guard = 0;
        loop {
            guard += 1;
            assert!(guard < 40, "runaway skill loop");
            let scene = sim.scene();
            match runner.next(&scene, last.as_ref()) {
                Next::Do(Do::Call { tool, args, .. }) => {
                    out.tools.push(tool.to_string());
                    last = Some(sim.apply(tool, &args));
                }
                Next::Do(Do::Vision { instruction }) => {
                    out.visions.push(instruction.clone());
                    out.tools.push("vision".into());
                    let to = sim
                        .vision
                        .iter()
                        .find(|(k, _)| instruction.contains(k))
                        .map(|(_, v)| *v);
                    if let Some(to) = to {
                        sim.go(to);
                    }
                    sim.focus_message_box();
                    last = Some(ActResult {
                        ok: true,
                        summary: "clicked".into(),
                    });
                }
                Next::Do(Do::Send {
                    how,
                    chat,
                    text,
                    auto_ok,
                    doubt,
                }) => {
                    out.send_requests
                        .push((chat, text, auto_ok, doubt.to_string()));
                    if !allow_send {
                        out.end = End::Fail("send declined".into());
                        return out;
                    }
                    out.tools.push("send".into());
                    sim.press_send(&how);
                    last = Some(ActResult {
                        ok: true,
                        summary: "sent".into(),
                    });
                }
                Next::Done(m) => {
                    out.end = End::Done(m);
                    if let Some(d) = runner.draft() {
                        out.draft = Some(d.clone());
                    }
                    break;
                }
                Next::Ask(q) => {
                    out.end = End::Ask(q);
                    return out;
                }
                Next::Fail(m) => {
                    out.end = End::Fail(m);
                    return out;
                }
                Next::Decline => {
                    out.end = End::Decline;
                    return out;
                }
            }
        }
    }
    out
}

pub fn tree(text: &str) -> Vec<Element> {
    parse_tree(text)
}
