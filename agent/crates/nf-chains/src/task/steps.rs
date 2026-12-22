//! What kind of step a piece of a request is, beyond its verb.
//!
//! A task step may carry content ("type this is my note"), refer back to an earlier step ("save
//! it", "close it", "select the first option"), read a value off the screen for a later step
//! ("collect its pricing") or use such a value ("write it on my notes"). The kind says which, so
//! the runner can pick the exact check and the ledger can pass values on. Pure text rules: no app,
//! site or phrase of one demo is named.

/// The kind of a step.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// Open an app or a site, as said.
    Open(String),
    /// Type this text (empty when the step names none).
    Type(String),
    /// Type a value collected earlier; the name says which ("" for the newest).
    TypeValue(String),
    /// Save the document in front.
    Save,
    /// Close what is in front, or the thing named ("" for "it").
    Close(String),
    /// Read this off the screen ("pricing", "address") and keep it.
    Read(String),
    /// Search for this.
    Search(String),
    /// Pick one of the options on screen ("the first option").
    Select(String),
    /// Send a message: the words after the verb ("Pranit hi").
    Message(String),
    /// Press send on the draft in the chat ("send it").
    Send,
    /// Play media.
    Play(String),
    /// Make a new document or note ("create a note"); the noun as said.
    NewDoc(String),
    /// Leave things as they are ("just keep it ready").
    Hold,
    /// Anything else: the planner decides, the generic check applies.
    Other,
}

impl Kind {
    /// Whether the step works on what the steps before it left on screen or in the ledger.
    pub fn needs_state(&self) -> bool {
        !matches!(self, Kind::Open(_) | Kind::Other)
            && !matches!(self, Kind::Close(t) if !t.is_empty())
    }

    /// Whether a second run could do harm (a duplicate message, text typed twice).
    pub fn once_only(&self) -> bool {
        matches!(self, Kind::Message(_) | Kind::Send)
    }
}

/// Words that start a piece but are not its verb.
const LEAD: &[&str] = &[
    "could",
    "you",
    "please",
    "can",
    "would",
    "will",
    "uh",
    "um",
    "umm",
    "also",
    "and",
    "then",
    "now",
    "okay",
    "ok",
    "just",
    "kindly",
    "hey",
    "so",
    "yo",
    "well",
    "i",
    "want",
    "to",
    "need",
    "wanna",
    "next",
    "after",
    "that",
    "afterwards",
    "phir",
    "fir",
    "uske",
    "baad",
    "first",
    "finally",
    "lastly",
    "us",
    "pe",
    "ab",
];

/// Lowercase word without the punctuation around it.
pub fn clean(w: &str) -> String {
    w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '&'))
        .to_lowercase()
}

/// The words of a step after its lead words, as written (case kept, punctuation kept).
fn body(text: &str) -> Vec<&str> {
    let ws: Vec<&str> = text.split_whitespace().collect();
    let mut i = 0;
    while i < ws.len() {
        let c = clean(ws[i]);
        let verbish = VERBS.contains(&c.as_str());
        if c.is_empty() || (LEAD.contains(&c.as_str()) && !(verbish && i + 1 < ws.len())) {
            i += 1;
        } else if LEAD.contains(&c.as_str()) && verbish {
            // "that" or "to" before a real verb is a lead word; a verb-looking lead word with
            // more words after it is only a lead when the next word is a verb too.
            let next = clean(ws.get(i + 1).copied().unwrap_or(""));
            if VERBS.contains(&next.as_str()) {
                i += 1;
            } else {
                break;
            }
        } else {
            break;
        }
    }
    ws[i..].to_vec()
}

/// Every verb [`classify`] knows.
const VERBS: &[&str] = &[
    "open", "launch", "start", "go", "switch", "bring", "visit", "head", "type", "write", "enter",
    "put", "paste", "dictate", "save", "close", "quit", "exit", "shut", "collect", "copy", "read",
    "grab", "extract", "fetch", "capture", "note", "search", "google", "look", "find", "lookup",
    "select", "choose", "pick", "click", "tap", "send", "text", "message", "tell", "dm", "ping",
    "play", "resume", "keep", "leave", "hold", "stay", "gather", "get", "create", "make", "new",
];

const PRONOUN: &[&str] = &["it", "that", "this", "them", "those", "these"];
const PREP: &[&str] = &["in", "on", "into", "to", "onto", "at", "inside"];
const ORDINALS: &[&str] = &[
    "first", "second", "third", "fourth", "fifth", "last", "top", "1st", "2nd", "3rd", "4th",
    "next", "previous", "one",
];
const OPTION_NOUNS: &[&str] = &[
    "option",
    "options",
    "result",
    "results",
    "one",
    "item",
    "suggestion",
    "suggestions",
    "link",
    "links",
    "video",
    "row",
    "entry",
    "match",
    "choice",
    "hit",
    "tweet",
    "post",
    "profile",
    "account",
    "person",
    "thing",
    "answer",
];
const VALUE_NOUNS: &[&str] = &[
    "pricing",
    "price",
    "prices",
    "cost",
    "costs",
    "address",
    "link",
    "url",
    "result",
    "results",
    "text",
    "details",
    "info",
    "information",
    "list",
    "data",
    "summary",
    "table",
    "title",
    "name",
    "number",
    "numbers",
    "rates",
    "plans",
    "plan",
    "output",
    "content",
    "contents",
    "stuff",
    "thing",
    "things",
    "answer",
    "tiers",
    "figures",
];
/// Singular nouns for what is in front, never an app's name when said with "the" or "that".
const GENERIC: &[&str] = &[
    "note", "file", "document", "doc", "window", "tab", "page", "draft", "text", "pane", "dialog",
    "popup", "thing", "one", "editor", "memo",
];
const COPULA: &[&str] = &[
    "is", "was", "are", "were", "will", "should", "can", "could", "has", "have", "does", "may",
    "might", "would", "means", "looks", "seems", "sounds", "must", "needs",
];
const DEST_NOUNS: &[&str] = &[
    "note", "notes", "notepad", "textedit", "document", "doc", "file", "editor", "field", "box",
    "window", "page", "pages", "word", "text", "memo", "sticky", "stickies", "app",
];

fn is_pronoun(w: &str) -> bool {
    PRONOUN.contains(&w)
}

/// Strip surrounding quotes and a trailing destination phrase from typed content.
fn clean_content(words: &[&str]) -> String {
    let mut ws: Vec<&str> = words.to_vec();
    // "the following", "this:", "that says"
    loop {
        let first = ws.first().map(|w| clean(w)).unwrap_or_default();
        let second = ws.get(1).map(|w| clean(w)).unwrap_or_default();
        if first == "the" && second == "following" {
            ws.drain(..2);
        } else if matches!(first.as_str(), "this" | "that")
            && ws.first().is_some_and(|w| w.ends_with(':'))
        {
            ws.remove(0);
        } else if first == "that" && matches!(second.as_str(), "says" | "said" | "reads") {
            ws.drain(..2);
        } else if matches!(first.as_str(), "this" | "that" | "these" | "those")
            && ws.len() > 1
            && !COPULA.contains(&second.as_str())
        {
            // "type this buy milk", "write that I am late": the demonstrative points at the
            // words that follow, it is not part of them. Before a copula it starts a sentence
            // ("this is my note") and stays.
            ws.remove(0);
        } else {
            break;
        }
    }
    // a trailing "in the notes", "into it", "on my notepad"
    for n in (1..=4).rev() {
        if ws.len() > n {
            let tail: Vec<String> = ws[ws.len() - n..].iter().map(|w| clean(w)).collect();
            let prep = clean(ws[ws.len() - n - 1]);
            let dest = tail.iter().all(|w| {
                matches!(
                    w.as_str(),
                    "my" | "the" | "a" | "new" | "this" | "that" | "app" | "or"
                ) || DEST_NOUNS.contains(&w.as_str())
                    || w == "it"
                    || w == "there"
            }) && tail
                .iter()
                .any(|w| DEST_NOUNS.contains(&w.as_str()) || w == "it" || w == "there");
            if dest && PREP.contains(&prep.as_str()) && ws.len() - n - 1 > 0 {
                ws.truncate(ws.len() - n - 1);
                break;
            }
        }
    }
    let s = ws.join(" ");
    // the speech engine's full stop or comma after the last word is not part of the text
    s.trim()
        .trim_end_matches(['.', ',', ';'])
        .trim_matches(|c| c == '"' || c == '\u{201c}' || c == '\u{201d}')
        .trim()
        .to_string()
}

/// The name a value step asks for: "the pricing", "its prices from this page" -> "pricing".
fn value_name(words: &[&str]) -> String {
    let ws: Vec<String> = words.iter().map(|w| clean(w)).collect();
    let mut out: Vec<String> = Vec::new();
    for w in ws {
        if out.is_empty()
            && matches!(
                w.as_str(),
                "the" | "its" | "their" | "this" | "that" | "those" | "all" | "of" | "a"
            )
        {
            continue;
        }
        if matches!(
            w.as_str(),
            "from" | "of" | "on" | "off" | "in" | "for" | "about" | "at" | "and" | "to" | "into"
        ) {
            break;
        }
        out.push(w);
    }
    out.join(" ")
}

/// Classify one step of a request.
pub fn classify(text: &str) -> Kind {
    // a full stop or comma the speech engine put after the last word is not part of the request
    let text = text.trim().trim_end_matches(['.', ',', ';']);
    let b = body(text);
    let Some(first) = b.first() else {
        return Kind::Other;
    };
    let verb = clean(first);
    let rest: Vec<&str> = b[1..].to_vec();
    let rc: Vec<String> = rest.iter().map(|w| clean(w)).collect();
    let rest_text = rest.join(" ");
    match verb.as_str() {
        "keep" | "leave" | "hold" | "stay" => {
            let blob = rc.join(" ");
            let ready = [
                "ready",
                "there",
                "open",
                "as it is",
                "as is",
                "like that",
                "on screen",
            ];
            if ready.iter().any(|r| blob.contains(r)) || rc.iter().all(|w| is_pronoun(w)) {
                Kind::Hold
            } else {
                Kind::Other
            }
        }
        "save" => {
            // "save it", "save the note as x": the document. "save the game" is something else.
            let first = rc.iter().find(|w| {
                !matches!(
                    w.as_str(),
                    "the" | "this" | "that" | "my" | "a" | "as" | "to" | "in"
                )
            });
            match first {
                None => Kind::Save,
                Some(w) if is_pronoun(w) || GENERIC.contains(&w.as_str()) => Kind::Save,
                Some(_)
                    if rc
                        .first()
                        .is_some_and(|w| matches!(w.as_str(), "as" | "to" | "in")) =>
                {
                    Kind::Save
                }
                Some(_) => Kind::Other,
            }
        }
        "close" | "quit" | "exit" | "shut" => {
            let t: Vec<&String> = rc
                .iter()
                .filter(|w| !matches!(w.as_str(), "the" | "this" | "that" | "my" | "down" | "a"))
                .collect();
            // "it", "that window", "the note": the document in front, not an app of that name
            if t.is_empty()
                || t.iter()
                    .all(|w| is_pronoun(w) || GENERIC.contains(&w.as_str()))
            {
                Kind::Close(String::new())
            } else {
                Kind::Close(rest_text)
            }
        }
        "open" | "launch" | "start" | "visit" | "go" | "switch" | "bring" | "head" => {
            // "go to", "switch to", "bring up", "head to"
            let mut r: Vec<&str> = rest.clone();
            while r.first().is_some_and(|w| {
                matches!(
                    clean(w).as_str(),
                    "to" | "up" | "over" | "the" | "my" | "back"
                )
            }) {
                r.remove(0);
            }
            if r.is_empty() {
                Kind::Other
            } else if verb == "start" && clean(r[0]).as_str() == "playing" {
                Kind::Play(r[1..].join(" "))
            } else {
                Kind::Open(r.join(" "))
            }
        }
        "type" | "write" | "enter" | "put" | "paste" | "dictate" => {
            let mut r: Vec<&str> = rest.clone();
            if r.first().is_some_and(|w| clean(w) == "down") {
                r.remove(0);
            }
            // "write it down in my notes": the "down" after the pronoun is not content
            if r.len() >= 2 && is_pronoun(&clean(r[0])) && clean(r[1]) == "down" {
                r.remove(1);
            }
            let rc: Vec<String> = r.iter().map(|w| clean(w)).collect();
            if r.is_empty() {
                return if verb == "paste" {
                    Kind::TypeValue(String::new())
                } else {
                    Kind::Type(String::new())
                };
            }
            // "put it on shuffle", "put this on mute": a mode, nothing is typed.
            const MODES: &[&str] = &[
                "shuffle",
                "random",
                "repeat",
                "loop",
                "mute",
                "silent",
                "vibrate",
                "hold",
                "speaker",
                "full",
                "fullscreen",
                "dark",
                "light",
                "airplane",
                "charge",
            ];
            if verb == "put"
                && is_pronoun(&rc[0])
                && rc.len() <= 4
                && rc
                    .get(1)
                    .is_some_and(|w| matches!(w.as_str(), "on" | "in" | "to" | "into"))
                && rc.get(2).is_some_and(|w| MODES.contains(&w.as_str()))
            {
                return Kind::Other;
            }
            let tail_is_dest = |from: usize| {
                rc[from..].is_empty()
                    || (PREP.contains(&rc[from].as_str())
                        && rc[from + 1..].iter().all(|w| {
                            matches!(
                                w.as_str(),
                                "my" | "the" | "a" | "new" | "or" | "this" | "that"
                            ) || DEST_NOUNS.contains(&w.as_str())
                                || w.chars().all(char::is_alphanumeric)
                        }))
            };
            if rc
                .iter()
                .all(|w| is_pronoun(w) || matches!(w.as_str(), "down" | "there"))
            {
                return Kind::TypeValue(String::new());
            }
            if is_pronoun(&rc[0])
                && (rc.len() == 1 || tail_is_dest(1))
                && !(rc[0] == "this" && rc.len() > 2 && !PREP.contains(&rc[1].as_str()))
            {
                return Kind::TypeValue(String::new());
            }
            if matches!(rc[0].as_str(), "the" | "its" | "their" | "those" | "all")
                && rc.len() >= 2
                && VALUE_NOUNS.contains(&rc[1].as_str())
                && (rc.len() == 2 || tail_is_dest(2))
            {
                return Kind::TypeValue(rc[1].clone());
            }
            if VALUE_NOUNS.contains(&rc[0].as_str())
                && rc.len() <= 3
                && (rc.len() == 1 || tail_is_dest(1))
                && verb == "paste"
            {
                return Kind::TypeValue(rc[0].clone());
            }
            Kind::Type(clean_content(&r))
        }
        "collect" | "copy" | "read" | "grab" | "extract" | "fetch" | "capture" | "gather"
        | "note" => {
            let w = value_name(&rest);
            let w = w.trim_start_matches("down ").to_string();
            Kind::Read(if w.is_empty() { "text".into() } else { w })
        }
        "get" => {
            let w = value_name(&rest);
            if !w.is_empty() && rc.iter().any(|x| VALUE_NOUNS.contains(&x.as_str())) {
                Kind::Read(w)
            } else {
                Kind::Other
            }
        }
        "search" | "google" | "look" | "find" | "lookup" => {
            let mut r: Vec<&str> = rest.clone();
            if verb == "look" {
                if r.first().is_some_and(|w| clean(w) == "up") {
                    r.remove(0);
                } else {
                    return Kind::Other;
                }
            }
            while r
                .first()
                .is_some_and(|w| matches!(clean(w).as_str(), "for" | "up" | "about" | "the"))
            {
                r.remove(0);
            }
            if r.is_empty() {
                Kind::Other
            } else if let Some(a) = nf_screen::search_ask(text) {
                if let Some(address) = nf_screen::spoken_address(&a.query) {
                    return Kind::Open(address);
                }
                let q = a.query.strip_prefix("the ").unwrap_or(&a.query);
                Kind::Search(super::bind::strip_place(q))
            } else {
                // the place at the end ("on twitter") says where, it is not searched for
                Kind::Search(super::bind::strip_place(&r.join(" ")))
            }
        }
        "select" | "choose" | "pick" | "click" | "tap" => {
            let has_ord = rc.iter().any(|w| ORDINALS.contains(&w.as_str()));
            let has_noun = rc.iter().any(|w| OPTION_NOUNS.contains(&w.as_str()));
            let picks = matches!(verb.as_str(), "select" | "choose" | "pick")
                && (has_noun || rc.iter().any(|w| is_pronoun(w)))
                && !rc.is_empty();
            if (has_ord && (has_noun || rc.len() <= 3)) || picks {
                Kind::Select(rest_text)
            } else {
                Kind::Other
            }
        }
        "send" | "text" | "message" | "tell" | "dm" | "ping" => {
            let content: Vec<&String> = rc
                .iter()
                .filter(|w| {
                    !matches!(
                        w.as_str(),
                        "the" | "a" | "message" | "my" | "now" | "please"
                    )
                })
                .collect();
            if verb == "send"
                && (content.is_empty()
                    || content
                        .iter()
                        .all(|w| is_pronoun(w) || matches!(w.as_str(), "off" | "out" | "away")))
            {
                Kind::Send
            } else if rc.is_empty()
                || (verb == "send"
                    && rc.iter().any(|w| {
                        matches!(
                            w.as_str(),
                            "email"
                                | "mail"
                                | "file"
                                | "photo"
                                | "picture"
                                | "image"
                                | "document"
                                | "money"
                        )
                    })
                    && !rc.iter().any(|w| w == "message"))
            {
                Kind::Other
            } else {
                Kind::Message(rest_text)
            }
        }
        "play" | "resume" => Kind::Play(rest_text),
        "create" | "make" | "new" => {
            let noun = rc.iter().find(|w| {
                matches!(
                    w.as_str(),
                    "note" | "document" | "doc" | "file" | "draft" | "memo"
                )
            });
            match noun {
                Some(n) => Kind::NewDoc(n.clone()),
                None => Kind::Other,
            }
        }
        _ => Kind::Other,
    }
}

/// A step that only opens an empty surface ("open a new tab", "make another window"), with the
/// app it names at the end if it names one ("in Edge"; empty otherwise). Such a surface holds
/// nothing to read before the next step, and no window or page carries its name.
pub fn opens_blank(text: &str) -> Option<String> {
    let text = text.trim().trim_end_matches(['.', ',', ';', '?', '!']);
    let b = body(text);
    let ws: Vec<String> = b.iter().map(|w| clean(w)).collect();
    if !matches!(
        ws.first()?.as_str(),
        "open" | "make" | "create" | "new" | "start" | "launch" | "bring" | "get"
    ) {
        return None;
    }
    let end = ws
        .iter()
        .position(|w| matches!(w.as_str(), "tab" | "window"))?;
    let head = &ws[..=end];
    let fresh = head
        .iter()
        .any(|w| matches!(w.as_str(), "new" | "another" | "more" | "blank" | "fresh"));
    let plain = head.iter().skip(1).all(|w| {
        matches!(
            w.as_str(),
            "up" | "me"
                | "more"
                | "a"
                | "an"
                | "one"
                | "new"
                | "another"
                | "blank"
                | "empty"
                | "fresh"
                | "private"
                | "incognito"
                | "browser"
                | "tab"
                | "window"
        )
    });
    if !fresh || !plain {
        return None;
    }
    let tail = &b[end + 1..];
    match tail.first().map(|w| clean(w)) {
        None => Some(String::new()),
        Some(p) if matches!(p.as_str(), "in" | "on") && tail.len() > 1 => Some(tail[1..].join(" ")),
        _ => None,
    }
}

/// What a save step names: the file name ("as nf-test") and the folder ("in Documents"), as said.
pub fn save_target(text: &str) -> (Option<String>, Option<String>) {
    let ws: Vec<&str> = text
        .trim()
        .trim_end_matches(['.', ',', ';'])
        .split_whitespace()
        .collect();
    let lc: Vec<String> = ws.iter().map(|w| clean(w)).collect();
    let mut name: Option<String> = None;
    let mut folder: Option<String> = None;
    let mut i = 0;
    while i < ws.len() {
        let w = lc[i].as_str();
        if w == "as" || w == "named" || w == "called" {
            let mut j = i + 1;
            let mut parts: Vec<&str> = Vec::new();
            while j < ws.len() && !matches!(lc[j].as_str(), "in" | "into" | "to" | "inside" | "on")
            {
                parts.push(ws[j]);
                j += 1;
            }
            if !parts.is_empty() {
                name = Some(parts.join(" "));
            }
            i = j;
            continue;
        }
        if matches!(w, "in" | "into" | "inside") || (w == "to" && i > 0 && lc[i - 1] != "as") {
            let parts: Vec<&str> = ws[i + 1..]
                .iter()
                .copied()
                .filter(|x| !matches!(clean(x).as_str(), "the" | "my" | "folder" | "directory"))
                .collect();
            if !parts.is_empty() && name.is_some() || (!parts.is_empty() && i > 0) {
                folder = Some(parts.join(" "));
                break;
            }
        }
        i += 1;
    }
    (name, folder)
}

/// The destination app a content step names at its end ("... on my notepad or notes"), as said.
pub fn dest_phrase(text: &str) -> Option<String> {
    let ws: Vec<String> = text.split_whitespace().map(clean).collect();
    for i in (0..ws.len()).rev() {
        if matches!(ws[i].as_str(), "in" | "on" | "into" | "onto") {
            let tail = ws[i + 1..].join(" ");
            if tail.contains("note")
                || tail.contains("textedit")
                || tail.contains("editor")
                || tail.contains("doc")
            {
                return Some(tail);
            }
        }
    }
    None
}

/// The ordinal a "select" step asks for, 1-based; `None` for "the last one" or no ordinal.
pub fn ordinal(text: &str) -> Option<usize> {
    for w in text.split_whitespace().map(clean) {
        let n = match w.as_str() {
            "first" | "1st" | "top" | "1" => 1,
            "second" | "2nd" | "2" => 2,
            "third" | "3rd" | "3" => 3,
            "fourth" | "4th" | "4" => 4,
            "fifth" | "5th" | "5" => 5,
            _ => continue,
        };
        return Some(n);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_steps_carry_their_text() {
        assert_eq!(
            classify("type hello world"),
            Kind::Type("hello world".into())
        );
        assert_eq!(
            classify("could you please write the meeting is at five in the notes"),
            Kind::Type("the meeting is at five".into())
        );
        assert_eq!(
            classify("type this is my first note"),
            Kind::Type("this is my first note".into())
        );
        assert_eq!(classify("type \"buy milk\""), Kind::Type("buy milk".into()));
        assert_eq!(
            classify("enter the following: call mom"),
            Kind::Type("call mom".into())
        );
        assert_eq!(
            classify("type hello there."),
            Kind::Type("hello there".into())
        );
        // content that looks like a destination stays content
        assert_eq!(
            classify("write meet me in the park"),
            Kind::Type("meet me in the park".into())
        );
    }

    #[test]
    fn a_pointing_word_before_the_text_is_not_the_text() {
        for (said, text) in [
            ("type this renew the library card", "renew the library card"),
            ("write that book train tickets", "book train tickets"),
            ("enter these milk eggs and bread", "milk eggs and bread"),
            ("put those call the dentist", "call the dentist"),
            ("please type this: pay the rent", "pay the rent"),
            ("write that I am late", "I am late"),
            ("dictate that says hello team", "hello team"),
        ] {
            assert_eq!(classify(said), Kind::Type(text.into()), "{said}");
        }
        // before a copula it starts the sentence and stays
        assert_eq!(
            classify("type this is my plan"),
            Kind::Type("this is my plan".into())
        );
        assert_eq!(
            classify("write that is fine"),
            Kind::Type("that is fine".into())
        );
        // alone it points at a collected value
        assert_eq!(classify("write that"), Kind::TypeValue(String::new()));
    }

    #[test]
    fn text_holding_the_product_name_is_typed_whole() {
        // the tail that matches the wake word or assistant name is part of the text
        for (said, text) in [
            ("type hello from nightfoll", "hello from nightfoll"),
            ("write nightfoll demo at five", "nightfoll demo at five"),
            (
                "please enter note to the nightfoll team.",
                "note to the nightfoll team",
            ),
            ("type this hello from nightfoll", "hello from nightfoll"),
            ("type hey siri what is up", "hey siri what is up"),
        ] {
            assert_eq!(classify(said), Kind::Type(text.into()), "{said}");
        }
    }

    #[test]
    fn a_step_that_uses_a_collected_value_says_so() {
        assert_eq!(
            classify("write it on my notepad or notes"),
            Kind::TypeValue(String::new())
        );
        assert_eq!(
            classify("paste that in the document"),
            Kind::TypeValue(String::new())
        );
        assert_eq!(
            classify("write the pricing in notes"),
            Kind::TypeValue("pricing".into())
        );
        assert_eq!(
            classify("type it into the note"),
            Kind::TypeValue(String::new())
        );
        assert_eq!(classify("paste it"), Kind::TypeValue(String::new()));
        assert_eq!(
            classify("write it down in my notes"),
            Kind::TypeValue(String::new())
        );
        assert_eq!(
            classify("write down the pricing in notes"),
            Kind::TypeValue("pricing".into())
        );
    }

    #[test]
    fn steps_that_refer_back_are_found() {
        assert_eq!(classify("save it"), Kind::Save);
        assert_eq!(classify("then save the note"), Kind::Save);
        assert_eq!(classify("close it"), Kind::Close(String::new()));
        assert_eq!(classify("close that window"), Kind::Close(String::new()));
        assert_eq!(classify("close Notes"), Kind::Close("Notes".into()));
        assert_eq!(
            classify("select the first option"),
            Kind::Select("the first option".into())
        );
        assert_eq!(
            classify("pick the second result"),
            Kind::Select("the second result".into())
        );
        assert_eq!(classify("and just keep it ready"), Kind::Hold);
        assert_eq!(classify("leave it open"), Kind::Hold);
        assert_eq!(classify("send it"), Kind::Send);
        assert_eq!(classify("save the note as ideas"), Kind::Save);
        assert_eq!(classify("save the game"), Kind::Other);
    }

    #[test]
    fn read_steps_name_what_they_collect() {
        assert_eq!(
            classify("collect its pricing"),
            Kind::Read("pricing".into())
        );
        assert_eq!(classify("copy the address"), Kind::Read("address".into()));
        assert_eq!(
            classify("grab all the prices from this page"),
            Kind::Read("prices".into())
        );
        assert_eq!(
            classify("read the title of the page"),
            Kind::Read("title".into())
        );
        assert_eq!(classify("get the price"), Kind::Read("price".into()));
        assert_eq!(classify("get me a coffee"), Kind::Other);
    }

    #[test]
    fn opens_searches_messages_and_plays() {
        assert_eq!(classify("open Notepad"), Kind::Open("Notepad".into()));
        assert_eq!(classify("go to twitter"), Kind::Open("twitter".into()));
        assert_eq!(
            classify("switch to the Comet browser"),
            Kind::Open("Comet browser".into())
        );
        assert_eq!(
            classify("search open router"),
            Kind::Search("open router".into())
        );
        assert_eq!(
            classify("search cats on youtube"),
            Kind::Search("cats".into())
        );
        assert_eq!(
            classify("look up the weather in pune"),
            Kind::Search("weather in pune".into())
        );
        assert_eq!(
            classify("send Pranit hi"),
            Kind::Message("Pranit hi".into())
        );
        assert_eq!(
            classify("text Aaryan Bains that I am late"),
            Kind::Message("Aaryan Bains that I am late".into())
        );
        assert_eq!(classify("play the video"), Kind::Play("the video".into()));
        assert_eq!(classify("scroll down"), Kind::Other);
        assert_eq!(classify("click on Ryan Bains"), Kind::Other);
    }

    #[test]
    fn a_save_step_names_its_file_and_folder() {
        assert_eq!(
            save_target("save it as nf-test in Documents"),
            (Some("nf-test".into()), Some("Documents".into()))
        );
        assert_eq!(
            save_target("save the note as ideas for monday into the Downloads folder."),
            (Some("ideas for monday".into()), Some("Downloads".into()))
        );
        assert_eq!(save_target("save it as plan"), (Some("plan".into()), None));
        assert_eq!(
            save_target("save it in my documents"),
            (None, Some("documents".into()))
        );
        assert_eq!(save_target("save it"), (None, None));
    }

    #[test]
    fn creating_a_document_is_its_own_step() {
        assert_eq!(classify("create a note"), Kind::NewDoc("note".into()));
        assert_eq!(
            classify("make a new document in Pages"),
            Kind::NewDoc("document".into())
        );
        assert_eq!(classify("new note"), Kind::NewDoc("note".into()));
        assert_eq!(classify("make me a sandwich"), Kind::Other);
        assert!(Kind::NewDoc("note".into()).needs_state());
    }

    #[test]
    fn ordinals_are_read() {
        assert_eq!(ordinal("the first option"), Some(1));
        assert_eq!(ordinal("pick the third result"), Some(3));
        assert_eq!(ordinal("that one"), None);
    }

    #[test]
    fn state_needs_follow_the_kind() {
        assert!(Kind::Save.needs_state());
        assert!(Kind::Close(String::new()).needs_state());
        assert!(!Kind::Close("Notes".into()).needs_state());
        assert!(!Kind::Open("x".into()).needs_state());
        assert!(Kind::Send.once_only());
    }
}
