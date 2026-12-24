//! Words read before any route: speech that stutters, a bare direction, a request taken back and
//! a wish too vague to act on.

/// Small words the recogniser repeats ("scroll it it up", "on on the logo").
const STUTTER: &[&str] = &[
    "a", "an", "the", "it", "up", "on", "in", "to", "of", "and", "that", "this", "i", "is", "you",
    "can", "down", "at", "my",
];
/// Words before a request that ask for nothing.
const LEAD: &[&str] = &[
    "now",
    "okay",
    "ok",
    "so",
    "yeah",
    "and",
    "then",
    "also",
    "please",
    "just",
    "go",
    "ahead",
    "uh",
    "um",
    "alright",
    "show",
    "me",
    "something",
    "some",
];

fn bare(w: &str) -> String {
    w.trim_matches(|c: char| !(c.is_alphanumeric() || c == '\''))
        .to_lowercase()
}

/// The text without an immediately repeated small word, or `None` when there is none.
pub(super) fn destutter(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut out: Vec<&str> = Vec::with_capacity(words.len());
    for w in &words {
        let again = out.last().is_some_and(|p| {
            // a stop between them ends one sentence: the two are not one stutter
            !p.ends_with(['.', '?', '!'])
                && bare(p) == bare(w)
                && STUTTER.contains(&bare(w).as_str())
        });
        if again {
            out.pop();
        }
        out.push(w);
    }
    (out.len() < words.len()).then(|| out.join(" "))
}

/// "Scroll it up": what is scrolled is the view in hand, not a thing named before.
pub(super) fn scroll_it(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let at = words.windows(3).position(|w| {
        bare(w[0]) == "scroll" && bare(w[1]) == "it" && matches!(bare(w[2]).as_str(), "up" | "down")
    })?;
    // With nothing but lead-ins around it, the direction alone is what is said.
    let asks = |w: &&str| {
        !BEFORE_REQUEST.contains(&bare(w).as_str())
            && !["i", "want", "you", "to", "can", "could", "please"].contains(&bare(w).as_str())
    };
    if !words[..at].iter().any(asks) && words.len() == at + 3 {
        return Some(format!("scroll {}", bare(words[at + 2])));
    }
    let mut out = words;
    out.remove(at + 1);
    Some(out.join(" "))
}

/// Words that may stand before a request in its own sentence.
const BEFORE_REQUEST: &[&str] = &[
    "but", "anyway", "anyways", "so", "yeah", "okay", "ok", "uh", "um", "alright", "and", "well",
];
/// Words by which a request leans on what was said before it.
const LEANS: &[&str] = &[
    "it", "that", "this", "them", "there", "one", "ones", "same", "those", "these", "him", "her",
    "instead", "again", "too",
];

/// "It's so random. Seriously. But anyway, can you open Messages": talk, then a request that
/// stands alone. The request, without its lead-in. `None` when the earlier words ask for
/// something themselves, or the request leans on them.
pub(super) fn after_talk(text: &str) -> Option<String> {
    let mut sentences = Vec::new();
    let mut from = 0;
    for (i, c) in text.char_indices() {
        // A dot inside an address ends nothing.
        let next = text[i + c.len_utf8()..].chars().next();
        if matches!(c, '.' | '?' | '!') && next.is_none_or(char::is_whitespace) {
            sentences.push(text[from..i + c.len_utf8()].trim());
            from = i + c.len_utf8();
        }
    }
    sentences.push(text[from..].trim());
    sentences.retain(|s| s.chars().any(char::is_alphanumeric));
    let (last, before) = sentences.split_last()?;
    let words: Vec<&str> = last.split_whitespace().collect();
    let lead = words
        .iter()
        .take_while(|w| BEFORE_REQUEST.contains(&bare(w).as_str()))
        .count();
    let request = &words[lead..];
    let framed = matches!(
        request
            .iter()
            .take(2)
            .map(|w| bare(w))
            .collect::<Vec<_>>()
            .join(" ")
            .as_str(),
        "can you" | "could you" | "would you" | "will you"
    );
    // Only a request to bring up something it names: a search, a scroll or a click takes its
    // place from what was said before ("the one on the right. Could you scroll up?").
    let named = request.get(2..).is_some_and(|rest| {
        let mut rest = rest.iter().map(|w| bare(w)).skip_while(|w| w == "please");
        matches!(rest.next().as_deref(), Some("open" | "launch")) && rest.next().is_some()
    });
    if before.is_empty()
        || !framed
        || !named
        || request.iter().any(|w| LEANS.contains(&bare(w).as_str()))
        || before.iter().any(|s| super::evidence::clearly_asks(s))
    {
        return None;
    }
    Some(request.join(" "))
}

/// The sentences of `text`, each without the words around its request.
fn plain_sentences(text: &str) -> Vec<Vec<String>> {
    text.split_inclusive(['.', '?', '!'])
        .fold(Vec::<String>::new(), |mut all, part| {
            // A dot inside an address ends nothing.
            let joined = all
                .last()
                .is_some_and(|l| l.ends_with('.') && !part.starts_with(char::is_whitespace));
            match all.last_mut().filter(|_| joined) {
                Some(l) => l.push_str(part),
                None => all.push(part.to_string()),
            }
            all
        })
        .iter()
        .map(|s| {
            s.split_whitespace()
                .map(bare)
                .filter(|w| {
                    !w.is_empty()
                        && !matches!(
                            w.as_str(),
                            "uh" | "um" | "please" | "yeah" | "okay" | "ok" | "so" | "now" | "i'll"
                        )
                })
                .collect::<Vec<_>>()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

/// "Please close Instagram. Uh close Safari.": two short requests of one kind, each with its own
/// thing. Read as one with two parts, where the second would else take the place of the first.
pub(super) fn two_acts(text: &str) -> Option<String> {
    let all = plain_sentences(text);
    let verb = |w: &Vec<String>| {
        matches!(
            w[0].as_str(),
            "open" | "close" | "quit" | "minimize" | "hide"
        )
        .then(|| w[0].clone())
    };
    let first = verb(all.first()?)?;
    let same = (2..=3).contains(&all.len())
        && all.iter().all(|w| {
            verb(w).as_ref() == Some(&first)
                && (2..=5).contains(&w.len())
                && !w.iter().any(|x| LEANS.contains(&x.as_str()) || x == "and")
        });
    let mut names: Vec<&[String]> = all.iter().map(|w| &w[1..]).collect();
    names.dedup();
    (same && names.len() == all.len()).then(|| {
        all.iter()
            .map(|w| w.join(" "))
            .collect::<Vec<_>>()
            .join(" and ")
    })
}

/// "Why did it open a new tab over here? I'm uh okay, close this tab.": talk that ends in a short
/// request complete in itself. `None` when the talk before it asks for something too.
pub(super) fn ends_with_act(text: &str) -> Option<String> {
    let (talk, last) = text
        .trim()
        .trim_end_matches(['.', '!', '?', ' '])
        .rsplit_once([',', '.', '?', '!'])?;
    let w: Vec<String> = last
        .split_whitespace()
        .map(bare)
        .filter(|w| {
            !matches!(
                w.as_str(),
                "" | "uh"
                    | "um"
                    | "please"
                    | "just"
                    | "now"
                    | "okay"
                    | "so"
                    | "could"
                    | "can"
                    | "would"
                    | "you"
            )
        })
        .collect();
    let w: Vec<&str> = w.iter().map(String::as_str).collect();
    let far = matches!(
        w.as_slice(),
        ["scroll", "up" | "down", "all", "the", "way"]
            | ["scroll", "all", "the", "way", "up" | "down"]
            | ["scroll", "all", "the", "way", "up" | "down", _]
            | ["scroll", "to", "the", "top" | "bottom" | "end"]
    );
    // "Nobody asked to click on that. Please close this tab.": only the second half asks.
    let talk = talk
        .split(['.', '?', '!'])
        .filter(|s| {
            let s = format!(" {} ", s.to_lowercase().replace('\u{2019}', "'"));
            ![
                " nobody ",
                " didn't ask ",
                " did not ask ",
                " never asked ",
                " not asking ",
                " wasn't asking ",
            ]
            .iter()
            .any(|n| s.contains(n))
        })
        .collect::<Vec<_>>()
        .join(".");
    let asks = super::evidence::clearly_asks(&talk);
    let act = far
        || matches!(
            w.as_slice(),
            [
                "close" | "reload" | "refresh" | "minimize",
                "this" | "the" | "that",
                "tab" | "window" | "page"
            ]
        );
    (act && !asks).then(|| w.join(" "))
}

/// Addresses as speech-to-text hears them: "github dot form" is "github dot com".
pub(super) fn heard_address(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut hit = false;
    let out: Vec<String> = words
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let com = i > 0
                && bare(words[i - 1]) == "dot"
                && matches!(
                    bare(w).as_str(),
                    "form" | "calm" | "come" | "comb" | "kom" | "gom" | "com."
                );
            if com {
                hit = true;
                let end: String = w
                    .chars()
                    .rev()
                    .take_while(|c| !c.is_alphanumeric())
                    .collect();
                format!("com{}", end.chars().rev().collect::<String>())
            } else {
                (*w).to_string()
            }
        })
        .collect();
    hit.then(|| out.join(" "))
}

/// After a scroll: "even more", "slowly even more", and "scroll up" as it is misheard ("girl up",
/// "scroll off"). `dir` is where the last scroll went, 1 for down.
pub(super) fn scroll_again(text: &str, dir: i64) -> Option<String> {
    let w: Vec<String> = text
        .split_whitespace()
        .map(bare)
        .filter(|w| {
            !matches!(
                w.as_str(),
                "" | "uh" | "um" | "please" | "yeah" | "okay" | "could" | "you" | "and" | "no"
            )
        })
        .collect();
    let w: Vec<&str> = w.iter().map(String::as_str).collect();
    let way = if dir < 0 { "up" } else { "down" };
    // "Scroll down once again", "draw down once again": where to is said, whatever was heard of
    // the verb.
    if let Some(d) = way_again(&w) {
        return Some(format!("scroll {d}"));
    }
    let more = w
        .iter()
        .any(|x| matches!(*x, "more" | "further" | "again" | "going"))
        && w.iter().all(|x| {
            matches!(
                *x,
                "more"
                    | "further"
                    | "again"
                    | "going"
                    | "keep"
                    | "even"
                    | "slowly"
                    | "little"
                    | "bit"
                    | "a"
                    | "some"
                    | "once"
            )
        });
    if more {
        return Some(format!("scroll {way}"));
    }
    match w.as_slice() {
        ["scroll", "off" | "of"] => Some("scroll up".into()),
        [v, d @ ("up" | "down")] if MISHEARD_SCROLL.contains(v) => Some(format!("scroll {d}")),
        _ => None,
    }
}

/// "Scroll" as it is misheard.
const MISHEARD_SCROLL: &[&str] = &[
    "girl",
    "curl",
    "scrawl",
    "school",
    "stroll",
    "skull",
    "roll",
    "crawl",
    "score",
    "squirrel",
    "draw",
    "drawn",
    "drew",
    "troll",
    "scrolls",
    "scrolled",
    "scrolling",
    "growl",
    "screw",
    "scroller",
    "strong",
    "scrap",
    "straw",
    "row",
    "scowl",
];

/// "Down" of "scroll down once again".
fn way_again<'a>(w: &[&'a str]) -> Option<&'a str> {
    let (head, tail) = w.split_at_checked(2)?;
    let again = matches!(
        tail,
        ["again"] | ["once", "again" | "more"] | ["one", "more", "time"] | ["another", "time"]
    );
    match head {
        [v, d @ ("up" | "down")] if again && (*v == "scroll" || MISHEARD_SCROLL.contains(v)) => {
            Some(d)
        }
        _ => None,
    }
}

/// "Scroll up once again", also when nothing was scrolled before.
pub(super) fn scroll_repeated(text: &str) -> Option<String> {
    let w: Vec<String> = text
        .split_whitespace()
        .map(bare)
        .filter(|w| {
            !BEFORE_REQUEST.contains(&w.as_str())
                && !matches!(w.as_str(), "" | "please" | "could" | "can" | "you" | "just")
        })
        .collect();
    let w: Vec<&str> = w.iter().map(String::as_str).collect();
    (w.first() == Some(&"scroll"))
        .then(|| way_again(&w))
        .flatten()
        .map(|d| format!("scroll {d}"))
}

/// The sentences of `text` as they stand. A dot inside an address ends nothing.
fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut from = 0;
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        let next = text[end..].chars().next();
        if matches!(c, '.' | '?' | '!') && next.is_none_or(char::is_whitespace) {
            out.push(text[from..end].trim());
            from = end;
        }
    }
    out.push(text[from..].trim());
    out.retain(|s| s.chars().any(char::is_alphanumeric));
    out
}

/// "Click on uh so now in the left you can see it's on Home. Could you click the icon below?" and
/// "No, no, no. Reduce the sound": a request that was broken off, or a bare no, before the one
/// that is meant. The text without them.
pub(super) fn without_false_start(text: &str) -> Option<String> {
    let all = sentences(text);
    let (last, before) = all.split_last()?;
    if before.is_empty() || !super::evidence::clearly_asks(last) {
        return None;
    }
    let broken = |s: &str| {
        let w: Vec<String> = s.split_whitespace().map(bare).collect();
        let w: Vec<&str> = w
            .iter()
            .map(String::as_str)
            .filter(|x| !matches!(*x, "" | "uh" | "um" | "please"))
            .skip_while(|x| {
                BEFORE_REQUEST.contains(x) || matches!(*x, "exactly" | "could" | "can" | "you")
            })
            .collect();
        let mut rest = match w.as_slice() {
            ["click" | "press" | "tap" | "open" | "select" | "go" | "search", rest @ ..] => rest,
            _ => return false,
        };
        while let ["on" | "to" | "the" | "for" | "a", more @ ..] = rest {
            rest = more;
        }
        matches!(
            rest,
            [
                "so" | "well" | "wait" | "okay" | "actually" | "no" | "sorry" | "hmm" | "yeah",
                _,
                ..
            ] | [
                "now",
                "in" | "you" | "we" | "it" | "it's" | "there" | "here",
                ..
            ]
        )
    };
    // What leans on the words before it keeps them.
    let leans = last
        .split_whitespace()
        .any(|w| LEANS.contains(&bare(w).as_str()));
    let bare_no = |s: &str| {
        !leans
            && s.split_whitespace().map(bare).any(|w| w == "no")
            && s.split_whitespace().map(bare).all(|w| {
                w == "no"
                    || BEFORE_REQUEST.contains(&w.as_str())
                    || matches!(w.as_str(), "" | "nope" | "nah" | "oh" | "hey" | "sorry")
            })
    };
    let kept: Vec<&str> = all
        .iter()
        .copied()
        .enumerate()
        .filter(|(i, s)| i + 1 == all.len() || !(broken(s) || bare_no(s)))
        .map(|(_, s)| s)
        .collect();
    (kept.len() < all.len()).then(|| kept.join(" "))
}

/// What was said after "Open what?" or "Search for what?", when it is only the thing that was
/// missing: a name, no request of its own and no yes or no.
pub(super) fn the_missing_name(text: &str) -> Option<String> {
    let w: Vec<&str> = text
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !(c.is_alphanumeric() || matches!(c, '+' | '#' | '&'))))
        .filter(|w| !w.is_empty())
        .skip_while(|w| {
            let w = w.to_lowercase();
            BEFORE_REQUEST.contains(&w.as_str())
                || matches!(w.as_str(), "for" | "the" | "it's" | "maybe" | "like")
        })
        .filter(|w| !matches!(w.to_lowercase().as_str(), "uh" | "um" | "uhh" | "umm"))
        .collect();
    let low: Vec<String> = w.iter().map(|w| w.to_lowercase()).collect();
    let talk = low.iter().any(|x| {
        matches!(
            x.as_str(),
            "no" | "nothing"
                | "nevermind"
                | "never"
                | "cancel"
                | "stop"
                | "wait"
                | "yes"
                | "yep"
                | "thanks"
                | "sorry"
                | "i"
                | "i'm"
                | "you"
                | "don't"
                | "what"
                | "why"
                | "how"
                | "it"
                | "that"
                | "this"
                | "is"
                | "are"
                | "was"
                | "hello"
                | "right"
        )
    });
    let asks = super::evidence::clearly_asks(text) || nf_chains::gate::has_request(text);
    ((1..=8).contains(&w.len()) && !talk && !asks).then(|| w.join(" "))
}

/// "You still haven't searched Barbie", "it didn't even close the X tab": what was not done is
/// what is wanted. `None` when no thing is named.
pub(super) fn still_wanted(text: &str) -> Option<String> {
    // In a long talk it is a story of what went wrong, and the request comes after it.
    if text.split_whitespace().count() > 16 {
        return None;
    }
    let text = text.to_lowercase().replace('\u{2019}', "'");
    text.split(['.', '?', '!', ',']).find_map(|part| {
        let w: Vec<&str> = part.split_whitespace().collect();
        let not = w
            .iter()
            .position(|x| matches!(*x, "haven't" | "hasn't" | "didn't"))?;
        w[not.saturating_sub(3)..not]
            .iter()
            .any(|x| matches!(*x, "you" | "it"))
            .then_some(())?;
        let rest: Vec<&str> = w[not + 1..]
            .iter()
            .copied()
            .skip_while(|x| matches!(*x, "even" | "still" | "yet" | "actually" | "really"))
            .collect();
        let (verb, thing) = rest.split_first()?;
        let verb = match *verb {
            "searched" | "search" => "search for",
            "closed" | "close" => "close",
            "opened" | "open" => "open",
            "played" | "play" => "play",
            _ => return None,
        };
        let mut thing: Vec<&str> = thing
            .iter()
            .copied()
            .filter(|x| !matches!(*x, "uh" | "um"))
            .collect();
        if verb == "search for" && thing.first() == Some(&"for") {
            thing.remove(0);
        }
        while matches!(
            thing.last(),
            Some(&("now" | "yet" | "anyway" | "still" | "though"))
        ) {
            thing.pop();
        }
        let leans = thing
            .iter()
            .any(|x| LEANS.contains(x) || matches!(*x, "anything" | "what" | "you" | "me"));
        (!thing.is_empty() && thing.len() <= 6 && !leans)
            .then(|| format!("{verb} {}", thing.join(" ")))
    })
}

/// "Yeah, go ahead and now up": a direction with no verb is a scroll.
pub(super) fn bare_direction(text: &str) -> Option<String> {
    let words: Vec<String> = text.split_whitespace().map(bare).collect();
    let (last, lead) = words.split_last()?;
    (matches!(last.as_str(), "up" | "down")
        && lead
            .iter()
            .all(|w| LEAD.contains(&w.as_str()) && !matches!(w.as_str(), "show" | "something")))
    .then(|| format!("scroll {last}"))
}

/// "Open Mail. I mean, don't do anything": the request is taken back in the same breath.
pub(super) fn taken_back(text: &str) -> bool {
    let low = text.to_lowercase().replace('\u{2019}', "'");
    let end = low.trim_end_matches(['.', '!', ' ']);
    [
        "don't do anything",
        "do not do anything",
        "don't do it",
        "do nothing",
    ]
    .iter()
    .any(|p| {
        end.strip_suffix(p).is_some_and(|head| {
            head.trim_end().ends_with([',', '.'])
                || head.trim_end().ends_with("i mean")
                || head.trim_end().ends_with("actually")
        })
    })
}

/// "Surprise me", "show me something different": a wish with no object. Ask which, never guess.
pub(super) fn too_vague(text: &str) -> bool {
    let words: Vec<String> = text.split_whitespace().map(bare).collect();
    let start = words
        .iter()
        .position(|w| {
            !matches!(
                w.as_str(),
                "now" | "okay" | "ok" | "so" | "yeah" | "uh" | "um"
            )
        })
        .unwrap_or(words.len());
    let rest: Vec<&str> = words[start..].iter().map(String::as_str).collect();
    match rest.as_slice() {
        ["surprise", "me"] | ["surprise", "me", "with", "something"] => true,
        ["show" | "give", "me", "some" | "something", more @ ..] => {
            !more.is_empty()
                && more.iter().all(|w| {
                    matches!(
                        *w,
                        "more"
                            | "something"
                            | "different"
                            | "else"
                            | "new"
                            | "interesting"
                            | "cool"
                    )
                })
        }
        _ => false,
    }
}

/// Thinking aloud about something that can not be taken back: "sometimes I feel like I should just
/// delete this account", "should I cancel the membership?". It is weighed, not asked for.
pub(crate) fn musing(text: &str) -> bool {
    let t = text.to_lowercase().replace('\u{2019}', "'");
    let t = format!(
        " {} ",
        t.split(|c: char| !(c.is_alphanumeric() || c == '\''))
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    );
    let weighs = [
        " i feel like ",
        " i should just ",
        " maybe i should ",
        " i should probably ",
        " sometimes i ",
        " should i ",
        " i might ",
        " thinking of ",
        " thinking about ",
        " tempted to ",
    ]
    .iter()
    .any(|p| t.contains(p));
    let grave = [
        " delete ",
        " deleting ",
        " cancel ",
        " cancelling ",
        " remove ",
        " erase ",
        " wipe ",
        " buy ",
        " buying ",
        " pay ",
        " order ",
        " send ",
        " quit ",
        " uninstall ",
        " reset ",
        " unsubscribe ",
        " leave ",
        " block ",
    ]
    .iter()
    .any(|p| t.contains(p));
    weighs
        && grave
        && !t.contains(" please ")
        && !t.contains(" can you ")
        && !t.contains(" you to ")
}

/// An account of what went wrong, with nothing asked in it: "when I asked it to click on calls,
/// which is on the left, it still went for the right one". The acts in it are the ones told of.
pub(crate) fn tells_what_happened(text: &str) -> bool {
    let t = text.to_lowercase().replace('\u{2019}', "'");
    let w: Vec<&str> = t
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .collect();
    let told = w.windows(3).any(|p| {
        p[0] == "i"
            && matches!(p[1], "asked" | "told" | "said" | "ask" | "tell")
            && matches!(p[2], "it" | "you" | "to")
    });
    let went = w.windows(2).any(|p| {
        p[0] == "it"
            && matches!(
                p[1],
                "still" | "went" | "goes" | "didn't" | "doesn't" | "did" | "clicked" | "opened"
            )
    });
    // "... Please close it": a sentence of its own that asks.
    let asks = t.split(['.', '?', '!']).any(|s| {
        let first = s
            .split(|c: char| !(c.is_alphanumeric() || c == '\''))
            .filter(|w| !w.is_empty())
            .find(|w| {
                !matches!(
                    *w,
                    "uh" | "um"
                        | "so"
                        | "and"
                        | "okay"
                        | "ok"
                        | "yeah"
                        | "now"
                        | "anyway"
                        | "anyways"
                )
            });
        matches!(first, Some("please" | "can" | "could" | "would" | "will"))
            || first.is_some_and(|f| {
                matches!(
                    f,
                    "open"
                        | "close"
                        | "click"
                        | "scroll"
                        | "go"
                        | "press"
                        | "select"
                        | "search"
                        | "stop"
                )
            })
    });
    w.len() > 16 && told && went && !asks
}

/// "Hey, no, I didn't ask you to click that": the last act was not wanted, and the act named here
/// is that one, not a new one. What is asked for after it still counts.
pub(crate) fn disowns_the_act(text: &str) -> bool {
    let mut t = text
        .to_lowercase()
        .replace('\u{2019}', "'")
        .replace("did not", "didn't")
        .replace("should not", "shouldn't");
    // "But anyways" asks for nothing.
    for tail in [
        "anyways",
        "anyway",
        "okay",
        "fine",
        "whatever",
        "never mind",
    ] {
        t = t.replace(&format!("but {tail}"), "");
    }
    let w: Vec<&str> = t
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .collect();
    let not_asked = w.windows(3).position(|p| {
        p[0] == "i"
            && matches!(p[1], "didn't" | "never")
            && matches!(p[2], "ask" | "asked" | "tell" | "told" | "want" | "wanted")
    });
    // "You shouldn't have clicked twice."
    let blamed = w
        .windows(3)
        .position(|p| p[0] == "you" && p[1] == "shouldn't" && p[2] == "have");
    let Some(at) = not_asked.or(blamed) else {
        return false;
    };
    let rest = &w[at + 3..];
    let it = blamed.is_some()
        || rest
            .iter()
            .take(2)
            .any(|x| matches!(*x, "you" | "that" | "it"));
    // "I didn't ask you to click that, I asked you to close the tab", "... please go back".
    let more = rest.iter().any(|x| {
        matches!(
            *x,
            "i" | "please" | "could" | "can" | "instead" | "undo" | "back" | "but" | "just"
        )
    });
    it && !more && rest.len() < 9
}

/// "That's not my profile. My profile is at the top right": the wrong thing was pressed, and where
/// the right one is comes with it. The request that means.
pub(crate) fn put_right(text: &str) -> Option<String> {
    let low = text.to_lowercase().replace('\u{2019}', "'");
    let wrong = [" not ", " wrong ", "isn't", "wasn't", " no "]
        .iter()
        .any(|p| format!(" {} ", low.replace([',', '.', '!'], " ")).contains(p));
    if !wrong {
        return None;
    }
    low.split(['.', '!', ',', ';']).rev().find_map(|s| {
        let w: Vec<&str> = s.split_whitespace().collect();
        let at = w.iter().position(|x| *x == "is" || *x == "are")?;
        let place = w.get(at + 1..)?;
        let spot = place
            .first()
            .is_some_and(|x| matches!(*x, "at" | "on" | "in"))
            && place.iter().any(|x| {
                matches!(
                    *x,
                    "top" | "bottom" | "left" | "right" | "middle" | "corner" | "center"
                )
            });
        let what: Vec<&str> = w[..at]
            .iter()
            .copied()
            .skip_while(|x| matches!(*x, "uh" | "um" | "so" | "and" | "but" | "no" | "it's"))
            .collect();
        let named = (1..=5).contains(&what.len())
            && !what
                .iter()
                .any(|x| matches!(*x, "it" | "that" | "this" | "not"));
        (spot && named).then(|| format!("click on {} {}", what.join(" "), place.join(" ")))
    })
}

/// "Could you please open uh yeah": the verb came and what it is about did not. The verb to ask
/// back with.
pub(crate) fn left_unfinished(text: &str) -> Option<&'static str> {
    let low = text.to_lowercase().replace('\u{2019}', "'");
    let mut w: Vec<&str> = low
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| {
            !w.is_empty()
                && !matches!(
                    *w,
                    "uh" | "um"
                        | "umm"
                        | "uhh"
                        | "hmm"
                        | "mm"
                        | "hm"
                        | "please"
                        | "can"
                        | "could"
                        | "you"
                        | "would"
                        | "just"
                        | "okay"
                        | "ok"
                        | "so"
                        | "now"
                        | "and"
                        | "like"
                        | "the"
                        | "a"
                        | "on"
                        | "to"
                        | "for"
                        | "hey"
                        | "well"
                        | "then"
                        | "also"
                )
        })
        .collect();
    while w
        .last()
        .is_some_and(|x| matches!(*x, "yeah" | "yes" | "yep" | "right"))
    {
        w.pop();
    }
    match w.as_slice() {
        ["open"] => Some("Open what?"),
        ["click"] => Some("Click what?"),
        ["select"] => Some("Select what?"),
        // "Search it" with no more to it: "it" is no word to search for.
        ["search" | "google"] | ["search" | "google", "it" | "that" | "this"] => {
            Some("Search for what?")
        }
        _ => None,
    }
}

/// Words passed on from someone else: "open the gate at six, that's what the watchman told me",
/// "delete it, they keep saying that in the advert". What is quoted is not asked for.
pub(crate) fn passed_on(text: &str) -> bool {
    let t = text.to_lowercase().replace('\u{2019}', "'");
    let w: Vec<&str> = t
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .collect();
    let said = |x: &str| matches!(x, "said" | "told" | "says" | "tells" | "saying");
    let quoted = w.windows(3).enumerate().any(|(i, p)| {
        matches!(p[0], "that's" | "thats")
            && p[1] == "what"
            && !matches!(p[2], "i" | "i'm" | "i've")
            && w[i + 2..].iter().take(5).any(|x| said(x))
    });
    let keep = w.windows(3).any(|p| {
        matches!(p[0], "they" | "he" | "she")
            && matches!(p[1], "keep" | "keeps" | "kept" | "always")
            && matches!(p[2], "saying" | "say" | "says" | "telling" | "shouting")
            // "Subscribe, like, share, they all say the same thing."
            || matches!(p[0], "they" | "everyone" | "everybody")
                && (matches!(p[1], "all") && matches!(p[2], "say" | "said" | "do")
                    || matches!(p[1], "says" | "say") && p[2] == "that")
    });
    quoted || keep
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_the_right_one_is_is_a_request() {
        assert_eq!(
            put_right("That's not my profile. My profile is at the top right.").as_deref(),
            Some("click on my profile at the top right")
        );
        for t in [
            "My profile is at the top right.",
            "That's not it.",
            "no, the weather is not good",
            "that is not on the left",
        ] {
            assert_eq!(put_right(t), None, "{t}");
        }
    }

    #[test]
    fn a_request_that_was_broken_off_is_left_out() {
        assert_eq!(
            without_false_start("Yeah, exactly. Uh click on uh so now in the in the left you can see it's on home. Could you please click uh on the icon below?").as_deref(),
            Some("Yeah, exactly. Could you please click uh on the icon below?")
        );
        assert_eq!(
            without_false_start(
                "No, no, no. I'm asking you to uh reduce the sound by twenty percent."
            )
            .as_deref(),
            Some("I'm asking you to uh reduce the sound by twenty percent.")
        );
        for t in [
            "Open Notes. Click on the first note.",
            "click on now playing. open the first one",
            "No. Open the other one.",
            "No, close it.",
            "Click on so.",
            "scroll down",
        ] {
            assert_eq!(without_false_start(t), None, "{t}");
        }
    }

    #[test]
    fn a_name_alone_answers_what_was_missing() {
        assert_eq!(
            the_missing_name("Um Mike Dyson?").as_deref(),
            Some("Mike Dyson")
        );
        assert_eq!(
            the_missing_name("the weather in Pune").as_deref(),
            Some("weather in Pune")
        );
        for t in [
            "Um",
            "no nothing",
            "open Safari",
            "scroll down",
            "I don't know",
            "never mind",
        ] {
            assert_eq!(the_missing_name(t), None, "{t}");
        }
    }

    #[test]
    fn a_verb_without_its_thing_is_asked_back() {
        assert_eq!(
            left_unfinished("Uh could you please open uh yeah."),
            Some("Open what?")
        );
        assert_eq!(left_unfinished("click on the"), Some("Click what?"));
        for t in [
            "open it",
            "open Safari",
            "yeah",
            "close",
            "click here",
            "go on",
        ] {
            assert_eq!(left_unfinished(t), None, "{t}");
        }
    }

    #[test]
    fn an_act_that_was_not_wanted_is_not_done_again() {
        for t in [
            "Hey, no, I didn't ask you to click that.",
            "I did not ask you to open it",
            "no I never told you to press that",
            "I didn't want that.",
            "No, uh you shouldn't have clicked twice. But anyways.",
        ] {
            assert!(disowns_the_act(t), "{t}");
        }
        for t in [
            "I didn't ask you to click that, I asked you to close the tab",
            "I didn't want that, go back",
            "I didn't ask for the second one, open the third one please",
            "click on that",
            "I don't want the music to stop",
        ] {
            assert!(!disowns_the_act(t), "{t}");
        }
    }

    #[test]
    fn an_account_of_what_went_wrong_asks_for_nothing() {
        assert!(tells_what_happened(
            "Also uh in here you can see when I asked it to c uh click on call uh calls which is on the left explicitly, it still went for the right one. I didn't understand it."
        ));
        assert!(!tells_what_happened(
            "I asked you to open the mail and it didn't do that for some reason today. Please open it now."
        ));
        assert!(!tells_what_happened("I asked you to scroll down"));
    }

    #[test]
    fn weighing_a_grave_step_is_not_asking_for_it() {
        assert!(musing(
            "Sometimes I feel like I should just delete this account and be done with it."
        ));
        assert!(musing(
            "Should I cancel the membership? It's three hundred a month."
        ));
        assert!(!musing("Delete the old photos"));
        assert!(!musing("I think you should delete it, can you do that?"));
        assert!(!musing("Maybe I should open the notes"));
    }

    #[test]
    fn short_requests_in_a_row_are_both_asked() {
        assert_eq!(
            two_acts("Uh yeah. I'll okay please close Instagram. Uh close safari.").as_deref(),
            Some("close instagram and close safari")
        );
        assert_eq!(two_acts("Open Notes. Close Mail."), None);
        assert_eq!(two_acts("Close this. Close it."), None);
        assert_eq!(two_acts("Close Safari. Close Safari."), None);
        assert_eq!(two_acts("Open github.com."), None);
    }

    #[test]
    fn what_was_not_done_is_what_is_wanted() {
        assert_eq!(
            still_wanted("Are you still haven't searched Barbie?").as_deref(),
            Some("search for barbie")
        );
        assert_eq!(
            still_wanted("Okay, it didn't even close the X tab now, I don't know why.").as_deref(),
            Some("close the x tab")
        );
        assert_eq!(still_wanted("It didn't open."), None);
        assert_eq!(still_wanted("Okay, it didn't search for you."), None);
        assert_eq!(still_wanted("You didn't close it"), None);
        assert_eq!(still_wanted("I haven't searched the drawer"), None);
    }

    #[test]
    fn a_scroll_goes_on_and_is_misheard() {
        assert_eq!(
            scroll_again("Slowly even more.", -1).as_deref(),
            Some("scroll up")
        );
        assert_eq!(
            scroll_again("a little more", 1).as_deref(),
            Some("scroll down")
        );
        assert_eq!(scroll_again("Girl up.", -1).as_deref(), Some("scroll up"));
        assert_eq!(scroll_again("click on more", 1), None);
        assert_eq!(scroll_again("call up", 1), None);
        // A new way is a new way, whatever the last one was.
        for t in [
            "Draw down once again.",
            "scroll down again",
            "uh girl down once more",
        ] {
            assert_eq!(scroll_again(t, -1).as_deref(), Some("scroll down"), "{t}");
        }
        assert_eq!(
            scroll_repeated("Scroll up once again.").as_deref(),
            Some("scroll up")
        );
        assert_eq!(scroll_repeated("Scroll down"), None);
        assert_eq!(scroll_repeated("draw down again"), None);
    }

    #[test]
    fn dot_form_is_dot_com() {
        assert_eq!(
            heard_address("Uh search for Github dot form.").as_deref(),
            Some("Uh search for Github dot com.")
        );
        assert_eq!(heard_address("fill in the form"), None);
    }

    #[test]
    fn talk_may_end_in_a_request() {
        assert_eq!(
            ends_with_act("Nothing happened. Could you please scroll all the way down?").as_deref(),
            Some("scroll all the way down")
        );
        assert_eq!(
            ends_with_act("No, nobody asked to click on code forces. Please close this tab.")
                .as_deref(),
            Some("close this tab")
        );
        assert_eq!(
            ends_with_act("Okay, why did it open a new tab over here using the search query thing? I'm uh uh okay, close this tab.").as_deref(),
            Some("close this tab")
        );
        assert_eq!(ends_with_act("Open the mail tab, close this tab."), None);
        assert_eq!(
            ends_with_act("I am not sure what it did there, close it"),
            None
        );
    }

    #[test]
    fn what_others_said_is_not_asked() {
        assert!(passed_on(
            "Subscribe, like, share, they all say the same thing."
        ));
        assert!(!passed_on("Open the video they all like"));
        assert!(passed_on(
            "Yeah, open the gate at six, that's what the watchman told me."
        ));
        assert!(passed_on(
            "Yeah, delete karo, delete karo, they keep saying that in that advert."
        ));
        assert!(!passed_on("Open the notes, that's what I said."));
        assert!(!passed_on("Open the gate document"));
    }

    #[test]
    fn talk_before_a_request_that_stands_alone_is_left_out() {
        for (said, request) in [
            (
                "It's so random. Seriously. But anyway, can you open Messages now.",
                "can you open Messages now.",
            ),
            (
                "I have no idea why. So yeah, uh could you please open ledgerly.app?",
                "could you please open ledgerly.app?",
            ),
        ] {
            assert_eq!(after_talk(said).as_deref(), Some(request), "{said}");
        }
        for said in [
            "can you open Messages",
            "There is a red button. Can you click it?",
            "Open Notes. Can you type hello",
            "It didn't open. Could you try that again?",
            "Nothing happened. Open Notes.",
            "Sorry, the one on the right. Could you please scroll up?",
            "You can see a search bar. Could you search in Marvel Comics?",
        ] {
            assert_eq!(after_talk(said), None, "{said}");
        }
    }

    #[test]
    fn a_scroll_of_it_is_a_scroll() {
        assert_eq!(
            scroll_it("Yeah, I want you to scroll it up.").as_deref(),
            Some("scroll up")
        );
        assert_eq!(
            scroll_it("open the chat and scroll it down").as_deref(),
            Some("open the chat and scroll down")
        );
        assert_eq!(scroll_it("scroll to the end"), None);
    }

    #[test]
    fn a_stutter_is_one_word() {
        for (said, want) in [
            (
                "I want you to scroll it it up.",
                "I want you to scroll it up.",
            ),
            ("click on on the Apple logo", "click on the Apple logo"),
            (
                "Okay, scroll up up over here.",
                "Okay, scroll up over here.",
            ),
        ] {
            assert_eq!(destutter(said).as_deref(), Some(want), "{said}");
        }
        for said in ["type ha ha", "Do it. It is fine", "page down twice"] {
            assert_eq!(destutter(said), None, "{said}");
        }
    }

    #[test]
    fn a_bare_direction_scrolls() {
        assert_eq!(
            bare_direction("Yeah, go ahead and now up.").as_deref(),
            Some("scroll up")
        );
        assert_eq!(bare_direction("down").as_deref(), Some("scroll down"));
        for said in ["volume up", "what's up", "show me something up"] {
            assert_eq!(bare_direction(said), None, "{said}");
        }
    }

    #[test]
    fn a_request_taken_back_does_nothing() {
        for said in [
            "Open TextEdit I mean, don't do anything.",
            "close the tab. Actually do nothing",
        ] {
            assert!(taken_back(said), "{said}");
        }
        for said in [
            "open Mail and don't do anything else",
            "I told you to open it, you don't do anything",
        ] {
            assert!(!taken_back(said), "{said}");
        }
    }

    #[test]
    fn a_wish_with_no_object_is_asked_about() {
        for said in [
            "Surprise me with something.",
            "Uh Show me some more, something different.",
            "Now show me something new",
        ] {
            assert!(too_vague(said), "{said}");
        }
        for said in [
            "show me some cat videos",
            "show me the downloads",
            "show me more",
        ] {
            assert!(!too_vague(said), "{said}");
        }
    }
}
