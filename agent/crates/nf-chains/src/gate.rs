//! Reading the shape of an utterance: verbs, requests, state questions, corrections.
//!
//! Nothing here stops an utterance: every utterance goes to the planner. These are pure helpers
//! the agent uses to read one (is a request in it, is it a question that must not change the
//! machine, does it correct the last action). A long utterance (over [`LONG_UTTERANCE`] words) is
//! read by its last [`TAIL_WORDS`] words, the same rule the destructive-action guard uses.

/// Words after which a request is a ramble.
pub const LONG_UTTERANCE: usize = 24;
/// How much of a ramble can hold the request.
pub const TAIL_WORDS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Strength {
    None,
    Weak,
    Strong,
}

/// Verbs that open an imperative.
const VERBS: &[&str] = &[
    "open",
    "close",
    "quit",
    "exit",
    "launch",
    "start",
    "minimize",
    "maximize",
    "hide",
    "show",
    "switch",
    "focus",
    "bring",
    "click",
    "tap",
    "press",
    "hit",
    "select",
    "choose",
    "type",
    "write",
    "send",
    "scroll",
    "search",
    "google",
    "play",
    "pause",
    "resume",
    "skip",
    "mute",
    "unmute",
    "like",
    "unlike",
    "go",
    "move",
    "shift",
    "snap",
    "turn",
    "set",
    "increase",
    "decrease",
    "raise",
    "lower",
    "reply",
    "text",
    "message",
    "call",
    "take",
    "read",
    "copy",
    "paste",
    "find",
    "remove",
    "delete",
    "add",
    "create",
    "make",
    "enable",
    "disable",
    "toggle",
    "lock",
    "restart",
    "navigate",
    "visit",
    "refresh",
    "reload",
    "zoom",
    "drag",
    "swipe",
    "say",
    "tell",
    "ask",
    "remind",
    "save",
    "undo",
    "redo",
    "rename",
    "put",
    "change",
    "check",
    "look",
    "dismiss",
    "accept",
    "allow",
    "deny",
    "react",
    "stop",
    "cancel",
    "cut",
    "download",
    "upload",
    "share",
    "mark",
    "pin",
    "unpin",
    "sort",
    "filter",
    "reopen",
    "volume",
    "brightness",
    "next",
    "previous",
    "back",
    "forward",
    "scan",
    "print",
    "email",
    "book",
    "install",
    "uninstall",
    "update",
    "connect",
    "disconnect",
    "pair",
    "join",
    "leave",
    "record",
    "capture",
    "screenshot",
    "bookmark",
    "clear",
    "empty",
    "fill",
    "submit",
    "log",
    "sign",
    "run",
    "execute",
    "kill",
    "drop",
    "double",
    "right",
    "hold",
    "release",
    "tab",
    "dim",
    "brighten",
    "silence",
    "wake",
    "sleep",
    "shut",
    "reboot",
    "draw",
    "paint",
    "hover",
    "resize",
    "deactivate",
    "pull",
    "get",
    "use",
    "keep",
    "jump",
    "reduce",
    "route",
    "reveal",
    "force",
    "list",
    "activate",
    "warm",
    "bump",
    "new",
    "dial",
    "crank",
    "swap",
    "flip",
    "expand",
    "collapse",
    "fullscreen",
    "enter",
    "switch",
    "see",
    "view",
    "listen",
    "browse",
    "display",
    "highlight",
    "adjust",
    "tweak",
    "pick",
    "grab",
    "fetch",
    "tick",
    "untick",
    "uncheck",
    "insert",
    "duplicate",
    "export",
    "import",
    "merge",
    "split",
    "extract",
    "convert",
    "translate",
    "speak",
    "dictate",
    "unlock",
    "eject",
    "mount",
    "unmount",
    "underline",
    "bold",
    "italicize",
    "scrub",
    "seek",
    "rewind",
];

/// Words that may come before the verb of a request.
const LEAD: &[&str] = &[
    "please",
    "kindly",
    "hey",
    "okay",
    "ok",
    "so",
    "uh",
    "um",
    "umm",
    "uhh",
    "hmm",
    "well",
    "now",
    "then",
    "also",
    "and",
    "just",
    "yo",
    "alright",
    "anyway",
    "anyways",
    "actually",
    "first",
    "next",
    "finally",
    "lastly",
    "afterwards",
    "phir",
    "fir",
    "nightfoll",
    "assistant",
    "computer",
    "pls",
    "plz",
    "yeah",
    "yes",
    "yep",
];

/// Openers of a question.
const WH: &[&str] = &[
    "what", "what's", "whats", "why", "how", "when", "where", "who", "whom", "whose", "which",
    "is", "are", "was", "were", "am", "does", "do", "did", "has", "have", "had", "isn't", "aren't",
    "doesn't", "don't",
];

/// "can you", "could you" and the like: a polite request when a verb follows.
const POLITE: &[&str] = &["can", "could", "would", "will", "shall", "may", "should"];

/// Openers that state what the speaker wants done.
const DESIRE: &[&[&str]] = &[
    &["i", "want", "to"],
    &["i", "asked", "you", "to"],
    &["i", "told", "you", "to"],
    &["i", "wanna"],
    &["i", "wanted", "to"],
    &["i", "wanted", "you", "to"],
    &["i'd", "love", "to"],
    &["i", "would", "love", "to"],
    &["i", "need", "to"],
    &["i", "need", "you", "to"],
    &["i", "want", "you", "to"],
    &["i'd", "like", "to"],
    &["i'd", "like", "you", "to"],
    &["i", "would", "like", "to"],
    &["i", "would", "like", "you", "to"],
    &["let's"],
    &["lets"],
    &["let", "us"],
    &["go", "ahead", "and"],
    &["you", "should"],
    &["you", "can"],
    &["you", "could"],
    &["i'll"],
    &["i", "will"],
    &["i'm", "going", "to"],
    &["we", "should"],
    &["we", "can"],
    &["we'll"],
];

/// Acknowledgements that are not requests.
const ACK: &[&str] = &[
    "thanks",
    "thank",
    "great",
    "nice",
    "cool",
    "perfect",
    "awesome",
    "good",
    "wow",
    "sweet",
    "fine",
    "excellent",
    "amazing",
    "lol",
    "haha",
    "yes",
    "yeah",
    "yep",
    "no",
    "nope",
    "nah",
    "sure",
    "right",
    "true",
    "exactly",
    "interesting",
];

pub(crate) fn tokens(text: &str) -> Vec<String> {
    text.replace(['\u{2019}', '\u{2018}'], "'")
        .split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\''))
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

pub(crate) fn is_verb(w: &str) -> bool {
    VERBS.contains(&w)
}

/// Whether the words of one clause ask for something to be done (an imperative, a polite request
/// or a stated intent), and the verb it turns on.
pub fn action_verb(ws: &[String]) -> Option<String> {
    if clause(ws) == Strength::None {
        return None;
    }
    let ws = skip_lead(ws);
    ws.iter().find(|w| is_verb(w)).cloned()
}

/// A yes/no question about the state of things ("is this command center?", "has it understood?",
/// "does that work?", "what is this?"): it asks to know, never to change anything.
pub fn is_state_question(text: &str) -> bool {
    let t = text.trim();
    let ws = tokens(t);
    let ws = skip_lead(&ws);
    let Some(first) = ws.first().map(String::as_str) else {
        return false;
    };
    let aux = matches!(
        first,
        "is" | "are"
            | "was"
            | "were"
            | "does"
            | "did"
            | "has"
            | "have"
            | "am"
            | "isn't"
            | "aren't"
            | "what's"
            | "whats"
    ) || (first == "what" && matches!(ws.get(1).map(String::as_str), Some("is" | "are")))
        || (first == "how"
            && matches!(ws.get(1).map(String::as_str), Some("do" | "does"))
            && matches!(ws.get(2).map(String::as_str), Some("i" | "we")));
    // A later clause that is a plain command ("is it open, close it") is a request.
    aux && !clauses(t)
        .iter()
        .skip(1)
        .any(|c| clause(c) == Strength::Strong)
}

/// Whether any word of `text` is a verb the gate knows ("send", "close", "open").
pub fn has_verb(text: &str) -> bool {
    tokens(text).iter().any(|w| is_verb(w))
}

/// Leading words that may come before a verb ("please", "uh", "first").
pub(crate) fn skip_leading(ws: &[String]) -> &[String] {
    skip_lead(ws)
}

fn skip_lead(ws: &[String]) -> &[String] {
    let mut i = 0;
    // A lead word that is also a verb ("next", "go") leads only when more words follow.
    while i + 1 < ws.len() && LEAD.contains(&ws[i].as_str()) {
        i += 1;
    }
    &ws[i..]
}

/// Strength of one clause as a command. A polite or wished request that starts a few words in
/// ("uh c uh could you open App Store", "no I asked if you could search Reddit") counts as a
/// stated intent.
fn clause(ws: &[String]) -> Strength {
    let s = head(ws, true);
    if s != Strength::None {
        return s;
    }
    let ws = skip_lead(ws);
    for i in 1..ws.len().min(8) {
        if head(&ws[i..], false) != Strength::None {
            return Strength::Weak;
        }
    }
    Strength::None
}

/// The request shape at the start of `ws`. `bare` allows a plain imperative verb or the shape of
/// an unknown verb; the offset scan allows only the polite and wished forms.
fn head(ws: &[String], bare: bool) -> Strength {
    let ws = skip_lead(ws);
    // "I really wanted to open it": an adverb after the subject does not change the wish.
    let plain: Vec<String>;
    let ws = if ws.len() > 2
        && matches!(ws[0].as_str(), "i" | "we")
        && matches!(
            ws[1].as_str(),
            "really" | "just" | "also" | "definitely" | "still" | "actually" | "only" | "now"
        ) {
        plain = std::iter::once(ws[0].clone())
            .chain(ws[2..].iter().cloned())
            .collect();
        &plain[..]
    } else {
        ws
    };
    let Some(first) = ws.first().map(String::as_str) else {
        return Strength::None;
    };
    // "can you open the camera", "could I see my notes".
    if POLITE.contains(&first)
        && ws.len() >= 3
        && matches!(ws[1].as_str(), "you" | "i" | "we" | "u" | "it")
    {
        let rest = skip_lead(&ws[2..]);
        if rest.first().is_some_and(|v| is_verb(v)) {
            return Strength::Strong;
        }
        return Strength::None;
    }
    for d in DESIRE {
        if ws.len() > d.len()
            && ws[..d.len()]
                .iter()
                .map(String::as_str)
                .eq(d.iter().copied())
        {
            let rest = skip_lead(&ws[d.len()..]);
            // "let's see what happens" wonders; it asks for nothing.
            if matches!(d[0], "let's" | "lets" | "let")
                && rest.first().map(String::as_str) == Some("see")
                && rest.get(1).is_some_and(|w| {
                    matches!(
                        w.as_str(),
                        "what" | "how" | "if" | "whether" | "where" | "who" | "when" | "why" | "it"
                    )
                })
            {
                return Strength::None;
            }
            if rest.first().is_some_and(|v| is_verb(v)) {
                // "i'll close it" is narration as often as a request.
                let weak = d
                    .iter()
                    .any(|w| matches!(*w, "i'll" | "will" | "going" | "we'll"));
                if weak && !bare {
                    return Strength::None;
                }
                return if weak {
                    Strength::Weak
                } else {
                    Strength::Strong
                };
            }
            // "i want you to camera on": a wish for something, though no known verb follows.
            // Only a wish of the speaker's own counts; "we should talk about it" does not.
            // A past wish with no action verb ("I wanted to be a pilot") is a story.
            let wish =
                bare && !matches!(d[0], "you" | "we" | "we'll") && d.get(1) != Some(&"wanted");
            return if wish && !rest.is_empty() {
                Strength::Weak
            } else {
                Strength::None
            };
        }
    }
    if !bare {
        return Strength::None;
    }
    if is_verb(first) {
        return Strength::Strong;
    }
    // "do a new tab", "do that again": the plain verb "do" with an object.
    if first == "do"
        && ws.len() >= 3
        && matches!(
            ws[1].as_str(),
            "a" | "an" | "the" | "that" | "this" | "it" | "another" | "one" | "my"
        )
    {
        return Strength::Strong;
    }
    // A verb the list does not know ("highlight the first paragraph"): an opening word that is
    // not a subject, a determiner, an answer or a question word, followed by an object word.
    if ws.len() >= 3
        && !starts_declarative(ws)
        && !ACK.contains(&first)
        && !WH.contains(&first)
        && !SUBJECTS.contains(&first)
        && !matches!(
            first,
            "the" | "my" | "this" | "that" | "its" | "a" | "an" | "no" | "not"
        )
        && matches!(
            ws[1].as_str(),
            "it" | "this" | "that" | "them" | "these" | "those" | "the" | "my" | "a" | "an"
        )
    {
        return Strength::Weak;
    }
    Strength::None
}

/// Split into clauses at punctuation and at "then"/"and then".
fn clauses(text: &str) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    for part in text.split(['.', '?', '!', ';', ',', '\n']) {
        let ws = tokens(part);
        if ws.is_empty() {
            continue;
        }
        let mut cur: Vec<String> = Vec::new();
        for w in ws {
            if w == "then" && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            cur.push(w);
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    out
}

/// A one or two letter leftover of a word the recogniser clipped ("St I'm still waiting").
fn is_fragment(w: &str) -> bool {
    const SMALL: &[&str] = &[
        "i", "a", "go", "do", "be", "up", "on", "in", "so", "no", "ok", "hi", "oh", "to", "at",
        "my", "me", "we", "he", "it", "is", "if", "of", "or", "as", "by", "an", "us", "am",
    ];
    w.chars().count() <= 2 && w.chars().all(char::is_alphabetic) && !SMALL.contains(&w)
}

/// Whether the utterance is a correction of a past action that names what should have happened.
pub fn is_correction(text: &str) -> bool {
    let all = tokens(text);
    correction(&scoped_tokens(&all, all.len() > LONG_UTTERANCE)).is_some()
}

fn scoped_tokens(all: &[String], rambling: bool) -> Vec<String> {
    let tail = if rambling {
        &all[all.len() - TAIL_WORDS..]
    } else {
        all
    };
    tail.iter()
        .filter(|w| {
            !matches!(
                w.as_str(),
                "uh" | "um" | "umm" | "uhh" | "erm" | "hmm" | "mm-hmm"
            )
        })
        .cloned()
        .collect()
}

/// What a click, tap or scroll can be called when the user says what it "requires".
const GESTURES: &[&str] = &[
    "double", "right", "single", "triple", "long", "click", "tap", "scroll", "swipe", "press",
    "drag",
];

/// A correction of a past action that names what should have happened: "you didn't search
/// Reddit on Chrome", "I just wanted Reddit, not subreddit Reddit", "it requires a double click".
/// A complaint that names nothing ("you did that wrong", "that is not what I meant") is not one.
fn correction(ws: &[String]) -> Option<&'static str> {
    let w = |i: usize| ws.get(i).map(String::as_str);
    for i in 0..ws.len().min(6) {
        match w(i) {
            Some("you") => {
                let mut j = i + 1;
                match w(j) {
                    Some("didn't" | "haven't" | "never" | "couldn't" | "wouldn't") => j += 1,
                    Some("did" | "have") if w(j + 1) == Some("not") => j += 2,
                    Some("failed" | "forgot") if w(j + 1) == Some("to") => j += 2,
                    _ => continue,
                }
                while matches!(w(j), Some("even" | "just" | "actually" | "really" | "to")) {
                    j += 1;
                }
                if w(j).is_some_and(is_verb) && ws.len() > j + 1 {
                    return Some("correction: you did not do it");
                }
            }
            Some("i") => {
                let mut j = i + 1;
                while matches!(w(j), Some("just" | "only" | "really" | "actually")) {
                    j += 1;
                }
                if matches!(w(j), Some("wanted" | "meant" | "said" | "asked")) {
                    let rest = &ws[(j + 1).min(ws.len())..];
                    let rest = rest.strip_prefix(&["for".to_string()]).unwrap_or(rest);
                    let says_not = rest.iter().skip(1).any(|x| x == "not");
                    if !rest.is_empty() && (says_not || rest.first().is_some_and(|x| is_verb(x))) {
                        return Some("correction: what I wanted");
                    }
                }
            }
            Some("it" | "that" | "this") => {
                if matches!(w(i + 1), Some("requires" | "needs" | "takes" | "wants")) {
                    let mut j = i + 2;
                    while matches!(w(j), Some("a" | "an" | "the")) {
                        j += 1;
                    }
                    if w(j).is_some_and(|x| GESTURES.contains(&x)) {
                        return Some("correction: it needs a gesture");
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// Words that make a verb after them a statement ("I like this", "we open", "he close").
const SUBJECTS: &[&str] = &[
    "i", "we", "you", "they", "he", "she", "it", "who", "which", "that", "to", "will", "would",
    "gonna", "going", "should", "might", "can", "could",
];

fn starts_declarative(ws: &[String]) -> bool {
    const SUBJECT: &[&str] = &[
        "i", "i'm", "i've", "it", "it's", "we", "we're", "he", "he's", "she", "she's", "they",
        "they're", "you", "you're", "there", "there's", "because", "but", "if", "yeah", "that's",
    ];
    const DET: &[&str] = &["the", "my", "this", "that", "its", "this's"];
    const COPULA: &[&str] = &[
        "is", "was", "are", "were", "has", "had", "will", "would", "should", "looks", "seems",
        "keeps", "does", "doesn't", "isn't", "wasn't", "won't", "can't", "feels", "sounds",
        "makes", "means",
    ];
    // "St I'm still waiting": a clipped word in front of the statement
    let ws = match ws {
        [first, rest @ ..] if is_fragment(first) && !rest.is_empty() => rest,
        w => w,
    };
    match ws.first().map(String::as_str) {
        Some(w) if SUBJECT.contains(&w) => true,
        // "the other window again" is a follow-up; "this is great" is a remark.
        Some(w) if DET.contains(&w) => ws.iter().any(|x| COPULA.contains(&x.as_str())),
        _ => false,
    }
}
