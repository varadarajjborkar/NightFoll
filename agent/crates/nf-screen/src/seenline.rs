//! Text that is only in the picture. Some apps leave a button out of what they tell accessibility,
//! while its words are plain to see. A line that says just what was asked for is that button; a word
//! in the middle of a sentence is none.

/// A line read off the picture, with its place on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenLine {
    /// Its text.
    pub text: String,
    /// Left, top, width and height.
    pub frame: (i64, i64, i64, i64),
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// The words a description gives in quotation marks, or after "called", "labelled" or "that says".
fn quoted(desc: &str) -> Option<&str> {
    const MARKS: &[char] = &['\'', '"', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}'];
    // An apostrophe stands inside a word, a mark at the edge of one.
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    let at: Vec<(usize, char)> = desc
        .char_indices()
        .filter(|(_, c)| MARKS.contains(c))
        .collect();
    let open = at.iter().position(|(i, _)| edge(desc[..*i].chars().last()));
    if let Some(o) = open {
        let from = at[o].0 + at[o].1.len_utf8();
        let close = at[o + 1..]
            .iter()
            .find(|(i, c)| edge(desc[i + c.len_utf8()..].chars().next()));
        if let Some((to, _)) = close {
            return Some(&desc[from..*to]).filter(|t| !t.trim().is_empty());
        }
    }
    let low = desc.to_ascii_lowercase();
    [
        " labelled ",
        " labeled ",
        " called ",
        " named ",
        " that says ",
        " saying ",
    ]
    .iter()
    .filter_map(|w| low.find(w).map(|i| i + w.len()))
    .min()
    .map(|i| &desc[i..])
}

/// The name in a description: "the Reject all button" names "reject all". `None` when it is said by
/// its place, its number or its looks, which no text tells.
pub fn name_in(desc: &str) -> Option<String> {
    if let Some(q) = quoted(desc) {
        let w = words(q.split(" in the ").next().unwrap_or(q));
        let name = w.join(" ");
        return (name.len() > 1 && w.len() <= 8).then_some(name);
    }
    const KINDS: &[&str] = &[
        "button", "link", "icon", "tab", "text", "option", "menu", "item", "row", "label", "word",
        "words", "thing", "one", "entry", "heading", "title", "box", "checkbox", "control",
    ];
    const LEADS: &[&str] = &[
        "the", "a", "an", "that", "this", "on", "says", "saying", "called", "named", "with",
        "which", "where", "it", "labelled", "labeled", "reading", "for",
    ];
    const NOT_BY_NAME: &[&str] = &[
        "left", "right", "top", "bottom", "middle", "center", "centre", "corner", "above", "below",
        "next", "first", "second", "third", "fourth", "fifth", "last", "picture", "photo", "image",
        "video", "red", "blue", "green", "yellow", "orange", "purple", "pink", "black", "white",
        "gray", "grey", "biggest", "largest", "smallest", "near", "beside", "under", "over",
    ];
    // "The button in the Safari window": where it is, is no part of its name.
    let low = desc.to_lowercase();
    let low = low.split(" in the ").next().unwrap_or(&low);
    let mut w = words(low);
    if w.iter().any(|x| NOT_BY_NAME.contains(&x.as_str())) {
        return None;
    }
    while w.first().is_some_and(|x| {
        LEADS.contains(&x.as_str()) || (w.len() > 1 && KINDS.contains(&x.as_str()))
    }) {
        w.remove(0);
    }
    while w.len() > 1 && w.last().is_some_and(|x| KINDS.contains(&x.as_str())) {
        w.pop();
    }
    let name = w.join(" ");
    (name.len() > 1 && w.len() <= 6 && !KINDS.contains(&name.as_str())).then_some(name)
}

/// The line without a sign before or behind it: a magnifying glass is read as "Q", a bullet or an
/// arrow as a letter or two. A number is no sign.
fn without_sign(text: &str) -> Option<String> {
    let w: Vec<&str> = text.split_whitespace().collect();
    // "No thanks" is not thanks.
    const WORDS: &[&str] = &[
        "no", "to", "go", "do", "on", "of", "in", "up", "if", "is", "it", "my", "me", "we", "or",
        "at", "by", "as", "an", "be", "he", "so", "us", "am", "i", "a",
    ];
    let sign = |t: &str| {
        t.chars().count() <= 2
            && !t.chars().any(char::is_numeric)
            && !WORDS.contains(&t.to_lowercase().as_str())
    };
    match w.as_slice() {
        [first, rest @ ..] if !rest.is_empty() && sign(first) => {
            Some(words(&rest.join(" ")).concat())
        }
        [rest @ .., last] if !rest.is_empty() && sign(last) => {
            Some(words(&rest.join(" ")).concat())
        }
        _ => None,
    }
}

/// The one line that says `name` and nothing else. Small slips of reading are allowed in longer
/// names, and a small sign beside it. `None` when there is none, or two.
pub fn line_saying<'a>(name: &str, lines: &'a [SeenLine]) -> Option<&'a SeenLine> {
    let want = words(name).concat();
    if want.chars().count() < 2 {
        return None;
    }
    // Two lines that fit end the search: which of them is not for the text to say.
    let one = |fits: &dyn Fn(&SeenLine) -> bool| {
        let mut hits = lines.iter().filter(|l| fits(l));
        let first = hits.next()?;
        Some(hits.next().is_none().then_some(first))
    };
    let long = want.chars().count();
    one(&|l| words(&l.text).concat() == want)
        .or_else(|| {
            one(&|l| long >= 6 && nf_fuzzy::similarity(&words(&l.text).concat(), &want) >= 0.87)
        })
        .or_else(|| one(&|l| long >= 3 && without_sign(&l.text).as_deref() == Some(want.as_str())))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(t: &[&str]) -> Vec<SeenLine> {
        t.iter()
            .enumerate()
            .map(|(i, s)| SeenLine {
                text: (*s).into(),
                frame: (10, 20 * i as i64, 80, 16),
            })
            .collect()
    }

    #[test]
    fn a_description_holds_a_name_or_none() {
        for (d, n) in [
            ("the Reject all button", Some("reject all")),
            ("Reject all", Some("reject all")),
            ("the button that says Save draft", Some("save draft")),
            (
                "the \"Continue\" link in the Safari window",
                Some("continue"),
            ),
            ("the button at the top right", None),
            ("the third photo", None),
            ("the button", None),
            ("the red one", None),
            ("clickable button labeled 'Writing'", Some("writing")),
            ("the blue button that says Don't save", Some("don t save")),
            ("the user's Add button", Some("user s add")),
            (
                "the link called \u{201c}Second try\u{201d}",
                Some("second try"),
            ),
            (
                "the button that says Next in the Safari window",
                Some("next"),
            ),
            ("the '' button", None),
            ("button saying \u{2019}\u{e9}\u{2019}", Some("\u{e9}")),
        ] {
            assert_eq!(name_in(d).as_deref(), n, "{d}");
        }
    }

    #[test]
    fn only_a_line_that_says_just_that_counts() {
        let l = lines(&[
            "We use cookies. Reject all or accept.",
            "Reject all",
            "Accept all",
            "Settings",
        ]);
        assert_eq!(line_saying("reject all", &l).map(|l| l.frame.1), Some(20));
        assert_eq!(line_saying("cookies", &l), None);
        assert_eq!(line_saying("reject", &l), None);
        // A magnifying glass, an arrow, and a number that is no sign.
        let l2 = lines(&["Q Search", "Medium C", "Page 2", "No thanks", "a", ""]);
        assert_eq!(line_saying("search", &l2).map(|l| l.frame.1), Some(0));
        assert_eq!(line_saying("medium", &l2).map(|l| l.frame.1), Some(20));
        assert_eq!(line_saying("page", &l2), None);
        assert_eq!(line_saying("thanks", &l2), None);
        // A slip of reading, and two of the same.
        assert_eq!(line_saying("setings", &l).map(|l| l.frame.1), Some(60));
        assert_eq!(
            line_saying("reject all", &lines(&["Reject all", "Reject All"])),
            None
        );
    }
}
