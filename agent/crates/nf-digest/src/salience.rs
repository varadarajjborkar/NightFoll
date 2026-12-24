//! The salience ranker: for one utterance, how likely is each thing on the screen the one meant.
//!
//! Deterministic, no I/O, nothing app specific. The precedence it serves is one ladder used by the
//! fast path, the screen route and the planner prompt: conversation, then the front window, then
//! other windows and tabs, then installed apps and OS components, then the web. This module ranks
//! the first two rungs (elements of the front window, helped by what the conversation named); the
//! caller compares the answer with what a global rule would have done.
//!
//! The utterance is cut into the verb, the name words and the words that only point ("like that",
//! "over there"). Every span of name words is scored against every label with the shared name
//! matcher of `nf-screen` (spelling, spacing, sound), so "Me Jet" finds `MeJet` and "D C X" finds
//! `DCX`. Features that only separate close names (whole label, first span, role fit, conversation)
//! never lift a poor name. Ordinals ("the first link") are answered from the content of the window:
//! the biggest vertical stack of alike items, never the toolbar.

use nf_screen::{name_score, Element};

/// Weights of the ranker. `Default` holds the tuned and frozen values (see the progress file).
#[derive(Debug, Clone, PartialEq)]
pub struct Weights {
    /// Points per extra word of the matching span (longer names are more specific).
    pub span_len: f64,
    /// Points when the matching span is the first name phrase after the verb.
    pub first_span: f64,
    /// Points taken per name word of the utterance the matching span leaves out ("ryan" for
    /// "Ryan Bains" explains one word of two).
    pub uncovered: f64,
    /// Points when the element is of a kind a click can land on.
    pub role_fit: f64,
    /// Points taken when it is not (a heading, a block of text).
    pub role_miss: f64,
    /// Points when the conversation named this element's label.
    pub conversation: f64,
    /// Name score at or above which a leader acts when it leads by `margin`.
    pub act_floor: f64,
    /// Name score at or above which a leader acts when it stands alone (a sound-alike name).
    pub solo_floor: f64,
    /// Name score at or above which a candidate is worth asking about.
    pub ask_floor: f64,
    /// Lead (in points) over the runner-up that makes a pick, otherwise the close ones are asked.
    pub margin: f64,
    /// Lead a lone sound-alike needs over the runner-up.
    pub solo_margin: f64,
}

impl Default for Weights {
    fn default() -> Self {
        Self {
            span_len: 2.0,
            first_span: 4.0,
            uncovered: 10.0,
            role_fit: 3.0,
            role_miss: 8.0,
            conversation: 6.0,
            act_floor: 84.0,
            solo_floor: 72.0,
            ask_floor: 70.0,
            margin: 8.0,
            solo_margin: 20.0,
        }
    }
}

impl Weights {
    /// Override weights from `name=value,name=value` (grid search and `NIGHTFOLL_SALIENCE`).
    pub fn with_overrides(mut self, spec: &str) -> Self {
        for kv in spec.split(',') {
            let Some((k, v)) = kv.split_once('=') else {
                continue;
            };
            let Ok(v) = v.trim().parse::<f64>() else {
                continue;
            };
            match k.trim() {
                "span_len" => self.span_len = v,
                "first_span" => self.first_span = v,
                "uncovered" => self.uncovered = v,
                "role_fit" => self.role_fit = v,
                "role_miss" => self.role_miss = v,
                "conversation" => self.conversation = v,
                "act_floor" => self.act_floor = v,
                "solo_floor" => self.solo_floor = v,
                "ask_floor" => self.ask_floor = v,
                "margin" => self.margin = v,
                "solo_margin" => self.solo_margin = v,
                _ => {}
            }
        }
        self
    }
}

/// What kind of act the utterance asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    /// Click, open, select, go to, tap, switch to: aimed at something visible or named.
    Click,
    /// Search or find.
    Search,
    /// Type or write.
    Type,
    /// Scroll or swipe.
    Scroll,
    /// Close or quit.
    Close,
    /// Minimise, maximise, move a window.
    Window,
    /// Play, pause, volume.
    Media,
    /// Reload, back, forward.
    Nav,
    /// Reply, send, like, delete and the like: acts the click route does not own.
    Other,
    /// No verb: a bare name ("Me Jet", "the history one").
    Bare,
}

/// "The second one", "the last link".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ordinal {
    /// 1-based position; `None` with `last`.
    pub n: Option<usize>,
    /// The last one.
    pub last: bool,
    /// What is counted ("link", "email"), when said.
    pub noun: Option<String>,
    /// The row it is counted in ("the first card in the second row"): 1-based, 0 for the last.
    pub row: Option<usize>,
}

/// An utterance cut into what the ranker needs.
#[derive(Debug, Clone, PartialEq)]
pub struct Utterance {
    /// The verb class of each clause that has one.
    pub verbs: Vec<Verb>,
    /// Name phrases: every span of 1 to 5 name words, with the index of its first word.
    pub spans: Vec<(String, usize)>,
    /// The name words, in order.
    pub words: Vec<String>,
    /// An ordinal, if said.
    pub ordinal: Option<Ordinal>,
    /// Name words that are not nouns or pointing words (what a span has to explain).
    pub core_words: usize,
    /// What kind of thing is named ("chat", "link", "email"), if said.
    pub noun: Option<String>,
    /// A word that moves the target to the OS or an app ("system", "settings app", "in settings").
    pub os_scope: bool,
    /// "sound settings", "display preferences": a pane name followed by settings.
    pub pane_settings: bool,
    /// A word that pins the target to the screen in front ("in this tab", "on screen").
    pub screen_scope: bool,
    /// Two different actions in one utterance ("open a new tab and search X").
    pub compound: bool,
    /// The target is named but meant to open somewhere else ("the docs link in a new tab", "in the
    /// background"): the click carries a modifier, so a plain click on the element is not it.
    pub opens_elsewhere: bool,
    /// The target is named by its relation to something else ("the other network", "the same
    /// one", "the remaining option"): no label says that, so no label can match it by name.
    pub relational: bool,
    /// "any chat", "some random email", "whichever": any of them will do.
    pub indefinite: bool,
    /// Two actions, and the first one opens a new tab or window: what is on the screen now is gone
    /// before the second action runs ("open a new tab and search for X").
    pub context_shift: bool,
}

/// Names of settings panes on macOS and Windows (the OS components, not any app).
const PANES: &[&str] = &[
    "sound",
    "display",
    "displays",
    "bluetooth",
    "wifi",
    "network",
    "notification",
    "notifications",
    "battery",
    "keyboard",
    "trackpad",
    "mouse",
    "privacy",
    "security",
    "focus",
    "accessibility",
    "wallpaper",
    "general",
    "appearance",
    "storage",
    "printers",
    "sharing",
    "users",
    "language",
    "time",
    "date",
    "power",
    "lock",
];

impl Utterance {
    /// An explicit scope marker names the global place: the app, the Mac, a settings pane.
    pub fn scoped(&self) -> bool {
        self.os_scope || self.pane_settings
    }

    /// Whether the first verb is click-like (or there is a bare name).
    pub fn click_like(&self) -> bool {
        matches!(self.verbs.first(), Some(Verb::Click | Verb::Bare)) && !self.compound
    }
}

const FILLERS: &[&str] = &[
    "uh",
    "um",
    "umm",
    "uhh",
    "hmm",
    "okay",
    "ok",
    "so",
    "yeah",
    "yes",
    "no",
    "well",
    "anyways",
    "anyway",
    "alright",
    "all",
    "right",
    "now",
    "then",
    "please",
    "pls",
    "also",
    "just",
    "actually",
    "basically",
    "and",
    "could",
    "can",
    "would",
    "will",
    "you",
    "i",
    "want",
    "need",
    "like",
    "to",
    "kindly",
    "hey",
    "sorry",
    "mean",
    "meant",
    "said",
    "asked",
    "ask",
    "say",
    "wanted",
    "wish",
    "if",
    "let",
    "go",
    "ahead",
    "thank",
    "thanks",
    "again",
    "mm",
    "hm",
    "oh",
    "the",
    "that",
    "is",
    "it",
    "was",
    "this",
    "one",
    "more",
];

const CLICK: &[&str] = &[
    "click", "open", "select", "tap", "press", "hit", "choose", "pick", "go", "goto", "switch",
    "navigate", "visit", "jump", "head", "show", "bring", "take", "launch", "start", "activate",
    "check", "view",
];
const SEARCH: &[&str] = &["search", "find", "look", "google", "lookup"];
const TYPE: &[&str] = &["type", "write", "enter", "dictate", "input"];
const SCROLL: &[&str] = &["scroll", "swipe", "pan"];
const CLOSE: &[&str] = &["close", "quit", "exit", "kill", "dismiss"];
const WINDOW: &[&str] = &[
    "minimize", "minimise", "maximize", "maximise", "resize", "move", "snap", "hide",
];
const MEDIA: &[&str] = &["play", "pause", "mute", "unmute", "volume", "skip"];
const NAV: &[&str] = &["reload", "refresh", "back", "forward", "undo", "redo"];
const OTHER: &[&str] = &[
    "reply",
    "send",
    "delete",
    "remove",
    "archive",
    "mark",
    "drag",
    "copy",
    "paste",
    "share",
    "like",
    "follow",
    "subscribe",
    "save",
    "download",
    "upload",
    "rename",
    "attach",
    "call",
    "compose",
    "forward",
    "unfollow",
    "block",
    "report",
    "post",
    "tweet",
    "retweet",
    "answer",
    "accept",
    "decline",
    "install",
];

const STOP: &[&str] = &[
    "the",
    "a",
    "an",
    "on",
    "onto",
    "to",
    "at",
    "for",
    "my",
    "this",
    "that",
    "over",
    "in",
    "under",
    "up",
    "out",
    "into",
    "of",
    "with",
    "from",
    "by",
    "is",
    "are",
    "it",
    "its",
    "there",
    "here",
    "our",
    "your",
    "one",
    "ones",
    "option",
    "button",
    "link",
    "thing",
    "things",
    "tab",
    "page",
    "screen",
    "which",
    "what",
    "something",
    "some",
    "any",
];

/// A name phrase ends where one of these starts: the words after only point or explain.
const TAIL: &[&str] = &[
    "like", "which", "because", "thingy", "thing", "or", "so", "but", "where", "while", "since",
    "if", "yeah", "right", "i", "you", "that's", "it's", "there", "over",
];

const ORD: &[(&str, usize)] = &[
    ("first", 1),
    ("1st", 1),
    ("second", 2),
    ("2nd", 2),
    ("third", 3),
    ("3rd", 3),
    ("fourth", 4),
    ("4th", 4),
    ("fifth", 5),
    ("5th", 5),
    ("sixth", 6),
    ("6th", 6),
    ("seventh", 7),
    ("7th", 7),
    ("eighth", 8),
    ("8th", 8),
    ("ninth", 9),
    ("9th", 9),
    ("tenth", 10),
    ("10th", 10),
    ("top", 1),
    ("topmost", 1),
];

const NOUNS: &[&str] = &[
    "link",
    "links",
    "result",
    "results",
    "email",
    "emails",
    "mail",
    "message",
    "messages",
    "chat",
    "chats",
    "conversation",
    "thread",
    "tab",
    "tabs",
    "post",
    "posts",
    "video",
    "videos",
    "account",
    "accounts",
    "item",
    "items",
    "file",
    "files",
    "row",
    "option",
    "options",
    "button",
    "tweet",
    "contact",
    "image",
    "output",
    "outputs",
    "notification",
    "photo",
    "card",
    "cards",
    "tile",
    "tiles",
];

/// What is played, as a kind of thing.
const PLAYED: &[&str] = &[
    "video", "videos", "song", "songs", "track", "tracks", "episode", "episodes", "clip", "clips",
    "movie", "film", "short", "reel", "podcast", "album", "playlist", "one",
];

fn word_class(w: &str) -> Option<Verb> {
    let hit = |l: &[&str]| l.contains(&w);
    if hit(CLICK) {
        Some(Verb::Click)
    } else if hit(SEARCH) {
        Some(Verb::Search)
    } else if hit(TYPE) {
        Some(Verb::Type)
    } else if hit(SCROLL) {
        Some(Verb::Scroll)
    } else if hit(CLOSE) {
        Some(Verb::Close)
    } else if hit(WINDOW) {
        Some(Verb::Window)
    } else if hit(MEDIA) {
        Some(Verb::Media)
    } else if hit(NAV) {
        Some(Verb::Nav)
    } else if hit(OTHER) {
        Some(Verb::Other)
    } else {
        None
    }
}

fn tokens(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// "in the second row", "of the bottom row" after what is counted: 1-based, 0 for the last row.
fn row_said(rest: &[String]) -> Option<usize> {
    let at = rest.iter().position(|w| w == "row")?;
    let which = rest.get(at.checked_sub(1)?)?;
    let inside = rest[..at]
        .iter()
        .any(|w| matches!(w.as_str(), "in" | "of" | "on" | "from"));
    if !inside {
        return None;
    }
    if matches!(which.as_str(), "last" | "bottom" | "final") {
        return Some(0);
    }
    ORD.iter().find(|(w, _)| w == which).map(|(_, n)| *n)
}

/// The items of one row of a grid, left to right. Items count as one row when their middles are
/// closer than half a height.
fn row_of<'a>(items: &[(usize, &'a Element)], row: usize) -> Vec<(usize, &'a Element)> {
    let middle = |e: &Element| e.frame.map_or(0, |f| f.1 + f.3 / 2);
    let mut rows: Vec<Vec<(usize, &Element)>> = Vec::new();
    let mut by_y = items.to_vec();
    by_y.sort_by_key(|(_, e)| middle(e));
    for it in by_y {
        let half = it.1.frame.map_or(0, |f| f.3 / 2).max(1);
        match rows.last_mut() {
            Some(r) if (middle(r[0].1) - middle(it.1)).abs() < half => r.push(it),
            _ => rows.push(vec![it]),
        }
    }
    let at = if row == 0 { rows.len() } else { row };
    let mut found = at
        .checked_sub(1)
        .and_then(|i| rows.get(i).cloned())
        .unwrap_or_default();
    found.sort_by_key(|(_, e)| e.frame.map_or(0, |f| f.0));
    found
}

/// "Play the first video", "watch the third one", "listen to the second song": the numbered thing
/// is chosen from what is listed, as with "open". Returns where the words after the verb start.
/// "Play the first minute" and "play the first move" count inside one thing, not in a list.
fn plays_from_a_list(cl: &[String]) -> Option<usize> {
    let at = cl.iter().position(|w| !FILLERS.contains(&w.as_str()))?;
    let next = |i: usize| cl.get(i).map(String::as_str);
    let mut i = match (next(at)?, next(at + 1)) {
        ("play" | "watch", _) => at + 1,
        ("listen", Some("to")) | ("put", Some("on")) => at + 2,
        _ => return None,
    };
    let from = i;
    if next(i) == Some("me") {
        i += 1;
    }
    let numbered = matches!(next(i)?, "the" | "that" | "this")
        && ORD.iter().any(|(w, _)| next(i + 1) == Some(*w));
    let inside = matches!(
        next(i + 2),
        Some(
            "move"
                | "moves"
                | "minute"
                | "minutes"
                | "second"
                | "seconds"
                | "half"
                | "part"
                | "round"
                | "level"
                | "few"
        )
    );
    (numbered && !inside).then_some(from)
}

/// Cut `text` into verbs, name words, spans, ordinal and scope words.
pub fn parse_utterance(text: &str) -> Utterance {
    let lower = text.to_lowercase();
    let padded = format!(" {} ", tokens(&lower).join(" "));
    let os_scope = [
        " system ",
        " settings app ",
        " in settings ",
        " in the settings ",
        " preferences ",
        " control panel ",
        " in the dock ",
        " on the phone ",
        " on my phone ",
        " on my mac ",
        " on my computer ",
        " mac ",
        " mac's ",
        " macs ",
        " computer ",
        " my computer ",
        " laptop ",
        " app ",
        " application ",
    ]
    .iter()
    .any(|p| padded.contains(p));
    let tk = tokens(&lower);
    let pane_settings = tk.windows(2).any(|p| {
        matches!(p[1].as_str(), "settings" | "preferences" | "setting")
            && PANES.contains(&p[0].as_str())
    });
    let screen_scope = [
        " in this tab ",
        " on this tab ",
        " on this page ",
        " in this page ",
        " on the screen ",
        " on screen ",
        " in this window ",
        " on this screen ",
        " in the current tab ",
    ]
    .iter()
    .any(|p| padded.contains(p));

    // Clauses: sentence marks, then "and"/"then" before a verb.
    let mut clauses: Vec<Vec<String>> = Vec::new();
    for sent in lower.split(['.', '?', '!', ';', ',']) {
        let mut toks = tokens(sent);
        // "Like, can you click it": a filler, where "like the first post" is a wish.
        while let Some(i) = toks.windows(2).position(|p| {
            p[0] == "like"
                && matches!(
                    p[1].as_str(),
                    "can" | "could" | "would" | "will" | "please" | "you"
                )
        }) {
            toks.remove(i);
        }
        if toks.is_empty() {
            continue;
        }
        let mut cur: Vec<String> = Vec::new();
        for (i, t) in toks.iter().enumerate() {
            let starts_verb = |from: usize| {
                toks[from..]
                    .iter()
                    .find(|w| !FILLERS.contains(&w.as_str()) || word_class(w).is_some())
                    .is_some_and(|w| word_class(w).is_some())
            };
            if matches!(t.as_str(), "and" | "then" | "after")
                && !cur.is_empty()
                && starts_verb(i + 1)
            {
                clauses.push(std::mem::take(&mut cur));
                continue;
            }
            cur.push(t.clone());
        }
        if !cur.is_empty() {
            clauses.push(cur);
        }
    }

    // Only when it is all that is asked: "open YouTube and play the first video" stays two acts.
    let one_act = clauses
        .iter()
        .filter(|c| c.iter().any(|w| word_class(w).is_some()) || plays_from_a_list(c).is_some())
        .count()
        == 1;
    let mut verbs = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut ordinal = None;
    let mut name_clause_done = false;
    for cl in &clauses {
        let plays = plays_from_a_list(cl).filter(|_| one_act);
        // Ordinal anywhere in the clause.
        for (i, t) in cl.iter().enumerate() {
            // "At the top right", "the bottom bar": a place, not the first or the last of a list.
            let place = matches!(t.as_str(), "top" | "bottom")
                && cl.get(i + 1).is_some_and(|w| {
                    matches!(
                        w.as_str(),
                        "left" | "right" | "corner" | "bar" | "edge" | "side" | "half" | "part"
                    )
                });
            if place {
                continue;
            }
            let n = ORD.iter().find(|(w, _)| w == t).map(|(_, n)| *n);
            let last = matches!(t.as_str(), "last" | "bottom" | "final");
            if (n.is_some() || last) && ordinal.is_none() {
                let noun = cl[i + 1..]
                    .iter()
                    .take(2)
                    .find(|w| NOUNS.contains(&w.as_str()))
                    .cloned();
                let row = row_said(&cl[i + 1..]);
                ordinal = Some(Ordinal { n, last, noun, row });
            }
        }
        // The verb: the first verb word after the fillers.
        let vpos = cl
            .iter()
            .position(|w| word_class(w).is_some() && !(FILLERS.contains(&w.as_str()) && w != "go"));
        let first_content = cl
            .iter()
            .position(|w| !FILLERS.contains(&w.as_str()) || word_class(w).is_some());
        let (verb, rest_from) = match (vpos, first_content) {
            _ if plays.is_some() => (Verb::Click, plays.unwrap_or(0)),
            (Some(v), Some(f)) if v <= f + 1 => (word_class(&cl[v]).unwrap_or(Verb::Bare), v + 1),
            _ => (Verb::Bare, 0),
        };
        if verb != Verb::Bare || verbs.is_empty() {
            verbs.push(verb);
        } else if name_clause_done {
            // A bare second sentence ("the first one") only adds to the first clause.
        }
        if name_clause_done && verb == Verb::Bare {
            continue;
        }
        // Name words: after the verb (and the "me" of "show me"), stopping at the first pointing
        // word. Words after "for", "called", "named" are the name ("an option for history").
        let mut out: Vec<String> = Vec::new();
        let mut started = false;
        let mut seen_noun = false;
        let mut i = rest_from;
        // "show me notifications": me is the listener. "open me chat" names the chat "Me": when
        // nothing but a kind noun follows, the word is the name.
        if verb != Verb::Bare
            && cl.get(i).is_some_and(|w| matches!(w.as_str(), "me" | "us"))
            && cl[i + 1..].iter().any(|w| {
                !NOUNS.contains(&w.as_str())
                    && !STOP.contains(&w.as_str())
                    && !FILLERS.contains(&w.as_str())
            })
        {
            i += 1;
        }
        let mut labelled = false;
        if let Some(m) = cl.iter().rposition(|w| {
            matches!(
                w.as_str(),
                "for" | "called" | "named" | "labelled" | "titled"
            )
        }) {
            if m + 1 < cl.len() && m + 1 >= i {
                i = m + 1;
                labelled = true;
            }
        }
        while i < cl.len() {
            let w = cl[i].as_str();
            if TAIL.contains(&w) && (started || seen_noun) {
                break;
            }
            if !started && (STOP.contains(&w) || FILLERS.contains(&w) && w != "all") {
                seen_noun |= NOUNS.contains(&w) || w == "one";
                i += 1;
                continue;
            }
            if started
                && matches!(
                    w,
                    "on" | "at" | "in" | "under" | "inside" | "from" | "within" | "of"
                )
                && (cl
                    .get(i + 1)
                    .is_some_and(|n| matches!(n.as_str(), "the" | "my" | "this" | "that" | "a"))
                    // "the other network on known networks": a place after a noun is a place.
                    // ("of" is not a place: "the video of Speed reaching 1 million" names it.)
                    || (w != "of"
                        && (seen_noun
                            || labelled
                            || out.iter().any(|o| {
                                NOUNS.contains(&o.as_str())
                                    || matches!(
                                        o.as_str(),
                                        "other"
                                            | "another"
                                            | "next"
                                            | "previous"
                                            | "same"
                                            | "remaining"
                                    )
                            }))))
            {
                break;
            }
            if ORD.iter().any(|(o, _)| *o == w) || matches!(w, "last" | "bottom" | "final") {
                seen_noun = true;
                i += 1;
                continue;
            }
            // "The second song": what is counted, no name to look for.
            if plays.is_some() && !started && PLAYED.contains(&w) {
                seen_noun = true;
                i += 1;
                continue;
            }
            started = true;
            out.push(w.to_string());
            i += 1;
        }
        if !out.is_empty() {
            name_clause_done = true;
        }
        words.extend(out);
    }
    // "D C X" is DCX: runs of single letters join.
    let mut joined: Vec<String> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let single = |w: &String| w.chars().count() == 1 && w.chars().all(|c| c.is_alphabetic());
        if single(&words[i]) && i + 1 < words.len() && single(&words[i + 1]) {
            let mut j = i;
            let mut s = String::new();
            while j < words.len() && single(&words[j]) {
                s.push_str(&words[j]);
                j += 1;
            }
            joined.push(s);
            i = j;
        } else {
            joined.push(words[i].clone());
            i += 1;
        }
    }
    let mut words = joined;
    // "the first search result": the word before the noun only qualifies it.
    if ordinal.is_some() {
        if let Some(i) = words.iter().position(|w| NOUNS.contains(&w.as_str())) {
            if i > 0 {
                words.remove(i - 1);
            }
        }
    }
    let content = |w: &String| !NOUNS.contains(&w.as_str()) && !STOP.contains(&w.as_str());
    let core_words = words.iter().filter(|w| content(w)).count();
    let mut spans = Vec::new();
    for a in 0..words.len() {
        for n in 1..=5usize.min(words.len() - a) {
            let sp = &words[a..a + n];
            let edge = |w: &String| STOP.contains(&w.as_str());
            if edge(&sp[0]) || edge(&sp[n - 1]) {
                continue;
            }
            // A bare noun ("chat", "email") says what kind, not which one.
            if n == 1 && words.len() > 1 && NOUNS.contains(&sp[0].as_str()) {
                continue;
            }
            spans.push((sp.join(" "), a));
        }
    }
    let opens_elsewhere = [
        " in a new tab ",
        " in new tab ",
        " in another tab ",
        " in a new window ",
        " in a private window ",
        " in an incognito window ",
        " in the background ",
        " in a background tab ",
    ]
    .iter()
    .any(|p| padded.contains(p));
    let relational = tk.iter().any(|w| {
        matches!(
            w.as_str(),
            "other" | "another" | "remaining" | "opposite" | "different"
        )
    });
    let indefinite = tk.iter().any(|w| {
        matches!(
            w.as_str(),
            "any" | "some" | "random" | "whichever" | "whatever" | "either"
        )
    });
    let context_shift = clauses.len() > 1
        && clauses.first().is_some_and(|c| {
            c.windows(2).any(|p| {
                matches!(p[0].as_str(), "new" | "another" | "fresh")
                    && matches!(p[1].as_str(), "tab" | "tabs" | "window" | "windows")
            })
        });
    let first = verbs.first().copied();
    let compound = {
        let mut kinds = verbs.clone();
        kinds.retain(|v| *v != Verb::Bare);
        kinds.dedup();
        kinds.len() >= 2
    };
    let _ = first;
    let noun = clauses
        .iter()
        .flatten()
        .find(|w| NOUNS.contains(&w.as_str()))
        .cloned();
    Utterance {
        verbs,
        spans,
        words,
        ordinal,
        noun,
        pane_settings,
        core_words,
        os_scope,
        screen_scope,
        compound,
        opens_elsewhere,
        relational,
        indefinite,
        context_shift,
    }
}

/// One scored element.
#[derive(Debug, Clone, PartialEq)]
pub struct Cand {
    /// Index into the element list given.
    pub index: usize,
    /// The element's executor ref.
    pub r#ref: String,
    /// Its label (the lead of an aggregated row).
    pub label: String,
    /// Its role.
    pub role: String,
    /// The best name match, 0 to 100.
    pub name: u32,
    /// Total points.
    pub score: f64,
    /// The span that matched.
    pub span: String,
    /// Another element has the same label and role.
    pub dup: bool,
    /// Share of the label (letters) the matching span covers, 0 to 1.
    pub cover: f64,
    /// Why it ranks where it does, for the prompt.
    pub reason: String,
}

/// What the ranker advises.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// One clear match: act on it.
    Act(Cand),
    /// Several close matches: ask, listing these (at most three).
    Ask(Vec<Cand>),
    /// Nothing clear: leave it to the next stage.
    Pass,
}

const CLICKABLE: &[&str] = &[
    "Button",
    "Link",
    "MenuItem",
    "MenuButton",
    "PopUpButton",
    "CheckBox",
    "RadioButton",
    "Switch",
    "Row",
    "Cell",
    "Tab",
    "TabItem",
    "ListItem",
    "SearchField",
    "TextField",
    "DisclosureTriangle",
    "Image",
];

fn clickable(role: &str) -> bool {
    CLICKABLE.contains(&role)
}

fn norm(s: &str) -> String {
    tokens(s).join("")
}

/// Rank the labelled elements of the front window for this utterance, best first. `named` are
/// labels the conversation mentioned or acted on in the last turns.
pub fn rank_elements(u: &Utterance, els: &[Element], named: &[String], w: &Weights) -> Vec<Cand> {
    if u.spans.is_empty() {
        return Vec::new();
    }
    let min_start = u.spans.iter().map(|(_, a)| *a).min().unwrap_or(0);
    let kind_roles = u
        .noun
        .as_deref()
        .filter(|_| u.words.len() > 1 || u.ordinal.is_some())
        .map(|n| noun_roles(Some(n)));
    let mut out: Vec<Cand> = Vec::new();
    for (index, e) in els.iter().enumerate() {
        if kind_roles.is_some_and(|r| !r.contains(&e.role.as_str())) {
            continue;
        }
        if e.label.trim().is_empty()
            || e.role == "Window"
            || e.role == "StaticText" && e.label.len() > 60
        {
            continue;
        }
        let forms = [e.label.as_str(), e.lead()];
        let mut best: Option<(u32, f64, &str)> = None;
        for (sp, from) in &u.spans {
            let words_in = sp.split(' ').count();
            let s = forms.iter().map(|f| name_score(sp, f)).max().unwrap_or(0);
            if s < 40 {
                continue;
            }
            let explained = sp
                .split(' ')
                .filter(|x| !NOUNS.contains(x) && !STOP.contains(x))
                .count();
            let left_out = u.core_words.saturating_sub(explained);
            let mut pts =
                s as f64 + w.span_len * (words_in as f64 - 1.0) - w.uncovered * left_out as f64;
            if *from == min_start {
                pts += w.first_span;
            }
            if best.is_none_or(|(_, p, _)| pts > p) {
                best = Some((s, pts, sp.as_str()));
            }
        }
        let Some((name, mut pts, span)) = best else {
            continue;
        };
        let cover = (norm(span).chars().count() as f64
            / norm(e.lead())
                .chars()
                .count()
                .max(norm(span).chars().count())
                .max(1) as f64)
            .min(1.0);
        let fits = clickable(&e.role);
        if name >= 70 {
            pts += if fits { w.role_fit } else { -w.role_miss };
            if named.iter().any(|n| name_score(n, e.lead()) >= 90) {
                pts += w.conversation;
            }
        }
        let mut reason = if name >= 100 {
            "exact label".to_string()
        } else {
            "close name".to_string()
        };
        if name >= 70 && named.iter().any(|n| name_score(n, e.lead()) >= 90) {
            reason = "named in the conversation".into();
        }
        out.push(Cand {
            index,
            r#ref: e.r#ref.clone(),
            label: e.lead().to_string(),
            role: e.role.clone(),
            name,
            score: pts,
            span: span.to_string(),
            dup: false,
            cover,
            reason,
        });
    }
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.index.cmp(&b.index)));
    for i in 0..out.len() {
        let key = (norm(&out[i].label), out[i].role.clone());
        let d = out
            .iter()
            .enumerate()
            .any(|(j, o)| j != i && (norm(&o.label), o.role.clone()) == key);
        out[i].dup = d;
    }
    out
}

/// Decide on a ranking made by [`rank_elements`].
pub fn decide(list: &[Cand], w: &Weights) -> Verdict {
    let Some(top) = list.first() else {
        return Verdict::Pass;
    };
    if f64::from(top.name) < w.ask_floor {
        return Verdict::Pass;
    }
    // The runner-up is the best candidate with another label; a repeated label is a duplicate.
    let key = norm(&top.label);
    let rival = list.iter().skip(1).find(|c| norm(&c.label) != key);
    let lead = rival.map_or(f64::INFINITY, |r| top.score - r.score);
    if top.dup {
        let same: Vec<Cand> = list
            .iter()
            .filter(|c| norm(&c.label) == key && c.role == top.role)
            .take(3)
            .cloned()
            .collect();
        return Verdict::Ask(same);
    }
    if (f64::from(top.name) >= w.act_floor && lead >= w.margin)
        || (f64::from(top.name) >= w.solo_floor && lead >= w.solo_margin)
        || (f64::from(top.name) >= w.solo_floor && top.cover >= 0.7 && lead >= w.margin)
    {
        let mut c = top.clone();
        if rival.is_none() {
            c.reason = format!("{}, the only match", c.reason);
        }
        return Verdict::Act(c);
    }
    let close: Vec<Cand> = list
        .iter()
        .filter(|c| {
            f64::from(c.name) >= w.ask_floor && top.score - c.score < w.margin.max(w.solo_margin)
        })
        .take(3)
        .cloned()
        .collect();
    if close.len() >= 2 {
        Verdict::Ask(close)
    } else {
        Verdict::Pass
    }
}

fn noun_roles(noun: Option<&str>) -> &'static [&'static str] {
    match noun.unwrap_or("") {
        "link" | "links" | "video" | "videos" | "post" | "posts" | "tweet" | "image" => &["Link"],
        // What a search or a list found is never a button or a tab.
        "result" | "results" | "item" | "items" | "entry" => &["Link", "Row", "Cell", "ListItem"],
        "email" | "emails" | "mail" | "message" | "messages" | "chat" | "chats"
        | "conversation" | "thread" | "file" | "files" | "row" | "contact" => {
            &["Row", "Cell", "ListItem"]
        }
        "tab" | "tabs" => &["Tab", "TabItem"],
        "button" => &["Button"],
        _ => &["Link", "Row", "Cell", "ListItem", "Button", "Tab"],
    }
}

/// The element of `named` (a label the conversation named) in the list, for "his chat" and "that
/// one" when the utterance names nothing itself. `noun` limits the roles.
pub fn named_element(u: &Utterance, els: &[Element], named: &[String]) -> Option<Cand> {
    // "the second one" picks among alike items, "any chat" picks none in particular, "the other
    // one" is a relation: none of them points back at what was just named.
    if u.ordinal.is_some() || u.relational || u.indefinite {
        return None;
    }
    if u.spans.iter().any(|(sp, _)| !NOUNS.contains(&sp.as_str())) {
        return None;
    }
    let roles = u.noun.as_deref().map(|n| noun_roles(Some(n)));
    for n in named.iter().rev() {
        let hit = els.iter().enumerate().find(|(_, e)| {
            !e.label.is_empty()
                && roles.is_none_or(|r| r.contains(&e.role.as_str()))
                && clickable(&e.role)
                && name_score(n, e.lead()) >= 95
        });
        if let Some((index, e)) = hit {
            return Some(Cand {
                index,
                r#ref: e.r#ref.clone(),
                label: e.lead().to_string(),
                role: e.role.clone(),
                name: 100,
                score: 100.0,
                span: n.clone(),
                dup: false,
                cover: 1.0,
                reason: "named in the conversation".into(),
            });
        }
    }
    None
}

/// "The first link", "the last email": the n-th item of the content of the window, in reading
/// order. The content is the set of three or more alike items with the most area: a vertical
/// stack (same column, different heights) or a grid (same size, two or more rows and columns, as
/// cards and video tiles are), so a strip of tabs, the toolbar or a sidebar is never it.
pub fn ordinal_pick(u: &Utterance, els: &[Element]) -> Option<Cand> {
    let o = u.ordinal.as_ref()?;
    // A name that matched nothing ("open chrome first") is not a request for the first item.
    if u.spans.iter().any(|(sp, _)| !NOUNS.contains(&sp.as_str())) {
        return None;
    }
    let noun = o.noun.as_deref().or(u.noun.as_deref());
    let roles = noun_roles(noun);
    let mut items: Vec<(usize, &Element)> = els
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            roles.contains(&e.role.as_str()) && e.frame.is_some() && !e.label.trim().is_empty()
        })
        .collect();
    if items.is_empty() {
        return None;
    }
    let tabs = matches!(noun, Some("tab" | "tabs"));
    let chosen: Vec<(usize, &Element)> = if tabs {
        items.sort_by_key(|(_, e)| e.frame.map_or(0, |f| f.0));
        items
    } else {
        // Items of one size laid out in rows and columns are one grid.
        let mut grids: Vec<Vec<(usize, &Element)>> = Vec::new();
        for it in &items {
            let (_, _, wd, ht) = it.1.frame.unwrap_or_default();
            let near = |a: i64, b: i64| (a - b).abs() * 10 <= a.max(b);
            match grids.iter_mut().find(|g| {
                let (_, _, gw, gh) = g[0].1.frame.unwrap_or_default();
                near(gw, wd) && near(gh, ht)
            }) {
                Some(g) => g.push(*it),
                None => grids.push(vec![*it]),
            }
        }
        grids.retain(|g| {
            let distinct = |f: fn((i64, i64, i64, i64)) -> i64| {
                let mut v: Vec<i64> = g.iter().filter_map(|(_, e)| e.frame.map(f)).collect();
                v.sort_unstable();
                v.dedup();
                v.len()
            };
            g.len() >= 3 && distinct(|f| f.0 / 24) >= 2 && distinct(|f| f.1 / 6) >= 2
        });
        // Group by column (left edge within 24 px, width within 25 percent).
        let mut stacks: Vec<Vec<(usize, &Element)>> = Vec::new();
        for it in items {
            let (x, _, wd, _) = it.1.frame.unwrap_or_default();
            if let Some(s) = stacks.iter_mut().find(|s| {
                let (sx, _, sw, _) = s[0].1.frame.unwrap_or_default();
                (sx - x).abs() <= 24 && (sw - wd).abs() as f64 <= 0.25 * sw.max(wd) as f64
            }) {
                s.push(it);
            } else {
                stacks.push(vec![it]);
            }
        }
        let area = |s: &Vec<(usize, &Element)>| -> i64 {
            let mut ys: Vec<i64> = s
                .iter()
                .map(|(_, e)| e.frame.map_or(0, |f| f.1 / 6))
                .collect();
            ys.sort_unstable();
            ys.dedup();
            if ys.len() < 3 {
                return 0;
            }
            s.iter()
                .map(|(_, e)| e.frame.map_or(0, |f| f.2 * f.3))
                .sum()
        };
        let whole = |g: &Vec<(usize, &Element)>| -> i64 {
            g.iter()
                .map(|(_, e)| e.frame.map_or(0, |f| f.2 * f.3))
                .sum()
        };
        let best = stacks
            .iter()
            .map(|s| (area(s), s))
            .chain(grids.iter().map(|g| (whole(g), g)))
            .max_by_key(|(a, s)| (*a, s.len()))
            .map(|(_, s)| s.clone())
            .unwrap_or_default();
        // Counted is what can be seen now: a sliver at the edge of a scrolled list is not.
        let mut best = best;
        let frames: Vec<_> = best
            .iter()
            .map(|(_, e)| e.frame.unwrap_or_default())
            .collect();
        let mut seen = nf_screen::seen::seen_well(&frames, els).into_iter();
        best.retain(|_| seen.next().unwrap_or(true));
        best.sort_by_key(|(_, e)| e.frame.map_or((0, 0), |f| (f.1, f.0)));
        match o.row {
            Some(r) => row_of(&best, r),
            None => best,
        }
    };
    let pick = if o.last {
        chosen.last()
    } else {
        chosen.get(o.n? - 1)
    }?;
    let e = pick.1;
    Some(Cand {
        index: pick.0,
        r#ref: e.r#ref.clone(),
        label: e.lead().to_string(),
        role: e.role.clone(),
        name: 0,
        score: 0.0,
        span: String::new(),
        dup: false,
        cover: 1.0,
        reason: format!(
            "{} of the content list",
            if o.last {
                "last".to_string()
            } else {
                format!("number {}", o.n.unwrap_or(0))
            }
        ),
    })
}

/// Ordinal among name matches: "click on rp bains, the first one" counts only the matches, in
/// reading order.
pub fn ordinal_among(u: &Utterance, list: &[Cand], els: &[Element], w: &Weights) -> Option<Cand> {
    let o = u.ordinal.as_ref()?;
    let top = list.first()?;
    let mut hits: Vec<&Cand> = list
        .iter()
        .filter(|c| {
            f64::from(c.name) >= w.ask_floor && top.score - c.score < w.margin.max(w.solo_margin)
        })
        .collect();
    if hits.len() < 2 {
        return None;
    }
    hits.sort_by_key(|c| els[c.index].frame.map_or((0, 0), |f| (f.1, f.0)));
    let pick = if o.last {
        hits.last()
    } else {
        hits.get(o.n? - 1)
    }?;
    let mut c = (*pick).clone();
    c.reason = format!(
        "{} of {} matches",
        if o.last {
            "last".into()
        } else {
            format!("number {}", o.n.unwrap_or(0))
        },
        hits.len()
    );
    Some(c)
}

/// One line of the `[focus]` section: what the ranker thinks the utterance points at.
pub fn focus_line(c: &Cand, id: Option<&str>) -> String {
    let who = id.map_or_else(|| c.r#ref.clone(), str::to_string);
    format!(
        "{who} \"{}\" ({}): {}",
        c.label,
        c.role.to_lowercase(),
        c.reason
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_screen::parse_tree;

    fn els(t: &str) -> Vec<Element> {
        parse_tree(t)
    }

    const X: &str = "e1 Window \"Home / X\" @0,38,1440,860\n e2 Link \"Home\" @110,120,200,32\n e3 Link \"Notifications\" @110,224,200,32\n e4 Link \"History\" @110,328,200,32\n e5 RadioButton \"Likes\" @800,100,80,32\n e6 Link \"@JuliusBrummack Julius Brummack\" @1050,400,330,32";

    #[test]
    fn exact_label_beats_pointing_words() {
        let u = parse_utterance("Uh could you please click on notifications like that?");
        assert!(u.click_like(), "{u:?}");
        let r = rank_elements(&u, &els(X), &[], &Weights::default());
        assert_eq!(r[0].label, "Notifications", "{r:?}");
        assert!(matches!(decide(&r, &Weights::default()), Verdict::Act(_)));
    }

    #[test]
    fn spelled_letters_and_spacing_find_the_name() {
        let t = "e1 Window \"w\" @0,0,1,1\n e2 Link \"Trade with DCX: zero fee\" @560,300,460,40\n e3 Button \"LeetCode\" @1280,100,90,32";
        let u = parse_utterance(
            "Uh could you please click on trade with D C X thingy on the right side.",
        );
        let r = rank_elements(&u, &els(t), &[], &Weights::default());
        assert_eq!(r[0].label, "Trade with DCX: zero fee", "{r:?}");
        let u = parse_utterance("select Me Jet");
        let t = "e1 Window \"w\" @0,0,1,1\n e2 Row \"Me | hi | 9:12\" @100,160,300,56\n e3 Row \"MeJet | see you | 8:40\" @100,220,300,56";
        let r = rank_elements(&u, &els(t), &[], &Weights::default());
        assert_eq!(r[0].label, "MeJet", "{r:?}");
    }

    #[test]
    fn two_actions_are_compound() {
        assert!(parse_utterance("open a new tab and search GitHub").compound);
        assert!(parse_utterance("Please open preview. Yeah, please scroll down.").compound);
        assert!(
            !parse_utterance(
                "Could you please click on Ryan Bains chat? Could you please open his chat?"
            )
            .compound
        );
        assert!(!parse_utterance("go to notifications").compound);
    }

    #[test]
    fn scope_words_move_the_target() {
        assert!(parse_utterance("open notifications in system settings").os_scope);
        assert!(parse_utterance("open the settings app").os_scope);
        assert!(!parse_utterance("go to notifications").os_scope);
        assert!(parse_utterance("click notifications in this tab").screen_scope);
    }

    #[test]
    fn ordinals_count_the_content_not_the_chrome() {
        let t = "e1 Window \"g\" @0,38,1440,860\n e2 Button \"New Tab\" @1197,51,28,24\n e3 Link \"All\" @180,170,40,28\n e4 Link \"Images\" @240,170,60,28\n e5 Link \"Videos\" @320,170,60,28\n e6 Link \"First hit\" @180,260,520,30\n e7 Link \"Second hit\" @180,380,520,30\n e8 Link \"Third hit\" @180,500,520,30";
        let e = els(t);
        let u = parse_utterance("select the first link which is provided in under all");
        let c = ordinal_pick(&u, &e).expect("pick");
        assert_eq!(c.label, "First hit");
        let u = parse_utterance("open the last result");
        assert_eq!(ordinal_pick(&u, &e).unwrap().label, "Third hit");
    }

    #[test]
    fn a_grid_of_cards_is_the_content_not_the_sidebar() {
        let mut t = String::from("e1 Window \"g\" @0,0,1440,900");
        for (i, y) in [110, 162, 214, 266, 318].iter().enumerate() {
            t.push_str(&format!("\n e{} Button \"Side {i}\" @20,{y},200,40", i + 2));
        }
        for i in 0..6 {
            let (x, y) = (280 + 320 * (i % 3), 120 + 180 * (i / 3));
            t.push_str(&format!(
                "\n e{} Button \"Card {}\" @{x},{y},280,150",
                i + 7,
                i + 1
            ));
        }
        let e = els(&t);
        for (said, want) in [
            ("tap the fourth card", "Card 4"),
            ("click the first one", "Card 1"),
            ("click the first card in the second row", "Card 4"),
            ("select the second card in the top row", "Card 2"),
            ("tap the last card in the bottom row", "Card 6"),
            ("tap the sixth card", "Card 6"),
        ] {
            let u = parse_utterance(said);
            assert_eq!(ordinal_pick(&u, &e).expect(said).label, want, "{said}");
        }
        // There is no third row: nothing is picked in its place.
        let u = parse_utterance("tap the first card in the third row");
        assert!(ordinal_pick(&u, &e).is_none());
    }

    #[test]
    fn a_corner_of_the_window_is_not_the_first_of_a_list() {
        for t in [
            "click the play button at the top right",
            "press the gear in the bottom left corner",
        ] {
            assert!(parse_utterance(t).ordinal.is_none(), "{t}");
        }
        assert!(parse_utterance("open the top result").ordinal.is_some());
        assert!(parse_utterance("open the bottom one").ordinal.is_some());
    }

    #[test]
    fn like_before_a_polite_frame_is_a_filler() {
        for t in [
            "Okay, like can you click the first one?",
            "like could you open the first result",
        ] {
            let u = parse_utterance(t);
            assert_eq!(u.verbs.last(), Some(&Verb::Click), "{t} {u:?}");
            assert!(u.click_like(), "{t}");
        }
        assert_eq!(
            parse_utterance("like the first post").verbs.first(),
            Some(&Verb::Bare)
        );
    }

    #[test]
    fn playing_the_nth_thing_chooses_it_from_the_list() {
        for (t, n) in [
            ("play the first video", 1),
            ("Okay, now play the second one.", 2),
            ("could you please watch the third video", 3),
            ("listen to the second song", 2),
            ("play me the first episode", 1),
        ] {
            let u = parse_utterance(t);
            assert!(u.click_like(), "{t} {u:?}");
            assert_eq!(u.ordinal.as_ref().and_then(|o| o.n), Some(n), "{t}");
            assert_eq!(u.core_words, 0, "{t} {u:?}");
        }
        for t in [
            "play the next song",
            "play some music",
            "play the last video",
            "play the first minute of it",
            "play the first move",
            "pause the first video",
        ] {
            assert_ne!(parse_utterance(t).verbs.first(), Some(&Verb::Click), "{t}");
        }
        // Two acts stay two acts.
        assert!(parse_utterance("search for cats and play the first video").compound);
        assert!(parse_utterance("open YouTube and play the first video").compound);
    }

    #[test]
    fn two_close_names_are_a_question() {
        let t = "e1 Window \"w\" @0,0,1,1\n e2 Link \"RP Bains @rpsingh\" @560,170,440,64\n e3 Link \"Dr RP Bains @dr_rpsingh1\" @560,250,440,64\n e4 Link \"RP Bains Raipur\" @560,330,440,64";
        let u = parse_utterance("click on RP Bains");
        let r = rank_elements(&u, &els(t), &[], &Weights::default());
        assert!(
            matches!(decide(&r, &Weights::default()), Verdict::Ask(v) if v.len() >= 2),
            "{r:?}"
        );
    }

    #[test]
    fn nothing_on_screen_passes() {
        let u = parse_utterance("open notifications");
        let r = rank_elements(
            &u,
            &els("e1 Window \"p\" @0,0,1,1\n e2 Button \"Zoom\" @1,1,1,1"),
            &[],
            &Weights::default(),
        );
        assert_eq!(decide(&r, &Weights::default()), Verdict::Pass);
    }

    #[test]
    fn a_pointing_clause_after_the_noun_is_not_a_name() {
        let u = parse_utterance("Select the first link which is provided in under all.");
        assert!(u.spans.is_empty(), "{u:?}");
        assert_eq!(u.noun.as_deref(), Some("link"));
        assert_eq!(u.ordinal.as_ref().and_then(|o| o.n), Some(1));
    }

    #[test]
    fn a_name_after_for_or_called_is_the_name() {
        let u = parse_utterance("Okay, in under X tab you can see there is an option for history. It's on the left. Click on that.");
        assert!(u.spans.iter().any(|(s, _)| s == "history"), "{u:?}");
        assert!(!u.spans.iter().any(|(s, _)| s == "x"), "{u:?}");
    }

    #[test]
    fn a_trailing_first_is_not_an_ordinal_pick() {
        let t = "e1 Window \"m\" @0,0,1,1\n e2 Row \"A | x\" @100,100,300,50\n e3 Row \"B | y\" @100,160,300,50\n e4 Row \"C | z\" @100,220,300,50";
        let e = els(t);
        let u = parse_utterance("Okay, open Chrome first.");
        assert!(ordinal_pick(&u, &e).is_none(), "{u:?}");
        let u = parse_utterance("open the first email");
        assert_eq!(ordinal_pick(&u, &e).unwrap().label, "A");
    }

    #[test]
    fn the_mac_and_the_app_and_a_pane_are_scope_words() {
        for t in [
            "open the trash on my mac",
            "open the Mac's trash",
            "open the Music app",
            "open sound settings",
            "open the notes app",
            "open the Mac's notifications",
        ] {
            assert!(parse_utterance(t).scoped(), "{t}");
        }
        for t in [
            "open trash",
            "open settings",
            "go to messages",
            "open history",
        ] {
            assert!(!parse_utterance(t).scoped(), "{t}");
        }
    }

    #[test]
    fn a_heard_name_finds_the_visible_name_and_the_surname_decides() {
        let t = "e1 Window \"w\" @0,0,1,1\n e2 Row \"Aaryan Bains | okay | 8:02\" @100,100,300,50\n e3 Row \"Aryan Morkar | ok | Mon\" @100,160,300,50\n e4 Row \"Arjun Bains | hi | Tue\" @100,220,300,50";
        let e = els(t);
        for said in [
            "click on Ryan Bains chat",
            "open R in Bains",
            "select ryan bains",
        ] {
            let u = parse_utterance(said);
            let r = rank_elements(&u, &e, &[], &Weights::default());
            match decide(&r, &Weights::default()) {
                Verdict::Act(c) => assert_eq!(c.label, "Aaryan Bains", "{said}"),
                v => panic!("{said}: {v:?} {r:?}"),
            }
        }
    }

    #[test]
    fn a_place_after_a_noun_is_not_the_name() {
        for said in [
            "select the other network on known networks",
            "click the second contact in the sidebar",
            "open the chat called Mum under favourites",
        ] {
            let u = parse_utterance(said);
            assert!(
                !u.words
                    .iter()
                    .any(|w| matches!(w.as_str(), "known" | "networks" | "sidebar" | "favourites")),
                "{said}: {:?}",
                u.words
            );
        }
        // A name that has "in" inside it is still found when nothing before it is a noun.
        let u = parse_utterance("click on Pizza in Pune");
        assert!(u.words.iter().any(|w| w == "pune"), "{:?}", u.words);
    }

    #[test]
    fn relations_indefinites_and_other_places_are_not_names() {
        for said in [
            "select the other network on known networks",
            "pick the other tab",
            "click on another profile",
            "choose the remaining option",
        ] {
            assert!(parse_utterance(said).relational, "{said}");
        }
        for said in ["open any chat", "click some random email", "pick whichever"] {
            assert!(parse_utterance(said).indefinite, "{said}");
        }
        for said in [
            "open the docs link in a new tab",
            "open the pricing page link in a new window",
            "open that in the background",
        ] {
            assert!(parse_utterance(said).opens_elsewhere, "{said}");
        }
        let u = parse_utterance("click on Aaryan Bains");
        assert!(!u.relational && !u.indefinite && !u.opens_elsewhere);
    }

    #[test]
    fn the_second_one_is_not_the_last_named_element() {
        let t = "e1 Window \"w\" @0,0,1,1\n e2 Button \"Varad\" @100,100,80,30\n e3 Button \"Guest\" @100,140,80,30";
        let e = els(t);
        let named = vec!["Varad".to_string()];
        for said in ["the second one", "pick the other one", "open any one"] {
            let u = parse_utterance(said);
            assert!(named_element(&u, &e, &named).is_none(), "{said}");
        }
        // "his chat" with no ordinal still points at the named one.
        let u = parse_utterance("click on that one");
        assert_eq!(named_element(&u, &e, &named).unwrap().label, "Varad");
    }

    #[test]
    fn a_new_tab_first_shifts_the_context_of_the_second_step() {
        for said in [
            "open a new tab and search for open router",
            "Could you please open another new tab and search GitHub?",
            "open a new window, then go to the settings page",
            "make a new tab and look up the weather",
        ] {
            let u = parse_utterance(said);
            assert!(u.context_shift, "{said}: {u:?}");
        }
        for said in [
            "open a new tab",
            "click on the search field and type hello",
            "search for open router and then open the first result",
            "click the new tab button",
        ] {
            assert!(!parse_utterance(said).context_shift, "{said}");
        }
    }
}
