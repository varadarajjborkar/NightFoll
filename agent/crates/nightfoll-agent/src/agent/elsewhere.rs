//! What is not in the front window: the Dock, the menu bar, the desktop, notifications, downloads,
//! other windows and tabs, and the installed apps.
//!
//! The planner is shown the front window. "There is an app YouTube Music in my dock, click on it"
//! was then searched in the picture of the editor in front and not found, though the icon was in
//! plain view. These places are read live through the executor extra `places_look`; every item comes
//! with a ref that `ui_click` opens. A small planner seldom asks for a list by itself (1 of 8 tries),
//! so the agent looks first and shows it only what answers to the request.

use std::time::Duration;

use nf_core_types::{CancelToken, ToolCall};
use nf_fuzzy::{best_span, similarity, words, Phrase};
use nf_mcp::{CallOptions, McpClient};
use serde_json::{json, Value};

use super::sense::Sense;
use super::Agent;
use crate::report::RequestReport;

/// One thing of a place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Item {
    pub r#ref: String,
    pub name: String,
    pub kind: String,
    pub place: String,
    pub app: Option<String>,
    pub badge: Option<String>,
    /// Tenths of a second since the user moved the pointer, for what it rests on.
    pub moved: Option<u64>,
}

fn item(v: &Value) -> Option<Item> {
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    Some(Item {
        r#ref: s("ref")?,
        name: s("name")?,
        kind: s("kind").unwrap_or_default(),
        place: s("place")?,
        app: s("app"),
        badge: s("badge"),
        moved: v
            .get("moved_ago")
            .and_then(Value::as_f64)
            .map(|m| (m.max(0.0) * 10.0) as u64),
    })
}

/// How a place is called when it is spoken of.
fn place_name(place: &str) -> &'static str {
    match place {
        "dock" => "in the Dock",
        "menu_bar" => "in the menu bar",
        "desktop" => "on the desktop",
        "windows" => "an open window",
        "tabs" => "a browser tab",
        "notifications" => "in the notifications",
        "downloads" => "in Downloads",
        _ => "installed",
    }
}

/// What to do with the item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Act {
    Open,
    Menu,
    Windows,
}

/// A request about a place, with the words that say which thing of it is meant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Said {
    pub place: &'static str,
    pub act: Act,
    /// The request without the words for the place and the act.
    pub words: Vec<String>,
}

const OPENS: &[&str] = &[
    "open", "opens", "opening", "click", "clicks", "press", "launch", "start", "hit", "select",
    "tap", "choose", "pick", "go", "run", "show", "double",
];

/// Words that say nothing about which thing is meant.
const FILL: &[&str] = &[
    "a",
    "about",
    "actually",
    "again",
    "all",
    "an",
    "and",
    "anyway",
    "app",
    "application",
    "are",
    "ask",
    "asked",
    "asking",
    "at",
    "been",
    "but",
    "button",
    "called",
    "can",
    "could",
    "did",
    "do",
    "document",
    "down",
    "file",
    "folder",
    "for",
    "from",
    "given",
    "got",
    "has",
    "have",
    "hey",
    "hm",
    "hmm",
    "i",
    "icon",
    "in",
    "is",
    "it",
    "item",
    "its",
    "just",
    "kindly",
    "let",
    "like",
    "logo",
    "me",
    "menu",
    "mean",
    "meant",
    "my",
    "named",
    "no",
    "not",
    "now",
    "of",
    "okay",
    "ok",
    "on",
    "one",
    "over",
    "please",
    "program",
    "right",
    "s",
    "said",
    "saved",
    "see",
    "so",
    "sorry",
    "symbol",
    "that",
    "the",
    "then",
    "there",
    "thing",
    "thingy",
    "this",
    "to",
    "uh",
    "uhm",
    "um",
    "up",
    "us",
    "want",
    "wanted",
    "was",
    "we",
    "well",
    "which",
    "will",
    "with",
    "would",
    "yeah",
    "yes",
    "you",
    "your",
];

/// Words for an act that is not opening: such a request is not for here.
const OTHER_ACTS: &[&str] = &[
    "add", "arrange", "clear", "close", "copy", "delete", "drag", "empty", "hide", "how", "keep",
    "minimise", "minimize", "move", "paste", "pin", "quit", "remove", "rename", "resize",
    "restart", "save", "scroll", "search", "send", "type", "undo", "unpin", "what", "where", "who",
    "why", "write", "put", "find", "drop", "turn", "switch", "change", "set", "enable", "disable",
    "adjust", "mute", "toggle", "allow", "stop", "dismiss",
];

/// How the Dock is heard. Only after "in my", "on the" and the like.
const DOCK: &[&str] = &["dock", "doc", "dok", "docks", "taskbar"];

/// The place a request names and the words that name it (start, length).
fn place_said(w: &[String]) -> Option<(&'static str, usize, usize)> {
    let at = |i: usize| w.get(i).map_or("", String::as_str);
    let mut hit = None;
    for i in 0..w.len() {
        let led = i > 0
            && (["in", "on", "from", "at", "inside"].contains(&at(i - 1))
                || (["my", "the", "your", "this"].contains(&at(i - 1))
                    && (i < 2 || ["in", "on", "from", "at", "inside"].contains(&at(i - 2)))));
        let two = |a: &str, b: &str| at(i) == a && at(i + 1) == b;
        let found = if led && DOCK.contains(&at(i)) {
            Some(("dock", 1))
        } else if at(i) == "dock" && ["icon", "item"].contains(&at(i + 1)) {
            Some(("dock", 2))
        } else if two("menu", "bar") || two("status", "bar") || two("top", "bar") {
            Some(("menu_bar", 2))
        } else if at(i) == "menubar" {
            Some(("menu_bar", 1))
        } else if led && at(i) == "desktop" {
            Some(("desktop", 1))
        } else if two("downloads", "folder") || two("download", "folder") {
            Some(("downloads", 2))
        } else if led && at(i) == "downloads" || at(i) == "downloaded" {
            Some(("downloads", 1))
        } else if at(i).starts_with("notification") && !two("notification", "center") {
            Some(("notifications", 1))
        } else {
            None
        };
        if let Some((p, n)) = found {
            hit = Some((p, i, n));
        }
    }
    hit
}

/// A request to open something of a place, or to show its menu or windows.
pub(super) fn parse(text: &str) -> Option<Said> {
    let w = words(text);
    let (place, i, n) = place_said(&w)?;
    let mut rest: Vec<String> = w[..i].iter().chain(&w[i + n..]).cloned().collect();
    let mut act = None;
    let mut cut = |rest: &mut Vec<String>, phrase: &[&str], a: Act| {
        if let Some(at) = rest
            .windows(phrase.len())
            .position(|x| x.iter().zip(phrase).all(|(a, b)| a == b))
        {
            rest.drain(at..at + phrase.len());
            act = Some(a);
        }
    };
    cut(&mut rest, &["right", "click"], Act::Menu);
    cut(&mut rest, &["context", "menu"], Act::Menu);
    cut(&mut rest, &["all", "windows"], Act::Windows);
    cut(&mut rest, &["all", "the", "windows"], Act::Windows);
    if rest.iter().any(|x| OTHER_ACTS.contains(&x.as_str())) {
        return None;
    }
    // "The notification settings" are a page of the settings.
    if place == "notifications"
        && rest
            .iter()
            .any(|x| x.starts_with("setting") || x == "center")
    {
        return None;
    }
    let opens = rest.iter().any(|x| OPENS.contains(&x.as_str()));
    let act = act.or(opens.then_some(Act::Open))?;
    Some(Said {
        place,
        act,
        words: rest,
    })
}

fn is_plain(w: &str) -> bool {
    FILL.contains(&w) || OPENS.contains(&w)
}

/// Kinds of files by what people call them.
const KINDS: &[(&[&str], &[&str])] = &[
    (&["pdf", "pdfs"], &["pdf"]),
    (
        &["image", "picture", "photo", "screenshot"],
        &["png", "jpg", "jpeg", "heic", "gif", "webp"],
    ),
    (&["video", "movie", "clip"], &["mp4", "mov", "mkv", "webm"]),
    (&["zip", "archive"], &["zip", "rar", "7z", "gz"]),
    (
        &["installer", "dmg", "setup"],
        &["dmg", "pkg", "exe", "msi"],
    ),
    (&["presentation", "slides", "ppt"], &["ppt", "pptx", "key"]),
    (
        &["spreadsheet", "excel", "sheet"],
        &["xls", "xlsx", "csv", "numbers"],
    ),
    (&["word", "docx"], &["doc", "docx"]),
];

/// "The last download", "the pdf I just downloaded": the first of a list that is the newest first.
fn newest<'a>(content: &[&String], items: &'a [Item]) -> Option<&'a Item> {
    let mut ends: Option<&[&str]> = None;
    for c in content {
        let c = c.as_str();
        if [
            "last", "latest", "newest", "recent", "recently", "first", "download",
        ]
        .contains(&c)
        {
            continue;
        }
        ends = Some(KINDS.iter().find(|(k, _)| k.contains(&c))?.1);
    }
    items.iter().find(|i| {
        ends.is_none_or(|e| {
            i.name
                .rsplit_once('.')
                .is_some_and(|(_, x)| e.contains(&x.to_lowercase().as_str()))
        })
    })
}

/// How the words answer to a name, 0 to 100. `said` may hold filler; every other word of it has to
/// be accounted for by the name.
fn fit(said: &[String], name: &str) -> u32 {
    let stem = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && (1..=5).contains(&e.len()) => s,
        _ => name,
    };
    let mut best = 0;
    for n in [name, stem] {
        let phrase = Phrase::new(n);
        if let Some((s, at, len)) = best_span(said, &phrase) {
            let clean = said[..at]
                .iter()
                .chain(&said[at + len..])
                .all(|w| is_plain(w));
            if clean {
                best = best.max(s);
            }
        }
    }
    // Some of its words are enough when nothing else was said: "the budget file".
    let content: Vec<&String> = said.iter().filter(|w| !is_plain(w)).collect();
    let nw = words(name);
    let has = |c: &&String| {
        nw.iter()
            .any(|n| n == *c || (c.len() >= 4 && similarity(n, c) >= 0.8))
    };
    if !content.is_empty() && content.iter().all(has) {
        let share = (content.len() * 10 / nw.len().max(1)).min(10) as u32;
        best = best.max(80 + share);
    }
    best
}

/// What a request means among the items of its place.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Which<'a> {
    One(&'a Item),
    Some(Vec<&'a Item>),
    None,
}

/// A name that fits at least this well is the one.
const SURE: u32 = 70;

pub(super) fn which<'a>(said: &Said, items: &'a [Item]) -> Which<'a> {
    let content: Vec<&String> = said.words.iter().filter(|w| !is_plain(w)).collect();
    let mut scored: Vec<(u32, &Item)> = items
        .iter()
        .map(|i| (fit(&said.words, &i.name), i))
        .filter(|(s, _)| *s >= SURE)
        .collect();
    scored.sort_by_key(|x| std::cmp::Reverse(x.0));
    let Some(&(top, first)) = scored.first() else {
        if said.place == "downloads" {
            return newest(&content, items).map_or(Which::None, Which::One);
        }
        // "Open the notification" with one there.
        return match items {
            [one] if content.is_empty() && said.place == "notifications" => Which::One(one),
            _ => Which::None,
        };
    };
    let mut same: Vec<&Item> = Vec::new();
    for (s, i) in &scored {
        if top - s <= 2 && !same.iter().any(|x| x.name == i.name) {
            same.push(i);
        }
    }
    // Lists that are the newest first are not asked about.
    if same.len() == 1 || ["downloads", "notifications"].contains(&said.place) {
        return Which::One(first);
    }
    Which::Some(same)
}

/// What to say when a place was read and holds nothing of that name. An empty list may mean that it
/// could not be read, and many words that something else was asked.
fn missing(said: &Said, items: &[Item]) -> Option<String> {
    let name: Vec<&str> = said
        .words
        .iter()
        .map(String::as_str)
        .filter(|w| !is_plain(w))
        .collect();
    if name.is_empty() || name.len() > 3 || items.is_empty() {
        return None;
    }
    let at = place_name(said.place);
    Some(format!("I do not see {} {at}.", name.join(" ")))
}

/// A question for the things of a place: "what tabs do I have open", "how many files are on my
/// desktop". Nothing else may be in it.
fn asks_for_list(w: &[String]) -> Option<&'static str> {
    let has = |l: &[&str]| w.iter().any(|x| l.contains(&x.as_str()));
    if !has(&["what", "whats", "which", "many", "list"]) || w.len() > 14 {
        return None;
    }
    let place = if has(&["tab", "tabs"]) {
        "tabs"
    } else if has(&["window", "windows"]) {
        "windows"
    } else {
        place_said(w)
            .map(|(p, _, _)| p)
            .filter(|p| ["desktop", "downloads", "notifications"].contains(p))?
    };
    let known = |x: &String| {
        is_plain(x)
            || [
                "what",
                "whats",
                "which",
                "many",
                "how",
                "list",
                "tab",
                "tabs",
                "window",
                "windows",
                "desktop",
                "download",
                "downloads",
                "downloaded",
                "notification",
                "notifications",
                "files",
                "things",
                "stuff",
                "folders",
                "currently",
                "any",
                "new",
                "recent",
                "recently",
                "last",
                "latest",
                "running",
                "tell",
                "browser",
                "screen",
                "computer",
                "laptop",
                "mac",
            ]
            .contains(&x.as_str())
    };
    w.iter().all(known).then_some(place)
}

/// The things of a place in a sentence, the first eight by name.
fn told(place: &str, items: &[Item]) -> Option<String> {
    let n = items.len();
    if n == 0 {
        return (place == "notifications").then(|| "No notification is on the screen.".into());
    }
    let one = match place {
        "tabs" => "tab",
        "windows" => "window",
        "notifications" => "notification",
        _ => "file",
    };
    let names: Vec<String> = items
        .iter()
        .take(8)
        .map(|i| i.name.chars().take(60).collect())
        .collect();
    let more = if n > 8 {
        format!(" and {} more", n - 8)
    } else {
        String::new()
    };
    let s = if n == 1 { "" } else { "s" };
    let at = match place {
        "desktop" | "downloads" => format!(" {}", place_name(place)),
        _ => String::new(),
    };
    Some(format!("{n} {one}{s}{at}: {}{more}.", names.join(", ")))
}

/// Whether a badge is asked about: "do I have any WhatsApp messages", "any unread mail".
fn asks_for_badge(w: &[String]) -> bool {
    let has = |l: &[&str]| w.iter().any(|x| l.contains(&x.as_str()));
    has(&["any", "new", "unread", "many"])
        && has(&[
            "message",
            "messages",
            "mail",
            "mails",
            "email",
            "emails",
            "notification",
            "notifications",
            "unread",
            "update",
            "updates",
            "chats",
        ])
        && !has(&[
            "open", "click", "read", "send", "write", "type", "show", "turn", "clear",
        ])
}

/// The answer from the badges of the Dock, for an app that is named and is there.
fn badge_answer(text: &str, dock: &[Item]) -> Option<String> {
    let w = words(text);
    if !asks_for_badge(&w) {
        return None;
    }
    let app = dock
        .iter()
        .filter(|i| i.kind == "app")
        .find(|i| best_span(&w, &Phrase::new(&i.name)).is_some_and(|(s, _, _)| s >= 85))?;
    Some(match app.badge.as_deref() {
        Some(b) if b.chars().all(|c| c.is_ascii_digit()) => {
            format!("{} shows {b} on its icon.", app.name)
        }
        Some(_) => format!("{} has something new.", app.name),
        None => format!("{} shows nothing new on its icon.", app.name),
    })
}

/// How a request leans on the user's own pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pointed {
    /// "Click where my mouse is", "right click what I am pointing at".
    Press(Act),
    /// "Click this": only when the pointer was just moved there.
    Maybe(Act),
    /// "What is my mouse on?"
    Asks,
}

pub(super) fn pointed(text: &str) -> Option<Pointed> {
    let w = words(text);
    let has = |l: &[&str]| w.iter().any(|x| l.contains(&x.as_str()));
    let pair = |a: &str, b: &str| w.windows(2).any(|x| x[0] == a && x[1] == b);
    if has(&[
        "move", "bring", "scroll", "drag", "hide", "your", "speed", "size", "colour", "color",
    ]) || w.len() > 16
    {
        return None;
    }
    let mine = has(&["my", "the"])
        && has(&["mouse", "cursor", "pointer"])
        && has(&["under", "where", "at", "on", "over", "is"])
        || has(&["pointing", "hovering"]) && has(&["i", "im"]);
    let act = if pair("right", "click") {
        Some(Act::Menu)
    } else {
        has(&["click", "press", "open", "select", "tap", "hit"]).then_some(Act::Open)
    };
    if mine {
        return match act {
            Some(a) => Some(Pointed::Press(a)),
            None => has(&["what", "whats", "which"]).then_some(Pointed::Asks),
        };
    }
    let bare = has(&["this", "here"])
        && w.iter().all(|x| is_plain(x) || x == "here" || x == "tap")
        && !has(&[
            "app", "file", "folder", "document", "show", "start", "run", "go",
        ]);
    bare.then_some(act).flatten().map(Pointed::Maybe)
}

/// "Search for this", "google the selected text": the request with the selected text in it.
pub(super) fn with_selection(text: &str, selected: &str) -> Option<String> {
    let one = selected.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.is_empty() || one.chars().count() > 160 {
        return None;
    }
    let (from, to) = selection_span(text)?;
    Some(format!("{}{one}{}", &text[..from], &text[to..]))
}

/// Where a search says "this" for what is selected.
fn selection_span(text: &str) -> Option<(usize, usize)> {
    let low = text.to_ascii_lowercase();
    let verb = ["search for ", "search ", "google ", "look up ", "look for "]
        .iter()
        .find_map(|v| low.find(v).map(|i| i + v.len()))?;
    for said in [
        "the selected text",
        "the highlighted text",
        "what i selected",
        "what i have selected",
        "what i highlighted",
        "the selection",
        "this text",
        "this",
    ] {
        if low[verb..].starts_with(said) {
            let to = verb + said.len();
            let rest = words(&low[to..]);
            let ends = rest.iter().all(|w| is_plain(w))
                || rest.len() == 2 && rest[0] == "on"
                || rest.len() == 3 && rest[0] == "on" && rest[1] == "the";
            return ends.then_some((verb, to));
        }
    }
    None
}

/// Everything of these places, read now. Empty when the executor has no such tool.
async fn look(mcp: &McpClient, places: &[&str], opts: CallOptions) -> Vec<Item> {
    match mcp
        .call_tool(
            "places_look",
            json!({ "places": places, "limit": 400 }),
            opts,
        )
        .await
    {
        Ok(o) if o.ok => o
            .data
            .get("items")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(item).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// The installed apps as the system itself knows them. The apps a browser makes of web pages and
/// those that live outside the usual folders are in it. `None` when the executor cannot say.
pub(super) async fn installed(mcp: &McpClient) -> Option<Vec<String>> {
    let opts = CallOptions {
        timeout: Some(Duration::from_secs(6)),
        cancel: None,
        retry_after_crash: false,
        meta: None,
    };
    let mut names: Vec<String> = look(mcp, &["apps"], opts)
        .await
        .into_iter()
        .map(|i| i.name)
        .collect();
    names.sort();
    names.dedup();
    (names.len() > 5).then_some(names)
}

/// Whether a ref is of such an item.
pub(super) fn is_place_ref(r: &str) -> bool {
    r.trim_end_matches(":windows")
        .strip_prefix('p')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// A name made of acts and small words ("Search", "Find", "Go") names nothing by itself.
fn is_an_act(name: &Phrase) -> bool {
    name.words
        .iter()
        .all(|x| is_plain(x) || OTHER_ACTS.contains(&x.as_str()))
}

/// Whether something is to be opened or pressed, or a place is named: only then the other places
/// matter. "Search for lighthouses" pressed an icon called Search when they were always shown.
fn wants_a_thing(w: &[String]) -> bool {
    w.iter().any(|x| OPENS.contains(&x.as_str())) || place_said(w).is_some()
}

/// The line of the prompt with what answers to the request elsewhere.
fn line(text: &str, items: &[Item]) -> Option<String> {
    let w = words(text);
    if !wants_a_thing(&w) {
        return None;
    }
    let mut hits: Vec<(u32, usize, &Item)> = items
        .iter()
        .filter_map(|i| {
            let p = Phrase::new(&i.name);
            let (s, _, len) = best_span(&w, &p)?;
            (s >= 85 && !is_an_act(&p) && !p.is_filler() && p.squash.len() > 2)
                .then_some((s, len, i))
        })
        .collect();
    hits.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.cmp(&a.0)));
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    for (_, _, i) in hits {
        let key = i.name.to_lowercase();
        if seen.contains(&key) || out.len() == 4 {
            continue;
        }
        seen.push(key);
        out.push(format!(
            "{} \"{}\" ({} {})",
            i.r#ref,
            i.name,
            i.kind,
            place_name(&i.place)
        ));
    }
    (!out.is_empty()).then(|| {
        format!(
            "[elsewhere] not in the front window; ui_click with the id opens it: {}",
            out.join(", ")
        )
    })
}

impl Agent {
    pub(super) async fn look_at(&self, places: &[&str], cancel: &CancelToken) -> Vec<Item> {
        if !self.finish_requests || self.platform == nf_core_types::Platform::Android {
            return Vec::new();
        }
        look(&self.mcp, places, Self::call_opts(cancel, 2500)).await
    }

    /// "Search for this" with some text selected.
    pub(super) async fn said_of_selection(
        &self,
        text: &str,
        cancel: &CancelToken,
    ) -> Option<String> {
        selection_span(text)?;
        let here = self.look_at(&["here"], cancel).await;
        let sel = here.iter().find(|i| i.kind == "selected text")?;
        with_selection(text, &sel.name)
    }

    /// "Click this", "what is my mouse on": what the user's own pointer rests on.
    async fn at_the_pointer(
        &self,
        text: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Sense> {
        let p = pointed(text)?;
        let here = self.look_at(&["here"], cancel).await;
        let it = here.iter().find(|i| i.kind != "selected text")?;
        match p {
            Pointed::Asks => {
                rep.rules.push("place.pointer".into());
                Some(Sense::Say(if it.name.is_empty() {
                    format!("Your mouse is on a {} without a name.", it.kind)
                } else {
                    format!("Your mouse is on \"{}\", a {}.", it.name, it.kind)
                }))
            }
            // Four seconds: long enough to say it, too short for a pointer left lying about.
            Pointed::Maybe(_) if it.moved.is_none_or(|m| m > 40) => None,
            Pointed::Press(a) | Pointed::Maybe(a) => {
                rep.rules.push("place.pointer".into());
                Some(Sense::Calls(vec![call(it, a)]))
            }
        }
    }

    /// A request that names a place ("in my dock", "on the desktop", "the notification from X").
    pub(super) async fn in_a_place(
        &self,
        text: &str,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> Option<Sense> {
        if asks_for_badge(&words(text)) {
            let dock = self.look_at(&["dock"], cancel).await;
            if let Some(a) = badge_answer(text, &dock) {
                rep.rules.push("place.badge".into());
                return Some(Sense::Say(a));
            }
        }
        if let Some(s) = self.at_the_pointer(text, cancel, rep).await {
            return Some(s);
        }
        if let Some(place) = asks_for_list(&words(text)) {
            if let Some(s) = told(place, &self.look_at(&[place], cancel).await) {
                rep.rules.push("place.list".into());
                return Some(Sense::Say(s));
            }
        }
        let said = parse(text)?;
        let items = self.look_at(&[said.place], cancel).await;
        match which(&said, &items) {
            Which::One(i) => {
                rep.rules.push(format!("place.{}", said.place));
                Some(Sense::Calls(vec![call(i, said.act)]))
            }
            Which::Some(l) => {
                rep.rules.push("place.which".into());
                let names: Vec<&str> = l.iter().take(3).map(|i| i.name.as_str()).collect();
                Some(Sense::Say(format!("Which one: {}?", names.join(" or "))))
            }
            // What stands in the menu bar has many names, and a word about notifications is often
            // about their settings: the planner decides.
            Which::None if ["menu_bar", "notifications"].contains(&said.place) => None,
            Which::None => {
                // "Open Spotify on my desktop": the computer was meant, not the place.
                let name = said.words.join(" ");
                if let Some(i) = self.named_anywhere(&name, cancel).await {
                    rep.rules.push("place.elsewhere".into());
                    return Some(Sense::Calls(vec![call(&i, said.act)]));
                }
                let say = missing(&said, &items)?;
                rep.rules.push("place.missing".into());
                Some(Sense::Say(say))
            }
        }
    }

    /// The thing that has exactly this name, wherever it is.
    async fn named_anywhere(&self, name: &str, cancel: &CancelToken) -> Option<Item> {
        let said = words(name);
        let items = self
            .look_at(&["dock", "menu_bar", "apps", "desktop"], cancel)
            .await;
        items
            .iter()
            .filter(|i| fit(&said, &i.name) >= 95 && !is_an_act(&Phrase::new(&i.name)))
            .max_by_key(|i| Phrase::new(&i.name).squash.len())
            .cloned()
    }

    /// The thing a description names, when it says which place it is in ("the tailscale menu bar
    /// icon"), or, with `anywhere`, in any place.
    pub(super) async fn described_elsewhere(
        &self,
        desc: &str,
        anywhere: bool,
        cancel: &CancelToken,
    ) -> Option<Item> {
        if let Some(said) = parse(&format!("open {desc}")) {
            let items = self.look_at(&[said.place], cancel).await;
            return match which(&said, &items) {
                Which::One(i) => Some(i.clone()),
                _ => None,
            };
        }
        if !anywhere {
            return None;
        }
        // Without a place the whole name has to be said.
        self.named_anywhere(desc, cancel).await
    }

    /// The prompt line of [`line`], from the places that are quick to read.
    pub(super) async fn elsewhere_line(&self, text: &str, cancel: &CancelToken) -> Option<String> {
        if !wants_a_thing(&words(text)) {
            return None;
        }
        let mut places = vec!["dock", "menu_bar", "apps", "windows"];
        if let Some((p, _, _)) = place_said(&words(text)) {
            places.retain(|x| *x != p);
            places.insert(0, p);
        }
        line(text, &self.look_at(&places, cancel).await)
    }
}

fn call(i: &Item, act: Act) -> ToolCall {
    match act {
        Act::Open => ToolCall::new("ui_click", json!({ "ref": i.r#ref })),
        Act::Menu => ToolCall::new("ui_click", json!({ "ref": i.r#ref, "button": "right" })),
        Act::Windows => ToolCall::new("ui_click", json!({ "ref": format!("{}:windows", i.r#ref) })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(place: &str, kind: &str, names: &[&str]) -> Vec<Item> {
        names
            .iter()
            .enumerate()
            .map(|(n, x)| Item {
                r#ref: format!("p{}", n + 1),
                name: (*x).to_string(),
                kind: kind.into(),
                place: place.into(),
                app: None,
                badge: None,
                moved: None,
            })
            .collect()
    }

    fn dock() -> Vec<Item> {
        items(
            "dock",
            "app",
            &[
                "Finder",
                "Apps",
                "System Settings",
                "Notes",
                "Helium",
                "Visual Studio Code",
                "App Store",
                "YouTube Music",
                "Discord",
                "Terminal",
                "Bin",
            ],
        )
    }

    fn pick(text: &str, all: &[Item]) -> Option<(String, Act)> {
        let said = parse(text)?;
        match which(&said, all) {
            Which::One(i) => Some((i.name.clone(), said.act)),
            _ => None,
        }
    }

    #[test]
    fn a_thing_of_the_dock_is_found_however_it_is_asked_for() {
        for (t, n, a) in [
            (
                "No, there is an app, uh YouTube music in my doc. Please click on that.",
                "YouTube Music",
                Act::Open,
            ),
            ("open discord from the dock", "Discord", Act::Open),
            (
                "click on system settings in my dock",
                "System Settings",
                Act::Open,
            ),
            ("click on the app store in the dock", "App Store", Act::Open),
            ("right click on Discord in the dock", "Discord", Act::Menu),
            ("could you please open the bin in my dock", "Bin", Act::Open),
            (
                "show all the windows of helium in the dock",
                "Helium",
                Act::Windows,
            ),
            (
                "Uh click the you tube music icon on the dock",
                "YouTube Music",
                Act::Open,
            ),
        ] {
            assert_eq!(pick(t, &dock()), Some((n.to_string(), a)), "{t}");
        }
    }

    #[test]
    fn other_acts_and_other_docs_are_left_alone() {
        for t in [
            "remove Notes from the dock",
            "what is in my dock",
            "hide the dock",
            "type hello in my doc",
            "open the doc about notes",
            "open Notes",
            "open discord from the dock and say hello to Sam",
            "drag the file to the bin in the dock",
            "turn off notifications",
            "open the notification settings",
            "turn off the unread count on the mail icon in the dock",
            "show the unread count on mail in the dock, turn it on",
        ] {
            assert_eq!(pick(t, &dock()), None, "{t}");
        }
    }

    #[test]
    fn files_and_notifications_are_found_by_some_of_their_words() {
        let desk = items(
            "desktop",
            "file",
            &["algo", "budget-2026.xlsx", "CV final.pdf"],
        );
        let p = pick("open the budget file on my desktop", &desk);
        assert_eq!(p.unwrap().0, "budget-2026.xlsx");
        let note = items(
            "notifications",
            "notification",
            &["Calendar: Lab review", "Discord: new message in builds"],
        );
        let p = pick("click on the notification from discord", &note);
        assert_eq!(p.unwrap().0, "Discord: new message in builds");
        assert_eq!(pick("open the notification", &note), None);
    }

    #[test]
    fn the_newest_download_of_a_kind_needs_no_name() {
        let d = items(
            "downloads",
            "file",
            &["setup.dmg", "week9.pdf", "old.pdf", "cat.png"],
        );
        for (t, n) in [
            ("open the pdf I just downloaded", "week9.pdf"),
            ("open my last downloaded file", "setup.dmg"),
            ("open the latest picture in my downloads", "cat.png"),
            ("open old from the downloads folder", "old.pdf"),
        ] {
            assert_eq!(pick(t, &d).map(|p| p.0).as_deref(), Some(n), "{t}");
        }
        assert_eq!(pick("open the video I just downloaded", &d), None);
    }

    #[test]
    fn a_question_for_a_list_gets_the_list() {
        for (t, p) in [
            ("what tabs do I have open", Some("tabs")),
            ("Which windows are open right now?", Some("windows")),
            ("how many files are on my desktop", Some("desktop")),
            (
                "what did I download, what is in my downloads",
                Some("downloads"),
            ),
            ("what is in my downloads", Some("downloads")),
            ("what notifications do I have", Some("notifications")),
            ("what does this tab say", None),
            ("close the windows", None),
            ("which tab is playing music", None),
        ] {
            assert_eq!(asks_for_list(&words(t)), p, "{t}");
        }
        let tabs = items("tabs", "tab", &["Inbox", "News"]);
        assert_eq!(told("tabs", &tabs).as_deref(), Some("2 tabs: Inbox, News."));
        assert_eq!(told("tabs", &[]), None);
        let many: Vec<&str> = ["a"; 11].to_vec();
        let s = told("desktop", &items("desktop", "file", &many)).unwrap();
        assert!(
            s.starts_with("11 files on the desktop: a, ") && s.ends_with("and 3 more."),
            "{s}"
        );
    }

    #[test]
    fn what_is_not_there_is_said_at_once() {
        let miss = |t: &str| missing(&parse(t).unwrap(), &dock());
        assert_eq!(
            miss("open the piano app in my dock").as_deref(),
            Some("I do not see piano in the Dock.")
        );
        assert_eq!(miss("open it in the dock"), None);
        assert_eq!(
            missing(&parse("open the piano app in my dock").unwrap(), &[]),
            None
        );
    }

    #[test]
    fn two_that_fit_alike_are_a_question() {
        let desk = items("desktop", "file", &["report May.pdf", "report June.pdf"]);
        let said = parse("open the report on my desktop").unwrap();
        assert!(matches!(which(&said, &desk), Which::Some(l) if l.len() == 2));
    }

    #[test]
    fn a_badge_answers_for_an_app_that_is_there() {
        let mut d = dock();
        d[8].badge = Some("3".into());
        assert_eq!(
            badge_answer("do I have any new messages on discord?", &d).as_deref(),
            Some("Discord shows 3 on its icon.")
        );
        assert_eq!(
            badge_answer("any unread notes", &d).as_deref(),
            Some("Notes shows nothing new on its icon.")
        );
        assert_eq!(badge_answer("do I have any new messages", &d), None);
        assert_eq!(badge_answer("open the new discord message", &d), None);
    }

    #[test]
    fn the_prompt_gets_only_what_was_named() {
        let l = line("open youtube music and play a song", &dock()).unwrap();
        assert!(
            l.contains("p8 \"YouTube Music\"") && !l.contains("Discord"),
            "{l}"
        );
        assert_eq!(line("scroll down a bit", &dock()), None);
        assert_eq!(line("write that discord is down", &dock()), None);
        let bar = items("menu_bar", "status icon", &["Search", "Clock"]);
        assert_eq!(line("open a tab and search for lighthouses", &bar), None);
        assert!(line("click on the clock", &bar).is_some());
        assert!(is_an_act(&Phrase::new("Search")) && !is_an_act(&Phrase::new("App Store")));
    }

    #[test]
    fn the_users_own_pointer_is_what_this_means_only_when_it_is_said_or_just_moved() {
        for (t, p) in [
            ("click where my mouse is", Some(Pointed::Press(Act::Open))),
            (
                "right click what I'm pointing at",
                Some(Pointed::Press(Act::Menu)),
            ),
            ("what is my cursor on?", Some(Pointed::Asks)),
            ("uh click this please", Some(Pointed::Maybe(Act::Open))),
            ("click here", Some(Pointed::Maybe(Act::Open))),
            ("click on that", None),
            ("close this", None),
            ("open this file", None),
            ("click this blue button", None),
            ("move your cursor to the right", None),
            ("scroll down here", None),
            ("open the mouse settings", None),
        ] {
            assert_eq!(pointed(t), p, "{t}");
        }
    }

    #[test]
    fn a_search_for_this_is_a_search_for_what_is_selected() {
        let s = "transformer  models\n";
        for (t, r) in [
            ("search for this", Some("search for transformer models")),
            (
                "Could you google this please?",
                Some("Could you google transformer models please?"),
            ),
            (
                "search this on YouTube",
                Some("search transformer models on YouTube"),
            ),
            (
                "look up the selected text",
                Some("look up transformer models"),
            ),
            ("search for this uh laptop", None),
            ("search for thistle", None),
            ("open this", None),
        ] {
            assert_eq!(with_selection(t, s).as_deref(), r, "{t}");
        }
        assert_eq!(with_selection("search for this", "  "), None);
    }

    #[test]
    fn refs_of_places_have_their_own_shape() {
        assert!(is_place_ref("p12") && is_place_ref("p12:windows"));
        assert!(!is_place_ref("p") && !is_place_ref("page"));
    }
}
