//! The command gate: is this utterance a command, a question or a remark?
//!
//! Runs before planning. Only remarks are stopped (they produce no action); questions and
//! commands go on, so a wrong "question" costs nothing. Rules decide first; the planner's mean
//! token log-probability (when the host has one) can only demote a command that rests on weak
//! evidence, never a plain imperative. Stateless and pure.
//!
//! Complements the ramble guard and the narration filter of the destructive-action guard: those
//! look at one planned call, this looks at the whole utterance before any call exists. A long
//! utterance (over [`LONG_UTTERANCE`] words) is read by its last [`TAIL_WORDS`] words, the same
//! rule the guard uses.

/// Words after which a request is a ramble.
pub const LONG_UTTERANCE: usize = 24;
/// How much of a ramble can hold the request.
pub const TAIL_WORDS: usize = 12;

/// What an utterance is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Asks for something to be done.
    Command,
    /// Asks something.
    Question,
    /// Talks about something; nothing to do.
    Remark,
}

/// The gate's decision and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Gated {
    /// The class.
    pub kind: Kind,
    /// A short reason for logs.
    pub why: &'static str,
}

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

fn is_question(ws: &[String], raw_end_q: bool) -> bool {
    let ws = skip_lead(ws);
    let Some(first) = ws.first().map(String::as_str) else {
        return false;
    };
    if WH.contains(&first) || POLITE.contains(&first) {
        return true;
    }
    raw_end_q && !is_verb(first)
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

/// Phrases of a speaker who tells a story or comments on the agent instead of asking for
/// something: hedges, first-person past tense, and the agent talked about in the third person.
const NARRATIVE: &[&str] = &[
    "i guess",
    "i don't know",
    "i dont know",
    "anyways",
    "anyway",
    "i think",
    "i mean",
    "obviously",
    "for some reason",
    "i have no issues",
    "i am expecting",
    "i'm expecting",
    "feels like",
    "it doesn't",
    "it didn't",
    "it can't",
    "it isn't",
    "it's not",
    "it is not",
    "he's",
    "i was",
    "i asked",
    "i ask",
    "i tried",
    "i said",
    "i wanted",
    "i'm trying",
    "trying to",
    "this is just",
    "feedback",
    "sort of",
    "kind of",
    "or something",
    "i'm quite",
    "we need",
    "it has to",
    "it needs",
    "it should",
    "it has gotten",
    "it got",
    "which is wrong",
    "told above",
    "let's see",
    "lets see",
    "we'll see",
    "i hope",
    "i wonder",
    "i doubt",
    "no issues",
    "by the way",
];

/// How many different narrative phrases the text holds ("I guess", "I don't know", "anyways",
/// "it doesn't even understand", "I asked it to"). A story has several; a command has none.
pub fn narrative_markers(text: &str) -> usize {
    let t = tokens(text);
    let padded = format!(" {} ", t.join(" "));
    NARRATIVE
        .iter()
        .filter(|m| padded.contains(&format!(" {m} ")))
        .count()
}

/// Classify with the rules only.
pub fn classify(text: &str) -> Gated {
    classify_with(text, None, f32::NEG_INFINITY)
}

/// Classify. `logprob` is the planner's mean token log-probability for the plan it proposed (when
/// the host has it); a command that rests on weak evidence is demoted to a remark when it falls
/// under `min_logprob`.
pub fn classify_with(text: &str, logprob: Option<f32>, min_logprob: f32) -> Gated {
    classify_in(text, logprob, min_logprob, false)
}

/// Words of a short follow-up that is still read as a request when an action just ran.
pub const FOLLOW_UP_WORDS: usize = 6;

/// Words that may open a sentence without being part of what it says ("okay", "so", "anyways").
const DISCOURSE: &[&str] = &[
    "uh",
    "um",
    "umm",
    "uhh",
    "erm",
    "hmm",
    "mm",
    "mm-hmm",
    "okay",
    "ok",
    "so",
    "well",
    "but",
    "and",
    "yeah",
    "yep",
    "yes",
    "no",
    "nope",
    "oh",
    "ooh",
    "ah",
    "anyways",
    "anyway",
    "basically",
    "actually",
    "now",
    "then",
    "wait",
    "sup",
    "bro",
    "dude",
    "man",
    "hi",
    "hello",
    "hey",
    "yo",
    "lol",
    "haha",
    "alright",
    "thanks",
    "thank",
    "sorry",
    "cool",
    "nice",
    "great",
    "ha",
];

/// Words that end a sentence nobody finished ("could you please uh", "she's", "if").
const DANGLING: &[&str] = &[
    "a", "an", "the", "to", "of", "for", "and", "or", "but", "if", "which", "you", "i", "could",
    "can", "would", "will", "uh", "um", "so", "because", "with", "in", "at", "is", "are", "was",
    "what", "when", "where", "how", "who", "we", "they",
];

/// Openers of a speaker who wonders, hopes or doubts instead of asking.
const WONDER: &[&[&str]] = &[
    &["let's", "see"],
    &["lets", "see"],
    &["let", "us", "see"],
    &["let", "me", "see"],
    &["we'll", "see"],
    &["we", "will", "see"],
    &["we", "shall", "see"],
    &["we'll", "find", "out"],
    &["let's", "find", "out"],
    &["i", "wonder"],
    &["i", "doubt"],
    &["i", "hope"],
    &["i", "wish"],
    &["i", "guess"],
    &["i", "suppose"],
    &["i", "think"],
    &["i", "feel"],
    &["i", "believe"],
    &["i", "know"],
    &["i", "knew"],
    &["i", "noticed"],
    &["i", "saw"],
    &["i", "expected"],
    &["i", "expect"],
    &["i", "don't"],
    &["i", "dont"],
    &["i", "do", "not"],
    &["i", "didn't"],
    &["i", "can't"],
    &["i", "won't"],
    &["i'm", "not", "sure"],
    &["i'm", "curious"],
    &["i'm", "waiting"],
    &["i'm", "just"],
    &["not", "sure"],
    &["who", "knows"],
    &["maybe"],
    &["probably"],
    &["hopefully"],
    &["perhaps"],
    &["moving", "on"],
];

/// Subjects that point at the agent or the situation, not at the user ("it", "this").
const ABOUT_IT: &[&str] = &[
    "it",
    "it's",
    "its",
    "that",
    "that's",
    "this",
    "they",
    "they're",
    "he",
    "he's",
    "she",
    "she's",
    "there",
    "there's",
    "which",
    "everything",
    "nothing",
    "something",
    "all",
];

/// Past or perfect tense of what the agent did: "it pressed", "it got", "it did", "it has".
const DID: &[&str] = &[
    "pressed",
    "did",
    "didn't",
    "went",
    "got",
    "gotten",
    "opened",
    "clicked",
    "typed",
    "scrolled",
    "closed",
    "understood",
    "said",
    "took",
    "tried",
    "failed",
    "worked",
    "moved",
    "sent",
    "searched",
    "turned",
    "selected",
    "read",
    "heard",
    "saw",
    "has",
    "had",
    "have",
    "been",
    "keeps",
    "kept",
    "was",
    "were",
    "needs",
    "need",
    "should",
    "must",
    "doesn't",
    "don't",
    "isn't",
    "wasn't",
    "can't",
    "won't",
    "seems",
    "looks",
    "takes",
    "taking",
];

/// Words that name what a follow-up should have been ("the other one", "a different tab").
const FOLLOW_CONTENT: &[&str] = &[
    "other",
    "another",
    "different",
    "instead",
    "wrong",
    "again",
    "same",
    "next",
    "previous",
    "double",
    "single",
    "right",
    "left",
    "top",
    "bottom",
    "first",
    "second",
    "third",
    "last",
];

/// Whether `ws` ends with a word nobody finishes a sentence on.
fn dangling_end(ws: &[String]) -> bool {
    ws.last()
        .is_some_and(|w| DANGLING.contains(&w.as_str()) || w.ends_with("'s") || w.ends_with("'m"))
}

/// Why one sentence is talk and not a request, or `None` when it may be a request. Features,
/// not phrases to match: nothing here knows an app or a site, and a real imperative never
/// trips one (a sentence whose core reading is a plain command stays a command).
fn remark_feature(sentence: &str) -> Option<&'static str> {
    let all = tokens(sentence);
    let mut i = 0;
    while i < all.len()
        && (DISCOURSE.contains(&all[i].as_str())
            || (all[i] == "you" && i > 0 && matches!(all[i - 1].as_str(), "thank" | "thanks")))
    {
        i += 1;
    }
    let ws = &all[i.min(all.len())..];
    let lead_only = i == all.len();
    if all.is_empty() || lead_only {
        return Some("discourse only");
    }
    // "could you please uh", "she's", "if": a sentence that stops before it says anything.
    let has_verb = ws.iter().any(|w| is_verb(w));
    if ws.len() <= 4 && !ws.iter().skip(2).any(|w| is_verb(w)) {
        let polite_only = ws
            .iter()
            .all(|w| DANGLING.contains(&w.as_str()) || w == "please" || w.ends_with("'s"));
        let ends_please = ws.last().is_some_and(|w| w == "please");
        if (dangling_end(ws) && (polite_only || !has_verb)) || (polite_only && ends_please) {
            return Some("unfinished sentence");
        }
    }
    let ws_s: Vec<&str> = ws.iter().map(String::as_str).collect();
    // "lot of it", "a bit of both": a quantity phrase that answers nothing asked.
    let ws_q: &[&str] = if ws_s.first() == Some(&"a") {
        &ws_s[1..]
    } else {
        &ws_s
    };
    if !has_verb
        && ws_q.len() <= 4
        && ws_q.first().is_some_and(|w| {
            matches!(
                *w,
                "lot" | "lots" | "bit" | "bunch" | "couple" | "few" | "ton" | "little"
            )
        })
        && ws_q.get(1) == Some(&"of")
    {
        return Some("a quantity phrase");
    }
    // "has it understood?", "is it working?": a question about the agent itself is not a request.
    if is_state_question(sentence)
        && matches!(
            ws_s.get(1),
            Some(&("it" | "you" | "that" | "this" | "nightfoll"))
        )
        && ws_s.iter().skip(2).any(|w| {
            matches!(
                *w,
                "understood"
                    | "understand"
                    | "finish"
                    | "work"
                    | "worked"
                    | "working"
                    | "works"
                    | "listening"
                    | "hearing"
                    | "heard"
                    | "done"
                    | "finished"
                    | "stuck"
                    | "frozen"
                    | "thinking"
                    | "processing"
                    | "right"
                    | "correct"
                    | "wrong"
                    | "slow"
                    | "ready"
                    | "recording"
            )
        })
    {
        return Some("a question about the agent");
    }
    // "sup man", "hey there": a greeting and a name for the listener.
    if ws.len() <= 2
        && !has_verb
        && all[..i]
            .iter()
            .any(|w| matches!(w.as_str(), "sup" | "hi" | "hello" | "hey" | "yo"))
    {
        return Some("greeting");
    }
    for w in WONDER {
        if ws_s.len() >= w.len() && ws_s[..w.len()] == **w {
            // "let's see the downloads" asks to see something; "let's see what happens" does not.
            if matches!(w[0], "let's" | "lets" | "let")
                && ws_s.len() > w.len()
                && !matches!(
                    ws_s[w.len()],
                    "what" | "how" | "if" | "whether" | "where" | "who" | "when" | "why" | "it"
                )
            {
                break;
            }
            // "I think so, close it" keeps its request: a later clause that is a plain imperative.
            let rest_cmd = clauses(sentence)
                .iter()
                .skip(1)
                .any(|c| clause(c) == Strength::Strong);
            return if rest_cmd {
                None
            } else {
                Some("wondering or stating a view")
            };
        }
    }
    // "it's too loud, turn it down": a later clause that is a plain imperative is the request.
    if clauses(sentence)
        .iter()
        .skip(1)
        .any(|c| clause(c) == Strength::Strong)
    {
        return None;
    }
    let core = classify_core(&ws.join(" "), None, f32::NEG_INFINITY);
    let soft = core.kind == Kind::Remark
        || matches!(
            core.why,
            "short phrase" | "stated intent" | "request after a statement"
        );
    if !soft || correction(ws).is_some() {
        return None;
    }
    let first = ws_s[0];
    let did = ws_s.iter().skip(1).take(3).any(|w| DID.contains(w));
    // "that one", "this tab": a pointing phrase that names something, not a statement about it.
    let deictic_ref = ws_s.len() < 3
        || matches!(
            ws_s.get(1),
            Some(&("one" | "ones" | "tab" | "window" | "app" | "page" | "chat" | "video"))
        );
    if ABOUT_IT.contains(&first) && !deictic_ref {
        let names_content = ws_s.iter().any(|w| FOLLOW_CONTENT.contains(w));
        if did && !names_content {
            return Some("statement about what it did or should do");
        }
        if !names_content
            || ws_s
                .iter()
                .skip(1)
                .take(3)
                .any(|w| *w == "pressed" || *w == "did")
        {
            if !names_content {
                return Some("statement about it");
            }
            if did {
                return Some("statement about what it did");
            }
        }
    }
    if matches!(first, "we" | "we're" | "you're")
        && ws_s.get(1).is_some_and(|w| {
            matches!(
                *w,
                "need" | "have" | "needed" | "are" | "were" | "should" | "must"
            )
        })
        && !correction(ws).is_some()
        && ws.len() > 3
        && !ws_s
            .iter()
            .skip(2)
            .take(2)
            .any(|w| is_verb(w) && *w != "need")
    {
        return Some("statement about what we need");
    }
    if narrative_markers(sentence) >= 1
        && matches!(core.why, "short phrase" | "statement without a request")
    {
        return Some("narrative marker");
    }
    None
}

/// Split into sentences for [`remark_feature`].
fn sentences(text: &str) -> Vec<&str> {
    text.split(['.', '?', '!', ';', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

/// Like [`classify_with`], with the context: `recent_action` is true when the agent acted a
/// moment ago. A short statement right after an action may be a correction or a follow-up ("it
/// requires a double click", "that's the wrong one"), but only one that names what it wants:
/// talk about the agent, wondering, doubts and unfinished sentences are never one, so "let's see
/// what happens" or "it pressed the wrong key" do not repeat the last action.
pub fn classify_in(
    text: &str,
    logprob: Option<f32>,
    min_logprob: f32,
    recent_action: bool,
) -> Gated {
    let sents = sentences(text);
    let talk: Vec<Option<&'static str>> = sents.iter().map(|s| remark_feature(s)).collect();
    if !sents.is_empty() && talk.iter().all(Option::is_some) {
        return Gated {
            kind: Kind::Remark,
            why: talk[0].unwrap_or("remark"),
        };
    }
    // A ramble is read by its tail in the core; only a short utterance is cut sentence by sentence.
    let dropped = talk.iter().any(Option::is_some) && tokens(text).len() <= LONG_UTTERANCE;
    let kept_text;
    let scoped = if dropped {
        kept_text = sents
            .iter()
            .zip(&talk)
            .filter(|(_, t)| t.is_none())
            .map(|(s, _)| *s)
            .collect::<Vec<_>>()
            .join(". ");
        kept_text.as_str()
    } else {
        text
    };
    let g = classify_core(scoped, logprob, min_logprob);
    // A weak intent among remarks ("I'll close what's there. Anyways, we need more") is one too.
    if dropped && g.kind == Kind::Command && g.why == "stated intent" {
        return Gated {
            kind: Kind::Remark,
            why: "stated intent among remarks",
        };
    }
    if recent_action
        && g.kind == Kind::Remark
        && tokens(text).len() <= FOLLOW_UP_WORDS
        && !matches!(g.why, "acknowledgement" | "empty")
        && !is_aside(&tokens(text))
        && !dropped
    {
        return Gated {
            kind: Kind::Command,
            why: "short follow-up after an action",
        };
    }
    g
}

/// A remark that is never a follow-up, even right after an action: the user commenting on the
/// agent or giving up on it ("I know it won't, but anyways", "I'm still waiting").
fn is_aside(ws: &[String]) -> bool {
    let ws: Vec<&str> = ws.iter().map(String::as_str).collect();
    let ws = match ws.as_slice() {
        [first, rest @ ..] if is_fragment(first) && !rest.is_empty() => rest,
        w => w,
    };
    matches!(
        ws,
        ["i", "know" | "guess" | "suppose" | "figured" | "knew", ..]
            | ["i'm" | "im", "still", ..]
            | ["i", "am", "still", ..]
            | ["still", "waiting", ..]
    ) || ws
        .last()
        .is_some_and(|w| matches!(*w, "anyway" | "anyways"))
}

/// A one or two letter leftover of a word the recogniser clipped ("St I'm still waiting").
fn is_fragment(w: &str) -> bool {
    const SMALL: &[&str] = &[
        "i", "a", "go", "do", "be", "up", "on", "in", "so", "no", "ok", "hi", "oh", "to", "at",
        "my", "me", "we", "he", "it", "is", "if", "of", "or", "as", "by", "an", "us", "am",
    ];
    w.chars().count() <= 2 && w.chars().all(char::is_alphabetic) && !SMALL.contains(&w)
}

fn classify_core(text: &str, logprob: Option<f32>, min_logprob: f32) -> Gated {
    let all = tokens(text);
    if all.is_empty() {
        return Gated {
            kind: Kind::Remark,
            why: "empty",
        };
    }
    // A ramble is read by its tail.
    let rambling = all.len() > LONG_UTTERANCE;
    let scoped: String = if rambling {
        all[all.len() - TAIL_WORDS..].join(" ")
    } else {
        text.to_string()
    };
    let cl = clauses(&scoped);
    let best = cl.iter().map(|c| clause(c)).max().unwrap_or(Strength::None);
    let ends_q = text.trim_end().ends_with('?');
    let first_clause_q = cl.first().is_some_and(|c| is_question(c, ends_q));

    match best {
        Strength::Strong => {
            // "what does the close button do" is a question even with a verb inside it; a
            // clause that starts with a wh-word never reaches here as strong.
            Gated {
                kind: Kind::Command,
                why: "imperative",
            }
        }
        Strength::Weak => {
            // A long story that only hints at a request at its end ("it should just select it,
            // I think") is a story: when in doubt, do nothing.
            let markers = narrative_markers(text);
            if (rambling && markers >= 3) || markers >= 2 {
                return Gated {
                    kind: Kind::Remark,
                    why: "narrative ramble",
                };
            }
            if logprob.is_some_and(|lp| lp < min_logprob) {
                Gated {
                    kind: Kind::Remark,
                    why: "weak command, low log-prob",
                }
            } else {
                Gated {
                    kind: Kind::Command,
                    why: "stated intent",
                }
            }
        }
        Strength::None => {
            // A complaint or correction that says what should have happened is a request.
            if let Some(why) = correction(&scoped_tokens(&all, rambling)) {
                return Gated {
                    kind: Kind::Command,
                    why,
                };
            }
            if first_clause_q || ends_q {
                return Gated {
                    kind: Kind::Question,
                    why: "question",
                };
            }
            let words = skip_lead(&all);
            let scope: &[String] = if rambling {
                &all[all.len() - TAIL_WORDS..]
            } else {
                &all
            };
            // A request can sit behind a statement: "the volume is too much reduce it", "ankey is
            // not responding kill it", "whatsapp is to be opened please".
            if let Some(why) = buried_request(scope) {
                return Gated {
                    kind: Kind::Command,
                    why,
                };
            }
            if rambling {
                return Gated {
                    kind: Kind::Remark,
                    why: "ramble without a request in its tail",
                };
            }
            if words.first().is_some_and(|w| ACK.contains(&w.as_str())) {
                return Gated {
                    kind: Kind::Remark,
                    why: "acknowledgement",
                };
            }
            // A bare name or short phrase ("whatsapp", "dark mode"): let the planner decide.
            let switch_like = words.len() <= 6
                && words
                    .last()
                    .is_some_and(|w| matches!(w.as_str(), "on" | "off"));
            if (words.len() <= 4 || switch_like) && !starts_declarative(words) {
                return Gated {
                    kind: Kind::Command,
                    why: "short phrase",
                };
            }
            Gated {
                kind: Kind::Remark,
                why: "statement without a request",
            }
        }
    }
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

/// Words after a verb that make it an instruction about something ("reduce it", "switch on").
const OBJECT_NEXT: &[&str] = &[
    "it",
    "this",
    "that",
    "them",
    "these",
    "those",
    "the",
    "my",
    "a",
    "an",
    "me",
    "on",
    "off",
    "up",
    "down",
    "to",
    "out",
    "in",
    "all",
    "everything",
    "volume",
    "brightness",
];

/// Words that make a verb after them a statement ("I like this", "we open", "he close").
const SUBJECTS: &[&str] = &[
    "i", "we", "you", "they", "he", "she", "it", "who", "which", "that", "to", "will", "would",
    "gonna", "going", "should", "might", "can", "could",
];

/// A request after or inside a statement. Quiet rules: a polite word anywhere; a verb with an
/// object in a sentence that does not start as a statement; in one that does, only a verb deep in
/// the sentence that no subject word leads.
fn buried_request(ws: &[String]) -> Option<&'static str> {
    if ws
        .iter()
        .any(|w| matches!(w.as_str(), "please" | "pls" | "plz" | "kindly"))
    {
        return Some("polite word");
    }
    let decl = starts_declarative(skip_lead(ws));
    for (i, w) in ws.iter().enumerate() {
        if !is_verb(w) {
            continue;
        }
        let next = ws.get(i + 1).map(String::as_str);
        if decl {
            let led = i >= 1 && SUBJECTS.contains(&ws[i - 1].as_str());
            if i >= 2 && !led && next.is_some_and(|n| OBJECT_NEXT.contains(&n)) {
                return Some("request after a statement");
            }
        } else if !(i >= 1 && SUBJECTS.contains(&ws[i - 1].as_str()) && ws[i - 1] != "to") {
            return Some("verb in a request");
        }
    }
    None
}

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

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(t: &str) -> Kind {
        classify(t).kind
    }

    #[test]
    fn the_demo_remark_about_the_agent_is_a_remark_and_a_tail_command_still_runs() {
        // 2026-12-21 phone demo: a 90-word complaint was turned into a tap
        let story = "But and once again it it doesn't even understand that for some reason. I don't know. At one point I I ask it to open um YouTube it does. But when it when I ask it to click on the sec uh I mean while opening the screen obviously it s sorts of feels like he's reading it, but whereas here if I'm click trying to click it, uh I mean asking it to click it on the screen for shots, it's not. I don't know what's the issue, whether it's reading the screen or not or what I I I don't know. But yeah, anyways.";
        assert!(
            narrative_markers(story) >= 6,
            "{}",
            narrative_markers(story)
        );
        assert_eq!(kind(story), Kind::Remark);
        // a story that ends in a plain request is still a request
        let with_request = "Well, it can see. I guess there is a screen recording sort of going on. I guess I don't know. Uh, anyways, uh open shorts.";
        assert_eq!(kind(with_request), Kind::Command);
        // a hint of a request at the end of a story is not enough
        let weak = "I think so most of the time which is being taken is from transferring the data. I don't know if the Wi Fi is being the issue or what, and obviously it feels like it is not the model. Anyways I want to open shorts maybe";
        assert_eq!(kind(weak), Kind::Remark);
        assert_eq!(narrative_markers("open youtube"), 0);
    }

    #[test]
    fn imperatives_and_polite_requests_are_commands() {
        for t in [
            "close the tab",
            "Please open WhatsApp",
            "could you open the camera",
            "can you turn the volume down",
            "uh okay, close the chess game",
            "I want to open Chrome",
            "I need you to close this window",
            "let's open Notes",
            "go ahead and send it",
            "open Safari and then search for cats",
        ] {
            assert_eq!(kind(t), Kind::Command, "{t}");
        }
    }

    #[test]
    fn a_verb_the_list_does_not_know_still_passes_when_it_has_an_object() {
        for t in [
            "highlight the first paragraph with the mouse",
            "squish the window to the left half",
            "yank this into the other tab",
        ] {
            assert_ne!(kind(t), Kind::Remark, "{t}");
        }
        // The shape does not catch statements.
        for t in [
            "the weather is nice today",
            "my battery is low again",
            "no it is fine",
        ] {
            assert_eq!(kind(t), Kind::Remark, "{t}");
        }
    }

    #[test]
    fn a_polite_request_after_noise_passes() {
        for t in [
            "uh c uh could you open App Store",
            "no I asked if you could search Reddit on Chrome for me",
        ] {
            assert_ne!(kind(t), Kind::Remark, "{t}");
        }
        assert_eq!(kind("I think I want to know more about it"), Kind::Remark);
    }

    #[test]
    fn the_demo_remarks_are_remarks_even_right_after_an_action() {
        for t in ["I know it won't, but anyways.", "St I'm still waiting."] {
            for recent in [false, true] {
                let g = classify_in(t, None, -1.5, recent);
                assert_eq!(g.kind, Kind::Remark, "{t} recent={recent}: {}", g.why);
            }
        }
        // a short follow-up that is a correction still is a command
        let g = classify_in("it requires a double click", None, -1.5, true);
        assert_eq!(g.kind, Kind::Command);
    }

    #[test]
    fn remarks_do_no_action() {
        for t in [
            "I'm out.",
            "it's really slow today",
            "that was funny",
            "the planner and the decision should work together",
            "I think the chain is not ready yet",
            "this is great",
            "thanks",
            "yeah it works now",
            "it won't be able to do two things at once",
        ] {
            assert_eq!(kind(t), Kind::Remark, "{t}");
        }
    }

    #[test]
    fn a_correction_that_names_the_action_is_a_command() {
        for t in [
            "Uh I just wanted uh Reddit, not subreddit Reddit. Mm-hmm.",
            "You didn't search Reddit on Chrome.",
            "you did not close my chrome",
            "you forgot to send it",
            "It requires a double click.",
            "that needs a right click",
            "I meant close the other tab",
        ] {
            assert_eq!(kind(t), Kind::Command, "{t}");
        }
    }

    #[test]
    fn a_complaint_that_names_nothing_stays_a_remark() {
        for t in [
            "you did that wrong",
            "that is not what I meant",
            "you didn't do that right",
            "it requires a lot of memory",
            "I said it was fine",
            "I wanted that to work",
            "you never listen",
        ] {
            assert_eq!(kind(t), Kind::Remark, "{t}");
        }
    }

    #[test]
    fn questions_pass_through_as_questions() {
        for t in [
            "what time is it",
            "how do I turn on dark mode",
            "is Safari open?",
            "why is it slow?",
            "the volume is at what?",
        ] {
            assert_eq!(kind(t), Kind::Question, "{t}");
        }
    }

    #[test]
    fn a_long_ramble_is_read_by_its_tail() {
        let ramble = "First of all I would want to close the loop because the chain is not ready to make a demo sort of thing and even if I say so it does not have that much of idea so the planner and the decision should work together I guess in order to have a chain of actions or states in the future";
        assert_eq!(kind(ramble), Kind::Remark);
        let ask = "so the planner and the decision model should work together in order to have a chain of actions or states I guess and then could it please close WhatsApp now";
        assert_eq!(kind(ask), Kind::Command);
        let ask2 = "so the planner and the decision model should work together in order to have a chain of actions or states I guess and then please close WhatsApp now";
        assert_eq!(kind(ask2), Kind::Command);
    }

    #[test]
    fn a_short_statement_right_after_an_action_is_a_follow_up() {
        assert_eq!(
            classify_in("it requires a double click", None, -1.0, true).kind,
            Kind::Command
        );
        assert_eq!(
            classify_in("it is the wrong one", None, -1.0, true).kind,
            Kind::Command
        );
        assert_eq!(
            classify_in("it is the wrong one", None, -1.0, false).kind,
            Kind::Remark
        );
        // A long remark is a remark either way; thanks stays an acknowledgement.
        let long = "it keeps opening the wrong thing and I do not know why";
        assert_eq!(classify_in(long, None, -1.0, true).kind, Kind::Remark);
        assert_eq!(classify_in("thanks", None, -1.0, true).kind, Kind::Remark);
        assert_eq!(
            kind("i want to tweak some stuff on this computer"),
            Kind::Command
        );
    }

    #[test]
    fn short_phrases_are_left_to_the_planner() {
        assert_eq!(kind("dark mode"), Kind::Command);
        assert_eq!(kind("whatsapp"), Kind::Command);
    }

    #[test]
    fn log_prob_demotes_only_weak_commands() {
        // "I'll close it" rests on stated intent: weak.
        assert_eq!(
            classify_with("I'll close it", Some(-3.0), -1.0).kind,
            Kind::Remark
        );
        assert_eq!(
            classify_with("I'll close it", Some(-0.2), -1.0).kind,
            Kind::Command
        );
        assert_eq!(
            classify_with("I'll close it", None, -1.0).kind,
            Kind::Command
        );
        // A plain imperative is never demoted.
        assert_eq!(
            classify_with("close it", Some(-9.0), -1.0).kind,
            Kind::Command
        );
    }

    #[test]
    fn a_polite_question_with_a_verb_is_a_command() {
        assert_eq!(kind("can you open Notes?"), Kind::Command);
        assert_eq!(kind("can you hear me"), Kind::Question);
    }
}
