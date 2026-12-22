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
        ["girl" | "curl" | "scrawl" | "school" | "stroll" | "skull" | "roll" | "crawl" | "score"
        | "squirrel", d @ ("up" | "down")] => Some(format!("scroll {d}")),
        _ => None,
    }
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
