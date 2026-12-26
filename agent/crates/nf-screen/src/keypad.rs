//! "Press seven plus eight equals", "one two three four": several buttons named one after the other,
//! as on a calculator or a number pad. Each word is looked up among the buttons in view; when one of
//! them has no button, nothing is taken.

use crate::tree::Element;

const DIGITS: &[&str] = &[
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
];
const TEENS: &[&str] = &[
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
];
const TENS: &[&str] = &[
    "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

/// What a sign is called, first by people and then on buttons.
const SIGNS: &[(&[&str], &[&str])] = &[
    (&["plus", "+", "add"], &["add", "plus", "+"]),
    (
        &["minus", "-", "subtract"],
        &["subtract", "minus", "-", "\u{2212}"],
    ),
    (
        &[
            "times",
            "multiply",
            "multiplied",
            "x",
            "*",
            "\u{d7}",
            "into",
        ],
        &["multiply", "times", "\u{d7}", "*", "x"],
    ),
    (
        &["divide", "divided", "over", "/", "\u{f7}"],
        &["divide", "\u{f7}", "/"],
    ),
    (&["equals", "equal", "="], &["equals", "equal", "="]),
    (
        &["point", "dot", "decimal"],
        &[
            "point",
            "decimal",
            "decimal point",
            "decimal separator",
            ".",
        ],
    ),
    (&["percent", "%"], &["percent", "%"]),
];

/// The words of the request, with "7+8" taken apart.
fn words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in text.to_lowercase().split_whitespace() {
        let mut cur = String::new();
        let bare = w.trim_matches(|c| matches!(c, ',' | '.' | '?' | '!'));
        for c in bare.chars() {
            if matches!(c, '+' | '*' | '/' | '=' | '%' | '\u{d7}' | '\u{f7}' | '-') {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                out.push(c.to_string());
            } else {
                cur.push(c);
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    out
}

/// The buttons to press in their order, or `None` when the request is no such row of names. At
/// least three: one or two may be a name of its own ("press three").
pub fn spelled(text: &str, els: &[Element]) -> Option<Vec<String>> {
    let buttons: Vec<(String, &Element)> = els
        .iter()
        .filter(|e| e.role == "Button" && e.enabled && e.frame.is_some())
        .map(|e| (e.lead().trim().to_lowercase(), e))
        .collect();
    let find = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| buttons.iter().find(|(l, _)| l == n))
            .map(|(_, e)| e.r#ref.clone())
    };
    let digit = |d: usize| find(&[&d.to_string(), DIGITS[d]]);
    // A pad has all ten: a page with a button "2" on it is none.
    if !(0..10).all(|d| digit(d).is_some()) {
        return None;
    }
    let all = words(text);
    let mut w: &[String] = &all;
    let mut sums = false;
    while let Some(f) = w.first() {
        match f.as_str() {
            "calculate" | "compute" => sums = true,
            "what" | "what's" | "whats" | "is" => sums = true,
            "uh" | "um" | "okay" | "ok" | "so" | "now" | "and" | "then" | "please" | "can"
            | "could" | "you" | "press" | "click" | "tap" | "hit" | "type" | "enter" | "do"
            | "put" | "in" | "on" | "dial" | "the" | "just" | "me" | "yeah" => {}
            _ => break,
        }
        w = &w[1..];
    }
    let mut out: Vec<String> = Vec::new();
    let mut signs = 0;
    let mut ends = false;
    let mut i = 0;
    while let Some(x) = w.get(i) {
        let x = x.as_str();
        i += 1;
        ends = false;
        if let Some(d) = DIGITS.iter().position(|n| *n == x) {
            out.push(digit(d)?);
        } else if let Some(d) = TEENS.iter().position(|n| *n == x) {
            out.push(digit(1)?);
            out.push(digit(d)?);
        } else if let Some(t) = TENS.iter().position(|n| *n == x) {
            out.push(digit(t + 2)?);
            // "Twenty five" is 25, "twenty" alone 20.
            let one = w
                .get(i)
                .and_then(|n| DIGITS.iter().position(|d| d == n))
                .filter(|d| *d > 0);
            out.push(digit(one.unwrap_or(0))?);
            i += usize::from(one.is_some());
        } else if x.chars().all(|c| c.is_ascii_digit() || c == '.') {
            for c in x.chars() {
                out.push(match c.to_digit(10) {
                    Some(d) => digit(d as usize)?,
                    None => find(SIGNS[5].1)?,
                });
            }
        } else if let Some((_, on)) = SIGNS.iter().find(|(said, _)| said.contains(&x)) {
            out.push(find(on)?);
            signs += 1;
            ends = x.starts_with("equal") || x == "=";
            // "Divided by", "multiplied by", "equal to".
            i += usize::from(w.get(i).is_some_and(|n| n == "by" || n == "to"));
        } else if !matches!(
            x,
            "and" | "then" | "please" | "uh" | "um" | "now" | "is" | "for" | "me"
        ) {
            return None;
        }
    }
    if sums && signs > 0 && !ends {
        out.push(find(SIGNS[4].1)?);
    }
    (out.len() >= 3).then_some(out)
}

/// Whether the words name a row of keys, whatever is on the screen: "nine times six equals".
pub fn is_a_row_of_keys(text: &str) -> bool {
    let signs = SIGNS.iter().map(|(_, on)| on[0].to_string());
    let pad: Vec<Element> = (0..10)
        .map(|d| d.to_string())
        .chain(signs)
        .map(|label| Element {
            r#ref: label.clone(),
            role: "Button".into(),
            label,
            value: String::new(),
            frame: Some((0, 0, 40, 40)),
            enabled: true,
            focused: false,
            selected: false,
            checked: false,
            depth: 1,
            index: 0,
        })
        .collect();
    spelled(text, &pad).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_tree;

    #[test]
    fn a_row_of_keys_is_known_by_its_words() {
        for t in [
            "press nine times six equals",
            "what is 45 plus 17?",
            "one two three four",
        ] {
            assert!(is_a_row_of_keys(t), "{t}");
        }
        for t in [
            "press equals",
            "press three",
            "open the second video",
            "take five minutes off",
        ] {
            assert!(!is_a_row_of_keys(t), "{t}");
        }
    }

    #[test]
    fn a_row_of_names_is_pressed_one_by_one() {
        let mut t = String::from("e90 Window \"Calculator\" @0,0,230,400\n");
        for (i, n) in ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"]
            .iter()
            .enumerate()
        {
            t.push_str(&format!(" e{i} Button \"{n}\" @{},50,40,40\n", 50 * i));
        }
        for (i, n) in ["Add", "Subtract", "Multiply", "Divide", "Equals", "Point"]
            .iter()
            .enumerate()
        {
            t.push_str(&format!(" e2{i} Button \"{n}\" @{},100,40,40\n", 50 * i));
        }
        let els = parse_tree(&t);
        for (said, want) in [
            ("press seven plus eight equals", "e7 e20 e8 e24"),
            ("Calculate twenty five times 4", "e2 e5 e22 e4 e24"),
            ("what is 12+30?", "e1 e2 e20 e3 e0 e24"),
            ("uh type nineteen divided by two equals", "e1 e9 e23 e2 e24"),
            ("one two three", "e1 e2 e3"),
            ("press 3.5 minus 1", "e3 e25 e5 e21 e1"),
        ] {
            assert_eq!(
                spelled(said, &els).map(|v| v.join(" ")).as_deref(),
                Some(want),
                "{said}"
            );
        }
        for t in [
            "press seven",
            "close the calculator",
            "make some random sums",
            "what is this",
            "open three tabs",
        ] {
            assert_eq!(spelled(t, &els), None, "{t}");
        }
        let page = parse_tree("e1 Button \"1\" @0,0,20,20\n e2 Button \"2\" @30,0,20,20");
        assert_eq!(spelled("one two one", &page), None);
    }
}
