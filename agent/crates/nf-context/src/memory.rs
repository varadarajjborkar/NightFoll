//! Session memory: what was asked, what ran, what it touched, compacted.
//!
//! Memory has two layers. The working layer keeps the last few turns in full
//! (request text, actions, outcome). When a turn falls out of that window it
//! is folded: its request text and action list are dropped and only what
//! later decisions can use stays: the entities it touched (apps, windows,
//! tabs, files, sites), per-app and per-browser use counts, and a count of
//! folded turns. Old turns and entities also expire by age.
//!
//! Privacy: memory is in this process only unless persistence is switched on
//! (then a JSON file in the NightFoll data folder holds the compacted layer
//! only). Window contents, selected text, typed text and screenshots are
//! never stored; addresses are reduced to their host, paths to the file
//! name, and requests that mention secrets are stored as `[hidden]`.

use crate::machine::Machine;
use nf_core_types::ToolCall;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;

/// Memory settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryConfig {
    /// Master switch (off: nothing is recorded, nothing is shown).
    pub enabled: bool,
    /// Turns kept in full before they are folded.
    pub keep_turns: usize,
    /// Seconds a turn stays visible.
    pub turn_ttl_s: u64,
    /// Seconds an entity stays visible.
    pub entity_ttl_s: u64,
    /// Entities kept.
    pub max_entities: usize,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            keep_turns: 4,
            turn_ttl_s: 30 * 60,
            entity_ttl_s: 2 * 60 * 60,
            max_entities: 12,
        }
    }
}

/// What kind of thing an entity is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntityKind {
    /// An application.
    App,
    /// A window of an app.
    Window,
    /// A browser tab.
    Tab,
    /// A web address (host only).
    Url,
    /// A file.
    File,
}

impl EntityKind {
    /// Word used in the prompt.
    pub fn word(self) -> &'static str {
        match self {
            EntityKind::App => "app",
            EntityKind::Window => "window",
            EntityKind::Tab => "tab",
            EntityKind::Url => "site",
            EntityKind::File => "file",
        }
    }
}

/// A thing earlier requests referred to or acted on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entity {
    /// Kind.
    pub kind: EntityKind,
    /// Display name (app name, title, host, file name).
    pub name: String,
    /// The app it belongs to (windows, tabs).
    pub app: Option<String>,
    /// Turn number that last touched it.
    pub last_turn: u32,
    /// Unix seconds of that turn.
    pub at: u64,
    /// How many turns touched it.
    pub mentions: u32,
}

/// One turn kept in full.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnRec {
    /// Turn number, from 1.
    pub n: u32,
    /// Unix seconds.
    pub at: u64,
    /// The request, clipped, or `[hidden]`.
    pub request: String,
    /// Short action lines (`app_open Notes`).
    pub actions: Vec<String>,
    /// Outcome in a few words.
    pub outcome: String,
    /// Everything succeeded.
    pub ok: bool,
}

/// An offer made to the user that a short "yes" can accept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// The app that was missing.
    pub app: String,
    /// The site to open instead.
    pub site_url: String,
    /// A search that finds the download page.
    pub install_url: String,
    /// Unix seconds the offer was made.
    pub at: u64,
}

/// An action as memory needs to see it.
#[derive(Debug, Clone)]
pub struct ActionRec<'a> {
    /// The call.
    pub call: &'a ToolCall,
    /// It succeeded.
    pub ok: bool,
}

/// The persisted part.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    folded: u32,
    next_turn: u32,
    entities: Vec<Entity>,
    app_counts: BTreeMap<String, u32>,
    browser_counts: BTreeMap<String, u32>,
}

/// Session memory.
#[derive(Debug, Clone)]
pub struct Memory {
    cfg: MemoryConfig,
    turns: VecDeque<TurnRec>,
    folded: u32,
    next_turn: u32,
    entities: Vec<Entity>,
    app_counts: BTreeMap<String, u32>,
    browser_counts: BTreeMap<String, u32>,
    front: Option<String>,
    prev_front: Option<String>,
    tab: Option<(String, String)>,
    prev_tab: Option<(String, String)>,
    offer: Option<Offer>,
    digest: VecDeque<Digest>,
    /// The newest request that did not go through and left the window: the goal stays verbatim.
    pinned: Option<TurnRec>,
}

/// Most folded turns kept as one-line digests.
pub const DIGEST_MAX: usize = 24;
/// Seconds a digest line stays retrievable.
const DIGEST_TTL: u64 = 6 * 60 * 60;

/// A folded turn reduced to one short line and the words to find it by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Digest {
    /// Turn number.
    pub n: u32,
    /// Unix seconds.
    pub at: u64,
    /// "request -> outcome", at most 90 characters.
    pub line: String,
    words: Vec<String>,
}

const STOP: &[&str] = &[
    "the", "that", "this", "with", "from", "into", "then", "again", "please", "open", "what",
    "which", "there", "them", "have", "were", "was", "did", "does", "you", "for", "and", "one",
    "earlier", "before", "last", "time", "back", "same", "like",
];

fn content_words(s: &str) -> Vec<String> {
    let mut v: Vec<String> = s
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 3 && !STOP.contains(&w.as_str()))
        .collect();
    v.sort();
    v.dedup();
    v
}

const CUES: &[&str] = &[
    "earlier",
    "before",
    "previously",
    "yesterday",
    "ago",
    "remember",
    "recall",
];

const SECRET_WORDS: &[&str] = &[
    "password",
    "passcode",
    "passphrase",
    "secret",
    "token",
    "api key",
    "apikey",
    "otp",
    "one time code",
    "pin",
    "cvv",
    "ssn",
    "credit card",
    "private key",
];

/// Whether text mentions something that must not be stored.
pub fn mentions_secret(s: &str) -> bool {
    let l = s.to_lowercase();
    let words: Vec<&str> = l
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    SECRET_WORDS.iter().any(|k| {
        if k.contains(' ') {
            l.contains(k)
        } else {
            words.contains(k)
        }
    })
}

fn clip(s: &str, n: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n.saturating_sub(3)).collect();
        t.push_str("...");
        t
    }
}

/// Host of an address (`https://a.b.com/x?y` becomes `a.b.com`).
pub fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    host.split(':')
        .next()
        .unwrap_or("")
        .trim_start_matches("www.")
        .to_string()
}

fn basename(path: &str) -> String {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_string()
}

/// A title safe to keep: clipped, and dropped when it looks like a secret.
fn keep_title(t: &str) -> Option<String> {
    let t = t.trim();
    if t.is_empty() || mentions_secret(t) {
        return None;
    }
    Some(clip(t, 48))
}

impl Memory {
    /// Empty memory.
    pub fn new(cfg: MemoryConfig) -> Self {
        Self {
            cfg,
            turns: VecDeque::new(),
            folded: 0,
            next_turn: 1,
            entities: Vec::new(),
            app_counts: BTreeMap::new(),
            browser_counts: BTreeMap::new(),
            front: None,
            prev_front: None,
            tab: None,
            prev_tab: None,
            offer: None,
            digest: VecDeque::new(),
            pinned: None,
        }
    }

    /// Whether memory records anything.
    pub fn enabled(&self) -> bool {
        self.cfg.enabled
    }

    /// Forget everything (the user's "forget that").
    pub fn clear(&mut self) {
        *self = Memory::new(self.cfg.clone());
    }

    /// Number of turns held in full.
    pub fn turn_count(&self) -> usize {
        self.turns.len()
    }

    /// Turns folded so far.
    pub fn folded(&self) -> u32 {
        self.folded
    }

    /// Entities currently held (including expired ones not yet pruned).
    pub fn entities(&self) -> &[Entity] {
        &self.entities
    }

    /// Turns still inside their time to live, oldest first.
    pub fn turns(&self, now: u64) -> impl Iterator<Item = &TurnRec> {
        let ttl = self.cfg.turn_ttl_s;
        self.turns
            .iter()
            .filter(move |t| now.saturating_sub(t.at) <= ttl)
    }

    /// Entities still inside their time to live, newest first.
    pub fn live_entities(&self, now: u64) -> Vec<&Entity> {
        let ttl = self.cfg.entity_ttl_s;
        let mut v: Vec<&Entity> = self
            .entities
            .iter()
            .filter(|e| now.saturating_sub(e.at) <= ttl)
            .collect();
        v.sort_by(|a, b| b.at.cmp(&a.at).then(b.last_turn.cmp(&a.last_turn)));
        v
    }

    /// The app that was in front before the current one.
    pub fn previous_front(&self) -> Option<&str> {
        self.prev_front.as_deref()
    }

    /// The tab (title, host) that was active before the current one.
    pub fn previous_tab(&self) -> Option<(&str, &str)> {
        self.prev_tab
            .as_ref()
            .map(|(t, h)| (t.as_str(), h.as_str()))
    }

    /// The browser the user opens things in most (at least two uses).
    pub fn favourite_browser(&self) -> Option<&str> {
        top(&self.browser_counts, 2)
            .first()
            .map(|(n, _)| n.as_str())
    }

    /// Most used apps (at least two uses), best first.
    pub fn frequent_apps(&self, n: usize) -> Vec<&str> {
        top(&self.app_counts, 2)
            .into_iter()
            .take(n)
            .map(|(a, _)| a.as_str())
            .collect()
    }

    /// Learn from a fresh machine read: the front app and active tab history.
    pub fn observe(&mut self, m: &Machine) {
        if !self.cfg.enabled {
            return;
        }
        if let Some(f) = m.front().map(|a| a.name.clone()) {
            if self.front.as_deref() != Some(f.as_str()) {
                self.prev_front = self.front.take();
                self.front = Some(f);
            }
        }
        if let Some(t) = m
            .tabs
            .as_ref()
            .and_then(|b| b.tabs.iter().find(|t| t.active))
        {
            if let Some(title) = keep_title(&t.title) {
                let cur = (title, host_of(&t.url));
                if self.tab.as_ref() != Some(&cur) {
                    self.prev_tab = self.tab.take();
                    self.tab = Some(cur);
                }
            }
        }
    }

    /// Record one finished request.
    pub fn record(&mut self, now: u64, request: &str, actions: &[ActionRec<'_>], outcome: &str) {
        if !self.cfg.enabled {
            return;
        }
        let n = self.next_turn;
        self.next_turn += 1;
        let hidden = mentions_secret(request)
            || actions.iter().any(|a| {
                a.call
                    .arguments
                    .to_string()
                    .to_lowercase()
                    .contains("password")
            });
        let lines: Vec<String> = actions.iter().map(|a| action_line(a.call)).collect();
        for a in actions.iter().filter(|a| a.ok) {
            self.learn(now, n, a.call);
        }
        self.turns.push_back(TurnRec {
            n,
            at: now,
            request: if hidden {
                "[hidden]".into()
            } else {
                clip(request, 80)
            },
            actions: lines,
            outcome: clip(outcome, 80),
            ok: actions.iter().all(|a| a.ok),
        });
        self.compact(now);
    }

    /// Fold turns beyond the window or past their time to live and prune
    /// expired entities.
    pub fn compact(&mut self, now: u64) {
        while self.turns.len() > self.cfg.keep_turns.max(1) {
            if let Some(t) = self.turns.pop_front() {
                self.fold(t);
            }
        }
        let ttl = self.cfg.turn_ttl_s;
        while self
            .turns
            .front()
            .is_some_and(|t| now.saturating_sub(t.at) > ttl)
        {
            if let Some(t) = self.turns.pop_front() {
                self.fold(t);
            }
        }
        while self
            .digest
            .front()
            .is_some_and(|d| now.saturating_sub(d.at) > DIGEST_TTL)
        {
            self.digest.pop_front();
        }
        let ettl = self.cfg.entity_ttl_s;
        self.entities.retain(|e| now.saturating_sub(e.at) <= ettl);
        if self.entities.len() > self.cfg.max_entities {
            self.entities.sort_by_key(|a| std::cmp::Reverse(a.at));
            self.entities.truncate(self.cfg.max_entities);
        }
        if self
            .offer
            .as_ref()
            .is_some_and(|o| now.saturating_sub(o.at) > 180)
        {
            self.offer = None;
        }
    }

    /// A turn leaves the window: keep one short line of it (the background compression of old
    /// turns), bounded in count and age, so a long session never grows the prompt.
    fn fold(&mut self, t: TurnRec) {
        self.folded += 1;
        // A request that did not go through is still the goal: it stays word for word until the
        // same request succeeds.
        if t.ok {
            if let Some(p) = &self.pinned {
                if same_goal(&p.request, &t.request) {
                    self.pinned = None;
                }
            }
        } else if t.request != "[hidden]" {
            self.pinned = Some(t.clone());
        }
        if t.request == "[hidden]" {
            return;
        }
        let line = clip(&format!("{} -> {}", t.request, clip(&t.outcome, 30)), 90);
        let mut words = content_words(&t.request);
        for a in &t.actions {
            words.extend(content_words(a));
        }
        words.sort();
        words.dedup();
        self.digest.push_back(Digest {
            n: t.n,
            at: t.at,
            line,
            words,
        });
        while self.digest.len() > DIGEST_MAX {
            self.digest.pop_front();
        }
    }

    /// The unfinished request that left the window, while it is younger than the digest lines.
    pub fn pinned(&self, now: u64) -> Option<&TurnRec> {
        self.pinned
            .as_ref()
            .filter(|t| now.saturating_sub(t.at) <= DIGEST_TTL)
    }

    /// Number of one-line digests held.
    pub fn digest_len(&self) -> usize {
        self.digest.len()
    }

    /// Fast retrieval of folded turns the request points back to ("what was that file I opened
    /// earlier"): needs a recall cue and at least one shared content word, returns at most two
    /// lines of the best overlap, newer first. Nothing otherwise (the inject-nothing gate).
    pub fn recall(&self, request: &str, now: u64) -> Vec<&Digest> {
        let lower = request.to_lowercase();
        if !lower
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| CUES.contains(&w))
        {
            return Vec::new();
        }
        let q = content_words(request);
        let mut hits: Vec<(usize, &Digest)> = self
            .digest
            .iter()
            .filter(|d| now.saturating_sub(d.at) <= DIGEST_TTL)
            .map(|d| (q.iter().filter(|w| d.words.contains(w)).count(), d))
            .filter(|(s, _)| *s > 0)
            .collect();
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.n.cmp(&a.1.n)));
        let best = hits.first().map_or(0, |h| h.0);
        hits.into_iter()
            .filter(|h| h.0 == best)
            .take(2)
            .map(|(_, d)| d)
            .collect()
    }

    fn touch(&mut self, now: u64, n: u32, kind: EntityKind, name: &str, app: Option<&str>) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let key = |e: &Entity| e.kind == kind && e.name.eq_ignore_ascii_case(name);
        if let Some(e) = self.entities.iter_mut().find(|e| key(e)) {
            e.last_turn = n;
            e.at = now;
            e.mentions += 1;
            return;
        }
        self.entities.push(Entity {
            kind,
            name: name.to_string(),
            app: app.map(str::to_string),
            last_turn: n,
            at: now,
            mentions: 1,
        });
    }

    fn learn(&mut self, now: u64, n: u32, call: &ToolCall) {
        let a = &call.arguments;
        let s = |k: &str| a.get(k).and_then(Value::as_str).map(str::trim);
        match call.name.as_str() {
            "app_open" | "app_focus" | "app_hide" | "app_quit" => {
                if let Some(app) = s("app") {
                    self.touch(now, n, EntityKind::App, app, None);
                    if call.name != "app_quit" {
                        *self.app_counts.entry(app.to_string()).or_default() += 1;
                    }
                }
            }
            "window_focus" | "window_close" | "window_minimize" | "window_maximize" => {
                if let (Some(app), title) = (s("app"), s("title").unwrap_or("")) {
                    let name = keep_title(title).unwrap_or_else(|| format!("{app} window"));
                    self.touch(now, n, EntityKind::Window, &name, Some(app));
                    self.touch(now, n, EntityKind::App, app, None);
                }
            }
            "browser_tab_switch" | "browser_tab_close" => {
                if let Some(b) = s("browser") {
                    *self.browser_counts.entry(b.to_string()).or_default() += 1;
                }
                if let Some(m) = s("match").and_then(keep_title) {
                    self.touch(now, n, EntityKind::Tab, &m, s("browser"));
                }
            }
            "browser_open_url" | "browser_tab_new" => {
                if let Some(b) = s("browser") {
                    *self.browser_counts.entry(b.to_string()).or_default() += 1;
                }
                if let Some(u) = s("url") {
                    let h = host_of(u);
                    if !h.is_empty() {
                        self.touch(now, n, EntityKind::Url, &h, s("browser"));
                    }
                }
            }
            "file_open" | "file_reveal" => {
                if let Some(p) = s("path") {
                    let b = basename(p);
                    if !b.is_empty() && !mentions_secret(&b) {
                        self.touch(now, n, EntityKind::File, &clip(&b, 48), None);
                    }
                }
            }
            _ => {}
        }
    }

    /// Remember an offer a short "yes" can accept.
    pub fn set_offer(&mut self, offer: Offer) {
        if self.cfg.enabled {
            self.offer = Some(offer);
        }
    }

    /// The open offer, if it has not expired.
    pub fn offer(&self, now: u64) -> Option<&Offer> {
        self.offer
            .as_ref()
            .filter(|o| now.saturating_sub(o.at) <= 180)
    }

    /// Take the open offer (it is spent once used).
    pub fn take_offer(&mut self, now: u64) -> Option<Offer> {
        let o = self.offer.take()?;
        (now.saturating_sub(o.at) <= 180).then_some(o)
    }

    /// Save the compacted layer (no request text, no actions) as JSON.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let s = Saved {
            folded: self.folded + self.turns.len() as u32,
            next_turn: self.next_turn,
            entities: self.entities.clone(),
            app_counts: self.app_counts.clone(),
            browser_counts: self.browser_counts.clone(),
        };
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(&s).map_err(std::io::Error::other)?)?;
        std::fs::rename(&tmp, path)
    }

    /// Load a saved compacted layer into a fresh memory.
    pub fn load(cfg: MemoryConfig, path: &Path) -> Memory {
        let mut m = Memory::new(cfg);
        if let Some(s) = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str::<Saved>(&t).ok())
        {
            m.folded = s.folded;
            m.next_turn = s.next_turn.max(1);
            m.entities = s.entities;
            m.app_counts = s.app_counts;
            m.browser_counts = s.browser_counts;
        }
        m
    }
}

/// Two requests ask for the same thing: most content words of the shorter are in the other.
fn same_goal(a: &str, b: &str) -> bool {
    let (wa, wb) = (content_words(a), content_words(b));
    let (short, long) = if wa.len() <= wb.len() {
        (&wa, &wb)
    } else {
        (&wb, &wa)
    };
    !short.is_empty() && short.iter().filter(|w| long.contains(w)).count() * 10 >= short.len() * 7
}

fn top(m: &BTreeMap<String, u32>, min: u32) -> Vec<(&String, u32)> {
    let mut v: Vec<(&String, u32)> = m
        .iter()
        .map(|(k, c)| (k, *c))
        .filter(|(_, c)| *c >= min)
        .collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    v
}

/// One short line for a call, with nothing sensitive in it.
pub fn action_line(call: &ToolCall) -> String {
    let a = &call.arguments;
    let s = |k: &str| a.get(k).and_then(Value::as_str);
    match call.name.as_str() {
        "ui_type" => format!(
            "ui_type ({} chars)",
            s("text").map_or(0, |t| t.chars().count())
        ),
        "browser_open_url" | "browser_tab_new" => {
            format!(
                "{} {}",
                call.name,
                s("url").map(host_of).unwrap_or_default()
            )
        }
        "file_open" | "file_reveal" => {
            format!(
                "{} {}",
                call.name,
                clip(&s("path").map(basename).unwrap_or_default(), 40)
            )
        }
        "file_search" => "file_search".to_string(),
        _ => {
            let mut parts: Vec<String> = Vec::new();
            if let Value::Object(m) = a {
                for (k, v) in m {
                    let text = match v {
                        Value::String(t) => clip(t, 30),
                        other => clip(&other.to_string(), 20),
                    };
                    parts.push(format!("{k}={text}"));
                }
            }
            if parts.is_empty() {
                call.name.clone()
            } else {
                format!("{} {}", call.name, parts.join(" "))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(n: &str, a: Value) -> ToolCall {
        ToolCall::new(n, a)
    }

    fn rec(m: &mut Memory, now: u64, req: &str, c: &ToolCall) {
        m.record(now, req, &[ActionRec { call: c, ok: true }], "done");
    }

    #[test]
    fn a_request_that_failed_stays_word_for_word_after_it_leaves_the_window() {
        let mut m = Memory::new(MemoryConfig {
            keep_turns: 2,
            ..Default::default()
        });
        let c = call("app_open", json!({"app": "Notes"}));
        m.record(
            100,
            "send the invoice to Priya",
            &[ActionRec {
                call: &c,
                ok: false,
            }],
            "failed",
        );
        for (i, app) in ["Slack", "Figma", "Mail"].iter().enumerate() {
            let c = call("app_open", json!({"app": app}));
            rec(&mut m, 110 + i as u64, &format!("open {app}"), &c);
        }
        let p = m.pinned(200).expect("pinned");
        assert_eq!(p.request, "send the invoice to Priya");
        // the same request done later unpins it
        let c = call("app_open", json!({"app": "Mail"}));
        rec(&mut m, 130, "send the invoice to Priya", &c);
        for (i, app) in ["Notes", "Safari"].iter().enumerate() {
            let c = call("app_open", json!({"app": app}));
            rec(&mut m, 140 + i as u64, &format!("open {app}"), &c);
        }
        assert!(m.pinned(200).is_none());
    }

    #[test]
    fn turns_fold_after_the_window_and_entities_survive() {
        let mut m = Memory::new(MemoryConfig {
            keep_turns: 2,
            ..Default::default()
        });
        for (i, app) in ["Notes", "Slack", "Figma", "Mail"].iter().enumerate() {
            let c = call("app_open", json!({"app": app}));
            rec(&mut m, 100 + i as u64, &format!("open {app}"), &c);
        }
        assert_eq!(m.turn_count(), 2);
        assert_eq!(m.folded(), 2);
        // folded turns still leave their entities behind
        let names: Vec<_> = m
            .live_entities(110)
            .iter()
            .map(|e| e.name.clone())
            .collect();
        assert_eq!(names, ["Mail", "Figma", "Slack", "Notes"]);
    }

    #[test]
    fn folded_turns_become_bounded_digest_lines_that_recall_finds() {
        let mut m = Memory::new(MemoryConfig {
            keep_turns: 2,
            ..Default::default()
        });
        for i in 0..200u64 {
            let (req, c) = if i == 3 {
                (
                    "open the budget spreadsheet".to_string(),
                    call("file_open", json!({"path": "/Users/x/budget.xlsx"})),
                )
            } else {
                (
                    format!("open notes number {i}"),
                    call("app_open", json!({"app": "Notes"})),
                )
            };
            rec(&mut m, 100 + i, &req, &c);
        }
        // Bounded however long the session runs.
        assert!(m.digest_len() <= DIGEST_MAX, "{}", m.digest_len());
        assert_eq!(m.turn_count(), 2);
        // Turn 3 aged out of the digest; a recent one is found, and only on a cue.
        assert!(m.recall("open notes number 190 again", 310).len() <= 2);
        assert!(m.recall("what was notes number 190", 310).is_empty());
        let hit = m.recall("which notes number 190 did I open earlier", 310);
        assert_eq!(hit.len(), 1, "{hit:?}");
        assert!(hit[0].line.contains("number 190"), "{}", hit[0].line);
        assert!(hit[0].line.chars().count() <= 90);
        // A request with a cue and no shared word recalls nothing.
        assert!(m.recall("what was the weather earlier", 310).is_empty());
    }

    #[test]
    fn expiry_drops_old_turns_and_entities() {
        let mut m = Memory::new(MemoryConfig {
            turn_ttl_s: 60,
            entity_ttl_s: 120,
            ..Default::default()
        });
        rec(
            &mut m,
            0,
            "open notes",
            &call("app_open", json!({"app": "Notes"})),
        );
        assert_eq!(m.turns(30).count(), 1);
        assert_eq!(m.turns(61).count(), 0);
        assert_eq!(m.live_entities(100).len(), 1);
        assert_eq!(m.live_entities(121).len(), 0);
        m.compact(200);
        assert_eq!(m.turn_count(), 0);
        assert!(m.entities().is_empty());
    }

    #[test]
    fn privacy_redacts_secrets_text_urls_and_paths() {
        let mut m = Memory::new(MemoryConfig::default());
        let ty = call("ui_type", json!({"text": "hunter2 is my password"}));
        m.record(
            1,
            "type my password",
            &[ActionRec {
                call: &ty,
                ok: true,
            }],
            "typed",
        );
        let url = call(
            "browser_open_url",
            json!({"url": "https://user:pw@www.example.com/a/b?token=abc#x"}),
        );
        rec(&mut m, 2, "open example", &url);
        let f = call(
            "file_open",
            json!({"path": "/Users/me/Documents/taxes 2025.pdf"}),
        );
        rec(&mut m, 3, "open the taxes", &f);
        let all: String = m
            .turns(3)
            .map(|t| format!("{} {:?}", t.request, t.actions))
            .collect::<Vec<_>>()
            .join("|");
        assert!(!all.contains("hunter2"), "{all}");
        assert!(!all.contains("token") && !all.contains("pw@"), "{all}");
        assert!(all.contains("[hidden]") && all.contains("example.com"));
        assert!(!all.contains("/Users/me"), "{all}");
        let e: Vec<_> = m
            .live_entities(3)
            .iter()
            .map(|e| (e.kind, e.name.clone()))
            .collect();
        assert!(e.contains(&(EntityKind::File, "taxes 2025.pdf".into())));
        assert!(e.contains(&(EntityKind::Url, "example.com".into())));
    }

    #[test]
    fn failed_actions_do_not_create_entities() {
        let mut m = Memory::new(MemoryConfig::default());
        let c = call("app_open", json!({"app": "Zoom"}));
        m.record(
            1,
            "open zoom",
            &[ActionRec {
                call: &c,
                ok: false,
            }],
            "not installed",
        );
        assert!(m.entities().is_empty());
        assert!(!m.turns(1).next().unwrap().ok);
    }

    #[test]
    fn front_and_tab_history_feeds_previous() {
        use crate::machine::{AppEntry, TabEntry, TabsBucket};
        let mut m = Memory::new(MemoryConfig::default());
        let mk = |front: &str, tab: &str| Machine {
            apps: vec![AppEntry {
                name: front.into(),
                frontmost: true,
                instances: 1,
                ..Default::default()
            }],
            tabs: Some(TabsBucket {
                browser: "Safari".into(),
                tabs: vec![TabEntry {
                    index: 1,
                    title: tab.into(),
                    url: format!("https://{tab}.com/x"),
                    active: true,
                }],
            }),
            ..Default::default()
        };
        m.observe(&mk("Safari", "inbox"));
        m.observe(&mk("Safari", "docs"));
        m.observe(&mk("Notes", "docs"));
        assert_eq!(m.previous_front(), Some("Safari"));
        assert_eq!(m.previous_tab(), Some(("inbox", "inbox.com")));
    }

    #[test]
    fn offers_expire_and_are_taken_once() {
        let mut m = Memory::new(MemoryConfig::default());
        m.set_offer(Offer {
            app: "Zoom".into(),
            site_url: "https://zoom.us".into(),
            install_url: "https://x".into(),
            at: 10,
        });
        assert!(m.offer(100).is_some());
        assert!(m.take_offer(100).is_some());
        assert!(m.take_offer(100).is_none());
        m.set_offer(Offer {
            app: "Zoom".into(),
            site_url: "u".into(),
            install_url: "i".into(),
            at: 10,
        });
        assert!(m.take_offer(1000).is_none());
    }

    #[test]
    fn disabled_memory_records_nothing_and_clear_forgets() {
        let mut m = Memory::new(MemoryConfig {
            enabled: false,
            ..Default::default()
        });
        rec(
            &mut m,
            1,
            "open notes",
            &call("app_open", json!({"app": "Notes"})),
        );
        assert_eq!(m.turn_count(), 0);
        let mut m = Memory::new(MemoryConfig::default());
        rec(
            &mut m,
            1,
            "open notes",
            &call("app_open", json!({"app": "Notes"})),
        );
        m.clear();
        assert_eq!(m.turn_count(), 0);
        assert!(m.entities().is_empty());
    }

    #[test]
    fn preferences_need_repeat_use_and_save_only_the_compacted_layer() {
        let mut m = Memory::new(MemoryConfig::default());
        for i in 0..3 {
            rec(
                &mut m,
                i,
                "open site",
                &call(
                    "browser_open_url",
                    json!({"url": "https://a.com", "browser": "Chrome"}),
                ),
            );
        }
        rec(
            &mut m,
            5,
            "open notes",
            &call("app_open", json!({"app": "Notes"})),
        );
        assert_eq!(m.favourite_browser(), Some("Chrome"));
        assert!(m.frequent_apps(3).is_empty());
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("memory.json");
        m.save(&p).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(!text.contains("open site") && !text.contains("open notes"));
        let l = Memory::load(MemoryConfig::default(), &p);
        assert_eq!(l.favourite_browser(), Some("Chrome"));
        assert_eq!(l.turn_count(), 0);
        assert_eq!(l.entities().len(), m.entities().len());
    }

    #[test]
    fn secret_words_match_whole_words_only() {
        assert!(mentions_secret("type my password"));
        assert!(mentions_secret("enter the pin"));
        assert!(!mentions_secret("open pinterest"));
        assert!(!mentions_secret("open spinning wheel"));
    }
}
