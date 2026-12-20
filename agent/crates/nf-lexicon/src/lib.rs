//! Vocabulary biasing by post-ASR snapping.
//!
//! The executor knows the installed app names and settings panes. Spans of one to three
//! words in the transcript that are close to a vocabulary entry (edit distance on letters,
//! or on a coarse phonetic key) are replaced by the entry. Mirrors
//! `evals/stt/lexicon_eval.py`, where it lowered command WER from 6.8% to 5.3% and raised
//! entity accuracy from 92% to 96% on the synthetic command set, with no change on 150
//! conversational Indian-English clips.

const STOP: &[&str] = &[
    "to", "a", "an", "of", "in", "on", "is", "for", "or", "at", "by", "and", "the", "it", "as",
    "be", "my", "me", "he", "we", "so", "no",
];
const PROTECT: &[&str] = &[
    "open",
    "quit",
    "close",
    "hide",
    "show",
    "turn",
    "on",
    "off",
    "the",
    "volume",
    "tab",
    "to",
    "by",
    "percent",
    "play",
    "pause",
    "next",
    "set",
    "up",
    "down",
    "of",
    "in",
    "a",
    "mute",
    "go",
    "for",
    "me",
    "take",
    "add",
    "remove",
    "from",
    "dock",
    "settings",
    "can",
    "you",
    "please",
    "hey",
    "lock",
    "sleep",
    "click",
    "clicks",
    "tap",
    "press",
    "select",
    "scroll",
    "type",
    "search",
    "find",
    "chat",
    "chats",
    "send",
    "call",
    "start",
    "stop",
    "make",
    "mode",
    "dark",
    "light",
    "window",
    "screen",
    "bright",
    "brightness",
    "new",
    "back",
    "here",
    "there",
    "this",
    "that",
];

#[derive(Debug, Clone)]
struct Entry {
    name: String,
    norm: String,
    key: String,
}

#[derive(Debug, Clone, Default)]
pub struct Lexicon {
    entries: Vec<Entry>,
}

fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn phon(s: &str) -> String {
    let mut s = norm(s);
    for (a, b) in [
        ("ph", "f"),
        ("ck", "k"),
        ("c", "k"),
        ("q", "k"),
        ("x", "ks"),
        ("z", "s"),
        ("v", "f"),
        ("w", "v"),
        ("gh", "g"),
        ("j", "g"),
        ("d", "t"),
        ("b", "p"),
    ] {
        s = s.replace(a, b);
    }
    let mut it = s.chars();
    match it.next() {
        None => String::new(),
        Some(first) => {
            let rest: String = it.filter(|c| !"aeiouyh".contains(*c)).collect();
            format!("{first}{rest}")
        }
    }
}

fn lev(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let v = (prev[j + 1] + 1)
                .min(cur[j] + 1)
                .min(prev[j] + usize::from(ca != cb));
            cur.push(v);
        }
        prev = cur;
    }
    prev[b.len()]
}

fn ratio(a: &str, b: &str) -> f32 {
    lev(a, b) as f32 / a.chars().count().max(b.chars().count()).max(1) as f32
}

impl Lexicon {
    pub fn new<S: AsRef<str>>(names: &[S]) -> Self {
        let entries = names
            .iter()
            .map(|n| Entry {
                name: n.as_ref().to_string(),
                norm: norm(n.as_ref()),
                key: phon(n.as_ref()),
            })
            .filter(|e| e.norm.len() >= 4)
            .collect();
        Self { entries }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Return `text` with near-miss spans replaced by lexicon entries.
    pub fn correct(&self, text: &str) -> String {
        if self.entries.is_empty() {
            return text.to_string();
        }
        let words: Vec<&str> = text.split_whitespace().collect();
        let mut out: Vec<String> = Vec::with_capacity(words.len());
        let mut i = 0;
        while i < words.len() {
            let mut hit: Option<(usize, String)> = None;
            for span in (1..=3).rev() {
                if i + span > words.len() {
                    continue;
                }
                let cw = &words[i..i + span];
                let cand = norm(&cw.concat());
                if cand.len() < 4 || (span == 1 && PROTECT.contains(&cand.as_str())) {
                    continue;
                }
                if span > 1
                    && (STOP.contains(&norm(cw[0]).as_str())
                        || STOP.contains(&norm(cw[span - 1]).as_str()))
                {
                    continue;
                }
                let cp = phon(&cand);
                let mut best: Option<(f32, &Entry)> = None;
                for e in &self.entries {
                    if cand.len().abs_diff(e.norm.len()) > 3 {
                        continue;
                    }
                    let dl = ratio(&cand, &e.norm);
                    let dp = ratio(&cp, &e.key);
                    let lim = if e.norm.len() <= 5 { 0.2 } else { 0.26 };
                    let ok = dl <= lim || (dp <= 0.2 && dl <= 0.4 && e.norm.len() > 5);
                    if ok {
                        let sc = dl.min(dp + 0.05);
                        if best.map(|(b, _)| sc < b).unwrap_or(true) {
                            best = Some((sc, e));
                        }
                    }
                }
                if let Some((_, e)) = best {
                    let last = cw[span - 1];
                    let tail: String = last
                        .chars()
                        .rev()
                        .take_while(|c| !c.is_ascii_alphanumeric())
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect();
                    hit = Some((span, format!("{}{}", e.name, tail)));
                    break;
                }
            }
            match hit {
                Some((span, rep)) => {
                    out.push(rep);
                    i += span;
                }
                None => {
                    out.push(words[i].to_string());
                    i += 1;
                }
            }
        }
        out.join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lex() -> Lexicon {
        Lexicon::new(&[
            "Chrome", "Slack", "WhatsApp", "Postman", "Firefox", "Terminal", "Calendar", "Mail",
            "Finder",
        ])
    }

    #[test]
    fn command_words_are_not_snapped() {
        // Live demo 2026-12-20: "click on me chat" became "Clock on Me Chat" (Clock is installed).
        let l = Lexicon::new(&["Clock", "Chess", "Photos", "Stocks", "Notes"]);
        assert_eq!(
            l.correct("Could you click on me chat?"),
            "Could you click on me chat?"
        );
        assert_eq!(l.correct("select the chat"), "select the chat");
        assert_eq!(l.correct("open clock"), "open Clock");
    }

    #[test]
    fn snaps_near_misses() {
        let l = lex();
        assert_eq!(
            l.correct("Take VATs app off the dock."),
            "Take WhatsApp off the dock."
        );
        assert_eq!(l.correct("Quit Fi Fox"), "Quit Firefox");
        assert_eq!(
            l.correct("Add Postmon to the doc."),
            "Add Postman to the doc."
        );
        assert_eq!(l.correct("O can find her."), "O can Finder.");
    }

    #[test]
    fn leaves_ordinary_speech_alone() {
        let l = lex();
        for s in [
            "the rail station",
            "open the main door",
            "turn the volume down",
            "so for the past years",
        ] {
            assert_eq!(l.correct(s), s);
        }
    }
}
