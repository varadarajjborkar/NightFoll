//! The tone of text replies. A planner that cannot act sometimes answers with a quip or denies a
//! thing the agent can do ("I can't sing.", "I won't mate anything.", "I can't send messages for
//! you yet."). The demo of 2026-12-20 found that rude and wrong. Every text reply passes through
//! [`polish`]: a refusal is replaced by what was heard and the closest action, and a denial of a
//! real capability by how to ask for it.

/// Phrases that turn a reply into a refusal.
const DENIALS: &[&str] = &[
    "can't",
    "cannot",
    "can not",
    "can\u{2019}t",
    "unable to",
    "not able to",
    "don't know how",
    "do not know how",
    "won't",
    "will not",
    "won\u{2019}t",
    "i'm not allowed",
    "not allowed to",
    "not capable",
    "no ability",
    "not supported",
    "isn't supported",
    "i can only",
    "can only do",
    "one thing at a time",
    "only one thing",
    "only able to",
];

/// Capabilities the agent has, with the answer that says how to ask for them.
const CAPABILITIES: &[(&[&str], &str)] = &[
    (
        &["send", "message", "text", "reply", "whatsapp", "dm"],
        "I can send messages. Say who it is for and what to say, or say \"send it\" after I type the text.",
    ),
    (
        &["scroll"],
        "I can scroll. Say up or down, or \"next video\".",
    ),
    (
        &["type", "write", "dictate"],
        "I can type for you. Say \"type\" and then the words.",
    ),
    (
        &["click", "press", "tap", "like", "select"],
        "I can click things on the screen. Say what to click.",
    ),
    (
        &["close", "quit", "minimize", "minimise", "maximize", "maximise", "hide", "focus", "switch", "open", "launch", "move", "tab", "window", "app"],
        "I can do that. Say which app or window you mean.",
    ),
    (
        &["volume", "brightness", "mute", "screenshot", "search", "play", "pause", "lock", "sleep"],
        "I can do that. Say it again with what you want.",
    ),
];

fn has_word(lower: &str, w: &str) -> bool {
    lower
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .any(|x| x == w || (w.len() >= 4 && x.starts_with(w)))
}

/// The first words of what was said, for "I heard ...".
fn heard(transcript: &str) -> String {
    let t: Vec<&str> = transcript.split_whitespace().collect();
    let mut s = t.iter().take(9).copied().collect::<Vec<_>>().join(" ");
    s = s.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    if t.len() > 9 {
        s.push_str("...");
    }
    s
}

/// Whether the reply refuses or denies something.
pub(crate) fn is_refusal(reply: &str) -> bool {
    let l = reply.to_lowercase();
    // The first sentence decides: "I can't find X. What should I call it?" is a question about
    // a missing thing, not a refusal.
    let first = l.split(['.', '?', '!']).next().unwrap_or("");
    DENIALS.iter().any(|d| first.contains(d))
        && !["find", "see ", "found", "locate", "read ", "reach", "hear"]
            .iter()
            .any(|w| first.contains(w))
}

/// Words that make a sentence a request, wherever they stand.
const COMMAND_WORDS: &[&str] = &[
    "open", "close", "quit", "click", "scroll", "play", "pause", "type", "send", "switch", "go",
    "minimize", "minimise", "maximize", "maximise", "search", "turn", "set", "show", "tell",
    "press", "take", "move", "drag", "like", "launch", "hide", "mute", "unmute", "write", "add",
    "start", "stop", "reload", "refresh", "find", "make", "put", "bring", "reopen", "select",
    "please", "what", "how", "why", "when", "where", "who",
];

fn words_of(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '\u{2019}')
        .filter(|w| !w.is_empty())
        .map(|w| w.replace('\u{2019}', "'"))
        .collect()
}

/// A remark about the agent or the demo ("it won't be able to do two things", "it's clicking if
/// you could hear"): a statement about it or the situation, with no request in it. A reply to
/// that is neutral, never a claim about what the agent can or cannot do.
pub(crate) fn is_remark(transcript: &str) -> bool {
    let w = words_of(transcript);
    let w: Vec<&str> = w
        .iter()
        .map(String::as_str)
        .skip_while(|x| {
            matches!(
                *x,
                "uh" | "um"
                    | "okay"
                    | "ok"
                    | "so"
                    | "well"
                    | "oh"
                    | "yeah"
                    | "and"
                    | "but"
                    | "hmm"
                    | "anyway"
                    | "anyways"
            )
        })
        .collect();
    let Some(first) = w.first() else {
        return false;
    };
    let asks = w
        .windows(2)
        .any(|p| matches!(p[0], "could" | "can" | "would" | "will") && p[1] == "you");
    if transcript.trim_end().ends_with('?') || asks || w.iter().any(|x| COMMAND_WORDS.contains(x)) {
        return false;
    }
    matches!(
        *first,
        "it" | "it's"
            | "its"
            | "that"
            | "that's"
            | "this"
            | "this's"
            | "he"
            | "she"
            | "they"
            | "you're"
            | "youre"
            | "you"
            | "there"
            | "there's"
    ) || w.len() >= 3 && w[..3].contains(&"it's")
}

/// What is left of a transcript once first-person narration is dropped.
#[derive(Debug, PartialEq)]
pub(crate) enum Narration {
    /// Nothing to drop.
    None,
    /// Narration then a request: act on the request.
    Rest(String),
}

/// Whether one sentence is the speaker talking about what they will do ("I'll just pause this",
/// "I need to take a pause because ...", "so you and I'll take a pause after this"), not asking
/// for it. Needs a first-person opener and a verb that is talk, not an action on the computer.
fn is_narration_sentence(sentence: &str) -> bool {
    let w = words_of(sentence);
    let w: Vec<&str> = w
        .iter()
        .map(String::as_str)
        .skip_while(|x| {
            matches!(
                *x,
                "uh" | "um"
                    | "okay"
                    | "ok"
                    | "so"
                    | "well"
                    | "oh"
                    | "yeah"
                    | "and"
                    | "but"
                    | "anyways"
                    | "anyway"
                    | "you"
                    | "hmm"
            )
        })
        .filter(|x| !matches!(*x, "just" | "also" | "now" | "gonna"))
        .collect();
    if w.iter()
        .any(|x| matches!(*x, "please" | "could" | "can" | "would"))
    {
        return false;
    }
    let verb = match w.as_slice() {
        ["i'll" | "we'll", verb, ..]
        | ["i" | "we", "will", verb, ..]
        | ["i'm", "going", "to", verb, ..]
        | ["i", "am", "going", "to", verb, ..]
        | ["i" | "we", "need" | "have" | "want", "to", verb, ..]
        | ["let", "me", verb, ..] => *verb,
        _ => return false,
    };
    if verb == "take" {
        // "take a pause" is narration, "take a screenshot" is a request.
        return w.iter().any(|x| {
            matches!(
                *x,
                "pause" | "break" | "time" | "moment" | "minute" | "second"
            )
        });
    }
    matches!(
        verb,
        "pause"
            | "wait"
            | "see"
            | "check"
            | "explain"
            | "say"
            | "talk"
            | "think"
            | "look"
            | "stay"
            | "keep"
            | "continue"
    )
}

/// Drop narration sentences from a transcript. A demo narrates while it runs, and "pause" or
/// "take" inside that narration must not become a media key or a click.
pub(crate) fn strip_narration(transcript: &str) -> Narration {
    let sentences: Vec<&str> = transcript
        .split(['.', '?', '!'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let keep: Vec<&str> = sentences
        .iter()
        .copied()
        .filter(|s| !is_narration_sentence(s))
        .collect();
    if keep.len() == sentences.len() {
        return Narration::None;
    }
    // Only narration: nothing else is said, so the whole utterance goes on to be read.
    if keep.is_empty() {
        return Narration::None;
    }
    Narration::Rest(keep.join(". "))
}

/// A short statement that reads like text to write, not a request: it starts with the speaker
/// ("I'll be sending you soon"), has no command word and is short. Right after the agent typed a
/// message, it is probably more of that message.
pub(crate) fn is_dictation(transcript: &str) -> bool {
    let w = words_of(transcript);
    let w: Vec<&str> = w
        .iter()
        .map(String::as_str)
        .skip_while(|x| {
            matches!(
                *x,
                "uh" | "um" | "and" | "also" | "add" | "in" | "okay" | "ok"
            )
        })
        .collect();
    if w.len() < 3
        || w.len() > 16
        || w.iter().any(|x| COMMAND_WORDS.contains(x))
        || w.windows(2)
            .any(|p| matches!(p[0], "could" | "can" | "would") && p[1] == "you")
    {
        return false;
    }
    matches!(
        w[0],
        "i" | "i'll"
            | "i'm"
            | "i've"
            | "i'd"
            | "we"
            | "we'll"
            | "we're"
            | "my"
            | "let"
            | "this"
            | "thanks"
            | "thank"
            | "hope"
            | "sorry"
            | "see"
            | "talk"
            | "will"
            | "just"
    )
}

/// The text to offer to type from a dictation-like transcript: "Add in, X" is X.
pub(crate) fn dictation_text(transcript: &str) -> String {
    let t = transcript.trim();
    let lower = t.to_lowercase();
    for lead in ["add in,", "add in", "also add", "and add", "add"] {
        if lower.starts_with(lead) {
            return t[lead.len()..]
                .trim()
                .trim_matches(|c| c == ',' || c == '.')
                .trim()
                .to_string();
        }
    }
    t.trim_end_matches('.').trim().to_string()
}

/// A short yes.
pub(crate) fn is_yes(transcript: &str) -> bool {
    let w = words_of(transcript);
    !w.is_empty()
        && w.len() <= 4
        && w.iter().all(|x| {
            matches!(
                x.as_str(),
                "yes"
                    | "yeah"
                    | "yep"
                    | "yup"
                    | "sure"
                    | "okay"
                    | "ok"
                    | "please"
                    | "do"
                    | "it"
                    | "add"
                    | "that"
                    | "go"
                    | "ahead"
                    | "right"
                    | "correct"
                    | "uh"
                    | "um"
            )
        })
        && w.iter().any(|x| {
            matches!(
                x.as_str(),
                "yes" | "yeah" | "yep" | "yup" | "sure" | "okay" | "ok" | "add" | "do" | "go"
            )
        })
}

/// The reply to show for `reply`, given what was said. Questions and ordinary answers pass
/// unchanged.
pub(crate) fn polish(reply: &str, transcript: &str) -> String {
    let reply = reply.trim();
    if reply.is_empty() {
        return "I did not catch that. What would you like me to do?".into();
    }
    // A remark about the agent gets a neutral acknowledgement, whatever the model said: it must
    // never claim a limit ("I can only do one thing at a time") or answer a joke with a quip.
    if is_remark(transcript) && !reply.ends_with('?') {
        return "Okay.".into();
    }
    if is_remark(transcript) {
        return "Okay. What would you like me to do?".into();
    }
    // An apology or a promise says nothing: a short acknowledgement stands for it.
    let low = reply.to_lowercase();
    if ["i'm sorry", "i am sorry", "sorry", "i apologi"]
        .iter()
        .any(|p| low.starts_with(p))
    {
        return "Okay.".into();
    }
    if !is_refusal(reply) {
        return reply.to_string();
    }
    let l = reply.to_lowercase();
    // A denial of something the agent can do: say how to ask. The thing denied is in the first
    // sentence of the reply; a bare "I can't do that" falls back to what was asked.
    let first = l.split(['.', '?', '!']).next().unwrap_or("");
    let generic = ["do that", "do this", "do it", "help with"]
        .iter()
        .any(|g| first.contains(g));
    let subject = if generic {
        transcript.to_lowercase()
    } else {
        first.to_string()
    };
    for (words, how) in CAPABILITIES {
        if words.iter().any(|w| has_word(&subject, w)) {
            return (*how).to_string();
        }
    }
    // A quip or a refusal of something that is not a task ("I can't sing"): what was heard and
    // the way back to a request.
    let h = heard(transcript);
    if h.is_empty() {
        "What would you like me to do?".into()
    } else {
        format!("I heard \"{h}\". What would you like me to do?")
    }
}

/// What to do with a planner reply that has no calls.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Show this text.
    Say(String),
    /// Say nothing: the speaker asked the agent nothing, or the answer rests on nothing seen.
    Silent,
}

/// Words that open a question.
const QUESTION_WORDS: &[&str] = &[
    "what", "why", "how", "when", "where", "who", "which", "is", "are", "do", "does", "did",
    "should", "has", "have", "was", "were", "am",
];

/// Words in front of a request that are not part of it.
const LEAD: &[&str] = &[
    "uh",
    "um",
    "uhh",
    "umm",
    "okay",
    "ok",
    "so",
    "well",
    "oh",
    "yeah",
    "and",
    "but",
    "hey",
    "please",
    "kindly",
    "could",
    "can",
    "would",
    "will",
    "you",
    "just",
    "now",
    "then",
    "also",
    "actually",
    "anyways",
    "anyway",
    "alright",
    "let's",
    "lets",
    "nightfoll",
    "go",
    "ahead",
];

/// Words a statement opens with: pronouns, determiners, conjunctions, reactions.
const STATEMENT_OPENERS: &[&str] = &[
    "i",
    "i'm",
    "i'll",
    "i've",
    "i'd",
    "it",
    "it's",
    "that",
    "that's",
    "this",
    "he",
    "she",
    "they",
    "we",
    "you're",
    "there",
    "there's",
    "my",
    "the",
    "a",
    "an",
    "because",
    "since",
    "if",
    "as",
    "yes",
    "no",
    "right",
    "oh",
    "wow",
    "nice",
    "good",
    "great",
    "thanks",
    "thank",
    "sorry",
    "maybe",
    "anyone",
    "everyone",
    "someone",
    "so",
    "like",
    "its",
    "his",
    "her",
    "our",
    "their",
    "these",
    "those",
    "what's",
    "who",
    "not",
    "never",
    "always",
    "sometimes",
    "honestly",
    "basically",
];

/// Whether a clause of the transcript opens with a verb that asks the agent to act, or says what
/// the speaker wants done ("I wanted to open ...").
fn clause_is_request(clause: &str) -> bool {
    let w = words_of(clause);
    let mut i = 0;
    // "on my phone swipe it away": the device the request is for comes first.
    if w.first().map(String::as_str) == Some("on")
        && w.iter().take(4).any(|x| {
            matches!(
                x.as_str(),
                "phone" | "mac" | "computer" | "laptop" | "device"
            )
        })
    {
        i = w
            .iter()
            .take(4)
            .position(|x| {
                matches!(
                    x.as_str(),
                    "phone" | "mac" | "computer" | "laptop" | "device"
                )
            })
            .map_or(0, |p| p + 1);
    }
    while i < w.len() && LEAD.contains(&w[i].as_str()) && w[i] != "go" {
        i += 1;
    }
    let Some(first) = w.get(i).map(String::as_str) else {
        return false;
    };
    // "Penguins are so weird": a thing and what it is like. "Man," calls nobody to do anything.
    if w.get(i + 1).is_some_and(|n| {
        matches!(
            n.as_str(),
            "is" | "are" | "was" | "were" | "looks" | "look" | "seems" | "seem"
        )
    }) || (w.len() == 1 && matches!(first, "man" | "dude" | "bro" | "wow" | "god" | "damn"))
    {
        return false;
    }
    // "Like why would they?" is a filler and a question, "like it" is a request.
    if first == "like" {
        return !w.get(i + 1).is_some_and(|n| {
            QUESTION_WORDS.contains(&n.as_str())
                || matches!(
                    n.as_str(),
                    "i" | "we" | "they" | "he" | "she" | "you" | "there"
                )
        });
    }
    if QUESTION_WORDS.contains(&first) || first == "please" {
        return false;
    }
    // A clause that opens like a statement (a pronoun, a determiner, a conjunction) asks for
    // nothing; one that opens with anything else is a verb first: a command.
    if !STATEMENT_OPENERS.contains(&first) {
        return true;
    }
    // "I want to / I wanted to / I'd like to <verb>"
    let rest: Vec<&str> = w[i..].iter().map(String::as_str).collect();
    let desire = matches!(
        rest.as_slice(),
        ["i", "want" | "wanted" | "need" | "needed", "to", ..]
            | ["i'd" | "i", "like" | "love" | "'d", "to", ..]
            | ["i", "would", "like", "to", ..]
    );
    desire
        && rest
            .iter()
            .skip(3)
            .take(2)
            .any(|x| COMMAND_WORDS.contains(x))
}

/// Whether the transcript asks the agent to do something.
fn asks_for_action(transcript: &str) -> bool {
    transcript
        .split(['.', '?', '!', ',', ';'])
        .any(clause_is_request)
}

/// Whether the transcript puts a question.
fn puts_a_question(transcript: &str) -> bool {
    transcript.split_inclusive(['.', '?', '!']).any(|s| {
        s.trim_end().ends_with('?')
            || words_of(s)
                .iter()
                .find(|x| !LEAD.contains(&x.as_str()))
                .is_some_and(|f| QUESTION_WORDS.contains(&f.as_str()))
    })
}

/// Whether every clause opens like a statement (a pronoun, a determiner, a conjunction), not
/// like a command with a verb first.
fn is_declarative(transcript: &str) -> bool {
    transcript
        .split(['.', '?', '!', ',', ';'])
        .map(words_of)
        .filter(|w| w.len() >= 2)
        .all(|w| {
            w.iter()
                .find(|x| !matches!(x.as_str(), "uh" | "um" | "uhh" | "umm" | "and" | "but"))
                .is_some_and(|f| STATEMENT_OPENERS.contains(&f.as_str()))
        })
}

/// Words too common to show that a reply rests on what was seen.
const PLAIN: &[&str] = &[
    "that", "this", "with", "have", "will", "your", "there", "their", "they", "them", "then",
    "than", "from", "into", "what", "which", "when", "while", "would", "could", "should", "about",
    "just", "only", "also", "here", "been", "being", "does", "doing", "more", "most", "some",
    "such", "very", "like", "make", "made", "much", "many", "over", "under", "using", "used",
    "uses", "lets", "let's", "other", "every", "each", "itself", "basic", "part", "okay", "yeah",
];

fn content_words(text: &str) -> Vec<String> {
    words_of(text)
        .into_iter()
        .filter(|w| w.chars().count() >= 4 && !PLAIN.contains(&w.as_str()))
        .collect()
}

/// Whether a word of the evidence is the word or a form of it.
fn seen_in(w: &str, ev: &[String]) -> bool {
    ev.iter().any(|e| {
        e == w || (w.len() >= 5 && e.len() >= 5 && (e.starts_with(w) || w.starts_with(e.as_str())))
    })
}

/// Names and numbers in a reply: capitalised words that do not open a sentence, and digits.
fn specifics(reply: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut start = true;
    for tok in reply.split_whitespace() {
        let w: String = tok
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase();
        let cap = tok
            .chars()
            .find(|c| c.is_alphanumeric())
            .is_some_and(char::is_uppercase);
        if !w.is_empty() && !start && (cap || w.chars().any(|c| c.is_ascii_digit())) {
            out.push(w);
        }
        start = tok.ends_with(['.', '?', '!']);
    }
    out
}

/// Whether the reply rests on what was heard or seen. A name or number it states must be in the
/// evidence; without one, most of its content words must be. A reply that says things the screen
/// and the conversation do not contain is invented.
fn grounded(reply: &str, evidence: &str) -> bool {
    let ev = words_of(evidence);
    let named = specifics(reply);
    if !named.is_empty() {
        return named.iter().all(|w| seen_in(w, &ev));
    }
    let cw = content_words(reply);
    if cw.is_empty() {
        return true;
    }
    let hit = cw.iter().filter(|w| seen_in(w, &ev)).count();
    hit * 100 >= cw.len() * 60
}

/// Decide what to show for a reply that carries no calls. A reply answers a question put to the
/// agent, from what is on the screen and what was said; an action request that could not be done
/// gets the polished refusal; anything else (a remark, a comment, a rhetorical question) gets no
/// reply, and nothing the screen and history do not support is ever stated.
pub(crate) fn judge(reply: &str, transcript: &str, evidence: &str) -> Verdict {
    let r = reply.trim();
    if r.is_empty() || asks_for_action(transcript) {
        return Verdict::Say(polish(reply, transcript));
    }
    // A clarifying question back to something that sounds like an unfinished command.
    if !puts_a_question(transcript) {
        return if r.ends_with('?') && !is_declarative(transcript) && !is_remark(transcript) {
            Verdict::Say(polish(reply, transcript))
        } else {
            Verdict::Silent
        };
    }
    // A question back ("Which window do you mean?") asserts nothing.
    if r.ends_with('?') && !is_remark(transcript) && !is_declarative(transcript) {
        return Verdict::Say(polish(reply, transcript));
    }
    if grounded(r, &format!("{transcript} {evidence}")) {
        Verdict::Say(polish(reply, transcript))
    } else {
        Verdict::Silent
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remark_about_a_thing_is_no_request() {
        assert!(!asks_for_action("man, penguins are so weird"));
        assert!(!asks_for_action("The lamps look cheap"));
        assert!(asks_for_action("man, close that tab"));
        assert!(asks_for_action("open the page"));
    }

    #[test]
    fn an_apology_or_a_promise_is_only_an_acknowledgement() {
        for reply in [
            "I'm sorry for the frustration. I'll do exactly what you ask.",
            "Sorry, I can't fix that.",
        ] {
            assert_eq!(polish(reply, "get it right"), "Okay.", "{reply}");
        }
    }

    #[test]
    fn narration_before_a_request_is_dropped_and_narration_alone_is_kept_whole() {
        // nothing else is said: the whole utterance is read, never dropped
        for said in [
            "I'll just pause this.",
            "I need to take a pause because I every Messages which I send, it gets registered.",
            "So you and I'll take a pause after this.",
            "Uh okay, I'm going to take a break.",
        ] {
            assert_eq!(strip_narration(said), Narration::None, "{said}");
        }
        assert_eq!(
            strip_narration("I'll just pause this. Uh okay, close the Chess Games."),
            Narration::Rest("Uh okay, close the Chess Games".into())
        );
        for said in [
            "Pause the video.",
            "Could you pause this?",
            "I'll close it.",
            "Please take a screenshot.",
            "I need to open the terminal.",
            "I'll take a screenshot.",
        ] {
            assert_eq!(strip_narration(said), Narration::None, "{said}");
        }
    }

    #[test]
    fn remarks_about_the_agent_get_a_neutral_reply() {
        for (reply, said) in [
            (
                "I can only do one thing at a time. What would you like me to do?",
                "It won't be able to do two things.",
            ),
            (
                "I can't hear, but I can click. What should I click?",
                "Okay, it's it's it's clicking if you could hear, but",
            ),
        ] {
            let p = polish(reply, said);
            assert!(p.starts_with("Okay."), "{p}");
            assert!(!p.contains("can only") && !p.contains("can't hear"), "{p}");
        }
        // A request is not a remark.
        assert!(!is_remark("could you click the button"));
        assert!(!is_remark("close it"));
        assert!(!is_remark("it is slow, can you fix it"));
    }

    #[test]
    fn a_false_limit_is_never_shown() {
        let p = polish(
            "I can only do one thing at a time.",
            "scroll down and like it",
        );
        assert!(!p.to_lowercase().contains("one thing at a time"), "{p}");
    }

    #[test]
    fn dictation_after_typing_is_recognised() {
        assert!(is_dictation("I'll be sending you soon."));
        assert!(is_dictation("Add in, I'll be sending you soon."));
        assert_eq!(
            dictation_text("Add in, I'll be sending you soon."),
            "I'll be sending you soon"
        );
        assert_eq!(
            dictation_text("I'll be sending you soon."),
            "I'll be sending you soon"
        );
        assert!(!is_dictation("open Chrome"));
        assert!(!is_dictation(
            "I'll just pause this. Uh okay, close the Chess Games."
        ));
        assert!(!is_dictation("yes"));
        assert!(is_yes("yes please"));
        assert!(is_yes("yeah add it"));
        assert!(!is_yes("close chrome"));
    }

    #[test]
    fn quips_become_neutral() {
        for (reply, said) in [
            ("I can't sing.", "Oh Helm nan na na na na na."),
            (
                "I won't mate anything. What would you like me to do?",
                "I never asked it to close. You'll now mate.",
            ),
            (
                "I can't repeat swear words. I'll do what you ask.",
                "hmm odd choice of words",
            ),
        ] {
            let p = polish(reply, said);
            assert!(p.starts_with("I heard \""), "{p}");
            assert!(p.ends_with("What would you like me to do?"), "{p}");
            assert!(
                !p.contains("sing") && !p.contains("swear") && !p.contains("mate anything"),
                "{p}"
            );
        }
    }

    #[test]
    fn a_denied_capability_says_how_to_ask() {
        let p = polish(
            "I can't send messages for you yet.",
            "Or could you send that Messages?",
        );
        assert!(p.starts_with("I can send messages"), "{p}");
        let p = polish("I can't scroll right now.", "scroll for me");
        assert!(p.starts_with("I can scroll"), "{p}");
        let p = polish("I cannot do that.", "could you close it");
        assert!(p.starts_with("I can do that"), "{p}");
        // Swearing is typed when the user asks to type it, so it is not a refusal reason.
        let p = polish(
            "I can't repeat swear words.",
            "could you also type what the fuck is going on",
        );
        assert!(!p.contains("swear"), "{p}");
    }

    #[test]
    fn questions_and_answers_pass_unchanged() {
        for r in [
            "Which window do you mean?",
            "Okay.",
            "Which app do you mean, Software Update or Rosetta 2 Updater?",
            "I can't find an app named VS Xcode. What should I call it?",
        ] {
            assert_eq!(polish(r, "anything"), r);
        }
        assert_eq!(
            polish("  ", "x"),
            "I did not catch that. What would you like me to do?"
        );
    }

    #[test]
    fn only_questions_put_to_the_agent_get_a_grounded_answer() {
        let ev = "frontmost: Comet. tabs: YouTube Music, Kaggle, Reddit. screen: Show more, Clear";
        // remarks and statements: silence, whatever the model said
        for (reply, said) in [
            ("Enjoy your meal.", "I'm eating, I'm eating."),
            ("Glad to hear it.", "Oh, it did. It did it did well."),
            (
                "Scrolling is a basic part of using a computer.",
                "Because it can anyone can just scroll any how they want, right? Like why would they?",
            ),
        ] {
            assert_eq!(judge(reply, said, ev), Verdict::Silent, "{said}");
        }
        // a question whose answer is not on the screen or in the history: silence, not a guess
        assert_eq!(
            judge(
                "The tab is locked and can only be moved by the owner.",
                "Is that it okay, why am I not able to move the tab?",
                ev
            ),
            Verdict::Silent
        );
        // a question the screen answers: the answer
        assert!(matches!(
            judge(
                "Kaggle and Reddit are open besides YouTube Music.",
                "which tabs are open?",
                ev
            ),
            Verdict::Say(_)
        ));
        // a question back, and a request that could not be done, are still said
        assert!(matches!(
            judge("Which tab do you mean?", "why is it slow?", ev),
            Verdict::Say(_)
        ));
        assert!(matches!(
            judge(
                "I can't do that.",
                "could you please close the tab named zed",
                ev
            ),
            Verdict::Say(_)
        ));
    }

    #[test]
    fn a_request_hidden_in_a_ramble_is_still_a_request() {
        assert!(asks_for_action(
            "Context is also understanding right now. Uh like understandable. Uh could you please open uh Kaggle quick."
        ));
        assert!(asks_for_action("I wanted to open the settings"));
        assert!(!asks_for_action("I'm eating, I'm eating."));
        assert!(!asks_for_action("why am I not able to move the tab?"));
        assert!(puts_a_question("why is it slow"));
        assert!(!puts_a_question("it is slow."));
    }
}
