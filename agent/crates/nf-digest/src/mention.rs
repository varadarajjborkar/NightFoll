//! Which on-screen names the request mentions, and cleaned titles.
//!
//! `mentions` first tries the exact check (spacing and case only: "git hub" is "GitHub"), then
//! the shared name resolver (`nf_screen::name_score`: sound, short forms, decoration) over spans
//! of one to four words of the request, so a misheard name ("geo hotstar") is still marked.

/// Lowercase letters and digits only.
fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The parts of a title that can name it ("Turing machine - Wikipedia" gives both parts).
fn segments(label: &str) -> Vec<String> {
    let mut parts: Vec<String> = vec![squash(label)];
    for sep in [" - ", " | ", " \u{2013} ", " \u{2022} ", ": "] {
        if label.contains(sep) {
            parts.extend(label.split(sep).map(squash));
        }
    }
    parts.retain(|p| p.chars().count() >= 4);
    parts.sort();
    parts.dedup();
    parts
}

/// Whether the request mentions `label`, ignoring spacing and case (windows of one to four
/// consecutive words are joined and compared with each part of the label).
pub(crate) fn mentions(request: &str, label: &str) -> bool {
    let words: Vec<&str> = request
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let segs = segments(label);
    if segs.is_empty() {
        return false;
    }
    for i in 0..words.len() {
        let mut joined = String::new();
        for w in words.iter().skip(i).take(4) {
            joined.push_str(&squash(w));
            if segs.contains(&joined) {
                return true;
            }
        }
    }
    // The shared resolver: a span that is not only filler and fits the label by sound or form.
    for i in 0..words.len() {
        for n in 1..=4 {
            let Some(span) = words.get(i..i + n) else {
                break;
            };
            if span
                .iter()
                .all(|w| FILLER.contains(&w.to_lowercase().as_str()))
            {
                continue;
            }
            let span = span.join(" ");
            if span.chars().filter(|c| c.is_alphanumeric()).count() >= 4
                && nf_screen::name_score(&span, label) >= RESOLVER_MIN
            {
                return true;
            }
        }
    }
    false
}

/// The resolver score from which a span names the label (sound-alike and short forms pass,
/// a lone shared word does not).
const RESOLVER_MIN: u32 = 72;

/// Words that never name anything on their own.
const FILLER: &[&str] = &[
    "a", "an", "the", "to", "of", "on", "in", "and", "or", "please", "could", "can", "you",
    "would", "open", "close", "go", "switch", "tab", "tabs", "window", "app", "page", "site",
    "this", "that", "it", "my", "me", "i", "want", "wanted", "like", "now", "just", "also", "as",
    "well", "new",
];

/// A title as the user would say it: the unread-count prefix "(3) " and a trailing " - <app>"
/// (browsers append their name) are dropped.
pub(crate) fn clean_title(title: &str, app: &str) -> String {
    let mut t = title.trim().to_string();
    if t.starts_with('(') {
        if let Some(end) = t.find(") ") {
            if t[1..end].chars().all(|c| c.is_ascii_digit()) && end > 1 {
                t = t[end + 2..].to_string();
            }
        }
    }
    let app = app.trim();
    if !app.is_empty() {
        for sep in [" - ", " | ", " \u{2013} "] {
            let tail = format!("{sep}{app}");
            if t.to_lowercase().ends_with(&tail.to_lowercase()) && t.len() > tail.len() {
                t.truncate(t.len() - tail.len());
                break;
            }
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spacing_and_case() {
        assert!(mentions("close the git hub tab", "GitHub - home"));
        assert!(mentions("open chat GPT", "ChatGPT"));
        assert!(mentions("go to hackernews", "Hacker News - home"));
        assert!(mentions("open you tube", "YouTube"));
        assert!(mentions("close the new tab one", "New Tab"));
    }

    #[test]
    fn other_apps_and_parts() {
        assert!(mentions(
            "switch to the turing machine page",
            "Turing machine - Wikipedia"
        ));
        assert!(mentions("open wikipedia", "Turing machine - Wikipedia"));
        assert!(mentions("show me the quarterly report", "Quarterly report"));
    }

    #[test]
    fn no_false_hits() {
        assert!(!mentions("close the tab", "GitHub - home"));
        assert!(!mentions("turn the volume down", "Mail - Inbox"));
        assert!(!mentions("open mail", "Inbox"));
        assert!(!mentions("hi", "Hi"));
    }

    #[test]
    fn titles() {
        assert_eq!(clean_title("(3) Inbox - Comet", "Comet"), "Inbox");
        assert_eq!(
            clean_title("GitHub - Google Chrome", "Google Chrome"),
            "GitHub"
        );
        assert_eq!(clean_title("Comet", "Comet"), "Comet");
        assert_eq!(clean_title("(beta) Notes", "Comet"), "(beta) Notes");
    }

    #[test]
    fn a_misheard_or_short_name_is_still_marked() {
        assert!(mentions("I wanted to open geo hotstar", "JioHotstar"));
        assert!(mentions(
            "switch to the you tube music tab",
            "YouTube Music"
        ));
        assert!(mentions(
            "close chat GPT please",
            "ChatGPT - Memory usage - 190 MB"
        ));
    }

    #[test]
    fn filler_and_unrelated_words_mark_nothing() {
        assert!(!mentions(
            "close this tab",
            "Reddit - The heart of the internet"
        ));
        assert!(!mentions(
            "scroll down a bit",
            "Kaggle: The World's AI Proving Ground"
        ));
    }
}
