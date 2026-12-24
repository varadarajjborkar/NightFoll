//! Roundabout wording, said plainly.
//!
//! "Would you mind closing that tab for me?", "the second card, select that" and "search for lofi
//! beats, would you?" ask for the same things as "close that tab", "select the second card" and
//! "search for lofi beats". Every later step reads verbs and names, so the wording is made plain
//! once, here, and nowhere else. Text that is dictated or sent is never touched, and talk that only
//! mentions an action ("we could open Slack later") is no request and stays as it was.

/// Verbs of requests to a computer, with their "-ing" and past forms.
const VERBS: &[(&str, &str, &str)] = &[
    ("open", "opening", "opened"),
    ("close", "closing", "closed"),
    ("click", "clicking", "clicked"),
    ("select", "selecting", "selected"),
    ("press", "pressing", "pressed"),
    ("tap", "tapping", "tapped"),
    ("hit", "hitting", "hit"),
    ("choose", "choosing", "chosen"),
    ("pick", "picking", "picked"),
    ("scroll", "scrolling", "scrolled"),
    ("search", "searching", "searched"),
    ("find", "finding", "found"),
    ("switch", "switching", "switched"),
    ("go", "going", "gone"),
    ("show", "showing", "shown"),
    ("hide", "hiding", "hidden"),
    ("minimize", "minimizing", "minimized"),
    ("minimise", "minimising", "minimised"),
    ("maximize", "maximizing", "maximized"),
    ("maximise", "maximising", "maximised"),
    ("play", "playing", "played"),
    ("pause", "pausing", "paused"),
    ("stop", "stopping", "stopped"),
    ("undo", "undoing", "undone"),
    ("reload", "reloading", "reloaded"),
    ("refresh", "refreshing", "refreshed"),
    ("launch", "launching", "launched"),
    ("quit", "quitting", "quit"),
    ("turn", "turning", "turned"),
    ("set", "setting", "set"),
    ("mute", "muting", "muted"),
    ("unmute", "unmuting", "unmuted"),
    ("zoom", "zooming", "zoomed"),
    ("delete", "deleting", "deleted"),
    ("remove", "removing", "removed"),
    ("rename", "renaming", "renamed"),
    ("create", "creating", "created"),
    ("start", "starting", "started"),
    ("bring", "bringing", "brought"),
    ("reduce", "reducing", "reduced"),
    ("increase", "increasing", "increased"),
    ("raise", "raising", "raised"),
    ("decrease", "decreasing", "decreased"),
];

/// Verbs that press or open the thing they name.
const POINTS: &[&str] = &[
    "open", "close", "click", "select", "press", "tap", "hit", "choose", "pick",
];

/// Openings before a verb. `*` is any one word.
const FRAMES: &[&str] = &[
    "it would be great if you could",
    "it would be nice if you could",
    "it would be good if you could",
    "it would be lovely if you could",
    "it'd be great if you could",
    "it'd be nice if you could",
    "i would be grateful if you could",
    "i was wondering if you could",
    "is there any chance you could",
    "is there a chance you could",
    "any chance you could",
    "any chance you can",
    "would you be able to",
    "are you able to",
    "would you be so kind as to",
    "would you be so kind and",
    "would you kindly",
    "i'd really like you to",
    "i'd like you to",
    "i'd love you to",
    "i would really like you to",
    "i would love you to",
    "i really want you to",
    "i need you to",
    "do me a favour and",
    "do me a favor and",
    "be a * and",
    "the thing to do now is",
    "the next thing to do is",
    "what i want you to do is",
    "what you should do is",
    "why don't you",
    "next up",
    "next thing",
];

/// Openings before a verb in "-ing".
const MINDS: &[&str] = &[
    "would you mind",
    "do you mind",
    "mind",
    "you wouldn't mind",
    "how about",
];

/// Words that open a sentence and carry nothing.
const LEADS: &[&str] = &[
    "uh", "um", "umm", "okay", "ok", "so", "yeah", "now", "alright", "well", "hey", "please", "oh",
    "and", "then", "right", "anyway", "anyways", "just",
];

/// What follows a finished request and is no part of it, longest first.
const TAILS: &[&str] = &[
    "when you get a second",
    "when you get a moment",
    "when you get a minute",
    "when you get a chance",
    "when you have a second",
    "when you have a moment",
    "when you can",
    "whenever you can",
    "if you would",
    "real quick",
    "quickly",
    "if you don't mind",
    "if that's okay",
    "if you could",
    "if you can",
    "would you please",
    "could you please",
    "would you",
    "could you",
    "will you",
    "can you",
    "thank you so much",
    "thank you",
    "thanks a lot",
    "thanks",
    "cheers",
    "please",
    "for me",
    "over here",
    "for a second",
    "for a moment",
];

/// Words that are written or sent as they were said: such a request keeps all of its words.
const DICTATED: &[&str] = &[
    "type",
    "typing",
    "write",
    "writing",
    "dictate",
    "say",
    "saying",
    "send",
    "sending",
    "tell",
    "reply",
    "message",
    "email",
    "tweet",
    "post",
    "comment",
    "paste",
    "called",
    "named",
    "remind",
    "translate",
];

/// Words that may stand between the start of a request and its verb and say nothing about it:
/// "could I get you to", "I'm gonna need you to", "see if you can", "would it be possible to".
const AROUND: &[&str] = &[
    "i",
    "i'm",
    "i'd",
    "i'll",
    "me",
    "we",
    "you",
    "it",
    "it's",
    "could",
    "can",
    "would",
    "will",
    "be",
    "is",
    "are",
    "possible",
    "able",
    "to",
    "get",
    "have",
    "need",
    "want",
    "gonna",
    "going",
    "like",
    "love",
    "really",
    "kindly",
    "please",
    "if",
    "time",
    "see",
    "try",
    "now",
    "just",
    "asking",
    "ask",
    "how",
    "about",
    "don't",
    "why",
    "help",
    "do",
    "a",
    "any",
    "there",
    "way",
    "chance",
    "was",
    "wondering",
    "hoping",
    "shall",
    "maybe",
    "perhaps",
    "for",
    "us",
    "the",
    "and",
    "great",
    "nice",
    "good",
    "of",
    "all",
    "first",
    "let's",
];

/// What people call whom they talk to.
const CALLS: &[&str] = &[
    "mate",
    "buddy",
    "bro",
    "dude",
    "man",
    "pal",
    "boss",
    "friend",
    "dear",
    "sir",
    "computer",
    "assistant",
    "hey",
    "yo",
    "nightfall",
    "folks",
    "guys",
];

/// Where the verb is when only words of [`AROUND`] lead to it and it is the listener who is to
/// act. The speaker's own plans ("I'm going to open"), questions about the past and "you can open
/// it from the menu" are no requests.
fn asked_of_you(low: &[String]) -> Option<usize> {
    let v = low
        .iter()
        .position(|w| base_of(w, |v| v.0).is_some() && !matches!(w.as_str(), "go" | "find"))
        .filter(|&v| (2..=12).contains(&v) && low.len() > v + 1)?;
    let lead: Vec<&str> = low[..v].iter().map(String::as_str).collect();
    if !lead.iter().all(|w| AROUND.contains(w)) {
        return None;
    }
    // Forms every later step knows well stay as they are.
    let known = matches!(
        lead.iter()
            .copied()
            .filter(|w| *w != "please")
            .collect::<Vec<_>>()
            .as_slice(),
        ["can" | "could" | "would" | "will", "you"] | ["i", "want", "you", "to"]
    );
    let to_you = lead.ends_with(&["you", "to"])
        || lead.ends_with(&["you"])
        || lead.ends_with(&["you", "can"])
        || lead.ends_with(&["you", "could"]);
    let nobody = matches!(lead.first(), Some(&"time")) && lead.ends_with(&["to"])
        || lead.ends_with(&["possible", "to"])
        || matches!(lead.as_slice(), ["can" | "could" | "shall", "we"]);
    let other = matches!(lead[0], "you" | "are" | "is" | "was") && !lead.contains(&"chance")
        || lead[0] == "how" && lead.get(1) != Some(&"about")
        || lead[0] == "why" && lead.get(1) != Some(&"don't")
        || lead
            .windows(2)
            .any(|p| p == ["you", "want"] || p == ["you", "going"]);
    (!known && !other && (to_you || nobody)).then_some(v)
}

/// "Mate, close it", "first things first, open Mail", "if it's not too much trouble, scroll up":
/// where the request starts after a few words of its own clause.
fn after_a_lead(raw: &[&str], low: &[String]) -> Option<usize> {
    let cut = (1..low.len().min(9)).find(|&i| raw[i - 1].ends_with(','))?;
    let lead = &low[..cut];
    let skip = low[cut..]
        .iter()
        .take_while(|w| LEADS.contains(&w.as_str()))
        .count();
    let v = cut + skip;
    base_of(low.get(v)?, |v| v.0)?;
    let has = |l: &[&str]| lead.iter().any(|w| l.contains(&w.as_str()));
    let polite = has(&["if"])
        && has(&[
            "trouble", "mind", "possible", "could", "can", "okay", "alright", "time", "would",
            "bother",
        ]);
    let says_more = has(&[
        "when", "once", "after", "before", "until", "unless", "whenever", "because", "never",
        "don't", "said", "says", "told", "he", "she", "they", "in", "on", "at", "from", "under",
        "inside", "with", "next", "for", "is", "was", "are", "that's", "this", "that", "no", "not",
        "wait", "sorry", "if", "tomorrow", "tonight", "later", "mean",
    ]);
    // A name in front is somebody else's request, a verb is a step of its own.
    let named = raw[1..cut]
        .iter()
        .any(|w| w.starts_with(char::is_uppercase) && !w.starts_with('I'))
        || cut == 1 && !CALLS.contains(&lead[0].as_str());
    let step = lead.iter().any(|w| base_of(w, |v| v.0).is_some());
    (low.len() > v + 1 && !named && !step && (polite || !says_more)).then_some(v)
}

/// "Click it, the first one I mean": the thing after the word that stands for it.
fn thing_last(raw: &[&str], low: &[String]) -> Option<String> {
    if !POINTS.contains(&low.first()?.as_str())
        || !matches!(low.get(1)?.as_str(), "it" | "that")
        || !raw[1].ends_with(',')
    {
        return None;
    }
    let end = if low.ends_with(&["i".to_string(), "mean".to_string()]) {
        low.len() - 2
    } else {
        low.len()
    };
    let first = low.get(2)?;
    let clause = base_of(first, |v| v.0).is_some()
        || LEADS.contains(&first.as_str())
        || matches!(
            first.as_str(),
            "i" | "it" | "we" | "you" | "he" | "she" | "no" | "not" | "that's"
        );
    (end > 2 && end <= 14 && !clause)
        .then(|| said(&low[0], &raw[2..end]))
        .flatten()
}

/// "Type desk setup in the search bar and search": a search, not something to be written.
fn typed_search(raw: &[&str], low: &[String]) -> Option<String> {
    let v = low.iter().position(|w| w == "type")?;
    let asks = low[..v]
        .iter()
        .all(|w| LEADS.contains(&w.as_str()) || AROUND.contains(&w.as_str()));
    let at = (v + 2..low.len()).find(|&i| {
        matches!(low[i].as_str(), "in" | "into" | "on")
            && low[i + 1..].iter().take(3).any(|w| w == "search")
    })?;
    let place: Vec<&str> = low[at + 1..]
        .iter()
        .map(String::as_str)
        .filter(|w| !matches!(*w, "uh" | "um" | "the" | "this" | "that"))
        .collect();
    let send = match place.as_slice() {
        ["search", "bar" | "box" | "field", rest @ ..] => rest,
        _ => return None,
    };
    let sends = matches!(
        send,
        [] | ["and", "search"]
            | ["and", "search", "it" | "for"]
            | ["and", "search", "for", "it"]
            | ["and", "press" | "hit", "enter" | "return"]
    );
    // "Lofi be beats", "guitar uh chords": a word begun and said again, and sounds.
    let what: Vec<&str> = (v + 1..at)
        .filter(|&i| {
            let w = low[i].as_str();
            let begun = (2..=3).contains(&w.len())
                && low[i + 1].len() > w.len()
                && low[i + 1].starts_with(w)
                && !matches!(
                    w,
                    "in" | "to"
                        | "an"
                        | "the"
                        | "on"
                        | "so"
                        | "no"
                        | "is"
                        | "it"
                        | "we"
                        | "he"
                        | "me"
                        | "my"
                        | "do"
                        | "go"
                        | "or"
                        | "of"
                        | "for"
                        | "all"
                        | "new"
                        | "how"
                );
            !matches!(w, "uh" | "um") && !(begun && i + 1 < at)
        })
        .map(|i| raw[i])
        .collect();
    (asks && sends && !what.is_empty()).then(|| format!("Search for {}", what.join(" ")))
}

fn norm(w: &str) -> String {
    w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\''))
        .to_lowercase()
        .replace('\u{2019}', "'")
}

fn base_of(
    w: &str,
    form: fn(&(&'static str, &'static str, &'static str)) -> &'static str,
) -> Option<&'static str> {
    VERBS.iter().find(|v| form(v) == w).map(|v| v.0)
}

/// Whether `low` starts with the words of `frame`.
fn starts(low: &[String], frame: &str) -> Option<usize> {
    let f: Vec<&str> = frame.split(' ').collect();
    (low.len() > f.len() && f.iter().zip(low).all(|(a, b)| *a == "*" || a == b)).then_some(f.len())
}

fn no_end(w: &str) -> &str {
    w.trim_end_matches(['.', '?', '!', ','])
}

fn said(verb: &str, rest: &[&str]) -> Option<String> {
    let rest = rest.join(" ");
    let rest = no_end(rest.trim());
    (!rest.is_empty()).then(|| {
        let mut v = verb.to_string();
        v[..1].make_ascii_uppercase();
        format!("{v} {rest}")
    })
}

/// The last sentence of `text` and where it starts. "You see the gear? Click it." counts as one.
fn last_sentence(text: &str) -> usize {
    let mut ends: Vec<usize> = vec![0];
    let mut prev = ' ';
    for (i, c) in text.char_indices() {
        if c.is_whitespace() && matches!(prev, '.' | '?' | '!') && !text[i..].trim().is_empty() {
            ends.push(i + c.len_utf8());
        }
        prev = c;
    }
    let last = ends[ends.len() - 1];
    let Some(&before) = ends.len().checked_sub(2).and_then(|i| ends.get(i)) else {
        return last;
    };
    let low: Vec<String> = text[before..last].split_whitespace().map(norm).collect();
    let skip = low
        .iter()
        .take_while(|w| LEADS.contains(&w.as_str()))
        .count();
    let sees = matches!(low[skip..].first().map(String::as_str), Some("you" | "see"))
        && low[skip..].iter().take(3).any(|w| w == "see")
        && text[before..last].trim_end().ends_with('?');
    if sees {
        before
    } else {
        last
    }
}

/// "it", "that", "this one": what a short second clause points back at.
fn points_back(low: &[String]) -> bool {
    matches!(
        low.iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice(),
        ["it" | "that" | "this"] | ["that" | "this", "one"] | ["on", "it" | "that" | "this"]
    )
}

/// "The second card, select that", "you see the gear? Click it", "what I want is Asha, so open it".
fn thing_first(raw: &[&str], low: &[String]) -> Option<String> {
    let cut = (1..low.len()).rev().find(|&i| {
        raw[i - 1].ends_with([',', '?']) && {
            let j = i + usize::from(low[i] == "so" || low[i] == "and" || low[i] == "just");
            low.get(j).is_some_and(|v| POINTS.contains(&v.as_str())) && points_back(&low[j + 1..])
        }
    })?;
    let verb = low[cut..].iter().find(|w| POINTS.contains(&w.as_str()))?;
    let lead = low[..cut]
        .iter()
        .take_while(|w| LEADS.contains(&w.as_str()))
        .count();
    let head = &low[lead..cut];
    if head.len() == 1 && CALLS.contains(&head[0].as_str()) {
        return None;
    }
    // "There's the gear", "I'd go for the second one", "you see the last tab".
    let skip = [
        "you see",
        "do you see",
        "can you see",
        "see",
        "what i want is",
        "what i need is",
        "there's",
        "there is",
        "here's",
        "i'd go for",
        "i'll go for",
        "i'll take",
        "i'd take",
        "i'd like",
        "i want",
        "i need",
        "look at",
        "it's",
        "that's",
    ]
    .iter()
    .find_map(|f| starts(head, f))
    .unwrap_or(0);
    let thing = &raw[lead + skip..cut];
    let names = &head[skip..];
    // A clause with a verb of its own is not the name of a thing.
    let clause = names.first().is_none_or(|w| {
        base_of(w, |v| v.0).is_some()
            || matches!(
                w.as_str(),
                "i" | "you" | "we" | "he" | "she" | "they" | "it" | "there" | "if" | "when"
            )
    });
    (!clause && names.len() <= 10)
        .then(|| said(verb, thing))
        .flatten()
}

/// "I need the gear clicked", "I want that popup closed".
fn need_done(raw: &[&str], low: &[String]) -> Option<String> {
    let n = starts(low, "i need").or_else(|| starts(low, "i want"))?;
    let end = low.len() - 1;
    let verb = base_of(&low[end], |v| v.2)?;
    let first = low.get(n)?;
    let clause = matches!(first.as_str(), "to" | "you") || base_of(first, |v| v.0).is_some();
    (end > n && !clause && low.len() <= 14 && !raw[..end].iter().any(|w| w.ends_with(',')))
        .then(|| said(verb, &raw[n..end]))
        .flatten()
}

/// Openings that leave a request plain: every later step reads past them.
const PLAIN_OPENINGS: &[&[&str]] = &[
    &["can", "you"],
    &["could", "you"],
    &["would", "you"],
    &["will", "you"],
    &["go", "ahead", "and"],
    &["i", "want", "you", "to"],
];

fn form_of(w: &str) -> Option<&'static str> {
    base_of(w, |v| v.0)
        .or_else(|| base_of(w, |v| v.1))
        .or_else(|| base_of(w, |v| v.2))
}

/// Whether the model is asked what the request is: something may be asked, in words that are not
/// plain. "Open Mail", "could you please click the third one" are plain, and so is talk without
/// any verb of a request; dictated text is never touched, nor is what is refused or taken back.
pub(super) fn is_roundabout(text: &str) -> bool {
    let raw: Vec<&str> = text[last_sentence(text)..].split_whitespace().collect();
    let low: Vec<String> = raw.iter().map(|w| norm(w)).collect();
    if low.len() < 3
        || low.len() > 40
        || low.iter().any(|w| DICTATED.contains(&w.as_str()))
        || !low.iter().any(|w| form_of(w).is_some())
        || refuses(&low)
        || is_told(&low)
    {
        return false;
    }
    let mut at = 0;
    loop {
        let lead = low[at..]
            .iter()
            .take_while(|w| LEADS.contains(&w.as_str()) || *w == "like")
            .count();
        let after = &low[at + lead..];
        let open = PLAIN_OPENINGS
            .iter()
            .find(|o| after.len() > o.len() && o.iter().zip(after).all(|(a, b)| a == b))
            .map_or(0, |o| o.len());
        at += lead + open;
        if lead + open == 0 {
            break;
        }
    }
    let starts_plain = low
        .get(at)
        .is_some_and(|w| base_of(w, |v| v.0).is_some() || OTHER_VERBS.contains(&w.as_str()));
    let rest = &raw[at..];
    let comma = rest.iter().rev().skip(1).any(|w| w.ends_with(','));
    // "... and we're good", "... and take your time".
    let more = low[at..].windows(2).any(|p| {
        p[0] == "and"
            && matches!(
                p[1].as_str(),
                "we" | "we're" | "you" | "you're" | "i" | "i'm" | "that" | "that's" | "take"
            )
    });
    !(starts_plain && !comma && !more && rest.len() <= 16)
}

/// Verbs that open a plain request and are not in [`VERBS`]: "make it start when I log in".
const OTHER_VERBS: &[&str] = &[
    "make", "add", "put", "move", "change", "take", "keep", "give", "get", "let", "drag", "copy",
    "save", "increase", "decrease", "raise", "lower", "book", "check", "read", "look",
];

/// What somebody else said, and what was asked for before and is asked for again: such words mean
/// something only beside what came before them, so they are not restated on their own.
fn is_told(low: &[String]) -> bool {
    let again = low.windows(2).any(|p| {
        matches!(p[0].as_str(), "i" | "he" | "she" | "they" | "who")
            && matches!(
                p[1].as_str(),
                "said" | "says" | "asked" | "told" | "meant" | "wanted"
            )
    });
    let lead = low
        .iter()
        .take_while(|w| LEADS.contains(&w.as_str()))
        .count();
    let no = low.get(lead).is_some_and(|w| w == "no")
        && !matches!(
            low.get(lead + 1).map(String::as_str),
            Some("rush" | "hurry" | "worries" | "problem")
        );
    again || no
}

/// "Don't close that", "it is not opening": nothing is made a command of.
fn refuses(low: &[String]) -> bool {
    low.iter().enumerate().any(|(i, w)| {
        let next = low.get(i + 1).map_or("", String::as_str);
        match w.as_str() {
            // "If it's not too much trouble", "sorry, not that, the other".
            "not" => !matches!(next, "too" | "a" | "that" | "this"),
            "don't" => next != "mind",
            "never" | "won't" | "can't" | "cannot" | "didn't" | "doesn't" | "isn't" | "haven't"
            | "hasn't" | "wasn't" | "aren't" => true,
            _ => false,
        }
    })
}

/// Whether what the model made of `said` may stand for it: a command, and no word in it that was
/// not said but the verb in its plain form.
pub(super) fn stands_for(said: &str, plain: &str) -> bool {
    const SMALL: &[&str] = &[
        "the", "a", "an", "then", "and", "in", "that", "order", "on", "for", "to", "it", "up",
    ];
    let split = |t: &str| -> Vec<String> {
        t.split_whitespace()
            .flat_map(|w| {
                let w = norm(w);
                w.split(|c: char| !(c.is_alphanumeric() || c == '\''))
                    .filter(|x| !x.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    let (heard, out) = (split(said), split(plain));
    let Some(verb) = out.first().and_then(|w| base_of(w, |v| v.0)) else {
        return false;
    };
    // "Look up" is a search and "shut it" closes; any other verb must have been said.
    let verb_said = matches!(verb, "open" | "close" | "search" | "click")
        || heard.iter().any(|w| form_of(w) == Some(verb));
    // "Find Reddit and please close Safari": no act that was asked for is left out.
    let left_out = heard.windows(2).any(|p| {
        matches!(p[0].as_str(), "and" | "then" | "please")
            && base_of(&p[1], |v| v.0).is_some_and(|b| {
                !matches!(b, "go" | "find") && !out.iter().any(|w| form_of(w) == Some(b))
            })
    });
    out.len() > 1
        && verb_said
        && !left_out
        && out[1..].iter().all(|w| {
            heard.contains(w) || SMALL.contains(&w.as_str()) || base_of(w, |v| v.0).is_some()
        })
}

/// Slips of speech recognition that hide what is counted or named: "the fourth a chat" is the
/// fourth chat, "K L M N P" is one word. `None` when there is nothing to mend.
pub(super) fn tidied(text: &str) -> Option<String> {
    const NTH: &[&str] = &[
        "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth",
        "tenth", "last",
    ];
    let raw: Vec<&str> = text.split_whitespace().collect();
    if raw.iter().any(|w| DICTATED.contains(&norm(w).as_str())) {
        return None;
    }
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    let letter = |w: &str| {
        let n = w.trim_end_matches([',', '.', '?', '!']);
        n.chars().count() == 1 && n.chars().all(|c| c.is_ascii_uppercase())
    };
    while i < raw.len() {
        let run = raw[i..].iter().take_while(|w| letter(w)).count();
        if run >= 3 {
            let mut word: String = raw[i..i + run].iter().map(|w| no_end(w)).collect();
            let last = raw[i + run - 1];
            word.push_str(&last[no_end(last).len()..]);
            out.push(word);
            i += run;
            continue;
        }
        // "Minimal p terminal": minimize the terminal, heard badly. No request begins with it.
        if norm(raw[i]) == "minimal"
            && raw[..i]
                .iter()
                .all(|w| LEADS.contains(&norm(w).as_str()) || norm(w) == "mm-hmm")
            && raw
                .get(i + 1)
                .is_some_and(|w| norm(w).chars().count() == 1 || norm(w) == "the")
            && i + 2 < raw.len()
        {
            out.push("minimize the".to_string());
            i += 2;
            continue;
        }
        let stray = matches!(norm(raw[i]).as_str(), "a" | "uh" | "um")
            && i > 1
            && norm(raw[i - 2]) == "the"
            && NTH.contains(&norm(raw[i - 1]).as_str())
            && i + 1 < raw.len();
        if !stray {
            out.push(raw[i].to_string());
        }
        i += 1;
    }
    let out = out.join(" ");
    (out != raw.join(" ")).then_some(out)
}

/// "Enter Brave Browser over there": the words go into a box. "Press enter" and "enter full
/// screen" are something else.
fn entered(raw: &[&str], low: &[String]) -> Option<String> {
    let at = low.iter().position(|w| {
        !LEADS.contains(&w.as_str()) && !matches!(w.as_str(), "can" | "could" | "you")
    })?;
    if low[at] != "enter" {
        return None;
    }
    let mut end = low.len();
    for tail in [
        "in that area",
        "in this area",
        "in there",
        "over there",
        "over here",
        "there",
        "here",
        "please",
    ] {
        let t: Vec<&str> = tail.split(' ').collect();
        if end > at + 1 + t.len() && low[end - t.len()..end].iter().zip(&t).all(|(a, b)| a == b) {
            end -= t.len();
        }
    }
    let what: Vec<&str> = (at + 1..end)
        .filter(|&i| !matches!(low[i].as_str(), "uh" | "um"))
        .map(|i| raw[i])
        .collect();
    let first = norm(what.first()?);
    let other = matches!(
        first.as_str(),
        "full"
            | "fullscreen"
            | "the"
            | "key"
            | "in"
            | "into"
            | "and"
            | "to"
            | "split"
            | "it"
            | "that"
            | "this"
            | "again"
    );
    (!other).then(|| format!("Type {}", no_end(&what.join(" "))))
}

/// A restated request in the form speech recognition writes: a capital first, a full stop last.
pub(super) fn as_heard(plain: &str) -> String {
    let t = no_end(plain.trim());
    let mut c = t.chars();
    c.next()
        .map(|f| format!("{}{}.", f.to_uppercase(), c.as_str()))
        .unwrap_or_default()
}

/// "Go to the orange box and click it": one press on the thing that was named first.
fn go_and_press(raw: &[&str], low: &[String]) -> Option<String> {
    let n = starts(low, "go to")?;
    let and = low.iter().rposition(|w| w == "and").filter(|&a| a > n)?;
    let verb = low.get(and + 1)?;
    let press = matches!(verb.as_str(), "click" | "press" | "tap" | "hit" | "select");
    (press && points_back(&low[and + 2..]))
        .then(|| said(verb, &raw[n..and]))
        .flatten()
}

/// The request in plain words, or `None` when it is plain already or is not one.
pub(super) fn plainly(text: &str) -> Option<String> {
    let start = last_sentence(text);
    let raw: Vec<&str> = text[start..].split_whitespace().collect();
    let low: Vec<String> = raw.iter().map(|w| norm(w)).collect();
    if let Some(p) = typed_search(&raw, &low).or_else(|| entered(&raw, &low)) {
        return Some(format!("{}{p}.", &text[..start]));
    }
    if low.len() < 2 || low.len() > 30 || low.iter().any(|w| DICTATED.contains(&w.as_str())) {
        return None;
    }
    let lead = low
        .iter()
        .take_while(|w| LEADS.contains(&w.as_str()))
        .count();
    // What is thanked for or asked nicely at the end.
    let mut end = low.len();
    let looks = low[lead..]
        .iter()
        .any(|w| matches!(w.as_str(), "search" | "searching" | "find" | "google"));
    while let Some(n) = TAILS.iter().find_map(|t| {
        let t: Vec<&str> = t.split(' ').collect();
        let at = end.checked_sub(t.len()).filter(|&at| at > lead + 1)?;
        // "songs for me" may be what is searched.
        let kept = looks && t == ["for", "me"] || low[at - 1] == "for" || low[at - 1] == "and";
        (!kept && t.iter().zip(&low[at..end]).all(|(a, b)| a == b)).then_some(t.len())
    }) {
        end -= n;
    }
    let (raw, low) = (&raw[..end], &low[..end]);
    let (body, words) = (&raw[lead..], &low[lead..]);
    let taken_back = words.iter().enumerate().any(|(i, w)| {
        let next = words.get(i + 1).map_or("", String::as_str);
        match w.as_str() {
            // "If it's not too much trouble", "if you don't mind".
            "not" => !matches!(next, "too" | "a"),
            "don't" => next != "mind",
            "never" | "wait" | "cancel" | "later" | "when" | "whenever" | "ever" => true,
            _ => false,
        }
    }) && starts(words, "why don't you").is_none();
    let plain = (!taken_back)
        .then(|| {
            let framed = |frames: &[&str],
                              form: fn(
                    &(&'static str, &'static str, &'static str),
                ) -> &'static str| {
                    let n = frames.iter().find_map(|f| starts(words, f))?;
                    let skip = words[n..]
                        .iter()
                        .take_while(|w| {
                            matches!(
                                w.as_str(),
                                "just" | "please" | "quickly" | "maybe" | "uh" | "um"
                            )
                        })
                        .count();
                    let verb = base_of(words.get(n + skip)?, form)?;
                    let mut rest = &body[n + skip + 1..];
                    // "... now": when, and said with the frame.
                    if rest.len() > 1 && rest.last().is_some_and(|w| norm(w) == "now") {
                        rest = &rest[..rest.len() - 1];
                    }
                    said(verb, rest)
                };
            framed(FRAMES, |v| v.0)
                .or_else(|| framed(MINDS, |v| v.1))
                // "Let's search": with a verb that only a computer is asked for.
                .or_else(|| {
                    let on_screen = words.get(1).is_some_and(|v| {
                        matches!(
                            v.as_str(),
                            "search" | "scroll" | "click" | "select" | "press" | "tap"
                        )
                    });
                    on_screen.then(|| framed(&["let's"], |v| v.0)).flatten()
                })
                .or_else(|| need_done(body, words))
                .or_else(|| thing_last(body, words))
                .or_else(|| go_and_press(body, words))
                .or_else(|| thing_first(body, words))
                .or_else(|| {
                    let v = asked_of_you(words).or_else(|| after_a_lead(body, words))?;
                    // What follows the lead may be roundabout itself.
                    let rest = body[v..].join(" ");
                    Some(plainly(&rest).map_or_else(
                        || said(&words[v], &body[v + 1..]).unwrap_or(rest),
                        |p| p.trim_end_matches('.').to_string(),
                    ))
                })
        })
        .flatten();
    let tail = text[start..]
        .trim_end()
        .chars()
        .last()
        .filter(|c| matches!(c, '.' | '!'));
    let out = match plain {
        Some(p) => format!("{}{p}{}", &text[..start], tail.unwrap_or('.')),
        // Only the end was taken off.
        None if end < text[start..].split_whitespace().count() => {
            let kept = raw.join(" ");
            format!("{}{}{}", &text[..start], no_end(&kept), tail.unwrap_or('.'))
        }
        None => return None,
    };
    (out.trim() != text.trim()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundabout_requests_become_plain_ones() {
        for (said, want) in [
            (
                "Go to the orange box and click it.",
                "Click the orange box.",
            ),
            (
                "Type lofi be beats in the search bar and search.",
                "Search for lofi beats.",
            ),
            ("Mate, close it.", "Close it."),
            (
                "Quick one, tap on the first card in the second row.",
                "Tap on the first card in the second row.",
            ),
            ("Alright buddy, open GitHub.", "Open GitHub."),
            ("You know what, scroll it down.", "Scroll it down."),
            (
                "If it's not too much trouble, close this little window.",
                "Close this little window.",
            ),
            ("If you don't mind, open Mail.", "Open Mail."),
            ("Time to click the second one.", "Click the second one."),
            (
                "Could I get you to click the first one?",
                "Click the first one.",
            ),
            (
                "I'm gonna need you to scroll up the chat.",
                "Scroll up the chat.",
            ),
            ("Would it be possible to open Mail?", "Open Mail."),
            ("See if you can close that tab.", "Close that tab."),
            ("How about you open YouTube?", "Open YouTube."),
            ("Mind scrolling up now?", "Scroll up."),
            (
                "Open YouTube quickly when you get a second.",
                "Open YouTube.",
            ),
            (
                "There's the purple box, click that for me.",
                "Click the purple box.",
            ),
            ("I'd go for Ishaan Kadam, click it.", "Click Ishaan Kadam."),
            ("Click it, the first one I mean.", "Click the first one."),
            (
                "Alright, could you please type desk setup in the search uh bar and search?",
                "Search for desk setup.",
            ),
            ("Would you mind closing that tab for me?", "Close that tab."),
            (
                "Search for lofi beats, would you?",
                "Search for lofi beats.",
            ),
            ("Search for songs for me", "Search for songs for me"),
            ("The second card, select that.", "Select The second card."),
            ("You see the first one? Select it.", "Select the first one."),
            (
                "What I want is Rayan Mehta, so click it.",
                "Click Rayan Mehta.",
            ),
            ("Be a star and click Glacier study.", "Click Glacier study."),
            ("Next up, close it, thanks.", "Close it."),
            ("Hey, any chance you could close this?", "Close this."),
            (
                "I need that Sound popup closed, please.",
                "Close that Sound popup.",
            ),
            (
                "Let's search for sourdough bread here now.",
                "Search for sourdough bread here.",
            ),
            (
                "Why don't you close this little window that popped up?",
                "Close this little window that popped up.",
            ),
            ("I'd really like you to open Mail now.", "Open Mail."),
            (
                "It would be great if you could scroll down a bit.",
                "Scroll down a bit.",
            ),
            (
                "There are six profiles here. Would you mind selecting the yellow one?",
                "There are six profiles here. Select the yellow one.",
            ),
            (
                "Next up, open Asha and then Neel, one after the other, thanks.",
                "Open Asha and then Neel, one after the other.",
            ),
        ] {
            assert_eq!(plainly(said).as_deref().unwrap_or(said), want, "{said}");
        }
    }

    #[test]
    fn slips_of_recognition_are_mended() {
        for (said, want) in [
            (
                "Mm-hmm. Um minimal p terminal and open Comet browser.",
                "Mm-hmm. Um minimize the terminal and open Comet browser.",
            ),
            ("click on the fourth a chat", "click on the fourth chat"),
            (
                "the RDS K L M N P, thirty one chat",
                "the RDS KLMNP, thirty one chat",
            ),
        ] {
            assert_eq!(tidied(said).as_deref(), Some(want));
        }
        for t in [
            "open the first tab",
            "give me a second a day",
            "type A B C D",
            "plan A B",
        ] {
            assert_eq!(tidied(t), None, "{t}");
        }
    }

    #[test]
    fn enter_puts_words_into_a_box() {
        for (said, want) in [
            ("Enter um Brave Browser.", "Type Brave Browser."),
            (
                "enter emperor penguin in the address bar",
                "Type emperor penguin in the address bar.",
            ),
            (
                "Please enter Brew browser over there.",
                "Type Brew browser.",
            ),
        ] {
            assert_eq!(plainly(said).as_deref(), Some(want));
        }
        for t in [
            "Enter full screen",
            "press enter",
            "enter the room",
            "enter",
        ] {
            assert!(!plainly(t).unwrap_or_default().starts_with("Type"), "{t}");
        }
    }

    #[test]
    fn the_model_is_asked_only_about_wording_that_is_not_plain() {
        for t in [
            "Open the last email",
            "Okay, could you please select the third one?",
            "Yeah, go ahead and click on the delete button next to Soil report please",
            "Alright, like scroll down",
            "I don't know what this app is. Press the green box.",
            "Yeah.",
            "This is so random honestly",
            "It's not selecting at all.",
            "Don't open up Mail, I'm just saying it aloud.",
            "Type happy birthday, that would be great",
            "Haan, that's what she said, play it again, and then he just left.",
            "And make it start when I log in.",
            "I asked you to open the Ryan Bains chat",
            "no, open the one under search",
            "You haven't clicked on it yet, you know.",
        ] {
            assert!(!is_roundabout(t), "{t}");
        }
        for t in [
            "My hands are full, close that tab.",
            "Go for it, click the third one.",
            "Search guitar chords, that would be great.",
            "Scroll down in the assistant panel and we're good.",
            "I could use you closing the Bluetooth thing.",
        ] {
            assert!(is_roundabout(t), "{t}");
        }
    }

    #[test]
    fn a_restated_request_adds_nothing() {
        for (said, plain) in [
            ("My hands are full, close that tab.", "close that tab"),
            (
                "I could use you selecting the first one.",
                "select the first one",
            ),
            ("Shut the Wi-Fi popup, cheers.", "close the Wi-Fi popup"),
            ("Got it, open A and after that B", "open A and then B"),
        ] {
            assert!(stands_for(said, plain), "{plain}");
        }
        for (said, plain) in [
            ("My hands are full, close that tab.", "close the Safari tab"),
            ("That thing should go", "delete that thing"),
            ("It keeps selecting", "select"),
            (
                "I want Chrome to open Reddit and please close Safari",
                "open Reddit",
            ),
            ("Someone said something", ""),
        ] {
            assert!(!stands_for(said, plain), "{plain}");
        }
    }

    #[test]
    fn plain_requests_talk_and_dictation_stay_as_they_are() {
        for t in [
            "Open the last email",
            "Could you please open YouTube?",
            "We could launch Slack after the meeting, I guess.",
            "Maybe later I will ask you to launch Messages, not now.",
            "The thing is it would be nice if the prompt was a bit smarter.",
            "I think we should close the Bluetooth menu.",
            "Let's open a bakery together.",
            "Would you mind not closing that?",
            "Type happy birthday, thanks",
            "Send her a message that I need the door closed, please",
            "Why don't you ever close the right tab?",
            "I'm going to open the window, it's hot in here.",
            "I want to open a shop one day.",
            "Did you open the file?",
            "You can open it from the menu.",
            "How would you open a jar?",
            "When it finishes, close the window.",
            "Rahul, open the door.",
            "In the sidebar, click Home.",
            "Open Mail, click the first one.",
            "Do you want to close the deal tomorrow?",
            "He said we could open a new branch.",
            "Were you able to close that tab?",
            "He came late, open that",
            "thank you",
            "Yeah.",
            "Is that all you can do?",
        ] {
            assert_eq!(plainly(t), None, "{t}");
        }
    }
}
