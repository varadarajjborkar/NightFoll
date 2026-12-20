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
    /// Only narration: do nothing.
    Only,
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
    if keep.is_empty() {
        return Narration::Only;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narration_is_not_a_command() {
        for said in [
            "I'll just pause this.",
            "I need to take a pause because I every Messages which I send, it gets registered.",
            "So you and I'll take a pause after this.",
            "Uh okay, I'm going to take a break.",
        ] {
            assert_eq!(strip_narration(said), Narration::Only, "{said}");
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
}
