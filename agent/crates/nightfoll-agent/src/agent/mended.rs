//! What was said, mended before anything reads it: a request said in several starts, a correction
//! that only names the other side, talk about the program itself. Pure text in, plain text out.

/// Words around a request that say nothing of what is asked.
const AROUND: &[&str] = &[
    "uh", "um", "hmm", "mm", "ah", "oh", "no", "nope", "nah", "go", "please", "so", "okay", "ok",
    "yeah", "yes", "could", "can", "would", "you", "just", "now", "then", "back", "alright", "and",
    "wait", "sorry", "hey", "well",
];
const HESITATION: &[&str] = &["uh", "um", "hmm", "mm", "ah", "er"];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('\u{2019}', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// The sentences of `text`. A dot inside an address ends nothing.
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

/// "Uh no uh go uh go scroll up", "scroll down again a little": a scroll and nothing else.
fn only_a_scroll(text: &str) -> Option<String> {
    let w = words(text);
    let at = w.iter().position(|x| x == "scroll")?;
    if !w[..at].iter().all(|x| AROUND.contains(&x.as_str())) {
        return None;
    }
    let way = w.get(at + 1).filter(|x| *x == "up" || *x == "down")?;
    let rest = &w[at + 2..];
    let known = |x: &String| {
        matches!(
            x.as_str(),
            "again" | "a" | "little" | "bit" | "more" | "please" | "uh" | "um" | "slightly"
        )
    };
    let messy = w[..at]
        .iter()
        .any(|x| matches!(x.as_str(), "no" | "go" | "uh" | "um"))
        || rest.len() > 1 && rest.iter().any(|x| x == "again");
    if !messy || !rest.iter().all(known) {
        return None;
    }
    let little = rest
        .iter()
        .any(|x| matches!(x.as_str(), "little" | "bit" | "slightly"));
    let more = rest.iter().any(|x| x == "more");
    Some(format!(
        "Scroll {way}{}{}.",
        if little { " a little" } else { "" },
        if more { " more" } else { "" }
    ))
}

/// "Uh no, s instant search for YouTube": what is wanted in place of the last request. "Instead"
/// is heard as "instant".
fn wanted_instead(text: &str) -> Option<String> {
    let w = words(text);
    let at = w
        .iter()
        .position(|x| matches!(x.as_str(), "instead" | "instant" | "instance"))?;
    let verb = w.get(at + 1)?;
    let lead = &w[..at];
    let says_no = lead
        .iter()
        .any(|x| matches!(x.as_str(), "no" | "nope" | "wait" | "sorry"));
    let bare = lead
        .iter()
        .all(|x| AROUND.contains(&x.as_str()) || x.len() == 1);
    let asks = matches!(
        verb.as_str(),
        "search" | "open" | "go" | "click" | "play" | "type" | "look" | "select"
    );
    if !(says_no && bare && asks) || w.len() < at + 3 {
        return None;
    }
    // The words as they were written: names keep their capitals.
    let raw: Vec<&str> = text.split_whitespace().collect();
    let from = raw.iter().position(|x| words(x).first() == Some(verb))?;
    Some(raw[from..].join(" "))
}

/// "No, the right side, not the left side" after "select the first photo on the right side": the
/// request before it, on that side.
fn on_the_other_side(text: &str, before: Option<&str>) -> Option<String> {
    let w = words(text);
    if w.len() > 14 {
        return None;
    }
    let has = |x: &str| w.iter().any(|y| y == x);
    let asks = w.iter().any(|x| {
        matches!(
            x.as_str(),
            "click" | "open" | "select" | "scroll" | "go" | "press" | "move" | "put" | "swipe"
        )
    });
    if asks || !(has("no") || has("not")) {
        return None;
    }
    let refused = |side: &str| {
        w.iter()
            .enumerate()
            .any(|(i, x)| x == side && i > 0 && w[..i].iter().rev().take(3).any(|y| y == "not"))
    };
    let side = match (has("left"), has("right")) {
        (true, false) if !refused("left") => "left",
        (false, true) if !refused("right") => "right",
        (true, true) if refused("left") && !refused("right") => "right",
        (true, true) if refused("right") && !refused("left") => "left",
        _ => return None,
    };
    // "No, that's right" is no side.
    let a_place = w
        .windows(2)
        .any(|p| p[0] == "the" && p[1] == side || p[0] == side && p[1] == "side");
    if !a_place {
        return None;
    }
    let before = before?;
    let b = words(before);
    if !b.iter().any(|x| {
        matches!(
            x.as_str(),
            "click" | "open" | "select" | "press" | "choose" | "pick" | "play"
        )
    }) {
        return None;
    }
    let other = if side == "left" { "right" } else { "left" };
    let plain = before.trim_end_matches(['.', '?', '!', ' ']);
    let said: Vec<String> = plain
        .split_whitespace()
        .map(|x| {
            if x.eq_ignore_ascii_case(other) {
                side.to_string()
            } else {
                x.to_string()
            }
        })
        .collect();
    let said = said.join(" ");
    Some(if words(&said).iter().any(|x| x == side) {
        format!("{said}.")
    } else {
        format!("{said} on the {side} side.")
    })
}

/// "Open Helium browser, I mean app, one and the same": what is said about the name is no part of
/// the request.
fn named_twice(text: &str) -> Option<String> {
    let raw: Vec<&str> = text.split_whitespace().collect();
    let low: Vec<String> = raw.iter().map(|x| words(x).concat()).collect();
    let mean = low.windows(2).position(|p| p[0] == "i" && p[1] == "mean")?;
    let open = low
        .iter()
        .position(|x| matches!(x.as_str(), "open" | "launch" | "start" | "close" | "quit"))?;
    let kind = |x: &String| {
        matches!(
            x.as_str(),
            "browser" | "app" | "application" | "program" | "window"
        )
    };
    let lead = low[..open].iter().all(|x| AROUND.contains(&x.as_str()));
    // Only words of kind come after it, and no other name.
    let after = low[mean + 2..].iter().any(kind)
        && low[mean + 2..].iter().all(|x| {
            kind(x)
                || matches!(
                    x.as_str(),
                    "the"
                        | "a"
                        | "it"
                        | "its"
                        | "it's"
                        | "one"
                        | "and"
                        | "same"
                        | "is"
                        | "or"
                        | "thing"
                        | "whatever"
                        | "both"
                        | "are"
                        | "that"
                        | "uh"
                        | "um"
                )
        });
    (lead && after && mean > open + 1 && kind(&low[mean - 1])).then(|| {
        format!(
            "{}.",
            raw[open..mean].join(" ").trim_end_matches([',', '.'])
        )
    })
}

/// "Also type uh, I would say also type that alright um": the text after the last start, without
/// the hesitation around it.
fn typed_again(text: &str) -> Option<String> {
    let raw: Vec<&str> = text.split_whitespace().collect();
    let low: Vec<String> = raw.iter().map(|x| words(x).concat()).collect();
    let starts: Vec<usize> = low
        .iter()
        .enumerate()
        .filter(|(_, x)| *x == "type" || *x == "write")
        .map(|(i, _)| i)
        .collect();
    let (first, last) = (*starts.first()?, *starts.last()?);
    if !low[..first]
        .iter()
        .all(|x| AROUND.contains(&x.as_str()) || x == "also")
    {
        return None;
    }
    let edge = |x: &String| x.is_empty() || HESITATION.contains(&x.as_str());
    let mut from = first + 1;
    if last > first {
        // Between two starts there are only words that look for the text.
        let between = &low[first + 1..last];
        let searching = between.len() <= 10
            && between.iter().any(|x| HESITATION.contains(&x.as_str()))
            && between.iter().all(|x| {
                edge(x)
                    || AROUND.contains(&x.as_str())
                    || matches!(
                        x.as_str(),
                        "for"
                            | "i"
                            | "say"
                            | "mean"
                            | "also"
                            | "that"
                            | "it"
                            | "this"
                            | "want"
                            | "to"
                            | "let's"
                            | "actually"
                            | "like"
                    )
            });
        if !searching {
            return None;
        }
        from = last + 1;
        while low.get(from).is_some_and(|x| x == "that") && from + 1 < low.len() {
            from += 1;
        }
    }
    let mut to = low.len();
    while from < to && edge(&low[from]) {
        from += 1;
    }
    while to > from && edge(&low[to - 1]) {
        to -= 1;
    }
    let changed = last > first || to < low.len();
    let also = if low[..first].iter().any(|x| x == "also") {
        "also type"
    } else {
        "type"
    };
    (changed && to > from).then(|| format!("{also} {}", raw[from..to].join(" ")))
}

/// "Why, I didn't ask to scroll down in the search part. Uh go to home.": what was not asked for is
/// told, and the last sentence asks.
fn after_a_complaint(text: &str) -> Option<String> {
    let all = sentences(text);
    let (last, before) = all.split_last()?;
    let told = !before.is_empty()
        && before.iter().all(|s| {
            let s = format!(" {} ", words(s).join(" "));
            [
                " didn't ask ",
                " did not ask ",
                " never asked ",
                " not what i asked ",
                " not asking ",
            ]
            .iter()
            .any(|p| s.contains(p))
        });
    let w: Vec<String> = words(last)
        .into_iter()
        .skip_while(|x| x != "go" && AROUND.contains(&x.as_str()))
        .collect();
    let asks = matches!(
        w.first().map(String::as_str),
        Some("go" | "open" | "click" | "select" | "close" | "scroll" | "search" | "play" | "type")
    ) && w.len() >= 2
        && !w
            .iter()
            .any(|x| matches!(x.as_str(), "it" | "that" | "them" | "one"));
    (told && asks).then(|| (*last).to_string())
}

/// The request as it was meant, or `None` when there is nothing to mend. `before` is the request
/// that came before it.
pub(super) fn mended(text: &str, before: Option<&str>) -> Option<String> {
    only_a_scroll(text)
        .or_else(|| every_window(text))
        .or_else(|| wanted_instead(text))
        .or_else(|| on_the_other_side(text, before))
        .or_else(|| named_twice(text))
        .or_else(|| typed_again(text))
        .or_else(|| after_a_complaint(text))
        .filter(|t| t != text)
}

/// "Click on the third, uh, no I get it", "That's not the third video. Anyways.": what was begun is
/// left alone in the same breath.
pub(super) fn is_let_go(text: &str) -> bool {
    let all: Vec<String> = words(text)
        .into_iter()
        .filter(|x| !HESITATION.contains(&x.as_str()))
        .collect();
    let s = all.join(" ");
    let ends = [
        "no i get it",
        "no i got it",
        "no never mind",
        "never mind",
        "nevermind",
        "no forget it",
        "no leave it",
        "no it's fine",
        "no that's fine",
    ]
    .iter()
    .any(|e| s.ends_with(e));
    let shrugs = matches!(
        all.last().map(String::as_str),
        Some("anyways" | "anyway" | "whatever")
    ) && ["that's not ", "that isn't ", "that is not ", "it's not "]
        .iter()
        .any(|b| s.starts_with(b));
    // "Type never mind" is what is to be typed.
    let dictated = all.iter().any(|w| {
        matches!(
            w.as_str(),
            "type" | "write" | "say" | "send" | "reply" | "search" | "tell" | "called"
        )
    });
    all.len() > 2 && !dictated && (ends || shrugs)
}

/// "Show me all the windows which are open right now": macOS has a view for that.
fn every_window(text: &str) -> Option<String> {
    let w: Vec<String> = words(text)
        .into_iter()
        .filter(|x| {
            !HESITATION.contains(&x.as_str())
                && !matches!(
                    x.as_str(),
                    "the"
                        | "my"
                        | "of"
                        | "me"
                        | "which"
                        | "that"
                        | "are"
                        | "right"
                        | "now"
                        | "currently"
                        | "please"
                        | "or"
                        | "rather"
                        | "could"
                        | "can"
                        | "would"
                        | "you"
                        | "just"
                        | "okay"
                        | "i"
                        | "want"
                        | "to"
                        | "let"
                        | "have"
                )
        })
        .collect();
    let w: Vec<&str> = w.iter().map(String::as_str).collect();
    let all = matches!(
        w.as_slice(),
        ["show" | "see" | "view" | "display", "all" | "every", rest @ ..]
            if matches!(rest, ["windows" | "window"] | ["open", "windows"] | ["windows", "open"])
    );
    all.then(|| "open Mission Control".to_string())
}

/// "Thirty two thousand": a number and no word of what to do with it. A video says such things.
pub(super) fn only_a_number(text: &str) -> bool {
    const NUMBERS: &[&str] = &[
        "zero",
        "one",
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
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
        "twenty",
        "thirty",
        "forty",
        "fifty",
        "sixty",
        "seventy",
        "eighty",
        "ninety",
        "hundred",
        "thousand",
        "million",
        "billion",
        "lakh",
        "crore",
        "point",
        "and",
        "percent",
    ];
    let w: Vec<String> = words(text)
        .into_iter()
        .filter(|x| !HESITATION.contains(&x.as_str()))
        .collect();
    !w.is_empty()
        && w.iter()
            .all(|x| NUMBERS.contains(&x.as_str()) || x.chars().all(|c| c.is_ascii_digit()))
}

/// A long account of how the program does, with no request in it: "I don't know why you can't see
/// it, so this will go as a feedback".
pub(super) fn is_feedback(text: &str) -> bool {
    let w = words(text);
    let s = format!(" {} ", w.join(" "));
    let about = [
        " feedback ",
        " i don't know why you ",
        " you can't see it ",
        " doesn't make sense ",
        " we have to work ",
        " that's why it's ",
        " needs typing skills ",
        " what is it doing ",
    ]
    .iter()
    .filter(|p| s.contains(*p))
    .count();
    let asks = sentences(text)
        .last()
        .is_some_and(|l| super::evidence::clearly_asks(l) && words(l).len() < 14);
    w.len() > 24 && about >= 1 && !asks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(t: &str) -> Option<String> {
        mended(t, None)
    }

    // All of these are from the demo of 26 December.
    #[test]
    fn what_is_let_go_is_not_done() {
        for t in [
            "Could you please click on the third uh yeah yeah no I get it.",
            "That's not the third video. Uh anyways.",
            "open the settings, never mind",
        ] {
            assert!(is_let_go(t), "{t}");
        }
        for t in [
            "Uh minimize the terminal, yeah, anyways. Um open helium browser.",
            "click on Never Mind the Gap",
            "Uh anyways, could you scroll down",
            "that's not the one, click on the second",
            "type no it's fine with me",
            "uh type never mind",
        ] {
            assert!(!is_let_go(t), "{t}");
        }
    }

    #[test]
    fn all_windows_have_a_view_of_their_own() {
        for t in [
            "Uh or rather could you please show me uh all the windows which are open right now.",
            "show me all open windows",
            "I want to see all my windows",
        ] {
            assert_eq!(m(t).as_deref(), Some("open Mission Control"), "{t}");
        }
        for t in [
            "close all windows",
            "show me all the windows of Chrome",
            "show all tabs",
            "show me the window",
        ] {
            assert_ne!(m(t).as_deref(), Some("open Mission Control"), "{t}");
        }
    }

    #[test]
    fn a_scroll_said_in_several_starts() {
        assert_eq!(
            m("Uh no uh go uh go scroll up.").as_deref(),
            Some("Scroll up.")
        );
        assert_eq!(
            m("Scroll down again a little.").as_deref(),
            Some("Scroll down a little.")
        );
        for t in [
            "Scroll down.",
            "No, don't scroll up.",
            "Go to the chat and scroll up.",
            "no scroll up the comments",
        ] {
            assert_eq!(m(t), None, "{t}");
        }
    }

    #[test]
    fn what_is_wanted_instead() {
        assert_eq!(
            m("Uh no, s instant search for YouTube.").as_deref(),
            Some("search for YouTube.")
        );
        assert_eq!(
            m("No wait, instead open Safari").as_deref(),
            Some("open Safari")
        );
        assert_eq!(m("Search for instant noodles"), None);
        assert_eq!(m("Open instant search for me"), None);
    }

    #[test]
    fn the_other_side_is_the_last_request_there() {
        let said = Some("Could you select the first photo on the left side?");
        let t = "No no no the right side, not the left side.";
        assert_eq!(
            mended(t, said).as_deref(),
            Some("Could you select the first photo on the right side.")
        );
        assert_eq!(
            mended("not the right one, the left side", Some("click on Models")).as_deref(),
            Some("click on Models on the left side.")
        );
        assert_eq!(mended(t, Some("scroll down")), None);
        assert_eq!(mended(t, None), None);
        assert_eq!(mended("No, that's right.", said), None);
        assert_eq!(mended("No, click on the right side", said), None);
    }

    #[test]
    fn a_name_put_in_other_words() {
        assert_eq!(
            m("Uh no open helium browser I mean app one and the same.").as_deref(),
            Some("open helium browser.")
        );
        assert_eq!(m("Open Safari browser I mean Chrome browser"), None);
        assert_eq!(m("Open the app I mean"), None);
    }

    #[test]
    fn a_text_that_was_started_twice() {
        assert_eq!(
            m("uh also type uh for uh I would say also type that uh alright um").as_deref(),
            Some("also type alright")
        );
        assert_eq!(
            m("type see you then um").as_deref(),
            Some("type see you then")
        );
        for t in [
            "type alright cool. See you then.",
            "type I will type the report tomorrow",
            "click on type and then write hello",
        ] {
            assert_eq!(m(t), None, "{t}");
        }
    }

    #[test]
    fn a_complaint_before_a_request_asks_for_nothing() {
        assert_eq!(
            m("Why I didn't ask to scroll down in the search part. Uh go to home.").as_deref(),
            Some("Uh go to home.")
        );
        assert_eq!(m("Open Safari. Go to home."), None);
        assert_eq!(m("I didn't ask for that. Close it."), None);
    }

    #[test]
    fn a_number_alone_asks_for_nothing() {
        assert!(only_a_number("Thirty two thousand."));
        assert!(only_a_number("Uh 32"));
        assert!(!only_a_number("Volume thirty"));
        assert!(!only_a_number("Uh"));
    }

    #[test]
    fn talk_about_the_program_is_no_request() {
        assert!(is_feedback("You can see it on the right side. I don't know why you can't see it. Uh so this is sort of l it it'll go as a feedback because the comments are over here. This is a sort of a comment box and over that we can see there is a video that used to be which I mean I I I played so that's why it's over here. But yeah this is what is scrolling for"));
        assert!(!is_feedback("Open the feedback form"));
        assert!(!is_feedback("Anyways, we have to work upon that. Rest all is l literally cool, no issues. But yeah, not just for the comments thing, but I think so it's uh real feed from screen at times just doesn't make sense. But anyways, not an issue. Open WhatsApp"));
    }
}
