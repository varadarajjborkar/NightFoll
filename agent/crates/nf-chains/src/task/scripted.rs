//! A scripted planner stand-in for the evals: it plays the part of the planner and the grounder
//! over the mock [`World`]. It reads the accessibility tree like a planner does, finds the
//! element a step means by its role and label, and acts through the same tools. It is a rule
//! system, not a model: the evals run with it first, and with the real planner afterwards.

use super::ledger::Ledger;
use super::run::{StepCtx, StepDoer, StepDone};
use super::steps::{ordinal, Kind};
use super::world::{Platform, World};
use crate::observe::ToolRunner;
use crate::post::Post;
use async_trait::async_trait;
use nf_core_types::ToolCall;
use nf_screen::{parse_tree, Element};
use serde_json::{json, Value};

/// The stand-in.
pub struct Scripted<'a> {
    world: &'a World,
}

impl<'a> Scripted<'a> {
    /// A stand-in acting on `world`.
    pub fn new(world: &'a World) -> Self {
        Self { world }
    }

    async fn tree(&self) -> Vec<Element> {
        let o = self.world.run(&ToolCall::new("ui_tree", json!({}))).await;
        parse_tree(o.data.get("tree").and_then(Value::as_str).unwrap_or(""))
    }

    async fn act(&self, calls: &mut Vec<ToolCall>, name: &str, args: Value) -> bool {
        let c = ToolCall::new(name, args);
        let o = self.world.run(&c).await;
        calls.push(c);
        o.ok
    }

    async fn front(&self) -> String {
        let o = self
            .world
            .run(&ToolCall::new("app_list_running", json!({})))
            .await;
        o.data
            .get("apps")
            .and_then(Value::as_array)
            .and_then(|a| {
                a.iter()
                    .find(|x| x.get("frontmost").and_then(Value::as_bool) == Some(true))
            })
            .and_then(|x| x.get("name").and_then(Value::as_str))
            .unwrap_or("")
            .to_string()
    }

    /// The installed app a spoken name means ("notepad" on a Mac is TextEdit or Notes).
    fn resolve_app(&self, spoken: &str) -> Option<String> {
        let installed = self.world.installed();
        let mac = self.world.platform() == Platform::Mac;
        for w in spoken
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
        {
            let w = w.to_lowercase();
            let cands: Vec<&str> = match w.as_str() {
                "notepad" | "editor" => {
                    if mac {
                        vec!["TextEdit", "Notes"]
                    } else {
                        vec!["Notepad"]
                    }
                }
                "notes" | "note" => {
                    if mac {
                        vec!["Notes"]
                    } else {
                        vec!["Notepad"]
                    }
                }
                "textedit" => vec!["TextEdit"],
                "chrome" | "google" => vec!["Google Chrome"],
                "edge" => vec!["Microsoft Edge"],
                "browser" => {
                    if mac {
                        vec!["Safari"]
                    } else {
                        vec!["Microsoft Edge"]
                    }
                }
                "comet" => vec!["Comet"],
                "safari" => vec!["Safari"],
                "whatsapp" => vec!["WhatsApp"],
                "terminal" => vec!["Terminal"],
                "finder" => vec!["Finder"],
                _ => vec![],
            };
            for c in cands {
                if installed.iter().any(|i| i == c) {
                    return Some(c.to_string());
                }
            }
            if let Some(i) = installed
                .iter()
                .find(|i| i.to_lowercase().replace(' ', "") == w)
            {
                return Some(i.clone());
            }
        }
        None
    }

    fn site_for(spoken: &str) -> Option<String> {
        let s = spoken.to_lowercase();
        let w: Vec<&str> = s.split_whitespace().collect();
        for x in &w {
            match *x {
                "twitter" | "x" => return Some("https://x.com/home".into()),
                "youtube" => return Some("https://www.youtube.com/".into()),
                "google" => return Some("https://www.google.com/".into()),
                _ => {}
            }
            if x.contains('.') && !x.ends_with('.') {
                return Some(format!("https://{}", x.trim_end_matches('.')));
            }
        }
        None
    }

    fn save_chord(&self) -> &'static str {
        if self.world.platform() == Platform::Mac {
            "cmd+s"
        } else {
            "ctrl+s"
        }
    }

    fn close_chord(&self) -> &'static str {
        if self.world.platform() == Platform::Mac {
            "cmd+w"
        } else {
            "ctrl+w"
        }
    }

    async fn do_open(&self, target: &str) -> StepDone {
        let mut calls = Vec::new();
        if super::steps::opens_blank(&format!("open {target}")).is_some()
            && self.act(&mut calls, "browser_tab_new", json!({})).await
        {
            return StepDone {
                calls,
                did: "opened a new tab".into(),
                ..Default::default()
            };
        }
        if let Some(app) = self.resolve_app(target) {
            if self.act(&mut calls, "app_open", json!({"app": app})).await {
                return StepDone {
                    calls,
                    did: format!("opened {app}"),
                    ..Default::default()
                };
            }
        }
        if let Some(url) = Self::site_for(target) {
            let ok = self
                .act(&mut calls, "browser_open_url", json!({"url": url}))
                .await;
            if ok {
                return StepDone {
                    calls,
                    did: format!("opened {}", url.trim_start_matches("https://")),
                    ..Default::default()
                };
            }
        }
        StepDone {
            calls,
            failed: Some(format!("I could not find an app or site called {target}")),
            ..Default::default()
        }
    }

    /// Put text in the field that has focus, or click the first plain field and type there.
    async fn do_type(&self, text: &str, dest: Option<&str>, failure: Option<&str>) -> StepDone {
        let mut calls = Vec::new();
        let mut did = String::new();
        let mut extra = Vec::new();
        if let Some(d) = dest.and_then(|d| self.resolve_app(d)) {
            if self.front().await != d {
                self.act(&mut calls, "app_open", json!({"app": d})).await;
                did = format!("opened {d}, ");
            }
            extra.push(Post::FrontIs(d));
        }
        let els = self.tree().await;
        let focused = els
            .iter()
            .any(|e| e.focused && e.is_text_input() && e.label != "Address and search bar");
        if !focused || failure.is_some() {
            let f = els.iter().find(|e| {
                e.is_text_input() && e.label != "Address and search bar" && e.label != "Search"
            });
            match f {
                Some(f) => {
                    self.act(&mut calls, "ui_click", json!({"ref": f.r#ref}))
                        .await;
                }
                None if !focused => {
                    return StepDone {
                        calls,
                        failed: Some("there is no text field to type in".into()),
                        ..Default::default()
                    }
                }
                None => {}
            }
        }
        self.act(&mut calls, "ui_type", json!({"text": text})).await;
        StepDone {
            calls,
            did: format!("{did}typed the text"),
            extra,
            ..Default::default()
        }
    }

    async fn do_save(&self, _failure: Option<&str>, leave_sheet: bool) -> StepDone {
        let mut calls = Vec::new();
        // Read the screen first: a save sheet that is already open only needs its Save button.
        let mut els = self.tree().await;
        let sheet = |els: &[Element]| {
            els.iter()
                .any(|e| matches!(e.role.as_str(), "Sheet" | "Dialog"))
        };
        if !sheet(&els) {
            self.act(&mut calls, "ui_key", json!({"chord": self.save_chord()}))
                .await;
            els = self.tree().await;
        }
        if sheet(&els) && !leave_sheet {
            if let Some(b) = els.iter().find(|e| e.role == "Button" && e.label == "Save") {
                self.act(&mut calls, "ui_click", json!({"ref": b.r#ref}))
                    .await;
            }
        }
        StepDone {
            calls,
            did: "saved the document".into(),
            ..Default::default()
        }
    }

    async fn do_search(&self, q: &str, replan: bool, ledger: &Ledger) -> StepDone {
        let mut calls = Vec::new();
        let front = self.front().await;
        // On a replan after a search that landed elsewhere, go back to the site the step before
        // opened and search there.
        if let (true, Some(super::bind::Binding::Site { host, .. })) = (replan, &ledger.bound) {
            let url = format!("https://{host}/");
            self.act(&mut calls, "browser_open_url", json!({ "url": url }))
                .await;
        }
        let els = self.tree().await;
        let site_box = els.iter().find(|e| {
            e.role == "SearchField" && e.label == "Search" && e.frame.is_some_and(|f| f.0 > 600)
        });
        if let Some(b) = site_box {
            self.act(&mut calls, "ui_click", json!({"ref": b.r#ref}))
                .await;
            self.act(&mut calls, "ui_type", json!({"text": q})).await;
            let after = self.tree().await;
            if !after.iter().any(|e| e.role == "ListItem") {
                self.act(&mut calls, "ui_key", json!({"chord": "return"}))
                    .await;
            }
            return StepDone {
                calls,
                did: format!("searched for {q}"),
                ..Default::default()
            };
        }
        if crate::observe::is_browser(&front) {
            let mac = self.world.platform() == Platform::Mac;
            self.act(
                &mut calls,
                "ui_key",
                json!({"chord": if mac { "cmd+l" } else { "ctrl+l" }}),
            )
            .await;
            self.act(&mut calls, "ui_type", json!({"text": q})).await;
            self.act(&mut calls, "ui_key", json!({"chord": "return"}))
                .await;
        } else {
            let url = format!("https://www.google.com/search?q={}", q.replace(' ', "+"));
            self.act(&mut calls, "browser_open_url", json!({"url": url}))
                .await;
        }
        StepDone {
            calls,
            did: format!("searched for {q}"),
            ..Default::default()
        }
    }

    async fn do_select(&self, rest: &str) -> StepDone {
        let mut calls = Vec::new();
        let n = ordinal(rest).unwrap_or(1);
        let els = self.tree().await;
        let mut items: Vec<&Element> = els.iter().filter(|e| e.role == "ListItem").collect();
        if items.is_empty() {
            items = els.iter().filter(|e| e.role == "Link").collect();
        }
        match items.get(n - 1) {
            Some(e) => {
                let label = e.lead().to_string();
                self.act(&mut calls, "ui_click", json!({"ref": e.r#ref}))
                    .await;
                StepDone {
                    calls,
                    did: format!("selected \"{label}\""),
                    ..Default::default()
                }
            }
            None => StepDone {
                calls,
                failed: Some(format!("there is no option number {n} on screen")),
                ..Default::default()
            },
        }
    }

    async fn do_message(&self, rest: &str) -> StepDone {
        let mut calls = Vec::new();
        let mut front_calls = Vec::new();
        if self.front().await != "WhatsApp" {
            self.act(&mut front_calls, "app_open", json!({"app": "WhatsApp"}))
                .await;
        }
        calls.append(&mut front_calls);
        let els = self.tree().await;
        let roster: Vec<String> = els
            .iter()
            .filter(|e| e.role == "Row")
            .map(|e| e.lead().to_string())
            .collect();
        let Some(pick) = super::contacts::pick(rest, &roster) else {
            return StepDone {
                calls,
                failed: Some("I see no contact that sounds like that".into()),
                ..Default::default()
            };
        };
        // Two contacts that fit equally: ask, never guess.
        if pick.ambiguous.len() > 1 {
            return StepDone {
                calls,
                asked: Some(format!("Which one: {}?", pick.ambiguous.join(" or "))),
                ..Default::default()
            };
        }
        let (name, text) = (pick.name, pick.text);
        if text.trim().is_empty() {
            return StepDone {
                calls,
                asked: Some(format!("What should I say to {name}?")),
                ..Default::default()
            };
        }
        let row = els
            .iter()
            .find(|e| e.role == "Row" && e.lead() == name)
            .map(|e| e.r#ref.clone());
        let Some(row) = row else {
            return StepDone {
                calls,
                failed: Some(format!("{name} is not in the list")),
                ..Default::default()
            };
        };
        self.act(&mut calls, "ui_click", json!({"ref": row})).await;
        // Read the header back before anything is typed or sent.
        let after = self.tree().await;
        let head = after
            .iter()
            .find(|e| e.role == "Heading")
            .map(|e| e.label.clone())
            .unwrap_or_default();
        if head != name {
            return StepDone {
                calls,
                failed: Some(format!("the chat opened is {head}, not {name}")),
                ..Default::default()
            };
        }
        // A draft already in the composer (a dialog ate the keys before) is not typed twice.
        let held = after
            .iter()
            .any(|e| e.role == "TextField" && e.value.trim() == text.trim());
        if !held {
            self.act(&mut calls, "ui_type", json!({"text": text})).await;
        }
        self.act(&mut calls, "ui_key", json!({"chord": "return"}))
            .await;
        StepDone {
            calls,
            did: format!("sent \"{text}\" to {name}"),
            extra: vec![Post::FieldEmpty, Post::ElementHas(text.clone())],
            irreversible: true,
            ..Default::default()
        }
    }

    async fn do_send(&self) -> StepDone {
        let mut calls = Vec::new();
        self.act(&mut calls, "ui_key", json!({"chord": "return"}))
            .await;
        StepDone {
            calls,
            did: "sent the message".into(),
            irreversible: true,
            ..Default::default()
        }
    }

    async fn do_play(&self) -> StepDone {
        let mut calls = Vec::new();
        let els = self.tree().await;
        match els
            .iter()
            .find(|e| e.role == "Button" && e.label.to_lowercase().starts_with("play"))
        {
            Some(b) => {
                self.act(&mut calls, "ui_click", json!({"ref": b.r#ref}))
                    .await;
                StepDone {
                    calls,
                    did: "pressed play".into(),
                    ..Default::default()
                }
            }
            None => StepDone {
                calls,
                failed: Some("I see no play button on screen".into()),
                ..Default::default()
            },
        }
    }
}

#[async_trait]
impl StepDoer for Scripted<'_> {
    fn aliases(&self, spoken: &str) -> Vec<String> {
        self.resolve_app(spoken).into_iter().collect()
    }

    async fn do_step(&self, ctx: &StepCtx<'_>) -> StepDone {
        self.world.begin_attempt();
        let _ = ctx.ledger as &Ledger;
        match &ctx.step.kind {
            Kind::Open(t) => self.do_open(t).await,
            Kind::Type(text) => {
                if text.trim().is_empty() {
                    return StepDone {
                        asked: Some("What should I type?".into()),
                        ..Default::default()
                    };
                }
                self.do_type(
                    text,
                    super::steps::dest_phrase(&ctx.step.text).as_deref(),
                    ctx.failure,
                )
                .await
            }
            Kind::TypeValue(_) => match ctx.value {
                Some(v) => {
                    self.do_type(
                        &v.text,
                        super::steps::dest_phrase(&ctx.step.text).as_deref(),
                        ctx.failure,
                    )
                    .await
                }
                None => StepDone {
                    failed: Some("there is nothing collected to write yet".into()),
                    ..Default::default()
                },
            },
            Kind::Save => {
                // a file name or folder in the step is for the sheet: leave it open
                let named = super::steps::save_target(&ctx.step.text) != (None, None);
                self.do_save(ctx.failure, named).await
            }
            Kind::Close(t) => {
                let mut calls = Vec::new();
                if !t.is_empty() {
                    if let Some(app) = self.resolve_app(t) {
                        self.act(&mut calls, "app_quit", json!({"app": app})).await;
                        return StepDone {
                            calls,
                            did: format!("closed {app}"),
                            ..Default::default()
                        };
                    }
                }
                self.act(&mut calls, "ui_key", json!({"chord": self.close_chord()}))
                    .await;
                StepDone {
                    calls,
                    did: "closed it".into(),
                    ..Default::default()
                }
            }
            Kind::NewDoc(_) => {
                let mut calls = Vec::new();
                let mac = self.world.platform() == Platform::Mac;
                if let Some(d) = super::steps::dest_phrase(&ctx.step.text)
                    .as_deref()
                    .and_then(|d| self.resolve_app(d))
                {
                    if self.front().await != d {
                        self.act(&mut calls, "app_open", json!({"app": d})).await;
                    }
                }
                self.act(
                    &mut calls,
                    "ui_key",
                    json!({"chord": if mac { "cmd+n" } else { "ctrl+n" }}),
                )
                .await;
                StepDone {
                    calls,
                    did: "made a new document".into(),
                    ..Default::default()
                }
            }
            Kind::Search(q) => self.do_search(q, ctx.failure.is_some(), ctx.ledger).await,
            Kind::Select(r) => self.do_select(r).await,
            Kind::Message(r) => self.do_message(r).await,
            Kind::Send => self.do_send().await,
            Kind::Play(_) => self.do_play().await,
            Kind::Read(_) | Kind::Hold => StepDone::default(),
            Kind::Other => StepDone {
                failed: Some("I do not know how to do that step".into()),
                ..Default::default()
            },
        }
    }
}

/// The stand-in with faults armed per step: `(step index, fault, attempts it affects)`.
pub struct Armed<'a> {
    inner: Scripted<'a>,
    world: &'a World,
    faults: Vec<(usize, super::world::Fault, u32)>,
}

impl<'a> Armed<'a> {
    /// A stand-in on `world` that arms `faults` when their step starts.
    pub fn new(world: &'a World, faults: Vec<(usize, super::world::Fault, u32)>) -> Self {
        Self {
            inner: Scripted::new(world),
            world,
            faults,
        }
    }
}

#[async_trait]
impl StepDoer for Armed<'_> {
    fn aliases(&self, spoken: &str) -> Vec<String> {
        self.inner.aliases(spoken)
    }

    async fn do_step(&self, ctx: &StepCtx<'_>) -> StepDone {
        if ctx.failure.is_none() {
            // the fault belongs to its step only: any other step starts clean
            match self.faults.iter().find(|(i, _, _)| *i == ctx.index) {
                Some((_, f, n)) => self.world.arm(*f, *n),
                None => self.world.arm(super::world::Fault::None, 0),
            }
        }
        self.inner.do_step(ctx).await
    }
}
