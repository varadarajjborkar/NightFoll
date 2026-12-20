//! A simulated machine for tests and the unit-action evals. It answers the read tools
//! (`app_list_running`, `window_list`, `browser_tab_list`, `ui_tree`) from a small world and
//! applies the action tools to it, or fails to, as the chosen [`Behavior`] says. It never touches
//! the real machine.
//!
//! The world records whether the intended effect really happened ([`Sim::effect`]), so an eval can
//! tell a true success from a false one.

use crate::observe::ToolRunner;
use async_trait::async_trait;
use nf_core_types::{ErrorCode, ToolCall, ToolOutcome};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Mutex;

/// How the simulated machine reacts to an action.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Behavior {
    /// The action does what it should.
    Works,
    /// The tool says ok and nothing changes.
    NoEffect,
    /// The tool says ok and something else changes (wrong app, wrong tab, wrong text field).
    WrongTarget,
    /// The reads fail; the action itself may have worked or not (see `UnreadableWorks`).
    Unreadable,
    /// The reads fail and the action did work.
    UnreadableWorks,
    /// A dialog swallows the first action; a button of it clears the dialog.
    ModalFirst {
        /// Dialog title.
        title: String,
        /// Button labels.
        buttons: Vec<String>,
    },
}

/// The starting world.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct World {
    /// Frontmost app.
    pub front: String,
    /// Other running apps.
    pub running: Vec<String>,
    /// Tab titles of the front browser (when it is one).
    pub tabs: Vec<String>,
    /// Active tab index (0-based).
    pub active: usize,
    /// Front window title.
    pub window_title: String,
    /// Text in the compose field.
    pub field: String,
    /// Open chat name.
    pub chat: Option<String>,
    /// Messages shown in the conversation.
    pub messages: Vec<String>,
    /// Like control state; `None` for no like control.
    pub liked: Option<bool>,
    /// Scroll offset, in rows.
    pub scroll: i64,
    /// Whether scrolling is possible (false at the end of the page).
    pub can_scroll: bool,
    /// An open dialog: title and buttons.
    pub modal: Option<(String, Vec<String>)>,
    /// URL of the active tab.
    pub url: String,
    /// Output volume, 0 to 100.
    pub volume: i64,
    /// Output muted.
    pub muted: bool,
    /// System dark mode.
    pub dark_mode: bool,
    /// Display brightness, 0 to 100.
    pub brightness: i64,
    /// Count of changes on an unrelated part of the page (a wrong click lands there).
    pub status: i64,
    /// The window fills the screen.
    pub maximized: bool,
    /// State of the toggled system feature.
    pub toggle: bool,
}

impl Default for World {
    fn default() -> Self {
        Self {
            front: "Terminal".into(),
            running: vec![
                "Finder".into(),
                "Safari".into(),
                "Notes".into(),
                "WhatsApp".into(),
            ],
            tabs: vec!["Home".into(), "Docs".into()],
            active: 0,
            window_title: "Window".into(),
            field: String::new(),
            chat: None,
            messages: Vec::new(),
            liked: None,
            scroll: 0,
            can_scroll: true,
            modal: None,
            url: "https://example.com/".into(),
            volume: 50,
            muted: false,
            dark_mode: false,
            brightness: 60,
            status: 0,
            maximized: false,
            toggle: false,
        }
    }
}

/// The simulator.
pub struct Sim {
    behavior: Behavior,
    world: Mutex<World>,
    effect: Mutex<bool>,
    swallowed: Mutex<bool>,
    log: Mutex<Vec<String>>,
}

impl Sim {
    /// A default world with `behavior`.
    pub fn new(behavior: Behavior) -> Sim {
        Sim::with_world(World::default(), behavior)
    }

    /// A given world.
    pub fn with_world(w: World, behavior: Behavior) -> Sim {
        Sim {
            behavior,
            world: Mutex::new(w),
            effect: Mutex::new(false),
            swallowed: Mutex::new(false),
            log: Mutex::new(Vec::new()),
        }
    }

    /// Whether the intended effect really happened.
    pub fn effect(&self) -> bool {
        *self.effect.lock().unwrap()
    }

    /// Tool names called, in order.
    pub fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    /// A copy of the world.
    pub fn world(&self) -> World {
        self.world.lock().unwrap().clone()
    }

    fn reads_fail(&self) -> bool {
        matches!(
            self.behavior,
            Behavior::Unreadable | Behavior::UnreadableWorks
        )
    }

    fn tree_text(w: &World) -> String {
        // (depth, "Role label ...") numbered at the end so refs are e1, e2, ...
        let mut rows: Vec<(usize, String)> = Vec::new();
        let (ww, wh) = if w.maximized {
            (1440, 900)
        } else {
            (1000, 800)
        };
        rows.push((0, format!("Window \"{}\" @0,0,{ww},{wh}", w.window_title)));
        if let Some(c) = &w.chat {
            rows.push((1, format!("Heading \"{c}\" @400,10,200,30")));
        }
        rows.push((
            1,
            format!("StaticText \"Row {}\" @400,100,200,30", w.scroll),
        ));
        rows.push((
            1,
            format!("StaticText \"Status {}\" @400,150,200,30", w.status),
        ));
        for m in &w.messages {
            rows.push((1, format!("StaticText \"{m}\" @400,200,200,30")));
        }
        rows.push((
            1,
            format!(
                "TextField \"Message\" =\"{}\" @400,700,400,30 [focused]",
                w.field
            ),
        ));
        if let Some(l) = w.liked {
            rows.push((
                1,
                format!(
                    "Button \"{}\" @900,500,40,40",
                    if l { "Unlike" } else { "Like" }
                ),
            ));
        }
        if let Some((title, buttons)) = &w.modal {
            rows.push((1, format!("Sheet \"{title}\" @300,300,400,200")));
            for b in buttons {
                rows.push((2, format!("Button \"{b}\" @320,450,80,30")));
            }
        }
        rows.iter()
            .enumerate()
            .map(|(i, (d, t))| format!("{}e{} {t}", " ".repeat(*d), i + 1))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn apply(&self, call: &ToolCall) -> ToolOutcome {
        let mut w = self.world.lock().unwrap();
        let a = &call.arguments;
        let s = |k: &str| a.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        // A dialog swallows the first action; clicks on its buttons clear it.
        if call.name == "ui_click" && w.modal.is_some() {
            let r = s("ref");
            // Button refs are numbered after the sheet in `tree_text`; any click on a ref found in
            // the dialog dismisses it.
            let tree = Self::tree_text(&w);
            let is_btn = tree
                .lines()
                .any(|l| l.trim_start().starts_with(&format!("{r} Button")) && l.starts_with("  "));
            if is_btn {
                w.modal = None;
                return ToolOutcome::success("clicked");
            }
        }
        if let Behavior::ModalFirst { title, buttons } = &self.behavior {
            let mut sw = self.swallowed.lock().unwrap();
            if !*sw {
                *sw = true;
                w.modal = Some((title.clone(), buttons.clone()));
                return ToolOutcome::success("done");
            }
        }
        let works = matches!(
            self.behavior,
            Behavior::Works | Behavior::UnreadableWorks | Behavior::ModalFirst { .. }
        );
        let wrong = self.behavior == Behavior::WrongTarget;
        let mut did = false;
        match call.name.as_str() {
            "app_open" | "app_focus" => {
                let app = s("app");
                if works {
                    w.front = app.clone();
                    if !w.running.contains(&app) {
                        w.running.push(app);
                    }
                    did = true;
                } else if wrong {
                    w.front = "Finder".into();
                }
            }
            "app_quit" => {
                let app = s("app");
                if works {
                    w.running.retain(|r| *r != app);
                    did = true;
                } else if wrong {
                    w.running.retain(|r| r != "Finder");
                }
            }
            "window_focus" => {
                if works {
                    w.front = s("app");
                    let t = s("title");
                    if !t.is_empty() {
                        w.window_title = t;
                    }
                    did = true;
                } else if wrong {
                    w.front = "Finder".into();
                }
            }
            "window_close" | "window_minimize" | "window_maximize" => {
                if works {
                    if call.name == "window_maximize" {
                        w.maximized = true;
                    } else {
                        w.window_title = format!("{} (changed)", w.window_title);
                    }
                    did = true;
                } else if wrong {
                    w.scroll += 1;
                }
            }
            "ui_click" => {
                if works {
                    w.window_title = format!("{} *", w.window_title);
                    if let Some(l) = w.liked {
                        w.liked = Some(!l);
                    }
                    did = true;
                } else if wrong {
                    // The click landed on something else.
                    w.status += 1;
                }
            }
            "ui_type" => {
                if works {
                    w.field.push_str(&s("text"));
                    did = true;
                } else if wrong {
                    // The text went to another field.
                    w.window_title = format!("{} typed", w.window_title);
                }
            }
            "ui_key" => {
                let c = s("chord").to_lowercase().replace(' ', "");
                if works {
                    match c.as_str() {
                        "return" | "enter" if !w.field.is_empty() => {
                            let m = std::mem::take(&mut w.field);
                            w.messages.push(m);
                            did = true;
                        }
                        "cmd+t" => {
                            w.tabs.push("New Tab".into());
                            w.active = w.tabs.len() - 1;
                            did = true;
                        }
                        "cmd+w" if !w.tabs.is_empty() => {
                            w.tabs.pop();
                            w.active = w.active.min(w.tabs.len().saturating_sub(1));
                            did = true;
                        }
                        _ => {
                            w.window_title = format!("{} +", w.window_title);
                            did = true;
                        }
                    }
                } else if wrong {
                    w.scroll += 1;
                }
            }
            "ui_scroll" => {
                if works && w.can_scroll {
                    w.scroll += 5;
                    did = true;
                } else if works {
                    // at the end of the page: nothing moves, the tool still says ok
                } else if wrong {
                    w.window_title = format!("{} ?", w.window_title);
                }
            }
            "browser_open_url" => {
                let url = s("url");
                if works {
                    w.tabs.push("Loaded".into());
                    w.active = w.tabs.len() - 1;
                    w.url = url;
                    did = true;
                } else if wrong {
                    w.tabs.push("Loaded".into());
                    w.active = w.tabs.len() - 1;
                    w.url = "https://wrong.example/".into();
                }
            }
            "browser_tab_new" => {
                if works {
                    w.tabs.push("New Tab".into());
                    w.active = w.tabs.len() - 1;
                    did = true;
                }
            }
            "browser_tab_close" => {
                if works && !w.tabs.is_empty() {
                    w.tabs.pop();
                    w.active = w.active.min(w.tabs.len().saturating_sub(1));
                    did = true;
                } else if wrong {
                    w.tabs.push("Oops".into());
                }
            }
            "browser_tab_switch" => {
                let n = w.tabs.len();
                let idx = a.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                if works && n > 0 {
                    w.active = if idx > 0 {
                        (idx - 1).min(n - 1)
                    } else {
                        (w.active + 1) % n
                    };
                    did = true;
                } else if wrong && n > 1 {
                    w.active = (w.active + 1) % n;
                    if idx > 0 && w.active + 1 == idx {
                        w.active = (w.active + 1) % n;
                    }
                }
            }
            "audio_set_volume" if works => {
                w.volume = a.get("percent").and_then(Value::as_i64).unwrap_or(w.volume);
                did = true;
            }
            "audio_mute" if works => {
                w.muted = a.get("muted").and_then(Value::as_bool).unwrap_or(w.muted);
                did = true;
            }
            "audio_change_volume" if works => {
                let d = a.get("delta").and_then(Value::as_i64).unwrap_or(0);
                w.volume = (w.volume + d).clamp(0, 100);
                did = true;
            }
            "display_set_brightness" if works => {
                w.brightness = a
                    .get("percent")
                    .and_then(Value::as_i64)
                    .unwrap_or(w.brightness);
                did = true;
            }
            "display_set_dark_mode" if works => {
                w.dark_mode = a
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(w.dark_mode);
                did = true;
            }
            "system_toggle" if works => {
                w.toggle = a
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(w.toggle);
                did = true;
            }
            _ => {
                did = works;
            }
        }
        if did {
            *self.effect.lock().unwrap() = true;
        }
        ToolOutcome::success("done")
    }
}

#[async_trait]
impl ToolRunner for Sim {
    async fn run(&self, call: &ToolCall) -> ToolOutcome {
        self.log.lock().unwrap().push(call.name.clone());
        match call.name.as_str() {
            "app_list_running" => {
                if self.reads_fail() {
                    return ToolOutcome::failure(ErrorCode::Failed, "cannot read");
                }
                let w = self.world.lock().unwrap();
                let mut apps = vec![json!({"name": w.front, "frontmost": true})];
                for r in w.running.iter().filter(|r| **r != w.front) {
                    apps.push(json!({"name": r, "frontmost": false}));
                }
                let mut o = ToolOutcome::success("apps");
                o.data.insert("apps".into(), json!(apps));
                o
            }
            "window_list" => {
                if self.reads_fail() {
                    return ToolOutcome::failure(ErrorCode::Failed, "cannot read");
                }
                let w = self.world.lock().unwrap();
                let mut o = ToolOutcome::success("windows");
                o.data.insert(
                    "windows".into(),
                    json!([{"title": w.window_title, "focused": true}]),
                );
                o
            }
            "browser_tab_list" => {
                if self.reads_fail() {
                    return ToolOutcome::failure(ErrorCode::Failed, "cannot read");
                }
                let w = self.world.lock().unwrap();
                let tabs: Vec<Value> = w
                    .tabs
                    .iter()
                    .enumerate()
                    .map(|(i, t)| {
                        json!({"index": i + 1, "title": t, "url": if i == w.active { w.url.clone() } else { String::new() }, "active": i == w.active})
                    })
                    .collect();
                let mut o = ToolOutcome::success("tabs");
                o.data.insert("tabs".into(), json!(tabs));
                o
            }
            "ui_tree" => {
                if self.reads_fail() {
                    return ToolOutcome::failure(ErrorCode::NotFound, "no window");
                }
                let w = self.world.lock().unwrap();
                let mut o = ToolOutcome::success("tree");
                o.data.insert("tree".into(), json!(Self::tree_text(&w)));
                o
            }
            "audio_get_volume"
            | "display_get_brightness"
            | "display_get_dark_mode"
            | "system_get_toggle" => {
                if self.reads_fail() {
                    return ToolOutcome::failure(ErrorCode::Failed, "cannot read");
                }
                let w = self.world.lock().unwrap();
                let mut o = ToolOutcome::success("reading");
                match call.name.as_str() {
                    "audio_get_volume" => {
                        o.data.insert("volume".into(), json!(w.volume));
                        o.data.insert("muted".into(), json!(w.muted));
                    }
                    "display_get_brightness" => {
                        o.data.insert("brightness".into(), json!(w.brightness));
                    }
                    "system_get_toggle" => {
                        o.data.insert("enabled".into(), json!(w.toggle));
                    }
                    _ => {
                        o.data.insert("dark_mode".into(), json!(w.dark_mode));
                    }
                }
                o
            }
            _ => self.apply(call),
        }
    }
}
