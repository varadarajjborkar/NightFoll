//! Generic app skills as short plans over the existing UI tools.
//!
//! A [`Runner`] is a pure step machine. The agent reads the screen (`ui_tree`), builds a
//! [`Scene`], asks the runner for the next move, runs it through the usual safety gate and
//! floor, waits for the screen to settle, reads it again and repeats. After every move the next
//! scene is the verification: a skill only reports success for what it can see. When the tree is
//! thin the runner asks for the vision grounder ([`Do::Vision`]) once.
//!
//! No app is named here. Everything comes from [`crate::afford`]: a search field is whatever
//! looks like one, a composer is the wide text box at the bottom of the conversation.

use crate::afford::{classify, Affordance, Analysis, MenuAction};
use crate::bubble::{bubbles_of, match_message, Bubble, MessageQuery, MsgPick};
use crate::names::{same_word, words};
use crate::route::{match_target, Pick, Target};
use crate::text::{emoji_glyph, emoji_key, emoji_search_word};
use crate::tree::Element;
use serde_json::{json, Value};

/// Whom a message is for.
#[derive(Debug, Clone, PartialEq)]
pub enum Who {
    /// The chat that is open.
    Current,
    /// A named chat or contact.
    Named(String),
    /// The words after the verb: a chat name may be their first one to three words, the rest is
    /// the message. Resolved against the chat list on screen.
    Lead(Vec<String>),
    /// The words after a final "to": a chat name when one on screen fits, else part of the message.
    Tail(Vec<String>),
}

/// Where a search is meant.
#[derive(Debug, Clone, PartialEq)]
pub enum Scope {
    /// The app in front.
    Here,
    /// The named app, which must be the one in front.
    App(String),
}

/// One generic skill.
#[derive(Debug, Clone, PartialEq)]
pub enum Skill {
    /// Type a query into the app's own search field.
    InAppSearch {
        /// What to search for.
        query: String,
        /// Where.
        scope: Scope,
    },
    /// Open a chat, thread, contact or list entry by name (sound-alike tolerant).
    OpenItem {
        /// The name as said.
        name: String,
    },
    /// Put text into the message composer. Never sends.
    Compose {
        /// The text (empty when `to` is a [`Who::Lead`]).
        text: String,
        /// Whom.
        to: Who,
    },
    /// Send what is in the composer. Reaches another person, so the agent applies the send
    /// policy (countdown or question) before the final key or click.
    Send {
        /// The user said "send" as a command (not an ambiguous trailing "and send it").
        explicit: bool,
    },
    /// Reply to one message: its context menu or hover action, then the text.
    ReplyTo {
        /// Which message.
        message: MessageQuery,
        /// What to write, when said.
        text: Option<String>,
    },
    /// React to one message with an emoji.
    React {
        /// Which message.
        message: MessageQuery,
        /// Reaction key (`thumbs_up`, `heart`, ...).
        emoji: String,
    },
}

/// The screen as a skill sees it.
#[derive(Debug, Clone)]
pub struct Scene {
    /// Elements of the front window.
    pub els: Vec<Element>,
    /// Their affordances.
    pub an: Analysis,
    /// Messages of the open conversation.
    pub bubbles: Vec<Bubble>,
    /// Front app.
    pub app: String,
    /// Front window title.
    pub title: String,
}

impl Scene {
    /// Classify `els` and read the messages.
    pub fn new(els: Vec<Element>, app: &str, title: &str) -> Self {
        let an = classify(&els);
        let bubbles = bubbles_of(&els, &an);
        Self {
            els,
            an,
            bubbles,
            app: app.to_string(),
            title: title.to_string(),
        }
    }

    /// A hash of what is on the screen (roles, labels, values), to tell "nothing changed"
    /// from "the same ref on another screen".
    pub fn fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for e in &self.els {
            (&e.role, &e.label, &e.value, e.focused, e.selected).hash(&mut h);
        }
        h.finish()
    }

    fn first(&self, a: Affordance) -> Option<usize> {
        self.an.of(a).first().copied()
    }

    /// The search field: the topmost, leftmost one.
    /// In a window that shows a page, the page's own field; never the address bar.
    pub fn search(&self) -> Option<usize> {
        if let Some(i) = crate::page::page_search_box(&self.els) {
            return Some(i);
        }
        // A field that is a search box by its place and shape but not by its name.
        let page = crate::page::page_elements(&self.els);
        if page.is_none() && self.els.iter().any(crate::page::is_address_field) {
            return None;
        }
        let on_page = |i: usize| {
            page.as_ref()
                .is_none_or(|p| p.iter().any(|e| e.r#ref == self.els[i].r#ref))
        };
        self.an
            .of(Affordance::SearchField)
            .into_iter()
            .filter(|&i| !crate::page::is_address_field(&self.els[i]) && on_page(i))
            .min_by_key(|&i| {
                self.els[i]
                    .frame
                    .map_or((i64::MAX, i64::MAX), |f| (f.1, f.0))
            })
    }

    /// The composer to type into: the focused one, else the main one.
    pub fn composer(&self) -> Option<usize> {
        let all = self.an.of(Affordance::MessageComposer);
        all.iter()
            .copied()
            .find(|&i| self.els[i].focused)
            .or(self.an.composer)
            .or_else(|| all.first().copied())
    }

    /// How many composers are on screen.
    pub fn composers(&self) -> usize {
        self.an.of(Affordance::MessageComposer).len()
    }

    /// The send button next to the composer.
    pub fn send_button(&self) -> Option<usize> {
        self.first(Affordance::SendButton)
    }

    fn menu(&self, a: MenuAction) -> Option<usize> {
        self.an
            .of(Affordance::MenuAction(a))
            .into_iter()
            .find(|&i| self.els[i].enabled)
    }

    fn reaction(&self, key: &str) -> Option<usize> {
        self.an
            .of(Affordance::Reaction)
            .into_iter()
            .find(|&i| emoji_key(&self.els[i].label) == Some(key))
    }

    fn menu_open(&self) -> bool {
        !self.an.menu_items().is_empty() || !self.an.of(Affordance::Reaction).is_empty()
    }

    /// Words of the header of the open conversation (names near the top, right of the list)
    /// and of the window title.
    fn header_words(&self) -> Vec<String> {
        let mut out = words(&self.title);
        if let Some((wx, wy, _, wh)) = self.an.win {
            let band = wy + wh * 12 / 100;
            let x0 = self.an.conv_x.map_or(wx, |c| c.0);
            for e in &self.els {
                let Some(f) = e.frame else { continue };
                if f.1 + f.3 / 2 < band
                    && f.0 + f.2 / 2 > x0
                    && !e.label.is_empty()
                    && e.label.chars().count() <= 60
                    && matches!(
                        e.role.as_str(),
                        "StaticText" | "Heading" | "Text" | "Button" | "Group" | "Link"
                    )
                {
                    out.extend(words(&e.label));
                }
            }
        }
        out
    }

    /// The name of the open conversation, best effort ("" when unknown).
    pub fn conversation_name(&self) -> String {
        if let Some((wx, wy, _, wh)) = self.an.win {
            let band = wy + wh * 12 / 100;
            let x0 = self.an.conv_x.map_or(wx, |c| c.0);
            let mut best: Option<(&Element, i64)> = None;
            for e in &self.els {
                let Some(f) = e.frame else { continue };
                if f.1 + f.3 / 2 < band
                    && f.0 + f.2 / 2 > x0
                    && matches!(e.role.as_str(), "StaticText" | "Heading" | "Text")
                    && !e.label.is_empty()
                    && e.label.chars().count() <= 40
                    && best.is_none_or(|(_, y)| f.1 < y)
                {
                    best = Some((e, f.1));
                }
            }
            if let Some((e, _)) = best {
                return e.label.clone();
            }
        }
        self.title.clone()
    }

    fn header_has(&self, name: &[String]) -> bool {
        let hw = self.header_words();
        !name.is_empty() && name.iter().all(|n| hw.iter().any(|h| same_word(n, h)))
    }

    /// Whether the screen shows that a reply is being written.
    fn replying(&self) -> bool {
        self.els.iter().any(|e| {
            let l = e.label.to_lowercase();
            l.starts_with("replying to")
                || l.starts_with("reply to")
                || l.contains("cancel reply")
                || l.contains("close reply")
                || l.contains("replying in")
        })
    }

    fn rows(&self) -> Vec<Element> {
        self.els
            .iter()
            .enumerate()
            .filter(|(i, _)| matches!(self.an.aff(*i), Affordance::ChatRow | Affordance::ListRow))
            .map(|(_, e)| e.clone())
            .collect()
    }

    fn others(&self) -> Vec<Element> {
        self.els
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                !matches!(
                    self.an.aff(*i),
                    Affordance::MessageBubble
                        | Affordance::MessageComposer
                        | Affordance::SearchField
                )
            })
            .map(|(_, e)| e.clone())
            .collect()
    }
}

/// What the last move did.
#[derive(Debug, Clone, PartialEq)]
pub struct ActResult {
    /// The executor reported success.
    pub ok: bool,
    /// Its summary.
    pub summary: String,
}

/// How to send.
#[derive(Debug, Clone, PartialEq)]
pub enum SendHow {
    /// Click this ref.
    Button(String),
    /// Press Enter.
    Enter,
}

/// A text that was typed and what is known about it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Draft {
    /// The text as typed.
    pub text: String,
    /// The conversation it was typed in ("" when unknown).
    pub chat: String,
    /// The recipient was asked for by name and the header matches it (or none was named).
    pub recipient_ok: bool,
    /// The composer showed the same text after typing.
    pub readback_ok: bool,
}

/// One move.
#[derive(Debug, Clone, PartialEq)]
pub enum Do {
    /// Run a tool call.
    Call {
        /// Tool name.
        tool: &'static str,
        /// Arguments.
        args: Value,
        /// Why, for the report.
        why: &'static str,
    },
    /// Find this on a screenshot with the grounder and click it.
    Vision {
        /// What to click ("the message box").
        instruction: String,
    },
    /// Send: the agent applies the send policy, then clicks or presses.
    Send {
        /// How.
        how: SendHow,
        /// The conversation, best effort.
        chat: String,
        /// The text about to be sent.
        text: String,
        /// Every check passed and the user said "send" as a command.
        auto_ok: bool,
        /// Why `auto_ok` is false, for the question and the log.
        doubt: &'static str,
    },
}

/// What a runner wants next.
#[derive(Debug, Clone, PartialEq)]
pub enum Next {
    /// Do this, then read the screen again.
    Do(Do),
    /// Finished; say this.
    Done(String),
    /// Need an answer from the user (a short question).
    Ask(String),
    /// Cannot, and why.
    Fail(String),
    /// Not for this skill (only before the first move): let the planner handle the request.
    Decline,
}

#[derive(Debug, Clone, PartialEq)]
enum Phase {
    Start,
    // OpenItem
    Clicked { label: String, had_composer: bool },
    Searched,
    Searching,
    // InAppSearch
    Focused,
    Selected,
    Typed,
    OpenedSearch,
    KeyTried,
    VisionTried,
    // Compose
    Opening,
    Typing,
    TypedFocused,
    // Send
    Pressed { before: String },
    // ReplyTo, React
    Menu { bubble: String, ctx: usize },
    ReplyClicked,
    ReactClicked,
    PickerSearched,
    Delegated,
}

/// Executes one [`Skill`] move by move.
#[derive(Debug, Clone)]
pub struct Runner {
    skill: Skill,
    phase: Phase,
    modifier: &'static str,
    steps: u32,
    sub: Option<Box<Runner>>,
    draft: Option<Draft>,
    expect: Option<Draft>,
    resolved: Option<(String, String)>,
    asked_more: bool,
    hovered: bool,
    vision_used: bool,
    searched_for_open: bool,
    last_call: Option<(String, u64)>,
    composers_before: usize,
    soft: bool,
    /// The send was made from the remembered draft because the box could not be read.
    blind_send: bool,
}

const MAX_STEPS: u32 = 14;

fn norm(s: &str) -> String {
    words(s).join(" ")
}

fn lead_of(label: &str) -> String {
    let l = label.split(" | ").next().unwrap_or(label).trim();
    l.to_string()
}

/// A word that cannot start a person's name (so a capitalised first word of a message is not
/// taken for one).
fn is_plain_word(w: &str) -> bool {
    matches!(
        w.to_lowercase().as_str(),
        "hi" | "hello"
            | "hey"
            | "ok"
            | "okay"
            | "yes"
            | "no"
            | "thanks"
            | "thank"
            | "i"
            | "i'll"
            | "i'm"
            | "i've"
            | "we"
            | "the"
            | "a"
            | "an"
            | "can"
            | "could"
            | "please"
            | "what"
            | "where"
            | "when"
            | "why"
            | "how"
            | "are"
            | "is"
            | "do"
            | "did"
            | "will"
            | "good"
            | "see"
            | "sorry"
            | "happy"
            | "let"
            | "let's"
            | "call"
            | "come"
            | "reached"
            | "running"
            | "on"
            | "in"
            | "at"
            | "to"
            | "my"
            | "your"
            | "it"
            | "this"
            | "that"
            | "sure"
    )
}

impl Runner {
    /// A runner for `skill`. `modifier` is `cmd` on macOS and `ctrl` on Windows. `expect` is the
    /// draft a [`Skill::Send`] is allowed to send without a question.
    pub fn new(skill: Skill, modifier: &'static str, expect: Option<Draft>) -> Self {
        Self {
            skill,
            phase: Phase::Start,
            modifier,
            steps: 0,
            sub: None,
            draft: None,
            expect,
            resolved: None,
            asked_more: false,
            hovered: false,
            vision_used: false,
            searched_for_open: false,
            last_call: None,
            composers_before: 0,
            soft: true,
            blind_send: false,
        }
    }

    /// The request named the box ("in the message box"): when none is found, ask the grounder
    /// instead of leaving the request to the planner.
    pub fn explicit_box(mut self) -> Self {
        self.soft = false;
        self
    }

    /// The skill being run.
    pub fn skill(&self) -> &Skill {
        &self.skill
    }

    /// The draft this runner typed, once it has.
    pub fn draft(&self) -> Option<&Draft> {
        self.draft.as_ref()
    }

    /// The next move, from what the screen shows now.
    pub fn next(&mut self, sc: &Scene, last: Option<&ActResult>) -> Next {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return Next::Fail("I got stuck and stopped".into());
        }
        if let Some(l) = last {
            if !l.ok && self.sub.is_none() {
                return self.on_failure(sc, l);
            }
        }
        if let Some(mut sub) = self.sub.take() {
            match sub.next(sc, last) {
                Next::Done(_) => {
                    if let Some(d) = sub.draft().cloned() {
                        self.draft = Some(d);
                    }
                    return self.after_sub(sc);
                }
                other => {
                    self.sub = Some(sub);
                    return other;
                }
            }
        }
        let n = match self.skill.clone() {
            Skill::InAppSearch { query, scope } => self.search(sc, &query, &scope),
            Skill::OpenItem { name } => self.open(sc, &name),
            Skill::Compose { text, to } => self.compose(sc, &text, &to),
            Skill::Send { explicit } => self.send(sc, explicit),
            Skill::ReplyTo { message, text } => self.reply(sc, &message, text.as_deref()),
            Skill::React { message, emoji } => self.react(sc, &message, &emoji),
        };
        self.guard(n, sc.fingerprint())
    }

    /// The same move on the same screen twice in a row is a loop.
    fn guard(&mut self, n: Next, fp: u64) -> Next {
        if let Next::Do(Do::Call { tool, args, .. }) = &n {
            let key = (format!("{tool}{args}"), fp);
            if self.last_call.as_ref() == Some(&key) && self.sub.is_none() {
                return Next::Fail("the screen did not react, so I stopped".into());
            }
            if self.sub.is_none() {
                self.last_call = Some(key);
            }
        }
        n
    }

    fn on_failure(&mut self, _sc: &Scene, l: &ActResult) -> Next {
        Next::Fail(format!("that did not work: {}", l.summary))
    }

    fn call(tool: &'static str, args: Value, why: &'static str) -> Next {
        Next::Do(Do::Call { tool, args, why })
    }

    fn click(r: &str, why: &'static str) -> Next {
        Self::call("ui_click", json!({ "ref": r }), why)
    }

    fn sub_runner(&mut self, skill: Skill) {
        self.sub = Some(Box::new(Runner::new(skill, self.modifier, None)));
    }

    /// The skill whose sub-runner just finished continues here.
    fn after_sub(&mut self, sc: &Scene) -> Next {
        match self.skill.clone() {
            Skill::Compose { text, to } => {
                self.phase = Phase::Typing;
                let text = self.final_text(&text, &to);
                self.compose(sc, &text, &Who::Current)
            }
            Skill::OpenItem { name } => {
                // The search for the name is done: look for the entry now.
                self.phase = Phase::Searched;
                self.open(sc, &name)
            }
            Skill::ReplyTo { text, .. } => {
                self.phase = Phase::Delegated;
                let _ = text;
                let chat = sc.conversation_name();
                Next::Done(format!("Wrote the reply in {chat}"))
            }
            _ => Next::Done("Done".into()),
        }
    }

    fn final_text(&self, text: &str, to: &Who) -> String {
        match (&self.resolved, to) {
            (Some((_, content)), _) => content.clone(),
            _ => text.to_string(),
        }
    }

    // InAppSearch -------------------------------------------------------------------------

    fn search(&mut self, sc: &Scene, query: &str, scope: &Scope) -> Next {
        if self.phase == Phase::Start {
            if let Scope::App(app) = scope {
                let aw = words(&sc.app);
                let want = words(app);
                if !want.iter().all(|w| aw.iter().any(|a| same_word(w, a))) {
                    return Next::Decline;
                }
            }
        }
        let field = sc.search();
        let has_query = |i: usize| norm(&sc.els[i].value).contains(&norm(query));
        match (&self.phase, field) {
            (Phase::Typed, Some(i)) => {
                if has_query(i) {
                    Next::Done(format!("Searched for {query}"))
                } else {
                    Next::Done(format!(
                        "Typed {query} in the search box; I could not read it back"
                    ))
                }
            }
            (Phase::Typed, None) => Next::Done(format!("Typed {query} in the search box")),
            (Phase::Focused, Some(i)) => {
                if sc.els[i].value.trim().is_empty() {
                    self.phase = Phase::Typed;
                    Self::call(
                        "ui_type",
                        json!({"text": query, "ref": sc.els[i].r#ref}),
                        "type the query",
                    )
                } else {
                    self.phase = Phase::Selected;
                    Self::call(
                        "ui_key",
                        json!({"chord": format!("{}+a", self.modifier)}),
                        "select the old query",
                    )
                }
            }
            (Phase::Selected, Some(i)) => {
                self.phase = Phase::Typed;
                Self::call(
                    "ui_type",
                    json!({"text": query, "ref": sc.els[i].r#ref}),
                    "type the query",
                )
            }
            (Phase::VisionTried, _) => {
                self.phase = Phase::Typed;
                Self::call("ui_type", json!({"text": query}), "type the query")
            }
            (_, Some(i)) => {
                if has_query(i) && self.phase == Phase::Start {
                    return Next::Done(format!("{query} is already in the search box"));
                }
                self.phase = Phase::Focused;
                Self::click(&sc.els[i].r#ref, "focus the search box")
            }
            (_, None) => {
                // No search field: a search button, then the shortcut, then the grounder.
                if self.phase != Phase::OpenedSearch {
                    let btn = sc.els.iter().enumerate().find(|(i, e)| {
                        let l = e.label.to_lowercase();
                        e.enabled
                            && matches!(e.role.as_str(), "Button" | "ToolbarButton" | "Link")
                            && (l == "search" || l.starts_with("search ") || l == "find")
                            && matches!(
                                sc.an.aff(*i),
                                Affordance::ToolbarButton | Affordance::Unknown
                            )
                    });
                    if let Some((_, e)) = btn {
                        self.phase = Phase::OpenedSearch;
                        return Self::click(&e.r#ref, "open the search");
                    }
                }
                // the find shortcut searches the text of a page, not the site: never for a page
                let web = sc
                    .els
                    .iter()
                    .any(|e| e.role == "WebArea" || crate::page::is_address_field(e));
                if !web && self.phase != Phase::KeyTried && self.phase != Phase::VisionTried {
                    self.phase = Phase::KeyTried;
                    return Self::call(
                        "ui_key",
                        json!({"chord": format!("{}+f", self.modifier)}),
                        "the find shortcut",
                    );
                }
                if !self.vision_used {
                    self.vision_used = true;
                    self.phase = Phase::VisionTried;
                    return Next::Do(Do::Vision {
                        instruction: "the search box".into(),
                    });
                }
                Next::Fail("I could not find a search box here".into())
            }
        }
    }

    // OpenItem ----------------------------------------------------------------------------

    fn open(&mut self, sc: &Scene, name: &str) -> Next {
        let nw = words(name);
        if nw.is_empty() {
            return Next::Fail("no name to open".into());
        }
        if let Phase::Clicked {
            label,
            had_composer,
        } = self.phase.clone()
        {
            let now_selected = sc.els.iter().any(|e| e.selected && e.label == label);
            let opened = sc.header_has(&nw)
                || (now_selected && (sc.an.composer.is_some() || sc.header_has(&nw)))
                || (!had_composer && sc.an.composer.is_some() && now_selected);
            if opened {
                return Next::Done(format!("Opened {}", lead_of(&label)));
            }
            if now_selected || sc.an.composer.is_some() && !had_composer {
                return Next::Done(format!(
                    "Opened {} (the title did not confirm it)",
                    lead_of(&label)
                ));
            }
            if !self.searched_for_open {
                self.searched_for_open = true;
                self.sub_runner(Skill::InAppSearch {
                    query: name.to_string(),
                    scope: Scope::Here,
                });
                self.phase = Phase::Searching;
                return self.next_sub_first(sc);
            }
            return Next::Fail(format!("I clicked {} but it did not open", lead_of(&label)));
        }
        let target = Target {
            name: nw.clone(),
            noun: Some("chat".into()),
            quant: None,
        };
        let rows = sc.rows();
        let mut pick = match_target(&target, &rows);
        if pick == Pick::None {
            let t2 = Target {
                name: nw.clone(),
                noun: None,
                quant: None,
            };
            pick = match_target(&t2, &sc.others());
        }
        match pick {
            Pick::Ref { r#ref, label } => {
                self.phase = Phase::Clicked {
                    label,
                    had_composer: sc.an.composer.is_some(),
                };
                Self::click(&r#ref, "open the entry")
            }
            Pick::Ambiguous(v) => {
                let names: Vec<String> = v.iter().map(|(_, l)| lead_of(l)).collect();
                Next::Ask(format!("Which one: {}?", names.join(" or ")))
            }
            Pick::None => {
                if self.searched_for_open || self.phase == Phase::Searched {
                    return Next::Fail(format!("I could not find {name}"));
                }
                self.searched_for_open = true;
                self.sub_runner(Skill::InAppSearch {
                    query: name.to_string(),
                    scope: Scope::Here,
                });
                self.phase = Phase::Searching;
                self.next_sub_first(sc)
            }
        }
    }

    fn next_sub_first(&mut self, sc: &Scene) -> Next {
        match self.sub.as_mut() {
            Some(s) => {
                let r = s.next(sc, None);
                match r {
                    Next::Decline => Next::Fail("I could not search here".into()),
                    Next::Done(_) => {
                        self.sub = None;
                        let name = match &self.skill {
                            Skill::OpenItem { name } => name.clone(),
                            _ => String::new(),
                        };
                        self.open(sc, &name)
                    }
                    other => other,
                }
            }
            None => Next::Fail("nothing to do".into()),
        }
    }

    // Compose -----------------------------------------------------------------------------

    fn resolve_who(&mut self, sc: &Scene, text: &str, to: &Who) -> Result<Option<String>, Next> {
        // Some(name) when a chat must be opened first; None for the open chat.
        match to {
            Who::Current => Ok(None),
            Who::Named(n) => Ok(Some(n.clone())),
            Who::Tail(xs) => {
                let rows = sc.rows();
                let t = Target {
                    name: xs.iter().map(|x| x.to_lowercase()).collect(),
                    noun: Some("chat".into()),
                    quant: None,
                };
                match match_target(&t, &rows) {
                    Pick::Ref { label, .. } if !sc.header_has(&t.name) => {
                        self.resolved = Some((lead_of(&label), text.to_string()));
                        Ok(Some(xs.join(" ")))
                    }
                    _ => {
                        self.resolved = Some((
                            String::new(),
                            format!("{} to {}", text, xs.join(" ")).trim().to_string(),
                        ));
                        Ok(None)
                    }
                }
            }
            Who::Lead(ws) => {
                let rows = sc.rows();
                let max = ws.len().min(3);
                // The prefix whose length is closest to the number of words of the name it
                // found ("Vaibhav Nadial" for "Vaibhav Naudiyal", not "Vaibhav Nadial I'll").
                let mut found: Option<(usize, usize, String)> = None;
                let mut asked: Option<Next> = None;
                for k in (1..=max).rev() {
                    let nm: Vec<String> = ws[..k].iter().map(|w| w.to_lowercase()).collect();
                    let t = Target {
                        name: nm,
                        noun: Some("chat".into()),
                        quant: None,
                    };
                    match match_target(&t, &rows) {
                        Pick::Ref { label, .. } => {
                            let n = words(&lead_of(&label)).len();
                            let diff = n.abs_diff(k);
                            if found.as_ref().is_none_or(|(d, _, _)| diff < *d) {
                                found = Some((diff, k, label));
                            }
                        }
                        Pick::Ambiguous(v) if asked.is_none() => {
                            let names: Vec<String> =
                                v.iter().map(|(_, l)| lead_of(l)).take(3).collect();
                            asked = Some(Next::Ask(format!(
                                "Which {}: {}?",
                                ws[..k].join(" "),
                                names.join(" or ")
                            )));
                        }
                        _ => {}
                    }
                }
                if let Some((_, k, label)) = found {
                    self.resolved = Some((lead_of(&label), ws[k..].join(" ")));
                    return Ok(Some(ws[..k].join(" ")));
                }
                if let Some(q) = asked {
                    return Err(q);
                }
                // Nobody on screen by that name. A capitalised first word that is not an
                // everyday word is taken for a name and searched for; otherwise the words are
                // the message for the open chat.
                let first = &ws[0];
                let cap = first.chars().next().is_some_and(char::is_uppercase);
                if cap
                    && !is_plain_word(first)
                    && sc.an.composer.is_none() == sc.an.composer.is_none()
                {
                    self.resolved = Some((first.clone(), ws[1..].join(" ")));
                    return Ok(Some(first.clone()));
                }
                self.resolved = Some((String::new(), ws.join(" ")));
                Ok(None)
            }
        }
    }

    fn compose(&mut self, sc: &Scene, text: &str, to: &Who) -> Next {
        if self.phase == Phase::Start {
            match self.resolve_who(sc, text, to) {
                Err(n) => return n,
                Ok(Some(name)) => {
                    // Open the chat first, unless it is the open one.
                    let nw = words(&name);
                    if !(sc.header_has(&nw) && sc.an.composer.is_some()) {
                        self.phase = Phase::Opening;
                        self.sub_runner(Skill::OpenItem { name });
                        let r = self.sub.as_mut().map(|s| s.next(sc, None));
                        return match r {
                            Some(Next::Done(_)) => {
                                self.sub = None;
                                self.phase = Phase::Typing;
                                let t = self.final_text(text, to);
                                self.compose(sc, &t, &Who::Current)
                            }
                            Some(Next::Decline) | None => {
                                Next::Fail("I could not open the chat".into())
                            }
                            Some(other) => self.guard(other, sc.fingerprint()),
                        };
                    }
                    self.phase = Phase::Typing;
                }
                Ok(None) => self.phase = Phase::Typing,
            }
            let t = self.final_text(text, to);
            return self.compose_type(sc, &t);
        }
        let t = self.final_text(text, to);
        self.compose_type(sc, &t)
    }

    fn compose_type(&mut self, sc: &Scene, text: &str) -> Next {
        if text.trim().is_empty() {
            // "message Vaibhav": opening the chat was all that was asked.
            return Next::Done(format!("Opened {}", sc.conversation_name()));
        }
        match self.phase.clone() {
            Phase::Typing | Phase::Start | Phase::Opening => {
                let Some(c) = sc.composer() else {
                    if self.soft && self.steps <= 1 {
                        // "write good morning" in an app with no message box: whatever has focus.
                        return Next::Decline;
                    }
                    if !self.vision_used {
                        self.vision_used = true;
                        self.phase = Phase::TypedFocused;
                        return Next::Do(Do::Vision {
                            instruction: "the message box".into(),
                        });
                    }
                    return Next::Fail("I could not find the message box".into());
                };
                if norm(&sc.els[c].value).contains(&norm(text)) {
                    self.draft = Some(self.make_draft(sc, text, true));
                    return Next::Done("The text is already in the message box".into());
                }
                self.composers_before = sc.composers();
                self.phase = Phase::Typed;
                Self::call(
                    "ui_type",
                    json!({"text": text, "ref": sc.els[c].r#ref}),
                    "type the text",
                )
            }
            Phase::TypedFocused => {
                self.phase = Phase::Typed;
                Self::call("ui_type", json!({"text": text}), "type the text")
            }
            _ => {
                let read = sc
                    .composer()
                    .is_some_and(|c| norm(&sc.els[c].value).contains(&norm(text)));
                let d = self.make_draft(sc, text, read);
                let chat = d.chat.clone();
                self.draft = Some(d);
                let at = if chat.is_empty() {
                    String::new()
                } else {
                    format!(" in the chat with {chat}")
                };
                if read {
                    Next::Done(format!("Typed the message{at}"))
                } else {
                    Next::Done(format!("Typed the message{at}; I could not read it back"))
                }
            }
        }
    }

    fn make_draft(&self, sc: &Scene, text: &str, readback: bool) -> Draft {
        let named = match (&self.skill, &self.resolved) {
            (
                Skill::Compose {
                    to: Who::Named(n), ..
                },
                _,
            ) => Some(words(n)),
            (_, Some((who, _))) if !who.is_empty() => Some(words(who)),
            _ => None,
        };
        let recipient_ok = named.as_ref().is_none_or(|n| sc.header_has(n));
        Draft {
            text: text.to_string(),
            chat: sc.conversation_name(),
            recipient_ok,
            readback_ok: readback,
        }
    }

    // Send --------------------------------------------------------------------------------

    fn send(&mut self, sc: &Scene, explicit: bool) -> Next {
        if let Phase::Pressed { before } = self.phase.clone() {
            let now = sc
                .composer()
                .map(|c| norm(&sc.els[c].value))
                .unwrap_or_default();
            let sent_bubble = sc
                .bubbles
                .iter()
                .rev()
                .any(|b| b.mine && norm(&b.text).contains(&before));
            if sent_bubble {
                return Next::Done("Sent".into());
            }
            if now.is_empty() {
                return Next::Done(if self.blind_send {
                    "Pressed send; I could not read the chat to confirm it".into()
                } else {
                    "Sent".into()
                });
            }
            return Next::Done("I pressed send, but the text is still in the box".into());
        }
        let Some(c) = sc.composer() else {
            return Next::Fail("there is no message box to send from".into());
        };
        let mut text = sc.els[c].value.clone();
        // Some apps (WhatsApp) show the box without its text. A text this agent typed a moment
        // ago, not already in a bubble of the user's own, is then what the box holds.
        let mut blind = false;
        if text.trim().is_empty() {
            match &self.expect {
                Some(d)
                    if !d.readback_ok
                        && !d.text.trim().is_empty()
                        && !sc
                            .bubbles
                            .iter()
                            .rev()
                            .take(4)
                            .any(|b| b.mine && norm(&b.text).contains(&norm(&d.text))) =>
                {
                    text = d.text.clone();
                    blind = true;
                }
                _ => {
                    return Next::Fail(
                        "the message box is empty, so there is nothing to send".into(),
                    )
                }
            }
        }
        self.blind_send = blind;
        let chat = sc.conversation_name();
        let (auto_ok, doubt) = match &self.expect {
            Some(d) if norm(&d.text) != norm(&text) => {
                (false, "the text in the box is not what I typed")
            }
            Some(d) if !d.chat.is_empty() && !chat.is_empty() && norm(&d.chat) != norm(&chat) => {
                (false, "the open chat is not the one I typed in")
            }
            Some(d) if !d.readback_ok && !blind => (false, "I could not read the text back"),
            Some(d) if !d.recipient_ok => (false, "the chat header does not match the recipient"),
            Some(_) if !explicit => (false, "you did not say to send it"),
            Some(_) => (true, ""),
            None => (false, "I did not type this text myself"),
        };
        let how = match sc.send_button() {
            Some(b) => SendHow::Button(sc.els[b].r#ref.clone()),
            None => SendHow::Enter,
        };
        self.phase = Phase::Pressed {
            before: norm(&text),
        };
        Next::Do(Do::Send {
            how,
            chat,
            text,
            auto_ok,
            doubt,
        })
    }

    // ReplyTo and React -------------------------------------------------------------------

    fn find_bubble(&self, sc: &Scene, q: &MessageQuery) -> Result<usize, Next> {
        if sc.bubbles.is_empty() {
            return Err(Next::Fail("I do not see an open conversation".into()));
        }
        match match_message(q, &sc.bubbles) {
            MsgPick::One(i) => Ok(i),
            MsgPick::Ambiguous(v) => {
                let short = |i: usize| {
                    let t = &sc.bubbles[i].text;
                    let mut s: String = t.chars().take(30).collect();
                    if t.chars().count() > 30 {
                        s.push_str("...");
                    }
                    format!("\"{s}\"")
                };
                Err(Next::Ask(format!(
                    "Which message: {}?",
                    v.iter().map(|&i| short(i)).collect::<Vec<_>>().join(" or ")
                )))
            }
            MsgPick::None => Err(Next::Fail("I could not find that message".into())),
        }
    }

    /// The menu of a message: right click, then hover, then the "more" button.
    fn open_menu(&mut self, bubble: &Bubble) -> Next {
        self.phase = Phase::Menu {
            bubble: bubble.r#ref.clone(),
            ctx: 0,
        };
        Self::call(
            "ui_click",
            json!({"ref": bubble.r#ref, "button": "right"}),
            "open the message menu",
        )
    }

    fn more_button(sc: &Scene) -> Option<usize> {
        sc.els.iter().position(|e| {
            let l = e.label.to_lowercase();
            e.enabled
                && matches!(
                    e.role.as_str(),
                    "Button" | "MenuButton" | "PopUpButton" | "ToolbarButton" | "Image"
                )
                && (l.contains("more actions")
                    || l.contains("message options")
                    || l == "more"
                    || l.starts_with("more "))
        })
    }

    fn reply(&mut self, sc: &Scene, q: &MessageQuery, text: Option<&str>) -> Next {
        match self.phase.clone() {
            Phase::Start => {
                if q.is_empty() {
                    // "reply to this": a Reply button already on screen (a mail toolbar).
                    if let Some(i) = sc.menu(MenuAction::Reply) {
                        self.phase = Phase::ReplyClicked;
                        return Self::click(&sc.els[i].r#ref, "click Reply");
                    }
                }
                let b = match self.find_bubble(sc, q) {
                    Ok(i) => sc.bubbles[i].clone(),
                    Err(n) => return n,
                };
                self.open_menu(&b)
            }
            Phase::Menu { bubble, .. } => {
                if let Some(i) = sc.menu(MenuAction::Reply) {
                    self.phase = Phase::ReplyClicked;
                    return Self::click(&sc.els[i].r#ref, "click Reply");
                }
                self.menu_fallback(sc, &bubble, "the Reply option")
            }
            Phase::ReplyClicked => {
                let ok = sc.replying()
                    || sc.composers() > self.composers_before.max(1)
                    || sc.composer().is_some_and(|c| sc.els[c].focused);
                if !ok {
                    return Next::Fail("I clicked Reply but could not see the reply start".into());
                }
                match text {
                    Some(t) if !t.is_empty() => {
                        self.phase = Phase::Delegated;
                        self.sub_runner(Skill::Compose {
                            text: t.to_string(),
                            to: Who::Current,
                        });
                        let r = self.sub.as_mut().map(|s| s.next(sc, None));
                        match r {
                            Some(Next::Done(_)) => {
                                if let Some(d) = self.sub.take().and_then(|s| s.draft) {
                                    self.draft = Some(d);
                                }
                                Next::Done("Wrote the reply".into())
                            }
                            Some(other) => other,
                            None => Next::Fail("nothing to do".into()),
                        }
                    }
                    _ => Next::Done("Reply is ready; tell me what to write".into()),
                }
            }
            Phase::Delegated => Next::Done("Wrote the reply".into()),
            _ => Next::Fail("lost my place".into()),
        }
    }

    fn menu_fallback(&mut self, sc: &Scene, bubble: &str, what: &str) -> Next {
        if let Some(m) = Self::more_button(sc) {
            if !self.asked_more {
                self.asked_more = true;
                return Self::click(&sc.els[m].r#ref, "open more actions");
            }
        }
        if !self.hovered {
            self.hovered = true;
            return Self::call(
                "ui_move",
                json!({"ref": bubble, "hold_ms": 700}),
                "hover the message",
            );
        }
        if !self.vision_used {
            self.vision_used = true;
            return Next::Do(Do::Vision {
                instruction: what.to_string(),
            });
        }
        Next::Fail(format!("{what} did not appear"))
    }

    fn react(&mut self, sc: &Scene, q: &MessageQuery, key: &str) -> Next {
        let glyph = emoji_glyph(key).unwrap_or("");
        match self.phase.clone() {
            Phase::Start => {
                let b = match self.find_bubble(sc, q) {
                    Ok(i) => sc.bubbles[i].clone(),
                    Err(n) => return n,
                };
                self.open_menu(&b)
            }
            Phase::Menu { bubble, ctx } => {
                if let Some(i) = sc.reaction(key) {
                    self.phase = Phase::ReactClicked;
                    return Self::click(&sc.els[i].r#ref, "pick the reaction");
                }
                if ctx == 1 {
                    if let Some(i) = sc.search() {
                        self.phase = Phase::PickerSearched;
                        return Self::call(
                            "ui_type",
                            json!({"text": emoji_search_word(key), "ref": sc.els[i].r#ref}),
                            "search the emoji",
                        );
                    }
                } else if let Some(i) = sc.menu(MenuAction::React) {
                    self.phase = Phase::Menu { bubble, ctx: 1 };
                    return Self::click(&sc.els[i].r#ref, "open the reactions");
                }
                self.menu_fallback(sc, &bubble, "the reaction button")
            }
            Phase::ReactClicked => {
                if sc.menu_open() {
                    Next::Done(format!("Picked {glyph}; the menu is still open"))
                } else {
                    Next::Done(format!("Reacted with {glyph}"))
                }
            }
            Phase::PickerSearched => {
                if let Some(i) = sc.reaction(key) {
                    self.phase = Phase::ReactClicked;
                    return Self::click(&sc.els[i].r#ref, "pick the reaction");
                }
                Next::Fail("the emoji picker had no match".into())
            }
            _ => Next::Fail("lost my place".into()),
        }
    }
}
