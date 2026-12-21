//! Text normalisation for the fast path.

/// Leading filler removed repeatedly (matched on whole words, ignoring case).
const LEADING: &[&str] = &[
    "hey nightfoll",
    "ok nightfoll",
    "okay nightfoll",
    "nightfoll",
    "hey",
    "hi",
    "hello",
    "okay",
    "ok",
    "so",
    // Spoken openers from the 2026-12-20 demo ("Yeah, could you open trash?"). Not "yes",
    // "no" or "right": those are answers or a mouse button.
    "yeah",
    "yep",
    "alright",
    "all right",
    "anyway",
    "anyways",
    "well",
    "sorry",
    "yo",
    "by the way",
    "hmm",
    "er",
    "um",
    "uh",
    "umm",
    "please",
    "kindly",
    "can you please",
    "could you please",
    "would you please",
    "will you please",
    "can you",
    "could you",
    "would you",
    "will you",
    "can u",
    "i asked you to",
    "i told you to",
    "i said to",
    "i want you to",
    "i want to",
    "i wanted you to",
    "i wanted to",
    "id like you to",
    "id like to",
    "id love to",
    "i would love to",
    "i would like you to",
    "i would like to",
    "i would like",
    "i need you to",
    "i need to",
    "i wanna",
    "go ahead and",
    "just",
    "now",
    "also",
];

/// Trailing filler removed repeatedly.
const TRAILING: &[&str] = &[
    "please",
    "for me",
    "right now",
    "now",
    "thanks",
    "thank you",
    "okay",
    "ok",
    "nightfoll",
    "buddy",
    "dude",
    "if you can",
    "if possible",
];

/// Normalise a transcript for matching. Case is preserved (app names are
/// passed to the executor as spoken); matching is case-insensitive.
///
/// Steps: trim, replace `%` and `percentage` with `percent`, turn hyphens and
/// most punctuation into spaces, unify "wi-fi" to "wifi", collapse spaces and
/// strip leading and trailing filler.
pub fn normalize(text: &str) -> String {
    let mut s = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        match ch {
            '%' => s.push_str(" percent "),
            '&' => s.push_str(" and "),
            '\u{2019}' | '\'' => {}
            '-' | '\u{2010}' | '\u{2011}' | '\u{2013}' | '/' | ',' | '!' | '?' | ';' | ':'
            | '"' | '(' | ')' => s.push(' '),
            '.' => s.push('.'),
            c if c.is_alphanumeric() || c == ' ' || c == '+' || c == '#' => s.push(c),
            c if c.is_whitespace() => s.push(' '),
            _ => s.push(' '),
        }
    }
    // A full stop is only kept between alphanumerics (e.g. "node.js"); others
    // are sentence punctuation.
    let chars: Vec<char> = s.chars().collect();
    let mut cleaned = String::with_capacity(chars.len());
    for (i, &c) in chars.iter().enumerate() {
        if c == '.' {
            let prev = i.checked_sub(1).map(|j| chars[j]);
            let next = chars.get(i + 1).copied();
            if prev.is_some_and(char::is_alphanumeric) && next.is_some_and(char::is_alphanumeric) {
                cleaned.push('.');
            } else {
                cleaned.push(' ');
            }
        } else {
            cleaned.push(c);
        }
    }
    let mut words: Vec<String> = cleaned.split_whitespace().map(str::to_string).collect();
    // A hesitation in the middle of a phrase ("close the uh command center") is not part of it.
    words.retain(|w| {
        !matches!(
            w.to_lowercase().as_str(),
            "uh" | "um" | "umm" | "uhh" | "erm"
        )
    });
    unify_words(&mut words);
    strip_reason(&mut words);
    strip_filler(&mut words);
    words.join(" ")
}

/// A reason tacked on after the request ("shift the terminal to the right because I can't see the
/// main window", "turn it down so that I can sleep") says why, not what: dropped. At least three
/// words must stay in front of it, so a request that merely contains the word is left alone.
fn strip_reason(words: &mut Vec<String>) {
    let at = (3..words.len()).find(|&i| {
        let w = words[i].to_lowercase();
        let next = words.get(i + 1).map(|n| n.to_lowercase());
        matches!(w.as_str(), "because" | "cause" | "cuz" | "coz" | "since")
            || (w == "so"
                && matches!(
                    next.as_deref(),
                    Some("that" | "i" | "we" | "ill" | "id" | "it")
                ))
    });
    if let Some(i) = at {
        words.truncate(i);
    }
}

fn unify_words(words: &mut Vec<String>) {
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let w = words[i].to_lowercase();
        let next = words.get(i + 1).map(|n| n.to_lowercase());
        match (w.as_str(), next.as_deref()) {
            ("wi", Some("fi")) => {
                out.push("wifi".into());
                i += 2;
                continue;
            }
            ("per", Some("cent")) => {
                out.push("percent".into());
                i += 2;
                continue;
            }
            ("percentage", _) | ("pct", _) => out.push("percent".into()),
            ("do", Some("not"))
                if words
                    .get(i + 2)
                    .is_some_and(|x| x.eq_ignore_ascii_case("disturb")) =>
            {
                out.push("do not disturb".into());
                i += 3;
                continue;
            }
            ("dont", Some("disturb")) => {
                out.push("do not disturb".into());
                i += 2;
                continue;
            }
            ("minimise", _) => out.push("minimize".into()),
            ("maximise", _) => out.push("maximize".into()),
            ("aeroplane", _) => out.push("airplane".into()),
            _ => out.push(words[i].clone()),
        }
        i += 1;
    }
    *words = out;
}

fn strip_filler(words: &mut Vec<String>) {
    loop {
        let before = words.len();
        for f in LEADING {
            let fw: Vec<&str> = f.split(' ').collect();
            if words.len() > fw.len()
                && words
                    .iter()
                    .zip(&fw)
                    .all(|(a, b)| a.eq_ignore_ascii_case(b))
            {
                words.drain(..fw.len());
                break;
            }
        }
        for f in TRAILING {
            let fw: Vec<&str> = f.split(' ').collect();
            if words.len() > fw.len() {
                let start = words.len() - fw.len();
                if words[start..]
                    .iter()
                    .zip(&fw)
                    .all(|(a, b)| a.eq_ignore_ascii_case(b))
                {
                    words.truncate(start);
                    break;
                }
            }
        }
        if words.len() == before {
            return;
        }
    }
}

const UNITS: &[(&str, u32)] = &[
    ("zero", 0),
    ("one", 1),
    ("two", 2),
    ("three", 3),
    ("four", 4),
    ("five", 5),
    ("six", 6),
    ("seven", 7),
    ("eight", 8),
    ("nine", 9),
    ("ten", 10),
    ("eleven", 11),
    ("twelve", 12),
    ("thirteen", 13),
    ("fourteen", 14),
    ("fifteen", 15),
    ("sixteen", 16),
    ("seventeen", 17),
    ("eighteen", 18),
    ("nineteen", 19),
];

const TENS: &[(&str, u32)] = &[
    ("twenty", 20),
    ("thirty", 30),
    ("forty", 40),
    ("fifty", 50),
    ("sixty", 60),
    ("seventy", 70),
    ("eighty", 80),
    ("ninety", 90),
];

const ORDINALS: &[(&str, u32)] = &[
    ("first", 1),
    ("second", 2),
    ("third", 3),
    ("fourth", 4),
    ("fifth", 5),
    ("sixth", 6),
    ("seventh", 7),
    ("eighth", 8),
    ("ninth", 9),
    ("tenth", 10),
];

fn lookup(table: &[(&str, u32)], w: &str) -> Option<u32> {
    table.iter().find(|(k, _)| *k == w).map(|(_, v)| *v)
}

/// Parse a spoken number starting at `i`. Returns the value and the number of
/// tokens used. Handles 0 to 199 style forms: "twenty five", "one hundred",
/// "a hundred", "hundred and five".
fn parse_number(tokens: &[String], i: usize) -> Option<(u32, usize)> {
    let w = |k: usize| tokens.get(k).map(|t| t.to_lowercase());
    let first = w(i)?;
    let mut pos = i;
    let mut value;
    if first == "a" && w(i + 1).as_deref() == Some("hundred") {
        value = 100;
        pos += 2;
    } else if first == "hundred" {
        value = 100;
        pos += 1;
    } else if let Some(t) = lookup(TENS, &first) {
        value = t;
        pos += 1;
        if let Some(u) = w(pos)
            .and_then(|x| lookup(UNITS, &x))
            .filter(|u| (1..=9).contains(u))
        {
            value += u;
            pos += 1;
        }
        return Some((value, pos - i));
    } else {
        let u = lookup(UNITS, &first)?;
        value = u;
        pos += 1;
        if w(pos).as_deref() == Some("hundred") && (1..=9).contains(&u) {
            value *= 100;
            pos += 1;
        } else {
            return Some((value, pos - i));
        }
    }
    // After a hundred: optional "and" then tens/units.
    let mut p2 = pos;
    if w(p2).as_deref() == Some("and") {
        p2 += 1;
    }
    if let Some(x) = w(p2) {
        if let Some(t) = lookup(TENS, &x) {
            value += t;
            p2 += 1;
            if let Some(u) = w(p2)
                .and_then(|x| lookup(UNITS, &x))
                .filter(|u| (1..=9).contains(u))
            {
                value += u;
                p2 += 1;
            }
            pos = p2;
        } else if let Some(u) = lookup(UNITS, &x).filter(|u| *u >= 1) {
            value += u;
            pos = p2 + 1;
        }
    }
    Some((value, pos - i))
}

/// Replace spoken numbers and ordinals with digits: "twenty five" becomes
/// "25", "third" becomes "3", "2nd" becomes "2".
pub fn numberize(text: &str) -> String {
    let tokens: Vec<String> = text.split_whitespace().map(str::to_string).collect();
    let mut out: Vec<String> = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        let lower = tokens[i].to_lowercase();
        if let Some(v) = lookup(ORDINALS, &lower) {
            out.push(v.to_string());
            i += 1;
            continue;
        }
        if let Some(stripped) = strip_ordinal_suffix(&lower) {
            out.push(stripped);
            i += 1;
            continue;
        }
        if let Some((v, used)) = parse_number(&tokens, i) {
            out.push(v.to_string());
            i += used;
            continue;
        }
        out.push(tokens[i].clone());
        i += 1;
    }
    out.join(" ")
}

fn strip_ordinal_suffix(w: &str) -> Option<String> {
    for suf in ["st", "nd", "rd", "th"] {
        if let Some(num) = w.strip_suffix(suf) {
            if !num.is_empty() && num.len() <= 2 && num.chars().all(|c| c.is_ascii_digit()) {
                return Some(num.to_string());
            }
        }
    }
    None
}

/// Split a normalised transcript into at most three clauses at "and", "then",
/// "and then" and "after that". Returns a single element when there is
/// nothing to split.
pub fn split_compound(text: &str) -> Vec<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut parts: Vec<Vec<&str>> = vec![Vec::new()];
    let mut i = 0;
    while i < words.len() {
        let w = words[i].to_lowercase();
        let w2 = words.get(i + 1).map(|x| x.to_lowercase());
        let skip = match (w.as_str(), w2.as_deref()) {
            ("and", Some("then")) | ("after", Some("that")) => 2,
            ("and", _) | ("then", _) | ("also", _) => 1,
            _ => 0,
        };
        if skip > 0 && !parts.last().is_some_and(Vec::is_empty) {
            parts.push(Vec::new());
            i += skip;
        } else if skip > 0 {
            i += skip;
        } else {
            parts.last_mut().expect("non-empty").push(words[i]);
            i += 1;
        }
    }
    parts
        .into_iter()
        .filter(|p| !p.is_empty())
        .map(|p| p.join(" "))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_filler_and_punctuation() {
        assert_eq!(
            normalize("Hey NightFoll, can you please open Safari?"),
            "open Safari"
        );
        assert_eq!(
            normalize("Turn the volume down 20%."),
            "Turn the volume down 20 percent"
        );
        assert_eq!(normalize("open Safari for me please"), "open Safari");
        assert_eq!(normalize("OK, mute"), "mute");
    }

    #[test]
    fn keeps_content_words_and_dots_inside_names() {
        assert_eq!(normalize("open node.js."), "open node.js");
        assert_eq!(
            normalize("shift the terminal to the right because I can't see it"),
            "shift the terminal to the right"
        );
        assert_eq!(
            normalize("turn it down so that I can sleep"),
            "turn it down"
        );
        assert_eq!(normalize("because I said so"), "because I said so");
        assert_eq!(normalize("open Wi-Fi settings"), "open wifi settings");
        assert_eq!(normalize("it's twenty-five"), "its twenty five");
    }

    #[test]
    fn unifies_variants() {
        assert_eq!(
            normalize("turn on do not disturb"),
            "turn on do not disturb"
        );
        assert_eq!(normalize("turn on don't disturb"), "turn on do not disturb");
        assert_eq!(normalize("minimise the window"), "minimize the window");
        assert_eq!(normalize("20 per cent"), "20 percent");
        assert_eq!(normalize("20 percentage"), "20 percent");
    }

    #[test]
    fn filler_only_text_is_not_erased() {
        assert_eq!(normalize("please"), "please");
        assert_eq!(normalize("ok"), "ok");
    }

    #[test]
    fn numberize_words() {
        let cases = [
            ("twenty five", "25"),
            ("twenty", "20"),
            ("fifteen percent", "15 percent"),
            ("one hundred", "100"),
            ("a hundred", "100"),
            ("hundred", "100"),
            ("one hundred and five", "105"),
            ("seventy two percent", "72 percent"),
            ("zero", "0"),
            ("volume to fifty", "volume to 50"),
            ("third tab", "3 tab"),
            ("2nd tab", "2 tab"),
            ("twenty thirty", "20 30"),
            ("twenty twenty", "20 20"),
            ("Open Two Dots", "Open 2 Dots"),
        ];
        for (i, o) in cases {
            assert_eq!(numberize(i), o, "input {i}");
        }
    }

    #[test]
    fn splits_compounds() {
        assert_eq!(
            split_compound("open Safari and mute"),
            vec!["open Safari", "mute"]
        );
        assert_eq!(
            split_compound("mute then open Notes and then close the tab"),
            vec!["mute", "open Notes", "close the tab"]
        );
        assert_eq!(split_compound("mute"), vec!["mute"]);
        assert_eq!(split_compound("and mute"), vec!["mute"]);
    }
}
