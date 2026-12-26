//! Casual words of today, said plainly: "yo hop on Helium real quick" is "open Helium", "crank it
//! up" is the volume, "drop a like on this" likes it. Only the start of a request is read, so what is
//! dictated or told stays as it was, and what a word means depends on the thing it is said of: an
//! app is killed by quitting it, a tab by closing it, the Wi-Fi by turning it off.

/// How people call whom they talk to, and words that only hurry.
const CALLS: &[&str] = &[
    "bro", "bruh", "dude", "fam", "man", "homie", "buddy", "pal", "mate", "chief", "boss", "yaar",
    "bhai", "dawg", "sis", "girl", "yo", "ayo", "hey", "pls", "plz", "please", "rn", "asap", "lol",
    "tho", "though", "ty", "thanks", "real", "quick", "quickly", "already", "again", "now", "then",
];
const LEADS: &[&str] = &[
    "uh", "um", "yo", "ayo", "hey", "ok", "okay", "alright", "aight", "so", "now", "please", "pls",
    "plz", "just", "yeah", "bro", "bruh", "dude", "fam", "man", "and", "then", "well", "oh",
    "like", "quickly", "nah", "no", "actually",
];
/// Openings that ask, longest first.
const OPENINGS: &[&str] = &[
    "could you please",
    "can you please",
    "could you just",
    "can you just",
    "would you",
    "could you",
    "can you",
    "can we",
    "could we",
    "can i",
    "could i",
    "let's",
    "lets",
    "let me",
    "lemme",
    "i wanna",
    "i want to",
    "i gotta",
    "i need to",
    "we gotta",
    "go ahead and",
    "try to",
    "help me",
    "go",
    "we should",
    "ima",
    "i'ma",
];
/// Ways to say open or bring up. The thing follows.
const OPENS: &[&str] = &[
    "pull up",
    "whip out",
    "whip up",
    "boot up",
    "fire up",
    "spin up",
    "crack open",
    "pop open",
    "bust open",
    "load up",
    "start up",
    "bring back up",
    "bring up",
    "throw open",
    "hop on to",
    "hop onto",
    "hop on",
    "hop into",
    "hop over to",
    "jump on to",
    "jump onto",
    "jump on",
    "jump into",
    "jump over to",
    "jump to",
    "slide over to",
    "slide into",
    "slide to",
    "swing over to",
    "head over to",
    "head to",
    "head into",
    "get into",
    "get on",
    "get me on",
    "get me into",
    "get me to",
    "take me to",
    "dive into",
    "switch over to",
    "flip to",
    "flip over to",
    "check on",
    "check out",
    "check",
    "peep",
    "see",
    "look at",
    "give me",
    "gimme",
    "get me",
    "hook me up with",
    "hit me with",
    "hit me up with",
    "show me",
    "roll out",
    "bless me with",
    "grab me",
    "grab",
    "log on to",
    "log into",
    "get up",
    "open up",
];
/// Ways to say end, close or take away.
const ENDS: &[&str] = &[
    "kill off",
    "kill",
    "ditch",
    "yeet out of",
    "yeet",
    "nuke",
    "bin",
    "trash",
    "murder",
    "axe",
    "get out of",
    "hop off of",
    "hop off",
    "bounce out of",
    "bounce from",
    "exit out of",
    "exit from",
    "exit",
    "x out of",
    "x out",
    "shut down",
    "shut off",
    "shut",
    "dip out of",
    "dip from",
    "get rid of",
    "dump",
    "scrap",
    "drop out of",
    "zap",
    "chuck",
    "toss out",
    "toss",
    "smoke",
    "clap",
    "end",
    "lose",
    "close out of",
    "close out",
    "back out of",
    "log off",
    "turn off",
    "cut off",
    "cut",
    "disable",
    "delete",
    "wipe out",
    "wipe",
    "clear out",
    "erase",
    "switch off",
    "flip off",
];
/// Ways to say put aside.
const HIDES: &[&str] = &[
    "stash",
    "tuck away",
    "tuck",
    "put away",
    "park",
    "shove away",
    "move away",
    "drop down",
];
/// Ways to say press.
const PRESSES: &[&str] = &[
    "smack",
    "smash",
    "bang on",
    "bang",
    "whack",
    "mash",
    "punch",
    "slap",
    "boop",
    "poke",
    "peep",
    "check out",
    "tap on",
    "hit up",
    "hit",
    "hop on",
    "hop into",
    "go for",
    "click",
];
/// Switches of the system.
const SWITCHES: &[&str] = &[
    "wifi",
    "wi-fi",
    "bluetooth",
    "dark mode",
    "light mode",
    "night light",
    "night shift",
    "do not disturb",
    "dnd",
    "airplane mode",
    "focus mode",
    "hotspot",
];
/// Words before "chat" that say which one without a name.
const NO_NAME: &[&str] = &[
    "the", "a", "an", "this", "that", "his", "her", "their", "my", "your", "our", "me", "first",
    "second", "third", "fourth", "fifth", "last", "next", "previous", "top", "bottom", "new",
    "other", "group", "same", "latest", "unread",
];
/// Names people shorten.
const SHORT: &[(&str, &str)] = &[
    ("insta", "instagram"),
    ("the gram", "instagram"),
    ("ig", "instagram"),
    ("yt", "youtube"),
    ("fb", "facebook"),
    ("snap", "snapchat"),
    ("the tube", "youtube"),
    ("gpt", "chatgpt"),
    ("vs code", "visual studio code"),
    ("calc", "calculator"),
];

fn norm(w: &str) -> String {
    w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\''))
        .to_lowercase()
        .replace('\u{2019}', "'")
}

/// The words of a request, each as it was written and in its plain form.
struct Said<'a> {
    raw: Vec<&'a str>,
    low: Vec<String>,
}

impl Said<'_> {
    /// Where the words after this phrase start, when the phrase stands at `at`.
    fn after(&self, at: usize, phrase: &str) -> Option<usize> {
        let p: Vec<&str> = phrase.split(' ').collect();
        let here = self.low.get(at..at + p.len())?;
        here.iter()
            .zip(&p)
            .all(|(a, b)| a == b)
            .then_some(at + p.len())
    }

    fn any(&self, at: usize, list: &[&str]) -> Option<usize> {
        list.iter().filter_map(|p| self.after(at, p)).max()
    }

    fn text(&self, from: usize) -> String {
        self.raw[from..]
            .join(" ")
            .trim_end_matches(['.', '!', '?', ','])
            .to_string()
    }
}

/// The thing named, without the small words before it and the hurry after it.
fn thing(t: &str) -> String {
    let mut w: Vec<&str> = t.split_whitespace().collect();
    while w.first().is_some_and(|x| {
        matches!(
            norm(x).as_str(),
            "the" | "my" | "that" | "this" | "your" | "a" | "an" | "some" | "our" | "up" | "damn"
        )
    }) {
        w.remove(0);
    }
    while w.last().is_some_and(|x| {
        let x = norm(x);
        CALLS.contains(&x.as_str())
            || matches!(
                x.as_str(),
                "app" | "browser" | "up" | "open" | "me" | "for" | "back"
            )
    }) {
        w.pop();
    }
    let said = w.join(" ");
    let low = said.to_lowercase();
    SHORT
        .iter()
        .find(|(s, _)| *s == low)
        .map_or(said, |(_, full)| (*full).to_string())
}

/// "All my notes", "these messages": the things in an app, never the app. What is said of them
/// (get rid, wipe) must not end up as an order to the app of that name.
fn speaks_of_things(low: &[String]) -> bool {
    low.iter().any(|w| {
        matches!(
            w.as_str(),
            "all" | "every" | "everything" | "my" | "these" | "those" | "some" | "old"
        )
    })
}

/// The request in plain words, or `None` when nothing casual is in it. `is_app` tells whether a name
/// is an app of this machine.
pub(super) fn plain(text: &str, is_app: &dyn Fn(&str) -> bool) -> Option<String> {
    let mut raw: Vec<&str> = text.split_whitespace().collect();
    // "... real quick", "... rn bro": the end hurries or calls somebody.
    while raw.len() > 1
        && raw
            .last()
            .is_some_and(|w| CALLS.contains(&norm(w).as_str()))
    {
        raw.pop();
    }
    let low: Vec<String> = raw.iter().map(|w| norm(w)).collect();
    let s = Said { raw, low };
    if s.low.is_empty() || s.low.len() > 14 {
        return None;
    }
    let mut at = 0;
    while s.low.get(at).is_some_and(|w| LEADS.contains(&w.as_str())) {
        at += 1;
    }
    // "Scratch that, search Pinterest": what stood before is taken back.
    if let Some(n) = s.any(
        at,
        &["scratch that", "forget that", "never mind that", "nvm"],
    ) {
        if n < s.low.len() {
            return Some(plain(&s.text(n), is_app).unwrap_or_else(|| s.text(n)));
        }
        return None;
    }
    let mut polite = at;
    while let Some(n) = s.any(polite, OPENINGS).filter(|n| *n < s.low.len()) {
        polite = n;
        while s.low.get(polite).is_some_and(|w| w == "just") {
            polite += 1;
        }
    }
    let rest = s.low.get(polite..)?.join(" ");
    // What is said as a whole.
    let whole = match rest.as_str() {
        "crank it up"
        | "crank it"
        | "pump it up"
        | "blast it"
        | "make it louder"
        | "louder"
        | "turn it up"
        | "turn that up"
        | "bump it up"
        | "a bit louder"
        | "it's too quiet"
        | "it's way too quiet"
        | "i can't hear it"
        | "i can't hear anything"
        | "turn it up a notch" => Some("turn the volume up"),
        "turn that down a notch"
        | "turn it down a notch"
        | "tone it down"
        | "make it quieter"
        | "quieter"
        | "it's too loud"
        | "it's way too loud"
        | "that's too loud"
        | "it's so loud"
        | "that's way too loud"
        | "take it down a notch"
        | "bring it down a notch"
        | "keep it down"
        | "turn it down"
        | "turn that down" => Some("turn the volume down"),
        "shush" | "hush" | "shh" | "zip it" | "shut it up" | "shut up" | "shut that up"
        | "silence" | "be quiet" | "kill the sound" | "kill the audio" | "cut the sound"
        | "no sound" => Some("mute the sound"),
        "bounce back" | "back it up" | "back up" | "run it back" | "go back a page"
        | "back up a page" | "take it back" | "one back" => Some("go back"),
        "next one" | "skip this" | "skip this one" | "skip it" | "skip that" | "onto the next"
        | "on to the next one" | "next one up" | "next vid" | "swipe" | "i'm bored next" => {
            Some("next video")
        }
        "shoot it" | "fire it off" | "send it off" | "fire away" | "shoot it over" | "ship it"
        | "let it rip" => Some("send it"),
        "keep it moving"
        | "keep it moving down"
        | "keep going down"
        | "move it down"
        | "further down" => Some("scroll down"),
        _ => None,
    };
    if let Some(p) = whole {
        return Some(p.into());
    }
    // "My eyes hurt, go dark".
    if rest.ends_with("go dark") || rest.ends_with("go dark mode") {
        return Some("turn on dark mode".into());
    }
    // A like, however it is given.
    let like = rest.ends_with(" a like")
        || rest.contains(" like on ")
        || rest.contains("that like")
        || rest.contains("the like button")
        || rest.ends_with("some love")
        || rest == "double tap that"
        || rest == "double tap this";
    let gives = [
        "drop", "smash", "toss", "throw", "show", "give", "hit", "leave", "slap", "double",
    ];
    if like && gives.iter().any(|g| rest.starts_with(g)) {
        return Some("like this video".into());
    }
    if rest.starts_with("sub to ")
        || [
            "hit subscribe",
            "smash subscribe",
            "smash that subscribe button",
            "hit that subscribe button",
        ]
        .contains(&rest.as_str())
        || rest == "follow this channel"
    {
        return Some("click Subscribe".into());
    }
    // What was typed.
    let typed = [
        "what i typed",
        "whatever i typed",
        "that text",
        "the text",
        "what i wrote",
        "my draft",
    ];
    if let Some(n) = s.any(polite, ENDS) {
        if typed.contains(&s.low[n..].join(" ").as_str()) {
            return Some("clear the text field".into());
        }
    }
    // "Get Helium out of my face."
    if s.low.get(polite).is_some_and(|w| w == "get" || w == "keep") {
        for end in [
            " outta my face",
            " out of my face",
            " outta the way",
            " out of the way",
            " off my screen",
            " outta here",
            " out of here",
        ] {
            // "Get out of here!" names nothing that could go.
            let named = rest.find(end).and_then(|i| rest.get(4..i));
            if let Some(named) = named.filter(|t| !t.trim().is_empty()) {
                let t = thing(named);
                if is_app(&t) || t == "window" || t.is_empty() {
                    return Some(if t.is_empty() || t == "window" {
                        "minimize this window".into()
                    } else {
                        format!("minimize {t}")
                    });
                }
            }
        }
        // "Can we get system settings up."
        if rest.ends_with(" up") {
            let t = thing(rest.trim_start_matches("get "));
            if is_app(&t) {
                return Some(format!("open {t}"));
            }
        }
    }
    // Searches.
    for p in [
        "google",
        "look up",
        "dig up some info on",
        "dig up info on",
        "dig up",
        "find out about",
        "search up",
        "look for",
        "bing",
        "check online for",
        "do some digging on",
    ] {
        if let Some(n) = s.after(polite, p).filter(|n| *n < s.low.len()) {
            let mut t = s.text(n);
            if let Some(cut) = t
                .to_ascii_lowercase()
                .strip_suffix(" instead")
                .map(str::len)
            {
                t.truncate(cut);
            }
            if is_app(&format!("google {t}")) || norm(&t) == "it" {
                break;
            }
            return Some(format!("search for {t}"));
        }
    }
    // Music.
    for p in [
        "throw on some",
        "throw on",
        "put on some",
        "put on",
        "bump some",
        "bump",
        "blast some",
        "blast",
        "queue up some",
        "queue up",
        "spin some",
    ] {
        if let Some(n) = s.after(polite, p).filter(|n| *n < s.low.len()) {
            let t = s.text(n);
            let low = t.to_ascii_lowercase();
            if SWITCHES.iter().any(|x| low.contains(x))
                || matches!(low.as_str(), "it" | "that" | "this")
            {
                break;
            }
            let site = [" on youtube", " on yt", " on the tube"]
                .iter()
                .find(|x| low.ends_with(*x));
            // "Throw on a jacket" is no music.
            let music = low.split_whitespace().any(|w| {
                matches!(
                    norm(w).as_str(),
                    "music"
                        | "song"
                        | "songs"
                        | "track"
                        | "tracks"
                        | "beats"
                        | "playlist"
                        | "album"
                        | "tunes"
                        | "lofi"
                        | "mix"
                        | "mixtape"
                        | "radio"
                        | "podcast"
                )
            });
            match site {
                Some(x) => {
                    return Some(format!("search YouTube for {}", &t[..t.len() - x.len()]));
                }
                None if music => return Some(format!("play {t}")),
                None => break,
            }
        }
    }
    // Switches: "kill the wifi", "flip on dark mode", "hit me up with dark mode".
    let of = SWITCHES.iter().find(|x| {
        let r = rest.trim_end_matches(" on").trim_end_matches(" off");
        r.ends_with(*x) || r.ends_with(&x.replace('-', " "))
    });
    if let Some(sw) = of {
        if s.any(polite, ENDS).is_some() {
            return Some(format!("turn off {sw}"));
        }
        if s.any(polite, OPENS).is_some()
            || s.any(
                polite,
                &[
                    "flip on",
                    "throw on",
                    "kick on",
                    "switch on",
                    "put on",
                    "pop on",
                    "bring on",
                ],
            )
            .is_some()
        {
            return Some(format!("turn on {sw}"));
        }
    }
    // "Send WhatsApp to the shadow realm", "send it packing": an app is no message.
    if let Some(n) = s.after(polite, "send").filter(|n| *n < s.low.len()) {
        let end = (n..s.low.len())
            .find(|i| {
                matches!(
                    s.low[*i].as_str(),
                    "to" | "packing" | "away" | "off" | "home"
                )
            })
            .unwrap_or(s.low.len());
        let t = thing(&s.raw[n..end].join(" "));
        if end < s.low.len() && is_app(&t) {
            return Some(format!("quit {t}"));
        }
    }
    // Ends: an app is quit, a tab or a window closed.
    if let Some(n) = s.any(polite, ENDS).filter(|n| *n < s.low.len()) {
        let t = thing(&s.text(n));
        let low = t.to_lowercase();
        let known = matches!(
            s.low[polite].as_str(),
            "close" | "delete" | "turn" | "switch" | "disable" | "cut" | "end" | "erase" | "exit"
        );
        if matches!(low.as_str(), "tab" | "page" | "site" | "window" | "one") {
            return Some(format!(
                "close this {}",
                if low == "window" { "window" } else { "tab" }
            ));
        }
        if low == "comments" || low == "comment section" {
            return Some("close the comments".into());
        }
        if !known && is_app(&t) && !speaks_of_things(&s.low[n..]) {
            return Some(format!("quit {t}"));
        }
    }
    // Put aside.
    if let Some(n) = s.any(polite, HIDES) {
        let t = thing(
            &rest
                .split(' ')
                .skip(n - polite)
                .collect::<Vec<_>>()
                .join(" "),
        );
        let low = t
            .replace(" away", "")
            .replace(" for later", "")
            .replace(" for", "");
        if matches!(low.as_str(), "" | "window" | "away" | "it") {
            return Some("minimize this window".into());
        }
        if is_app(&low) {
            return Some(format!("minimize {low}"));
        }
    }
    // A person: "hit up Tanmay", "open up Pranit's DM".
    for p in [
        "hit up",
        "slide into",
        "holla at",
        "ping",
        "dm",
        "open up",
        "pull up",
        "open",
    ] {
        let Some(n) = s.after(polite, p).filter(|n| *n < s.low.len()) else {
            continue;
        };
        let t = s.text(n);
        let low = t.to_ascii_lowercase();
        let chat = [" dms", " dm", " chat", " texts", " messages"]
            .iter()
            .find(|x| low.ends_with(*x));
        let person = chat.map(|x| {
            let p = t[..t.len() - x.len()].trim();
            p.trim_end_matches("'s")
                .trim_end_matches("\u{2019}s")
                .to_string()
        });
        let a_name = |w: &str| {
            !w.is_empty()
                && w.split(' ').count() <= 3
                && !w.split(' ').any(|x| NO_NAME.contains(&norm(x).as_str()))
        };
        if let Some(who) = person.filter(|w| a_name(w)) {
            return Some(format!("open the chat with {who}"));
        }
        if matches!(p, "hit up" | "holla at" | "ping")
            && !is_app(&thing(&t))
            && s.low.len() - n <= 3
        {
            return Some(format!("open the chat with {t}"));
        }
    }
    // Opens.
    if let Some(n) = s.any(polite, OPENS).filter(|n| *n < s.low.len()) {
        let t = thing(&s.text(n));
        let low = t.to_ascii_lowercase();
        if matches!(
            low.as_str(),
            "fresh tab" | "new tab" | "another tab" | "blank tab"
        ) {
            return Some("open a new tab".into());
        }
        if matches!(low.as_str(), "home" | "home page" | "homepage") {
            return Some("click Home".into());
        }
        if is_app(&t) {
            return Some(format!("open {t}"));
        }
        // "Pull up my chat with Pranit".
        if let Some(i) = low.find("chat with ") {
            return Some(format!("open the {}", &t[i..]));
        }
    }
    // Presses: "smack that first link".
    if let Some(n) = s.any(polite, PRESSES).filter(|n| *n < s.low.len()) {
        let t = s.text(n);
        let low = t.to_lowercase();
        let points = [
            " link", " button", " result", " video", " photo", " picture", " tab", " icon",
            " option", " one",
        ];
        if points.iter().any(|p| low.ends_with(p))
            && !matches!(s.low[polite].as_str(), "click" | "tap" | "hit")
        {
            return Some(format!("click {t}"));
        }
    }
    // A plain request with a casual lead or end: "bruh just open Terminal already".
    let verb = matches!(
        s.low.get(polite).map(String::as_str),
        Some(
            "open" | "close" | "quit" | "search" | "scroll" | "play" | "click" | "minimize" | "go"
        )
    );
    let slang = |w: &str| {
        matches!(
            w,
            "yo" | "ayo"
                | "bro"
                | "bruh"
                | "dude"
                | "fam"
                | "aight"
                | "homie"
                | "dawg"
                | "bhai"
                | "yaar"
        )
    };
    let said_casually = s.low[..at].iter().any(|w| slang(w))
        || text
            .split_whitespace()
            .last()
            .is_some_and(|w| slang(&norm(w)))
        || text.split_whitespace().last().map(norm).as_deref() == Some("already");
    (verb && said_casually && polite < s.low.len()).then(|| s.text(polite))
}

/// Verbs the other rules read. A request that holds one is theirs.
const PLAIN: &[&str] = &[
    "open",
    "close",
    "quit",
    "click",
    "select",
    "press",
    "tap",
    "choose",
    "pick",
    "scroll",
    "search",
    "switch",
    "minimize",
    "maximize",
    "pause",
    "undo",
    "reload",
    "refresh",
    "launch",
    "mute",
    "unmute",
    "zoom",
    "delete",
    "remove",
    "rename",
    "create",
    "type",
    "write",
    "say",
    "tell",
    "reply",
    "message",
    "remind",
    "copy",
    "paste",
    "save",
    "print",
    "move",
    "drag",
    "clicked",
    "opened",
    "closed",
    "scrolling",
    "clicking",
    "opening",
    "stop",
    "wait",
    "add",
    "arrange",
    "change",
    "check",
    "decrease",
    "enable",
    "enter",
    "fill",
    "hide",
    "increase",
    "lower",
    "put",
    "raise",
    "reduce",
    "set",
    "show",
    "stack",
    "start",
    "swap",
    "tick",
    "turn",
    "uncheck",
    "untick",
];

/// Words that carry a value, a time or a condition: a short plain command would lose them.
const EXACT: &[&str] = &[
    "percent",
    "if",
    "unless",
    "until",
    "when",
    "alarm",
    "timer",
    "stopwatch",
    "remind",
    "reminder",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "fifteen",
    "twenty",
    "thirty",
    "forty",
    "fifty",
    "sixty",
    "seventy",
    "eighty",
    "ninety",
    "hundred",
    "half",
    "both",
];

/// Whether the model is asked what these words want: nothing plain is in them, nothing is refused
/// or dictated, and they are no question.
pub(super) fn may_ask(text: &str) -> bool {
    let w: Vec<String> = text
        .split_whitespace()
        .map(norm)
        .filter(|x| !x.is_empty())
        .collect();
    let body: Vec<&str> = w
        .iter()
        .map(String::as_str)
        .skip_while(|x| LEADS.contains(x))
        .collect();
    let asks_back = matches!(
        body.first(),
        Some(
            &("why"
                | "who"
                | "when"
                | "how"
                | "which"
                | "is"
                | "are"
                | "do"
                | "does"
                | "did"
                | "what"
                | "what's"
                | "whats"
                | "who's"
                | "whos"
                | "how's"
                | "when's"
                | "whose")
        )
    );
    (3..=14).contains(&body.len())
        && !asks_back
        && !w.iter().any(|x| {
            PLAIN.contains(&x.as_str())
                || EXACT.contains(&x.as_str())
                || x.chars().any(|c| c.is_ascii_digit())
                || matches!(
                    x.as_str(),
                    "don't" | "not" | "never" | "didn't" | "can't" | "won't" | "isn't"
                )
        })
}

/// Whether the words have the shape of a request: an order ("get Chrome going"), a need ("I need",
/// "I'm done with"), or a search for a thing ("where's my"). "Chrome eats my memory" and "my sister
/// loves Safari" have somebody or something that does it, and ask for nothing.
fn has_the_shape(heard: &[String]) -> bool {
    let w: Vec<&str> = heard
        .iter()
        .map(String::as_str)
        .skip_while(|x| LEADS.contains(x))
        .collect();
    if w.iter().any(|x| {
        matches!(
            *x,
            "was"
                | "were"
                | "had"
                | "did"
                | "used"
                | "yesterday"
                | "ago"
                | "last"
                | "later"
                | "tomorrow"
                | "honestly"
                | "groups"
        )
    }) {
        return false;
    }
    match w.as_slice() {
        ["i" | "we", "need" | "want" | "wanna" | "gotta" | "require", ..]
        | ["i'm" | "im" | "we're", "done" | "finished" | "craving" | "dying", ..]
        | ["i'd", "like" | "love", ..]
        | ["i" | "we", "can" | "can't", "barely" | "hardly", ..]
        | ["where's" | "wheres", ..]
        | ["where", "is" | "did", ..]
        | ["it's" | "its" | "it" | "this" | "that", ..]
        | ["any", "good", ..]
        | ["my", "ears" | "eyes", ..] => true,
        [first, ..] => !matches!(
            *first,
            "i" | "i'm"
                | "i've"
                | "i'd"
                | "i'll"
                | "we"
                | "we're"
                | "he"
                | "she"
                | "they"
                | "you"
                | "you're"
                | "he's"
                | "she's"
                | "they're"
                | "my"
                | "his"
                | "her"
                | "our"
                | "their"
                | "the"
                | "a"
                | "an"
                | "these"
                | "those"
                | "some"
                | "everyone"
                | "nobody"
                | "somebody"
                | "people"
        ),
        [] => false,
    }
}

/// The command the model made of `said`, when it stands for it: the thing in it was named, and an
/// act that can not be taken back was asked for in so many words.
pub(super) fn checked(said: &str, command: &str, is_app: &dyn Fn(&str) -> bool) -> Option<String> {
    let heard: Vec<String> = said.split_whitespace().map(norm).collect();
    let has = |l: &[&str]| {
        heard
            .iter()
            .any(|w| l.iter().any(|x| w == x || x.len() > 4 && w.starts_with(x)))
    };
    let cmd = command.trim().trim_end_matches('.').to_lowercase();
    // What does something is no order: "Helium has been acting up".
    let subject = heard
        .iter()
        .position(|x| !LEADS.contains(&x.as_str()))
        .is_some_and(|i| {
            (1..=2).any(|n| heard.get(i..i + n).is_some_and(|w| is_app(&w.join(" "))))
        });
    let named = |t: &str| {
        let mut w = t.split_whitespace().map(norm).filter(|x| {
            !matches!(
                x.as_str(),
                "the" | "a" | "an" | "for" | "to" | "of" | "on" | "in" | "my" | "with" | "good"
            )
        });
        let mut any = false;
        w.all(|x| {
            any = true;
            heard.iter().any(|h| {
                *h == x || h.trim_end_matches("'s") == x || x.len() > 3 && h.starts_with(&x)
            }) || SHORT
                .iter()
                .any(|(s, f)| *f == x && said.to_lowercase().contains(s))
        }) && any
    };
    let sound = &[
        "ear", "ears", "loud", "louder", "quiet", "volume", "sound", "hear", "noise", "noisy",
        "audio", "music", "peace", "silence", "deaf", "speaker",
    ];
    let whole = match cmd.as_str() {
        "go back" => has(&["back", "previous", "before", "return", "last"]),
        "next video" => has(&[
            "next",
            "skip",
            "mid",
            "boring",
            "bored",
            "onward",
            "another",
            "swipe",
            "different",
        ]),
        "scroll down" | "scroll up" => has(&["down", "up", "further", "lower", "higher", "rest"]),
        "mute the sound" | "turn the volume up" | "turn the volume down" => has(sound),
        "close this tab" => has(&["tab", "page", "site"]),
        "close this window" | "minimize this window" => has(&["window", "screen"]),
        "open a new tab" => has(&["tab"]),
        "clear the text field" => has(&["message", "text", "typed", "wrote", "draft", "written"]),
        "send it" => {
            has(&["send", "shoot", "fire", "ship", "sent"])
                && has(&["it", "this", "that", "message"])
                && heard.len() < 6
        }
        _ => false,
    };
    if !has_the_shape(&heard) {
        return None;
    }
    if whole {
        return Some(cmd);
    }
    // One plain command does one thing: "Notes and Mail next to each other" would lose the other.
    let two = heard
        .iter()
        .skip_while(|x| LEADS.contains(&x.as_str()))
        .any(|x| x == "and");
    if two {
        return None;
    }
    let object = |v: &str| {
        cmd.strip_prefix(v)
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
    };
    // "This Wi-Fi is trash" is an opinion.
    let opinion = heard.iter().any(|w| {
        matches!(
            w.as_str(),
            "is" | "was"
                | "are"
                | "were"
                | "sucks"
                | "looks"
                | "feels"
                | "love"
                | "loves"
                | "like"
                | "likes"
                | "hate"
                | "hates"
                | "honestly"
                | "sounds"
                | "seems"
        )
    });
    // An app that is ended may hold work: the words have to speak of an end.
    let ends = has(&[
        "done", "finished", "enough", "bye", "goodbye", "rid", "misery", "welcome", "banish",
        "over", "packing", "gone", "leave", "sick", "tired", "farewell", "begone", "dismiss",
        "retire",
    ]);
    if let Some(t) = object("quit ") {
        // "I'm over WhatsApp groups" is about something else.
        let app = thing(&t);
        let last = said.to_lowercase();
        let last = thing(last.trim_end_matches(['.', '!', '?']));
        let is_last = last.ends_with(&app.to_lowercase());
        let order = !heard.iter().any(|w| w == "i'm" || w == "i" || w == "im");
        return (ends
            && !opinion
            && !speaks_of_things(&heard)
            && is_app(&app)
            && named(&app)
            && (is_last || order))
            .then_some(cmd);
    }
    if let Some(t) = object("open ").or_else(|| object("minimize ")) {
        let person = t.starts_with("the chat with ") && named(&t["the chat with ".len()..]);
        return (person || !subject && is_app(&thing(&t)) && named(&thing(&t)) && !opinion)
            .then_some(cmd);
    }
    if let Some(t) = object("turn on ").or_else(|| object("turn off ")) {
        let known = SWITCHES
            .iter()
            .any(|s| t.replace('-', "") == s.replace('-', ""));
        return (known && !opinion && named(&t.replace("wi-fi", "wifi"))).then_some(cmd);
    }
    for v in ["search for ", "search ", "play ", "click "] {
        if let Some(t) = object(v) {
            return (named(&t) && !opinion).then_some(cmd);
        }
    }
    None
}

/// Something told of somebody, or said for its own sake: "he totally ghosted me on WhatsApp".
pub(super) fn is_banter(text: &str) -> bool {
    let w: Vec<String> = text.split_whitespace().map(norm).collect();
    let Some(first) = w.iter().find(|x| !LEADS.contains(&x.as_str())) else {
        return false;
    };
    let told = matches!(
        first.as_str(),
        "he" | "she" | "they" | "he's" | "she's" | "they're"
    );
    // "I spent all night on Helium", "we met on WhatsApp".
    let second = w
        .iter()
        .skip_while(|x| LEADS.contains(&x.as_str()))
        .nth(1)
        .map_or("", String::as_str);
    let past = matches!(first.as_str(), "i" | "we")
        && (second.len() > 4 && second.ends_with("ed")
            || matches!(
                second,
                "spent"
                    | "met"
                    | "saw"
                    | "was"
                    | "were"
                    | "had"
                    | "went"
                    | "got"
                    | "lost"
                    | "love"
                    | "hate"
                    | "found"
                    | "made"
                    | "left"
                    | "sent"
                    | "told"
            ));
    (told || past) && !super::evidence::clearly_asks(text)
}

/// A remark about an app: "WhatsApp keeps blowing up today". Its name first is no order to it.
pub(super) fn is_about_an_app(text: &str, is_app: &dyn Fn(&str) -> bool) -> bool {
    let w: Vec<String> = text.split_whitespace().map(norm).collect();
    let from = w
        .iter()
        .take_while(|x| {
            LEADS.contains(&x.as_str()) || matches!(x.as_str(), "that" | "this" | "the")
        })
        .count();
    // "The email is devika at example dot org" fills in a form.
    let a_thing = from > 0 && w[from - 1] == "the";
    let refused = w
        .iter()
        .any(|x| x.ends_with("n't") || x == "not" || x == "please");
    !refused
        && !a_thing
        && !text.trim_end().ends_with('?')
        && w.len() > from + 3
        && (1..=2).any(|n| {
            w.get(from..from + n).is_some_and(|a| is_app(&a.join(" ")))
                && w.get(from + n).is_some_and(|v| {
                    matches!(
                        v.as_str(),
                        "is" | "keeps"
                            | "has"
                            | "was"
                            | "looks"
                            | "sucks"
                            | "feels"
                            | "seems"
                            | "eats"
                            | "crashed"
                            | "crashes"
                            | "saved"
                            | "gives"
                            | "gave"
                            | "makes"
                            | "made"
                            | "takes"
                            | "took"
                            | "got"
                            | "used"
                    )
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(t: &str) -> Option<String> {
        let apps = [
            "helium",
            "whatsapp",
            "chrome",
            "google chrome",
            "notes",
            "calculator",
            "terminal",
            "system settings",
            "safari",
            "instagram",
        ];
        plain(t, &|n| apps.contains(&n.to_lowercase().as_str()))
    }

    fn is(list: &[(&str, &str)]) {
        for (t, want) in list {
            assert_eq!(p(t).as_deref(), Some(*want), "{t}");
        }
    }

    #[test]
    fn an_app_is_opened_and_ended_in_many_words() {
        is(&[
            ("pull up WhatsApp.", "open WhatsApp"),
            ("yo hop on Helium real quick", "open Helium"),
            ("Lemme see my notes app", "open notes"),
            ("Can we get System Settings up?", "open system settings"),
            ("bruh just open Terminal already", "open Terminal"),
            ("kill WhatsApp", "quit WhatsApp"),
            ("yeet out of Terminal", "quit Terminal"),
            ("send WhatsApp to the shadow realm", "quit WhatsApp"),
            ("Get Helium outta my face", "minimize helium"),
            ("stash this window for now", "minimize this window"),
            ("open up insta", "open instagram"),
        ]);
    }

    #[test]
    fn a_word_means_what_its_thing_makes_it_mean() {
        is(&[
            ("kill the wifi", "turn off wifi"),
            ("kill this tab", "close this tab"),
            ("nuke what I typed", "clear the text field"),
            ("kill the sound", "mute the sound"),
            ("hit me up with dark mode", "turn on dark mode"),
            ("hit up Tanmay", "open the chat with Tanmay"),
            ("smack that first link", "click that first link"),
            ("drop a like on this", "like this video"),
        ]);
    }

    #[test]
    fn searches_and_music() {
        is(&[
            (
                "google cheap flights to Goa",
                "search for cheap flights to Goa",
            ),
            ("look for Spotify instead", "search for Spotify"),
            ("Nah scratch that, search Pinterest", "search Pinterest"),
            ("throw on some lofi on YouTube", "search YouTube for lofi"),
        ]);
    }

    #[test]
    fn a_guess_of_the_model_is_checked() {
        let is_app =
            |n: &str| ["whatsapp", "helium", "chrome"].contains(&n.to_lowercase().as_str());
        for (said, cmd) in [
            ("get Chrome going", "open Chrome"),
            ("I'm done with WhatsApp", "quit WhatsApp"),
            ("put WhatsApp out of its misery", "quit WhatsApp"),
            ("I need Helium up rn", "open Helium"),
            ("give me some peace and quiet", "mute the sound"),
            ("this one's mid, next", "next video"),
            (
                "find me a good biryani place",
                "search for a good biryani place",
            ),
            ("buzz Pranit", "open the chat with Pranit"),
            ("start over with this message", "clear the text field"),
        ] {
            assert!(checked(said, cmd, &is_app).is_some(), "{said} -> {cmd}");
        }
        for (said, cmd) in [
            ("send WhatsApp to the shadow realm", "send it"),
            ("I'm gonna hop off soon", "quit"),
            ("I'm gonna hop off soon", "quit WhatsApp"),
            ("I love Helium honestly", "quit Helium"),
            ("WhatsApp is so slow these days", "quit WhatsApp"),
            ("I feel like going on Helium", "quit Helium"),
            ("WhatsApp keeps blowing up today", "quit WhatsApp"),
            ("Chrome eats all my ram", "open Chrome"),
            ("I spent all night on Helium", "quit Helium"),
            ("I'm over WhatsApp groups", "quit WhatsApp"),
            ("the music at the party was so loud", "turn the volume down"),
            ("we met on WhatsApp last year", "open WhatsApp"),
            ("take me home", "go back"),
            ("we should get rid of all the Chrome", "quit Chrome"),
            (
                "I want to see Helium and Chrome at the same time",
                "open Helium",
            ),
            ("this wifi is trash", "turn off wifi"),
            ("she loves that song", "play despacito"),
            ("I'm over this", "close this tab"),
        ] {
            assert_eq!(checked(said, cmd, &is_app), None, "{said} -> {cmd}");
        }
    }

    #[test]
    fn the_model_is_asked_only_where_nothing_plain_is_said() {
        for t in [
            "get Chrome going",
            "I'm done with Terminal",
            "give me some peace and quiet",
        ] {
            assert!(may_ask(t), "{t}");
        }
        for t in [
            "open Mail",
            "please don't click that again",
            "what is on my screen",
            "yeah",
            "type hello there you",
            "I'll close it, there we go",
            "could you increase the volume by twenty percent",
            "so yeah can you reduce the volume by 20 percent",
            "tick check for new messages automatically",
            "check show contact photos",
            "what's the amount on this bill",
            "who's singing this",
            "I need an alarm at seven thirty",
            "put Mosaic Notes on the left and Tidewriter on the right",
            "yeah if the volume goes any higher the neighbour will complain",
            "could you hide Slack",
            "show me some more, something different",
        ] {
            assert!(!may_ask(t), "{t}");
        }
    }

    #[test]
    fn plain_words_and_talk_stay_as_they_were() {
        for t in [
            "open WhatsApp",
            "scroll down",
            "click on Home",
            "open Google Chrome",
            "google chrome",
            "that's fire",
            "kill me now man",
            "bro this song slaps",
            "I'm dead lol",
            "he totally ghosted me on WhatsApp",
            "type yo hop on Helium",
            "delete this chat",
            "close the window",
            "turn off the lights",
            "take me there",
            "check the weather",
            "tell him to kill the engine",
            "select the first photo on the right side",
            "get rid of all my notes",
            "get out of here no way",
            "get outta here",
            "keep out of the way",
            "wipe my notes",
            "open his chat",
            "open the first chat",
            "open me chat",
            "check show contact photos",
        ] {
            assert_eq!(p(t), None, "{t}");
        }
        assert!(is_banter("he totally ghosted me on WhatsApp"));
        assert!(is_banter("I spent all night on Helium"));
        assert!(!is_banter("I need Helium up"));
        assert!(!is_banter("open WhatsApp"));
        let is_app = |n: &str| ["whatsapp", "calculator"].contains(&n);
        assert!(is_about_an_app("WhatsApp keeps blowing up today", &is_app));
        assert!(is_about_an_app("that calculator saved my life", &is_app));
        for t in [
            "WhatsApp is not opening",
            "WhatsApp Pranit that I'm late",
            "is WhatsApp open?",
            "and the calculator is what I need here",
        ] {
            assert!(!is_about_an_app(t, &is_app), "{t}");
        }
    }

    /// Whatever is said, in whatever order and script: the words are read or left, never a crash.
    #[test]
    fn no_words_bring_it_down() {
        let mut vocab: Vec<String> = [
            CALLS, LEADS, OPENINGS, OPENS, ENDS, HIDES, PRESSES, SWITCHES, NO_NAME, PLAIN, EXACT,
        ]
        .concat()
        .iter()
        .map(|x| (*x).to_string())
        .collect();
        vocab.extend(
            "get keep send out of here my face the way off screen up instead chat dm dms with \
             youtube on yt some music lofi like subscribe typed what i that to packing away home \
             İstanbul ŞIK straße 日本語 café's don’t “quoted” 'n' - , . ?! é ẞ ŉ ǰ no not mean \
             scroll down also type side right left again wrong WhatsApp Helium google bing dig it"
                .split_whitespace()
                .map(String::from),
        );
        vocab.extend(
            [
                "out of here",
                "outta my face",
                "out of the way",
                "off my screen",
                "chat with",
                "on youtube",
                "a like",
                "like on",
                "the like button",
                "scratch that",
                "what i typed",
                "to the shadow realm",
            ]
            .map(String::from),
        );
        vocab.sort();
        vocab.dedup();
        let is_app = |n: &str| ["whatsapp", "helium", "notes"].contains(&n.to_lowercase().as_str());
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut roll = |n: usize| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % n as u64) as usize
        };
        for a in &vocab {
            for b in &vocab {
                let _ = plain(&format!("{a} {b}"), &is_app);
            }
        }
        for _ in 0..15_000 {
            let n = 1 + roll(9);
            let said: Vec<&str> = (0..n).map(|_| vocab[roll(vocab.len())].as_str()).collect();
            let sep = [" ", " ", ", ", ". ", "  "][roll(5)];
            let said = said.join(sep);
            let cmd = &vocab[roll(vocab.len())];
            let _ = plain(&said, &is_app);
            let _ = may_ask(&said);
            for v in [
                "open",
                "quit",
                "play",
                "turn off",
                "search for",
                "open the chat with",
            ] {
                let _ = checked(&said, &format!("{v} {cmd}"), &is_app);
            }
            let _ = super::super::textedit::try_words(&said, cmd);
            let _ = is_banter(&said);
            let _ = is_about_an_app(&said, &is_app);
            let _ = super::super::mended::mended(&said, Some("click on Models"));
            let _ = super::super::mended::mended(&said, None);
            let _ = super::super::mended::only_a_number(&said);
            let _ = super::super::mended::is_feedback(&said);
            let _ = nf_screen::region_scroll(&said, Some("scroll down the comments"));
        }
    }
}
