//! Spoken requests for the generic app skills: type, send, reply, react, search, open a chat.
//!
//! The hard part is the word "send". It can be a command ("send hi to Vaibhav") or part of
//! what is to be typed ("type can you send me the notes"). The rule (design
//! `docs/design/compose-send.md`): the first verb of the request, after politeness, decides.
//! `send`, `text`, `message`, `tell`, `ping`, `dm`, `reply` and `write back` start a SEND frame;
//! `type`, `write`, `draft`, `put`, `enter` and `compose` start a TYPE frame that never sends.
//! Every later "send" is content. The content is always a contiguous span of what was said.

use crate::bubble::{parse_message_query, MessageQuery};
use crate::skills::{Scope, Skill, Who};
use crate::text::emoji_key;

/// When a word of the transcript was spoken (from the speech engine's token timestamps).
#[derive(Debug, Clone, PartialEq)]
pub struct WordTime {
    /// The word as the engine wrote it.
    pub word: String,
    /// Start in milliseconds.
    pub start_ms: u64,
    /// End in milliseconds.
    pub end_ms: u64,
}

/// A pause at least this long before "and send it" makes it a command.
pub const PAUSE_MS: u64 = 400;

/// Why the request was read the way it was. Never holds the content text.
#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    /// `send`, `type`, `send_draft`, `reply`, `react`, `search`, `open`.
    pub intent: &'static str,
    /// The frame verb as said ("send", "type", ...).
    pub verb: String,
    /// Byte range of the content in the transcript, when there is one.
    pub span: Option<(usize, usize)>,
    /// The rule that fired.
    pub why: &'static str,
    /// The request named the box to type into ("in the message box", "in the chat").
    pub box_named: bool,
}

/// What to do for a request.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// The skills, in order.
    pub steps: Vec<Skill>,
    /// How the request was read.
    pub decision: Decision,
}

struct Tok {
    /// Lower case, edge punctuation removed.
    w: String,
    start: usize,
    end: usize,
    cap: bool,
    colon: bool,
    comma: bool,
}

fn tokenize(text: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut i = 0;
    // Walk whole characters: a byte cast to char reads the second byte of a
    // no-break space (C2 A0) as whitespace and cuts the string inside it.
    while i < text.len() {
        let rest = &text[i..];
        i += rest.len() - rest.trim_start().len();
        let s = i;
        let rest = &text[i..];
        i += rest.find(char::is_whitespace).unwrap_or(rest.len());
        if s == i {
            break;
        }
        let raw = &text[s..i];
        let w = raw
            .trim_matches(|c: char| ",.?!;:()\"\u{201c}\u{201d}".contains(c))
            .to_lowercase();
        if w.is_empty() {
            // A lone punctuation mark belongs to the word before it.
            if let Some(last) = out.last_mut() {
                let l: &mut Tok = last;
                l.end = i;
                l.colon |= raw.contains(':');
                l.comma |= raw.contains(',');
            }
            continue;
        }
        out.push(Tok {
            w,
            start: s,
            end: i,
            cap: raw
                .trim_start_matches(['"', '(', '\u{201c}'])
                .chars()
                .next()
                .is_some_and(char::is_uppercase),
            colon: raw.ends_with(':'),
            comma: raw.ends_with(','),
        });
    }
    out
}

const FILLERS: &[&str] = &["uh", "um", "uhh", "umm", "erm", "hmm", "ah", "er"];
const POLITE: &[&str] = &[
    "hey",
    "ok",
    "okay",
    "so",
    "please",
    "could",
    "can",
    "would",
    "will",
    "you",
    "kindly",
    "just",
    "yo",
    "nightfoll",
    "actually",
    "well",
    "also",
    "or",
    "and",
    "then",
    "now",
    "oh",
    "but",
    "again",
];
const SEND_VERBS: &[&str] = &[
    "send", "text", "message", "msg", "tell", "ping", "dm", "whatsapp",
];
const TYPE_VERBS: &[&str] = &["type", "write", "draft", "put", "enter", "compose"];
const PRONOUNS: &[&str] = &["him", "her", "them"];

fn is_filler(t: &Tok) -> bool {
    FILLERS.contains(&t.w.as_str())
}

fn words(t: &[Tok]) -> Vec<&str> {
    t.iter().map(|x| x.w.as_str()).collect()
}

/// Verbatim text of tokens `a..b`, fillers dropped, one trailing full stop dropped.
fn span_text(text: &str, t: &[Tok], a: usize, b: usize) -> String {
    let parts: Vec<&str> = t[a..b]
        .iter()
        .filter(|x| !is_filler(x))
        .map(|x| &text[x.start..x.end])
        .collect();
    let s = parts.join(" ");
    s.trim_end_matches('.')
        .trim()
        .trim_matches(|c| c == ',' || c == ':')
        .trim()
        .to_string()
}

fn span_of(t: &[Tok], a: usize, b: usize) -> Option<(usize, usize)> {
    (a < b).then(|| (t[a].start, t[b - 1].end))
}

/// Whether `content` is a contiguous run of `transcript` after light normalisation (case,
/// punctuation, filler words). The planner's proposed text must pass this before it is typed.
pub fn is_verbatim_span(content: &str, transcript: &str) -> bool {
    fn norm(s: &str) -> Vec<String> {
        tokenize(s)
            .into_iter()
            .filter(|t| !is_filler(t))
            .map(|t| t.w)
            .collect()
    }
    let c = norm(content);
    let t = norm(transcript);
    !c.is_empty() && t.windows(c.len()).any(|w| w == c.as_slice())
}

/// Whether the word list `w` ends with `pat`. A pattern word may list alternatives with `|`.
fn ends_with(w: &[&str], pat: &[&str]) -> bool {
    w.len() >= pat.len()
        && w[w.len() - pat.len()..]
            .iter()
            .zip(pat)
            .all(|(a, p)| p.split('|').any(|alt| alt == *a))
}

const TAIL_SEND: &[&[&str]] = &[
    &["and", "then", "send", "it|that|this"],
    &["and", "then", "send"],
    &["and", "send", "it|that|this"],
    &["and", "send", "the", "message|text|reply"],
    &["and", "send", "message"],
    &["and", "send", "now"],
    &["and", "send"],
    &["then", "send", "it|that|this"],
    &["then", "send"],
    &["and", "hit|press", "send|enter"],
    &["and", "hit|press", "the", "send", "button"],
];

fn tail_send(w: &[&str]) -> Option<usize> {
    TAIL_SEND
        .iter()
        .filter(|p| ends_with(w, p))
        .map(|p| w.len() - p.len())
        .min()
}

const FRAME_TAILS: &[(&[&str], &str)] = &[
    (&["for", "me", "please"], "me"),
    (&["for", "me"], "me"),
    (&["for", "him|her|them"], "pronoun"),
    (
        &[
            "in|into",
            "the",
            "message|text|input|chat",
            "box|bar|field|window|area",
        ],
        "box",
    ),
    (&["in|into", "the|this", "chat|conversation|thread"], "box"),
    (&["in|into", "the", "search", "bar|box|field"], "search"),
    (&["in|into", "the", "message", "box"], "box"),
    (
        &[
            "just",
            "add|type|put|write",
            "it|that|this",
            "in|into",
            "there|here",
        ],
        "box",
    ),
    (&["just", "a", "add", "in", "there|here"], "box"),
    (&["just", "add", "in", "there|here"], "box"),
    (
        &[
            "add|type|put|write",
            "it|that|this",
            "in|into",
            "there|here",
        ],
        "box",
    ),
    (&["add|type|put", "in", "there|here"], "box"),
    (&["in", "there|here"], "box"),
    (&["here"], "box"),
    (&["there"], "box"),
    (&["please"], "box"),
];

/// "there what I'm saying like", "in there like": the words that point at the box and introduce
/// the dictation; the text starts after them.
const FRAME_HEADS: &[&[&str]] = &[
    &[
        "in|into",
        "there|here",
        "what",
        "i'm|i",
        "am|saying",
        "saying",
    ],
    &["there|here", "what", "i'm|i", "am|saying", "saying"],
    &["what", "i'm|i", "am|saying", "saying"],
    &["in|into", "there|here"],
    &["there|here"],
];

/// Skip the frame at the head of `lo..hi`, and a "like" that introduces the dictation after it.
fn skip_frame_head(t: &[Tok], mut lo: usize, hi: usize) -> usize {
    loop {
        let w = words(&t[lo..hi]);
        let Some(pat) = FRAME_HEADS
            .iter()
            .filter(|p| {
                w.len() > p.len()
                    && w[..p.len()]
                        .iter()
                        .zip(p.iter())
                        .all(|(a, p)| p.split('|').any(|alt| alt == *a))
            })
            .max_by_key(|p| p.len())
        else {
            break;
        };
        lo += pat.len();
        // "like" right after the frame introduces the text
        if hi - lo > 1 && t[lo].w == "like" {
            lo += 1;
        }
        while lo < hi && is_filler(&t[lo]) {
            lo += 1;
        }
    }
    lo
}

/// Strip frame words from the end of `lo..hi`. Returns the new `hi` and what was found.
fn strip_frame_tail(t: &[Tok], lo: usize, mut hi: usize) -> (usize, Option<&'static str>) {
    let mut found = None;
    loop {
        let w = words(&t[lo..hi]);
        let Some((pat, kind)) = FRAME_TAILS
            .iter()
            .filter(|(p, _)| w.len() > p.len() && ends_with(&w, p))
            .max_by_key(|(p, _)| p.len())
        else {
            return (hi, found);
        };
        hi -= pat.len();
        if found.is_none() || *kind == "search" {
            found = Some(*kind);
        }
    }
}

/// Parse a spoken request. `timing` is the speech engine's word timing when it has one.
pub fn plan_request(text: &str, timing: Option<&[WordTime]>) -> Option<Plan> {
    let all = tokenize(text);
    let mut v = 0;
    while v < all.len() && (POLITE.contains(&all[v].w.as_str()) || is_filler(&all[v])) {
        v += 1;
    }
    if all.len() >= v + 3 && all[v].w == "go" && all[v + 1].w == "ahead" && all[v + 2].w == "and" {
        v += 3;
    }
    if v >= all.len() {
        return None;
    }
    let timing = timing.filter(|tm| {
        tm.len() == all.len()
            && tm.iter().zip(&all).all(|(a, b)| {
                a.word
                    .to_lowercase()
                    .trim_matches(|c: char| ",.?!;:".contains(c))
                    == b.w
            })
    });
    let verb = all[v].w.clone();
    deictic_send(&all, v, &verb)
        .or_else(|| permission_send(&all))
        .or_else(|| parse_add(text, &all))
        .or_else(|| parse_react(text, &all, v))
        .or_else(|| parse_reply(text, &all, v, timing))
        .or_else(|| parse_search(text, &all, v))
        .or_else(|| parse_open(text, &all, v))
        .or_else(|| parse_compose(text, &all, v, timing))
        .or_else(|| polite_send(&all, &verb))
}

/// "How could you send this Messages?", "I mean c uh could you please send this Messages?": a
/// polite send word after chatter. The word before "send" must be a request word, so "do not
/// send it" and "should I send it" stay out.
fn polite_send(t: &[Tok], verb: &str) -> Option<Plan> {
    const BEFORE: &[&str] = &[
        "you", "please", "could", "can", "would", "will", "just", "and", "then", "also", "now",
        "uh", "um", "okay", "ok", "yes", "so", "hit", "press", "kindly", "message", "messages",
    ];
    (1..t.len())
        .rev()
        .filter(|&i| t[i].w == "send" && BEFORE.contains(&t[i - 1].w.as_str()))
        .find_map(|i| deictic_send(t, i, verb))
}

/// "send", "send it", "yes send that", "send to him only": send the draft that is there.
fn deictic_send(t: &[Tok], v: usize, verb: &str) -> Option<Plan> {
    let mut i = v;
    while i < t.len()
        && matches!(
            t[i].w.as_str(),
            "yes" | "yeah" | "yep" | "ok" | "okay" | "sure"
        )
    {
        i += 1;
    }
    if i >= t.len() || t[i].w != "send" {
        return None;
    }
    let rest = &t[i + 1..];
    let ok = rest.iter().all(|x| {
        matches!(
            x.w.as_str(),
            "it" | "that"
                | "this"
                | "the"
                | "message"
                | "messages"
                | "msg"
                | "msgs"
                | "text"
                | "texts"
                | "draft"
                | "one"
                | "chat"
                | "now"
                | "please"
                | "to"
                | "him"
                | "her"
                | "them"
                | "only"
                | "na"
                | "already"
                | "out"
        )
    });
    ok.then(|| Plan {
        steps: vec![Skill::Send { explicit: true }],
        decision: Decision {
            intent: "send_draft",
            verb: verb.to_string(),
            span: None,
            why: "deictic_send",
            box_named: false,
        },
    })
}

/// Words a spoken permission to send may hold besides the send word and the okay word.
const PERMISSION_WORDS: &[&str] = &[
    "i",
    "i'm",
    "im",
    "i'll",
    "i'd",
    "mean",
    "you",
    "your",
    "with",
    "it",
    "that",
    "this",
    "the",
    "message",
    "messages",
    "msg",
    "msgs",
    "text",
    "texts",
    "draft",
    "go",
    "on",
    "ahead",
    "please",
    "to",
    "him",
    "her",
    "them",
    "are",
    "am",
    "is",
    "can",
    "could",
    "would",
    "now",
    "just",
    "so",
    "then",
    "for",
    "me",
    "us",
    "chat",
    "we",
    "all",
    "right",
    "uh",
    "um",
    "yeah",
    "well",
    "of",
    "course",
    "that's",
    "thats",
    "okay",
    "ok",
    "fine",
    "yes",
    "yep",
    "sure",
    "allow",
    "allowed",
    "permission",
    "proceed",
    "give",
    "gave",
    "have",
    "my",
    "has",
    "been",
    "and",
    "or",
    "also",
    "a",
    "an",
    "already",
    "out",
    "away",
    "do",
    "done",
    "up",
];

/// "I'm okay with you sending the messages, please go on": permission to send the draft.
/// Only a short request made of these words, with a send word and an okay word, counts; any
/// other word (a name, a negation, a type verb) means it is not one.
fn permission_send(t: &[Tok]) -> Option<Plan> {
    if t.len() > 16 {
        return None;
    }
    let w: Vec<&str> = t.iter().map(|x| x.w.as_str()).collect();
    let sends = w
        .iter()
        .any(|x| matches!(*x, "send" | "sending" | "sent" | "sends"));
    let okay = w.iter().any(|x| {
        matches!(
            *x,
            "okay"
                | "ok"
                | "fine"
                | "allow"
                | "allowed"
                | "permission"
                | "proceed"
                | "yes"
                | "yep"
                | "sure"
        )
    }) || w
        .windows(2)
        .any(|p| p[0] == "go" && matches!(p[1], "on" | "ahead"));
    let clean = w.iter().all(|x| {
        PERMISSION_WORDS.contains(x) || matches!(*x, "send" | "sending" | "sent" | "sends")
    });
    (sends && okay && clean).then(|| Plan {
        steps: vec![Skill::Send { explicit: true }],
        decision: Decision {
            intent: "send_draft",
            verb: "send".to_string(),
            span: None,
            why: "permission_send",
            box_named: false,
        },
    })
}

fn looks_like_message_ref(w: &[&str]) -> bool {
    w.iter().any(|x| {
        matches!(
            *x,
            "message"
                | "messages"
                | "msg"
                | "text"
                | "reply"
                | "last"
                | "latest"
                | "that"
                | "this"
                | "one"
                | "his"
                | "her"
                | "their"
                | "my"
                | "from"
                | "about"
                | "previous"
        )
    })
}

fn parse_react(text: &str, t: &[Tok], v: usize) -> Option<Plan> {
    let verb = t[v].w.as_str();
    let react_verbs = matches!(verb, "react" | "respond");
    let giving = matches!(
        verb,
        "add" | "put" | "give" | "leave" | "drop" | "send" | "throw" | "show"
    );
    let liking = matches!(
        verb,
        "like" | "love" | "heart" | "thumbs" | "clap" | "laugh"
    );
    if !(react_verbs || giving || liking) {
        return None;
    }
    let start = if liking { v } else { v + 1 };
    let mut i = start;
    while i < t.len()
        && matches!(
            t[i].w.as_str(),
            "with" | "a" | "an" | "the" | "reaction" | "emoji" | "react" | "using"
        )
    {
        i += 1;
    }
    // Smallest run of words that names a reaction.
    let mut emoji: Option<(&'static str, usize)> = None;
    for n in 1..=3 {
        if i + n > t.len() {
            break;
        }
        let phrase: Vec<&str> = t[i..i + n].iter().map(|x| &text[x.start..x.end]).collect();
        if let Some(k) = emoji_key(&phrase.join(" ")) {
            emoji = Some((k, i + n));
            break;
        }
    }
    let (key, mut j) = emoji?;
    if j < t.len() && matches!(t[j].w.as_str(), "reaction" | "emoji") {
        j += 1;
    }
    if j < t.len() && matches!(t[j].w.as_str(), "to" | "on" | "at" | "for" | "onto") {
        j += 1;
    }
    let rest = words(&t[j..]);
    if !react_verbs && !looks_like_message_ref(&rest) {
        return None;
    }
    // "like this video": a like button on a page, not a reaction to a chat message.
    if liking
        && !rest.iter().any(|x| {
            matches!(
                *x,
                "message"
                    | "messages"
                    | "msg"
                    | "text"
                    | "reply"
                    | "last"
                    | "latest"
                    | "from"
                    | "about"
                    | "his"
                    | "her"
                    | "their"
                    | "previous"
            )
        })
    {
        return None;
    }
    let desc = rest.join(" ");
    Some(Plan {
        steps: vec![Skill::React {
            message: parse_message_query(&desc),
            emoji: key.to_string(),
        }],
        decision: Decision {
            intent: "react",
            verb: verb.to_string(),
            span: None,
            why: "react_frame",
            box_named: false,
        },
    })
}

fn is_pronoun_only(w: &[&str]) -> bool {
    !w.is_empty()
        && w.iter()
            .all(|x| PRONOUNS.contains(x) || *x == "the" || *x == "message")
}

fn parse_reply(text: &str, t: &[Tok], v: usize, timing: Option<&[WordTime]>) -> Option<Plan> {
    if !matches!(t[v].w.as_str(), "reply" | "respond" | "answer") {
        return None;
    }
    let mut lo = v + 1;
    let to_mode = lo < t.len() && t[lo].w == "to";
    if to_mode {
        lo += 1;
    }
    let mut hi = t.len();
    let (h2, send_tail_at) = trim_send_tail(t, lo, hi);
    hi = h2;
    let (h3, _) = strip_frame_tail(t, lo, hi);
    hi = h3;
    // The last splitter between the description and the text.
    let split = (lo..hi).rev().find(|&i| {
        matches!(t[i].w.as_str(), "saying" | "say" | "says" | "with" | "that") || t[i].colon
    });
    let verb = t[v].w.clone();
    let mk = |steps: Vec<Skill>, why: &'static str, span: Option<(usize, usize)>| Plan {
        steps,
        decision: Decision {
            intent: "reply",
            verb: verb.clone(),
            span,
            why,
            box_named: false,
        },
    };
    let _ = send_tail_at;
    if !to_mode {
        // "reply saying ok" / "reply ok": a plain reply in the open chat.
        let a = split.filter(|&s| s == lo).map_or(lo, |s| s + 1);
        let content = span_text(text, t, a, hi);
        if content.is_empty() {
            return None;
        }
        return Some(mk(
            vec![
                Skill::Compose {
                    text: content,
                    to: Who::Current,
                },
                Skill::Send { explicit: true },
            ],
            "reply_plain",
            span_of(t, a, hi),
        ));
    }
    let (desc_end, text_start) = match split {
        Some(s) => (s, Some(s + 1)),
        None => (hi, None),
    };
    let desc_words = words(&t[lo..desc_end]);
    let content = text_start.map(|a| span_text(text, t, a, hi));
    if is_pronoun_only(&desc_words) || desc_words.is_empty() {
        let c = content?;
        if c.is_empty() {
            return None;
        }
        return Some(mk(
            vec![
                Skill::Compose {
                    text: c,
                    to: Who::Current,
                },
                Skill::Send { explicit: true },
            ],
            "reply_to_person",
            span_of(t, text_start?, hi),
        ));
    }
    let message: MessageQuery = parse_message_query(&desc_words.join(" "));
    let mut steps = vec![Skill::ReplyTo {
        message,
        text: content.clone().filter(|c| !c.is_empty()),
    }];
    if content.as_deref().is_some_and(|c| !c.is_empty()) {
        steps.push(Skill::Send { explicit: true });
    }
    let _ = timing;
    Some(mk(
        steps,
        "reply_to_message",
        text_start.and_then(|a| span_of(t, a, hi)),
    ))
}

/// Cut a trailing "and send it" off `lo..hi`. Returns the new end and where the tail began.
fn trim_send_tail(t: &[Tok], lo: usize, hi: usize) -> (usize, Option<usize>) {
    let w = words(&t[lo..hi]);
    match tail_send(&w) {
        Some(k) if k > 0 => (lo + k, Some(lo + k)),
        _ => (hi, None),
    }
}

const SCOPE_WORDS: &[&str] = &[
    "here",
    "this",
    "app",
    "window",
    "page",
    "chat",
    "chats",
    "list",
    "conversation",
    "conversations",
    "the",
    "my",
    "current",
    "inbox",
    "mail",
    "messages",
    "notes",
    "files",
    "folder",
    "screen",
    "sidebar",
    "in",
    "on",
];

fn parse_search(text: &str, t: &[Tok], v: usize) -> Option<Plan> {
    let verb = t[v].w.as_str();
    if !matches!(verb, "search" | "find" | "look") {
        return None;
    }
    let mut lo = v + 1;
    if verb == "look" {
        if lo < t.len() && t[lo].w == "up" {
            lo += 1;
        } else {
            return None;
        }
    }
    let hi = t.len();
    let (hi, kind) = strip_frame_tail(t, lo, hi);
    let w = words(&t[lo..hi]);
    // "search <scope> for <query>"
    let for_at = w.iter().position(|x| *x == "for");
    let (query_range, scope_words): ((usize, usize), Vec<&str>) = match for_at {
        Some(0) => {
            // "search for X in <scope>" or "search for X"
            match (lo + 1..hi)
                .rev()
                .find(|&i| matches!(t[i].w.as_str(), "in" | "on" | "within" | "inside"))
            {
                Some(p) if p > lo + 1 => ((lo + 1, p), words(&t[p + 1..hi])),
                _ => ((lo + 1, hi), Vec::new()),
            }
        }
        Some(k) => ((lo + k + 1, hi), w[..k].to_vec()),
        None => match (lo..hi)
            .rev()
            .find(|&i| matches!(t[i].w.as_str(), "in" | "on" | "within" | "inside"))
        {
            Some(p) if p > lo => ((lo, p), words(&t[p + 1..hi])),
            _ => ((lo, hi), Vec::new()),
        },
    };
    let query = span_text(text, t, query_range.0, query_range.1);
    if query.is_empty() {
        return None;
    }
    let scope = if kind == Some("search") || kind == Some("box") || kind == Some("me") {
        Scope::Here
    } else if scope_words.is_empty() {
        return None;
    } else if scope_words.iter().all(|x| SCOPE_WORDS.contains(x)) {
        Scope::Here
    } else {
        Scope::App(
            scope_words
                .iter()
                .filter(|x| !matches!(**x, "the" | "my" | "app" | "in" | "on"))
                .copied()
                .collect::<Vec<_>>()
                .join(" "),
        )
    };
    Some(Plan {
        steps: vec![Skill::InAppSearch { query, scope }],
        decision: Decision {
            intent: "search",
            verb: verb.to_string(),
            span: span_of(t, query_range.0, query_range.1),
            why: "search_scope",
            box_named: true,
        },
    })
}

const CHAT_NOUNS: &[&str] = &[
    "chat",
    "conversation",
    "thread",
    "channel",
    "dm",
    "contact",
    "group",
    "chats",
];

fn parse_open(text: &str, t: &[Tok], v: usize) -> Option<Plan> {
    let verb = t[v].w.as_str();
    let mut lo = v + 1;
    if matches!(verb, "go" | "switch") {
        if lo < t.len() && t[lo].w == "to" {
            lo += 1;
        } else {
            return None;
        }
    } else if !matches!(
        verb,
        "open" | "select" | "show" | "pick" | "choose" | "find"
    ) {
        return None;
    }
    while lo < t.len() && matches!(t[lo].w.as_str(), "the" | "a" | "my" | "up") {
        lo += 1;
    }
    let hi = t.len();
    // "Vaibhav's chat"
    if lo + 1 < hi && t[lo].w.ends_with("'s") && CHAT_NOUNS.contains(&t[lo + 1].w.as_str()) {
        let raw = &text[t[lo].start..t[lo].end];
        let name = raw
            .trim_end_matches("'s")
            .trim_end_matches("\u{2019}s")
            .to_string();
        return Some(open_plan(verb, name, span_of(t, lo, lo + 1)));
    }
    if lo >= hi || !CHAT_NOUNS.contains(&t[lo].w.as_str()) {
        return None;
    }
    lo += 1;
    while lo < hi
        && matches!(
            t[lo].w.as_str(),
            "with" | "named" | "called" | "of" | "for" | "from" | "to" | "the" | "name"
        )
    {
        lo += 1;
    }
    let name = span_text(text, t, lo, hi);
    if name.is_empty() {
        return None;
    }
    Some(open_plan(verb, name, span_of(t, lo, hi)))
}

fn open_plan(verb: &str, name: String, span: Option<(usize, usize)>) -> Plan {
    Plan {
        steps: vec![Skill::OpenItem { name }],
        decision: Decision {
            intent: "open",
            verb: verb.to_string(),
            span,
            why: "open_item",
            box_named: false,
        },
    }
}

/// Words that may come before the verb of an "add" frame: the stumbles of speech ("in i in in
/// the chat add in ...") and the name of the box.
const ADD_LEAD: &[&str] = &[
    "in",
    "into",
    "to",
    "on",
    "i",
    "the",
    "this",
    "a",
    "my",
    "chat",
    "message",
    "box",
    "composer",
    "conversation",
    "text",
    "field",
    "also",
    "and",
    "then",
    "now",
    "there",
    "it",
    "here",
    "current",
    "same",
    "open",
    "that",
];
const BOX_NOUNS: &[&str] = &[
    "chat",
    "message",
    "box",
    "composer",
    "conversation",
    "field",
];
const ADD_VERBS: &[&str] = &["add", "append", "type", "write", "put"];
/// After "add": words that point at the box, not part of the text ("add in that I will ...").
const ADD_SKIP: &[&str] = &[
    "in",
    "into",
    "that",
    "this",
    "saying",
    "also",
    "here",
    "following",
];
/// "add X to the dock": not text for a box.
const NOT_TEXT_TARGETS: &[&str] = &[
    "dock",
    "list",
    "playlist",
    "calendar",
    "cart",
    "queue",
    "favorites",
    "favourites",
    "library",
    "reminders",
    "contacts",
    "folder",
    "desktop",
    "bookmarks",
    "wishlist",
    "basket",
];

/// "In the chat add that I will be sending the demo soon", "add in that ...", "also add ...",
/// "uh in i in in the chat add in that ...": the text after the frame, verbatim, goes into the
/// composer that is open. Nothing before the verb is typed.
fn parse_add(text: &str, t: &[Tok]) -> Option<Plan> {
    let j = t
        .iter()
        .take(12)
        .position(|x| ADD_VERBS.contains(&x.w.as_str()))?;
    // Only stumbles and box words may come before the verb.
    if !t[..j]
        .iter()
        .all(|x| is_filler(x) || POLITE.contains(&x.w.as_str()) || ADD_LEAD.contains(&x.w.as_str()))
    {
        return None;
    }
    let verb = t[j].w.as_str();
    let box_named = t[..j].iter().any(|x| BOX_NOUNS.contains(&x.w.as_str()));
    let adding = matches!(verb, "add" | "append");
    let said_also = t[..j]
        .iter()
        .any(|x| matches!(x.w.as_str(), "also" | "and" | "then"));
    let pointed = t
        .get(j + 1)
        .is_some_and(|n| matches!(n.w.as_str(), "in" | "that" | "this" | "into"));
    // Without the box named, a bare verb is the ordinary frame (or not text at all).
    if !(box_named || (adding && (pointed || said_also))) {
        return None;
    }
    let mut lo = j + 1;
    while lo + 2 <= t.len() && ADD_SKIP.contains(&t[lo].w.as_str()) {
        lo += 1;
    }
    if lo >= t.len() {
        return None;
    }
    if adding && !box_named {
        let rest = words(&t[lo..]);
        if rest.len() < 2 {
            return None;
        }
        if rest.iter().enumerate().any(|(i, w)| {
            *w == "to"
                && rest[i + 1..rest.len().min(i + 4)]
                    .iter()
                    .any(|x| NOT_TEXT_TARGETS.contains(x))
        }) {
            return None;
        }
    }
    let mut hi = t.len();
    let (h2, tail_at) = trim_send_tail(t, lo, hi);
    let ask_send = tail_at.is_some();
    if ask_send {
        hi = h2;
    }
    if lo >= hi {
        return None;
    }
    let content = span_text(text, t, lo, hi);
    if content.is_empty() {
        return None;
    }
    let mut steps = vec![Skill::Compose {
        text: content,
        to: Who::Current,
    }];
    if ask_send {
        steps.push(Skill::Send { explicit: false });
    }
    Some(Plan {
        steps,
        decision: Decision {
            intent: "type",
            verb: verb.to_string(),
            span: span_of(t, lo, hi),
            why: "add_frame",
            box_named,
        },
    })
}

fn parse_compose(text: &str, t: &[Tok], v: usize, timing: Option<&[WordTime]>) -> Option<Plan> {
    let verb = t[v].w.as_str();
    let mut lo = v + 1;
    let mut send = SEND_VERBS.contains(&verb);
    let typing = TYPE_VERBS.contains(&verb);
    if !send && !typing {
        return None;
    }
    if verb == "write" && lo < t.len() && t[lo].w == "back" {
        send = true;
        lo += 1;
    } else if lo < t.len() && t[lo].w == "out" && typing {
        lo += 1;
    }
    let mut hi = t.len();
    if lo >= hi {
        return None;
    }
    // A spoken "and send it" at the end.
    let mut why: &'static str = "frame_verb";
    let mut ask_send = false;
    let (h2, tail_at) = trim_send_tail(t, lo, hi);
    if let Some(k) = tail_at {
        hi = h2;
        if !send {
            let pause = timing.is_some_and(|tm| {
                k > 0 && tm[k].start_ms.saturating_sub(tm[k - 1].end_ms) >= PAUSE_MS
            });
            if pause {
                send = true;
                why = "trailing_send_pause";
            } else {
                ask_send = true;
                why = "trailing_send_ask";
            }
        }
    }
    let (h3, tail_kind) = strip_frame_tail(t, lo, hi);
    hi = h3;
    lo = skip_frame_head(t, lo, hi);
    if lo >= hi {
        return None;
    }
    // "the message ..." / "a text ..."
    if hi - lo >= 3
        && matches!(t[lo].w.as_str(), "a" | "an" | "the")
        && matches!(
            t[lo + 1].w.as_str(),
            "message" | "text" | "reply" | "msg" | "note" | "email" | "mail"
        )
    {
        lo += 2;
    }
    if hi - lo > 1 && matches!(t[lo].w.as_str(), "saying" | "that" | "says" | "say") {
        lo += 1;
    }
    let search_box = tail_kind == Some("search");
    let mut to = Who::Current;
    let mut content_range = (lo, hi);
    let mut explicit_current = tail_kind == Some("me") || tail_kind == Some("pronoun");
    if search_box {
        let query = span_text(text, t, lo, hi);
        return Some(Plan {
            steps: vec![Skill::InAppSearch {
                query,
                scope: Scope::Here,
            }],
            decision: Decision {
                intent: "search",
                verb: verb.to_string(),
                span: span_of(t, lo, hi),
                why: "type_in_search_box",
                box_named: true,
            },
        });
    }
    // Recipient first: a pronoun, or a name before "saying" / "that" / a colon.
    let marker = (lo..hi).find(|&i| {
        i > lo
            && (matches!(t[i].w.as_str(), "saying" | "says" | "say" | "that") && !t[i].colon
                || t[i].colon)
    });
    let first_is_pronoun = PRONOUNS.contains(&t[lo].w.as_str());
    if first_is_pronoun {
        explicit_current = true;
        lo += 1;
        if lo < hi && matches!(t[lo].w.as_str(), "that" | "saying" | "say" | "says" | "to") {
            lo += 1;
        } else if lo < hi && t[lo - 1].colon {
            // "tell him: ..."
        }
        content_range = (lo, hi);
    } else if let Some(m) = marker.filter(|&m| {
        m - lo <= 3 && !matches!(t[lo].w.as_str(), "i" | "i'll" | "i'm" | "we" | "the" | "a")
    }) {
        let name = span_text(text, t, lo, if t[m].colon { m + 1 } else { m });
        let name = name.trim_end_matches(':').trim().to_string();
        to = Who::Named(name);
        content_range = (m + 1, hi);
    } else if let Some(p) = (lo + 1..hi).rev().find(|&i| t[i].w == "to") {
        let n = hi - p - 1;
        if (1..=3).contains(&n) {
            let xs = &t[p + 1..hi];
            if xs.len() == 1 && PRONOUNS.contains(&xs[0].w.as_str()) {
                explicit_current = true;
                content_range = (lo, p);
            } else if xs.iter().all(|x| x.cap) {
                to = Who::Named(span_text(text, t, p + 1, hi));
                content_range = (lo, p);
            } else {
                to = Who::Tail(
                    xs.iter()
                        .map(|x| text[x.start..x.end].to_string())
                        .collect(),
                );
                content_range = (lo, p);
            }
        }
    }
    let mut text_out = span_text(text, t, content_range.0, content_range.1);
    if matches!(to, Who::Current) && !explicit_current && send && !first_is_pronoun {
        // "tell me a joke", "send me a summary": the request is to the assistant, not a message.
        if matches!(
            t[content_range.0].w.as_str(),
            "me" | "us"
                | "myself"
                | "a"
                | "an"
                | "the"
                | "about"
                | "what"
                | "why"
                | "how"
                | "when"
                | "where"
                | "who"
                | "which"
                | "whether"
                | "if"
        ) {
            return None;
        }
        // "send Vaibhav I'll be late": a name may come first; the screen decides.
        let ws: Vec<String> = t[content_range.0..content_range.1]
            .iter()
            .filter(|x| !is_filler(x))
            .map(|x| text[x.start..x.end].to_string())
            .collect();
        if !ws.is_empty() {
            to = Who::Lead(ws);
            text_out = String::new();
        }
    }
    if text_out.is_empty() && !matches!(to, Who::Lead(_)) {
        return None;
    }
    let mut steps = vec![Skill::Compose { text: text_out, to }];
    if send {
        steps.push(Skill::Send { explicit: true });
    } else if ask_send {
        steps.push(Skill::Send { explicit: false });
    }
    Some(Plan {
        steps,
        decision: Decision {
            intent: if send { "send" } else { "type" },
            verb: verb.to_string(),
            span: span_of(t, content_range.0, content_range.1),
            why,
            box_named: tail_kind == Some("box"),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(s: &str) -> Plan {
        plan_request(s, None).unwrap_or_else(|| panic!("no plan for {s:?}"))
    }

    fn compose(p: &Plan) -> (String, Who, bool) {
        match (&p.steps[0], p.steps.len()) {
            (Skill::Compose { text, to }, n) => (text.clone(), to.clone(), n > 1),
            (s, _) => panic!("{s:?}"),
        }
    }

    #[test]
    fn add_frames_type_only_the_text_after_them() {
        for (said, want) in [
            (
                "Uh in i in in the chat add in that I will be sending him the demo soon. This is from the demo.",
                "I will be sending him the demo soon. This is from the demo",
            ),
            ("in the chat add I'll be late", "I'll be late"),
            ("add in that I will send it tomorrow", "I will send it tomorrow"),
            ("Add in, I'll be sending you soon.", "I'll be sending you soon"),
            ("also add see you at five", "see you at five"),
            ("in the message box type hello there", "hello there"),
        ] {
            let p = plan(said);
            let (text, to, sends) = compose(&p);
            assert_eq!(text, want, "{said}");
            assert_eq!(to, Who::Current, "{said}");
            assert!(!sends, "{said}");
            assert_eq!(p.decision.why, "add_frame", "{said}");
        }
    }

    #[test]
    fn add_is_not_a_frame_for_other_things() {
        for said in [
            "add Slack to the dock",
            "also add that song to the queue",
            "add a reminder for tomorrow",
            "add milk",
            "also add it",
        ] {
            let p = plan_request(said, None);
            assert!(
                p.as_ref().is_none_or(|p| p.decision.why != "add_frame"),
                "{said}: {p:?}"
            );
        }
    }

    #[test]
    fn a_request_to_the_assistant_is_not_a_message() {
        for s in [
            "tell me a joke about weather",
            "tell me what time it is",
            "tell us about the weather",
        ] {
            assert!(plan_request(s, None).is_none(), "{s}");
        }
    }

    #[test]
    fn the_first_verb_decides_and_later_sends_are_content() {
        let p = plan("send Vaibhav I'll be late");
        let (text, to, sends) = compose(&p);
        assert!(sends && text.is_empty());
        assert_eq!(
            to,
            Who::Lead(vec![
                "Vaibhav".into(),
                "I'll".into(),
                "be".into(),
                "late".into()
            ])
        );
        assert_eq!(p.decision.intent, "send");

        let p = plan("could you send hi how are you for me");
        assert_eq!(
            compose(&p),
            ("hi how are you".to_string(), Who::Current, true)
        );

        let p = plan("tell him that I'll send the notes tonight");
        assert_eq!(
            compose(&p),
            (
                "I'll send the notes tonight".to_string(),
                Who::Current,
                true
            )
        );

        let p = plan("type can you send me the notes for him");
        assert_eq!(
            compose(&p),
            ("can you send me the notes".to_string(), Who::Current, false)
        );
        assert_eq!(p.decision.intent, "type");

        let p = plan("write send me the pdf");
        assert_eq!(
            compose(&p),
            ("send me the pdf".to_string(), Who::Current, false)
        );

        let p = plan("send the message send me the pdf to Varad");
        assert_eq!(
            compose(&p),
            (
                "send me the pdf".to_string(),
                Who::Named("Varad".into()),
                true
            )
        );
    }

    #[test]
    fn recipients_and_indian_english_phrasings() {
        let p = plan("message him saying ok na");
        assert_eq!(compose(&p), ("ok na".to_string(), Who::Current, true));
        let p = plan("tell Vaibhav Nadial that I'll be late");
        assert_eq!(
            compose(&p),
            (
                "I'll be late".to_string(),
                Who::Named("Vaibhav Nadial".into()),
                true
            )
        );
        let p = plan("write hi to Vaibhav");
        assert_eq!(
            compose(&p),
            ("hi".to_string(), Who::Named("Vaibhav".into()), false)
        );
        let p = plan("type hello in the message box");
        assert_eq!(compose(&p), ("hello".to_string(), Who::Current, false));
        let p = plan("text mum I reached home");
        assert!(matches!(compose(&p).1, Who::Lead(_)));
        let p = plan("send hi to him");
        assert_eq!(compose(&p), ("hi".to_string(), Who::Current, true));
        let p = plan("text Varad saying I will be late");
        assert_eq!(
            compose(&p),
            (
                "I will be late".to_string(),
                Who::Named("Varad".into()),
                true
            )
        );
        let p = plan("message Varad I will be late");
        assert_eq!(p.decision.intent, "send");
        let p = plan("could you text Priya that dinner is ready");
        assert_eq!(p.decision.intent, "send");
        let p = plan("write back saying I'll call you tomorrow");
        assert_eq!(p.decision.intent, "send");
        let p = plan("uh could you please type the meeting is at four");
        assert_eq!(
            compose(&p),
            ("the meeting is at four".to_string(), Who::Current, false)
        );
    }

    #[test]
    fn a_follow_up_send_sends_the_draft() {
        for s in [
            "send",
            "send it",
            "yes send that",
            "okay send it now",
            "send to him only",
            "send the message",
            "Or could you send that Messages?",
            "could you send that message",
            "uh also send it please",
            "and then send it",
            "How could you send this Messages?",
            "I mean, c uh could you please send this Messages?",
            "Uh I asked, could you please send this Messages? Send it.",
            "please send this message",
            "press send",
        ] {
            let p = plan(s);
            assert_eq!(p.steps, vec![Skill::Send { explicit: true }], "{s}");
            assert_eq!(p.decision.intent, "send_draft");
        }
        // Not a deictic send: it has content.
        assert!(!matches!(plan("send hi").steps[0], Skill::Send { .. }));
    }

    #[test]
    fn a_spoken_permission_sends_the_draft() {
        // Demo v3, 2026-12-20.
        for s in [
            "I mean I I'm okay with you sending the Messages. Please go on.",
            "yes you can send it",
            "go ahead and send the message",
            "I'm fine with you sending that, go on",
        ] {
            let p = plan(s);
            assert_eq!(p.steps, vec![Skill::Send { explicit: true }], "{s}");
        }
        // Not a permission: content, a name or a negation.
        for s in [
            "please send hi to Vaibhav",
            "I'm not okay with you sending that",
            "send Priya the report, okay",
            "type okay you can send it",
        ] {
            assert!(
                plan_request(s, None)
                    .is_none_or(|p| p.steps != vec![Skill::Send { explicit: true }]),
                "{s}"
            );
        }
    }

    #[test]
    fn also_type_and_type_in_are_compose_frames() {
        let p = plan("Uh could you also type what the fuck is going on? Uh how could you do this?");
        let (text, who, _) = compose(&p);
        assert_eq!(who, Who::Current);
        assert_eq!(text, "what the fuck is going on? how could you do this?");
        let p = plan("Okay, uh could you type in, hey how are you? Uh WhatsApp?");
        assert_eq!(p.decision.intent, "type");
    }

    #[test]
    fn a_trailing_send_waits_for_a_pause() {
        let said = "type I'll call you and send it";
        let p = plan(said);
        assert_eq!(p.steps.len(), 2);
        assert_eq!(p.steps[1], Skill::Send { explicit: false });
        assert_eq!(p.decision.why, "trailing_send_ask");
        assert_eq!(compose(&p).0, "I'll call you");
        let words: Vec<&str> = said.split(' ').collect();
        let mk = |gap: u64| -> Vec<WordTime> {
            let mut t = 0;
            words
                .iter()
                .enumerate()
                .map(|(i, w)| {
                    if i == words.len() - 3 {
                        t += gap;
                    }
                    let s = t;
                    t += 300;
                    WordTime {
                        word: w.to_string(),
                        start_ms: s,
                        end_ms: t,
                    }
                })
                .collect()
        };
        let long = mk(600);
        let p = plan_request(said, Some(&long)).unwrap();
        assert_eq!(p.steps[1], Skill::Send { explicit: true });
        assert_eq!(p.decision.why, "trailing_send_pause");
        let short = mk(50);
        let p = plan_request(said, Some(&short)).unwrap();
        assert_eq!(p.steps[1], Skill::Send { explicit: false });
        // A SEND frame ignores the redundant tail.
        let p = plan("send hi for me and send it");
        assert_eq!(compose(&p).0, "hi");
    }

    #[test]
    fn replies_reactions_search_and_open() {
        let p = plan("reply to the message about the meeting saying I'll be late");
        match &p.steps[0] {
            Skill::ReplyTo { message, text } => {
                assert_eq!(message.topic, ["meeting"]);
                assert_eq!(text.as_deref(), Some("I'll be late"));
            }
            s => panic!("{s:?}"),
        }
        assert_eq!(p.steps[1], Skill::Send { explicit: true });
        let p = plan("reply to the message about the meeting");
        assert_eq!(p.steps.len(), 1);
        let p = plan("react thumbs up to his last message");
        assert!(matches!(&p.steps[0], Skill::React { emoji, .. } if emoji == "thumbs_up"));
        let p = plan("react with a heart to the message about dinner");
        assert!(
            matches!(&p.steps[0], Skill::React { emoji, message } if emoji == "heart" && message.topic == ["dinner"])
        );
        let p = plan("like his last message");
        assert!(matches!(&p.steps[0], Skill::React { emoji, .. } if emoji == "thumbs_up"));
        let p = plan("search for Priya in this app");
        assert_eq!(
            p.steps,
            vec![Skill::InAppSearch {
                query: "Priya".into(),
                scope: Scope::Here
            }]
        );
        let p = plan("search whatsapp for the invoice");
        assert_eq!(
            p.steps,
            vec![Skill::InAppSearch {
                query: "the invoice".into(),
                scope: Scope::App("whatsapp".into())
            }]
        );
        let p = plan("type quarterly report in the search bar");
        assert_eq!(
            p.steps,
            vec![Skill::InAppSearch {
                query: "quarterly report".into(),
                scope: Scope::Here
            }]
        );
        let p = plan("search for pasta here");
        assert!(matches!(
            &p.steps[0],
            Skill::InAppSearch {
                scope: Scope::Here,
                ..
            }
        ));
        let p = plan("open the chat with Vaibhav Nadial");
        assert_eq!(
            p.steps,
            vec![Skill::OpenItem {
                name: "Vaibhav Nadial".into()
            }]
        );
        let p = plan("open Vaibhav's chat");
        assert_eq!(
            p.steps,
            vec![Skill::OpenItem {
                name: "Vaibhav".into()
            }]
        );
        // Left to the fast path and the screen route.
        for s in [
            "search for pasta recipes",
            "open chrome",
            "turn the volume down",
            "click save",
            "type",
        ] {
            assert!(plan_request(s, None).is_none(), "{s}");
        }
    }

    #[test]
    fn typed_text_must_be_a_span_of_what_was_said() {
        let said = "uh send Vaibhav I'll be late for the meeting";
        assert!(is_verbatim_span("I'll be late", said));
        assert!(is_verbatim_span(
            "Vaibhav, I'll be late for the meeting.",
            said
        ));
        assert!(!is_verbatim_span("I will be late", said));
        assert!(!is_verbatim_span("", said));
    }

    #[test]
    fn multibyte_spaces_and_letters_never_split_a_word() {
        // The planner and pasted text can carry no-break and thin spaces.
        for said in [
            "open Safari and search\u{a0}penguin",
            "send Mia\u{a0}I'll be late",
            "type caf\u{e9}\u{202f}au lait\u{a0}",
            "\u{a0}\u{a0}\u{3042}\u{a0}\u{3044}",
        ] {
            let toks = tokenize(said);
            assert!(!toks.is_empty(), "{said:?}");
            for t in &toks {
                assert!(said.is_char_boundary(t.start) && said.is_char_boundary(t.end));
                assert!(!said[t.start..t.end].contains('\u{a0}'));
            }
            let _ = plan_request(said, None);
        }
        assert_eq!(tokenize("search\u{a0}penguin").len(), 2);
    }
}
