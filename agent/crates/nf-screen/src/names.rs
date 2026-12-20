//! The one place where the app-skills code reaches the shared sound-alike helpers. When the
//! helpers move to a shared module, only the `use` line below changes.

use nf_fuzzy::{similarity, skeleton, sound_key};

/// Lower-case alphanumeric words of `s` (apostrophes kept).
pub(crate) fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Whether two single words are the same word as heard or typed: equal, one a prefix of the
/// other (4 letters and up), or a close sound-alike (6 letters and up, same first sound).
pub(crate) fn same_word(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    if short.chars().count() >= 4 && long.starts_with(short) {
        return true;
    }
    let (ka, kb) = (sound_key(a), sound_key(b));
    if ka.chars().count() < 6 || kb.chars().count() < 6 || ka.chars().next() != kb.chars().next() {
        return false;
    }
    similarity(&ka, &kb) >= 0.8 && similarity(&skeleton(&ka), &skeleton(&kb)) >= 0.8
}

/// Words that carry no topic when matching "the message about the meeting".
const FILLER: &[&str] = &[
    "the",
    "a",
    "an",
    "about",
    "that",
    "this",
    "of",
    "on",
    "in",
    "to",
    "for",
    "from",
    "with",
    "and",
    "is",
    "was",
    "says",
    "said",
    "saying",
    "message",
    "messages",
    "text",
    "msg",
    "one",
    "which",
    "where",
    "he",
    "she",
    "they",
    "his",
    "her",
    "their",
    "my",
    "me",
    "you",
    "your",
    "i",
    "it",
    "regarding",
    "concerning",
    "mentioning",
    "mentions",
    "mentioned",
    "talking",
    "asking",
    "sent",
    "last",
    "latest",
    "recent",
    "previous",
    "first",
];

/// Topic words of a message description.
pub(crate) fn topic_words(s: &str) -> Vec<String> {
    words(s)
        .into_iter()
        .filter(|w| !FILLER.contains(&w.as_str()))
        .collect()
}

/// Share (0..=1) of `topic` words found in `text`.
pub(crate) fn topic_overlap(topic: &[String], text: &str) -> f64 {
    if topic.is_empty() {
        return 0.0;
    }
    let tw = words(text);
    let hit = topic
        .iter()
        .filter(|t| tw.iter().any(|w| same_word(t, w)))
        .count();
    hit as f64 / topic.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_match_by_prefix_and_sound() {
        assert!(same_word("meeting", "meetings"));
        assert!(same_word("nadial", "naudiyal"));
        assert!(!same_word("rahil", "rahul"));
        assert!(!same_word("cat", "dog"));
    }

    #[test]
    fn overlap_counts_topic_words() {
        let t = topic_words("the message about the meeting tomorrow");
        assert_eq!(t, ["meeting", "tomorrow"]);
        assert!(topic_overlap(&t, "Can we move the meeting to 5?") >= 0.5);
        assert_eq!(topic_overlap(&t, "lunch?"), 0.0);
    }
}
