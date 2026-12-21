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

fn tokens(text: &str) -> Vec<String> {
    text.replace(['\u{2019}', '\u{2018}'], "'")
        .split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\''))
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

fn is_verb(w: &str) -> bool {
    VERBS.contains(&w)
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
            let wish = bare && !matches!(d[0], "you" | "we" | "we'll");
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

/// Like [`classify_with`], with the context: `recent_action` is true when the agent acted a
/// moment ago. A short statement right after an action is probably a correction or a follow-up
/// ("it requires a double click", "that's the wrong one"), so it is not dropped as a remark.
pub fn classify_in(
    text: &str,
    logprob: Option<f32>,
    min_logprob: f32,
    recent_action: bool,
) -> Gated {
    let g = classify_core(text, logprob, min_logprob);
    if recent_action
        && g.kind == Kind::Remark
        && tokens(text).len() <= FOLLOW_UP_WORDS
        && !matches!(g.why, "acknowledgement" | "empty")
        && !is_aside(&tokens(text))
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
