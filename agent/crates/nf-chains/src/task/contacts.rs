//! Finding the contact a request names among the names a chat list shows, and the message that
//! goes with it. Spoken names are matched the way they sound ("Ryan Bains" for "Aaryan Bains") and
//! by first or last name alone; two names that fit about equally are ambiguous, and the caller
//! asks instead of guessing.

use super::steps::clean;
use nf_fuzzy::{phonetic_score, score_phrase, Phrase};

/// The contact and the message found in the words after "send".
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    /// The best contact.
    pub name: String,
    /// The words that are the message (the name and the connectors removed).
    pub text: String,
    /// Every contact that fits about as well as the best, when there is more than one.
    pub ambiguous: Vec<String>,
}

/// Score of the best span of the request against one name, with the span (start, length). A span
/// that fits the whole name wins over one that fits only its first or last name.
fn best_for(low: &[String], name: &str) -> Option<(u32, usize, usize)> {
    let full = Phrase::new(name);
    let mut whole: Option<(u32, usize, usize)> = None;
    let mut part: Option<(u32, usize, usize)> = None;
    let better = |cur: &Option<(u32, usize, usize)>, s: u32, len: usize| {
        cur.is_none_or(|b| s > b.0 || (s == b.0 && len > b.2))
    };
    for st in 0..low.len() {
        for len in 1..=3.min(low.len() - st) {
            let span = &low[st..st + len];
            let ph = Phrase::from_words(span.to_vec());
            for s in [score_phrase(&ph, &full), phonetic_score(span, &full.words)]
                .into_iter()
                .flatten()
            {
                if better(&whole, s, len) {
                    whole = Some((s, st, len));
                }
            }
            // first or last name alone: a little lower than the whole name
            if len == 1 && full.words.len() > 1 {
                for w in full.words.iter().filter(|w| w.chars().count() >= 3) {
                    let wp = Phrase::new(w);
                    for s in [score_phrase(&ph, &wp), phonetic_score(span, &wp.words)]
                        .into_iter()
                        .flatten()
                    {
                        let s = s.saturating_sub(8);
                        if better(&part, s, len) {
                            part = Some((s, st, len));
                        }
                    }
                }
            }
        }
    }
    whole
        .filter(|b| b.0 >= 70)
        .or_else(|| part.filter(|b| b.0 >= 70))
}

/// Find the contact in `rest` ("Pranit hi", "hello there to Mom", "Ryan Bains saying I am late").
pub fn pick(rest: &str, roster: &[String]) -> Option<Pick> {
    let raw: Vec<&str> = rest.split_whitespace().collect();
    let low: Vec<String> = raw.iter().map(|w| clean(w)).collect();
    let mut found: Vec<(u32, usize, usize, &String)> = roster
        .iter()
        .filter_map(|n| best_for(&low, n).map(|(s, st, len)| (s, st, len, n)))
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    let (top, st, len, name) = *found.first()?;
    // Same words as the name, whole: nothing else competes.
    let exact_name = raw[st..st + len]
        .join(" ")
        .eq_ignore_ascii_case(name.trim());
    let ambiguous: Vec<String> = if exact_name && top >= 95 {
        Vec::new()
    } else {
        let near: Vec<String> = found
            .iter()
            .filter(|f| f.0 + 15 >= top)
            .map(|f| f.3.clone())
            .collect();
        if near.len() > 1 {
            near
        } else {
            Vec::new()
        }
    };
    let mut text: Vec<&str> = raw
        .iter()
        .enumerate()
        .filter(|(i, _)| *i < st || *i >= st + len)
        .map(|(_, w)| *w)
        .collect();
    while text.first().is_some_and(|w| {
        matches!(
            clean(w).as_str(),
            "to" | "saying" | "say" | "that" | "says" | "message" | "a" | "the" | "it"
        )
    }) {
        text.remove(0);
    }
    while text
        .last()
        .is_some_and(|w| matches!(clean(w).as_str(), "to" | "saying"))
    {
        text.pop();
    }
    Some(Pick {
        name: name.clone(),
        text: text.join(" "),
        ambiguous,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roster() -> Vec<String> {
        [
            "Mom",
            "Aaryan Bains",
            "Aryan Sinha",
            "Pranit Shetty",
            "Prajwal Rao",
            "Pratik Jain",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    #[test]
    fn a_first_name_finds_the_full_contact() {
        let p = pick("Pranit hi", &roster()).unwrap();
        assert_eq!((p.name.as_str(), p.text.as_str()), ("Pranit Shetty", "hi"));
        assert!(p.ambiguous.is_empty(), "{:?}", p.ambiguous);
        let p = pick("hello there to Mom", &roster()).unwrap();
        assert_eq!((p.name.as_str(), p.text.as_str()), ("Mom", "hello there"));
    }

    #[test]
    fn a_misheard_name_is_found_by_sound() {
        let p = pick("Ryan Bains saying I am late", &roster()).unwrap();
        assert_eq!(p.name, "Aaryan Bains");
        assert_eq!(p.text, "I am late");
        assert!(p.ambiguous.is_empty(), "{:?}", p.ambiguous);
    }

    #[test]
    fn two_names_that_fit_equally_are_ambiguous() {
        let p = pick("Aryan Bains hello", &roster()).unwrap();
        assert!(p.ambiguous.len() >= 2, "{p:?}");
        let p = pick("Aaryan Bains hello", &roster()).unwrap();
        assert!(p.ambiguous.is_empty(), "{p:?}");
        let p = pick("Aryan Sinha hello", &roster()).unwrap();
        assert!(p.ambiguous.is_empty(), "{p:?}");
        assert_eq!(p.name, "Aryan Sinha");
    }

    #[test]
    fn an_unknown_name_finds_nothing() {
        assert!(pick("Zubin hello", &roster()).is_none());
    }
}
