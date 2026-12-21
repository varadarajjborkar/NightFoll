//! Post-recognition correction: replace a span of the transcript with a vocabulary term when
//! the two sound or spell alike strongly enough.
//!
//! One knob, `fuzziness` (0.0 off to 1.0 aggressive), sets the score a span must reach. The
//! score blends three views of the same pair of names (sound key, consonant skeleton, letters)
//! and then adds a prior from the term's [`Source`] (a label that is on screen right now needs
//! less evidence than an installed app) and from the words around the span ("open ___",
//! "___ browser"). A span that is an ordinary English word needs more evidence, and a span
//! inside verbatim text ("type ...", "send ... saying ...") is left alone except for proper
//! names (chat and contact terms).

use nf_fuzzy::{levenshtein, similarity, skeleton, sound_key, Phrase};

use crate::{Source, Vocabulary};

/// Settings of the corrector.
#[derive(Debug, Clone, PartialEq)]
pub struct CorrectorConfig {
    /// 0.0 turns correction off; 1.0 accepts weak matches.
    pub fuzziness: f64,
    /// Score added for a term by source, indexed by [`Source::rank`]: visible, running, chat,
    /// site, installed, lexicon.
    pub boosts: [f64; 6],
    /// Score added when the neighbouring words expect a name ("open ___", "___ browser").
    pub cue_bonus: f64,
    /// Score taken off when the span is an ordinary English word ("comment", "shots").
    pub common_penalty: f64,
    /// Longest span in words.
    pub max_span: usize,
}

impl Default for CorrectorConfig {
    fn default() -> Self {
        Self {
            fuzziness: 0.6,
            boosts: [0.10, 0.06, 0.04, 0.04, 0.0, -0.02],
            cue_bonus: 0.04,
            common_penalty: 0.10,
            max_span: 3,
        }
    }
}

impl CorrectorConfig {
    /// The score a candidate must reach at this fuzziness.
    pub fn threshold(&self) -> f64 {
        0.97 - 0.30 * self.fuzziness.clamp(0.0, 1.0)
    }
}

/// One replacement that was made.
#[derive(Debug, Clone, PartialEq)]
pub struct Correction {
    /// The words as recognised.
    pub from: String,
    /// The term written in their place.
    pub to: String,
    /// Source of the term.
    pub source: Source,
    /// Final score, including priors.
    pub score: f64,
}

/// The corrected transcript and what changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Corrected {
    /// Text after correction (equal to the input when nothing changed).
    pub text: String,
    /// Replacements, in order of position.
    pub changes: Vec<Correction>,
}

/// The corrector. Cheap to build; holds only its settings.
#[derive(Debug, Clone, Default)]
pub struct Corrector {
    cfg: CorrectorConfig,
}

/// Command words that are never a name, so they are never replaced on their own.
const COMMAND: &[&str] = &[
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
    "tabs",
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
    "switch",
    "first",
    "last",
    "minimize",
    "maximize",
    "browser",
    "app",
    "could",
    "would",
    "video",
    "like",
    "reduce",
    "increase",
    "decrease",
    "bring",
    "front",
    "again",
    "right",
    "left",
    "top",
    "bottom",
    "it",
    "and",
    "then",
    "also",
];

/// Ordinary English words a recogniser may produce for a name. A span made of one of these
/// needs more evidence than an unusual word.
const COMMON: &[&str] = &[
    "comment",
    "comments",
    "message",
    "page",
    "note",
    "sort",
    "shots",
    "shot",
    "chase",
    "test",
    "hearts",
    "versus",
    "comic",
    "comet",
    "chair",
    "chairs",
    "cheese",
    "ships",
    "short",
    "shore",
    "sports",
    "chrome",
    "mail",
    "notes",
    "clock",
    "photos",
    "music",
    "maps",
    "books",
    "stocks",
    "home",
    "files",
    "games",
    "news",
    "weather",
    "calendar",
    "contacts",
    "messages",
    "preview",
    "reminders",
    "safari",
    "terminal",
    "code",
    "phone",
    "face",
    "time",
    "pages",
    "numbers",
    "keynote",
    "update",
    "updates",
    "subscription",
    "reel",
    "reels",
    "real",
    "reals",
    "feel",
    "feels",
];

/// The 10,000 most frequent English words (see `data/README.md`).
static COMMON_10K: &str = include_str!("../data/common_words_10k.txt");

/// Whether `word` (lower case letters and digits) is an ordinary English word: in the built-in list of
/// the most frequent words or in the short list of names that also read as words.
pub fn is_common_word(word: &str) -> bool {
    use std::collections::HashSet;
    use std::sync::OnceLock;
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| {
        COMMON_10K
            .lines()
            .map(str::trim)
            .filter(|w| !w.is_empty())
            .collect()
    })
    .contains(word)
        || COMMON.contains(&word)
}

/// Least base score a span of five letters or fewer needs.
const SHORT_MIN: f64 = 0.93;

/// Function words that never belong inside a multi-word name ("not has" is not "Notes").
const STOP: &[&str] = &[
    "not", "has", "had", "have", "was", "were", "is", "are", "am", "be", "been", "what", "whats",
    "who", "how", "why", "when", "where", "which", "i", "you", "we", "he", "she", "they", "them",
    "do", "did", "does", "so", "if", "as", "at", "or", "but", "my", "your", "his", "her", "its",
    "our", "no", "yes", "than", "just", "will", "can", "um", "uh", "ok", "okay", "sort", "kind",
    "some", "any", "all", "one", "two",
];

/// First words of a spoken "VS Code" that may overlap a protected app name.
const VS_PARTICLES: &[&str] = &["vs", "versus", "vsc"];

/// Words before a span that expect a name.
const CUE_BEFORE: &[&str] = &[
    "open", "close", "quit", "launch", "minimize", "maximize", "hide", "switch", "to", "on", "in",
    "from", "select", "click", "tap", "bring", "start", "show", "of", "into",
];

/// Words that put the next word in the verb slot ("I'm wiring", "it should", "I don't know"): what
/// follows is a verb, never a name.
const SUBJECTS: &[&str] = &[
    "i", "im", "ive", "id", "ill", "you", "youre", "we", "were", "they", "theyre", "he", "she",
    "it", "its", "dont", "didnt", "doesnt", "cant", "wont", "wouldnt", "couldnt", "shouldnt",
    "isnt", "arent", "wasnt", "not", "who",
];

/// Words after a span that expect a name before them.
const CUE_AFTER: &[&str] = &[
    "browser",
    "app",
    "application",
    "window",
    "tab",
    "tabs",
    "chat",
    "website",
    "page",
    "on",
    "in",
];

/// Words that start verbatim text: what follows is typed or sent as written.
const VERBATIM: &[&str] = &["type", "types", "typing", "saying", "says", "enter"];

#[derive(Debug, Clone)]
struct Token {
    raw: String,
    core: String,
    /// A possessive `'s` that was cut off the core and goes back after a replacement.
    possessive: &'static str,
    /// Starts a new clause: the previous token ended with `.`, `,`, `;`, `?` or `!`.
    barrier_before: bool,
}

fn tokenize(text: &str) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    let mut barrier = false;
    for raw in text.split_whitespace() {
        let body = raw.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
        let possessive = ["'s", "\u{2019}s"]
            .into_iter()
            .find(|p| body.len() > 3 && body.ends_with(p))
            .unwrap_or("");
        let stem = &body[..body.len() - possessive.len()];
        // An address or file name ("Reddit.com", "a/b") is not a spoken name.
        let core: String = if stem.contains(['.', '/', '@', ':', '_']) {
            String::new()
        } else {
            stem.chars()
                .filter(|c| c.is_alphanumeric())
                .collect::<String>()
                .to_lowercase()
        };
        out.push(Token {
            raw: raw.to_string(),
            core,
            possessive: if possessive.is_empty() {
                ""
            } else if possessive.starts_with('\'') {
                "'s"
            } else {
                "\u{2019}s"
            },
            barrier_before: barrier,
        });
        barrier = raw.ends_with(['.', ',', ';', '?', '!', ':']);
    }
    out
}

/// Index of the first verbatim token, if the request contains typed or sent text.
fn verbatim_start(tokens: &[Token]) -> Option<usize> {
    tokens
        .iter()
        .position(|t| VERBATIM.contains(&t.core.as_str()))
        .map(|i| i + 1)
}

/// Strip leading and trailing non-alphanumerics of a raw token into (lead, body, tail).
fn split_punct(raw: &str) -> (String, String, String) {
    let lead: String = raw.chars().take_while(|c| !c.is_alphanumeric()).collect();
    let tail: String = {
        let r: Vec<char> = raw
            .chars()
            .rev()
            .take_while(|c| !c.is_alphanumeric())
            .collect();
        r.into_iter().rev().collect()
    };
    let body = raw
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .trim_end_matches(|c: char| !c.is_alphanumeric())
        .to_string();
    (lead, body, tail)
}

/// Blend of sound, skeleton and letter similarity for a spoken span against a name form, or
/// `None` when a guard rejects the pair.
pub fn match_score(spoken: &Phrase, form: &Phrase) -> Option<f64> {
    let (sn, fnn) = (spoken.squash.chars().count(), form.squash.chars().count());
    if sn < 3 || fnn < 4 {
        return None;
    }
    if spoken.squash == form.squash {
        return Some(0.97);
    }
    let (sk, fk) = (sound_key(&spoken.squash), sound_key(&form.squash));
    if sn.abs_diff(fnn) > 3 {
        return None;
    }
    // The first sound must agree, or the consonant skeletons must be nearly the same.
    let (ss, fs) = (skeleton(&sk), skeleton(&fk));
    let skel_sim = similarity(&ss, &fs);
    if sk.chars().next() != fk.chars().next() && skel_sim < 0.85 {
        return None;
    }
    let key_sim = similarity(&sk, &fk);
    let char_sim = 1.0 - levenshtein(&spoken.squash, &form.squash) as f64 / sn.max(fnn) as f64;
    let mut score = 0.45 * key_sim + 0.25 * skel_sim + 0.30 * char_sim;
    if sk == fk {
        score = score.max(0.90);
    }
    // A different number of words is a different phrase unless one side is a single word.
    if spoken.words.len() != form.words.len()
        && spoken.words.len() > 1
        && form.words.len() > 1
        && score < 0.95
    {
        score -= 0.08;
    }
    Some(score)
}

struct Candidate {
    start: usize,
    len: usize,
    to: String,
    source: Source,
    score: f64,
}

impl Corrector {
    /// A corrector with these settings.
    pub fn new(cfg: CorrectorConfig) -> Self {
        Self { cfg }
    }

    /// The settings.
    pub fn config(&self) -> &CorrectorConfig {
        &self.cfg
    }

    /// Correct `text` against `vocab`.
    pub fn correct(&self, text: &str, vocab: &Vocabulary) -> Corrected {
        let unchanged = || Corrected {
            text: text.to_string(),
            changes: Vec::new(),
        };
        if self.cfg.fuzziness <= 0.0 || vocab.is_empty() {
            return unchanged();
        }
        let tokens = tokenize(text);
        if tokens.is_empty() {
            return unchanged();
        }
        let verbatim_from = verbatim_start(&tokens).unwrap_or(usize::MAX);
        let thr = self.cfg.threshold();
        // Prepare every form once.
        let forms: Vec<(Phrase, usize, &str)> = vocab
            .terms()
            .iter()
            .enumerate()
            .flat_map(|(i, t)| t.forms().map(move |f| (i, f)))
            .map(|(i, f)| (Phrase::new(f), i, f))
            .filter(|(p, _, _)| !p.words.is_empty())
            .collect();
        // Letters only, per term: a span that already reads as the term in any spoken form
        // ("VS Code" for "VSCode", "WhatsApp" for "Whats App") is left as it is.
        let squash = |s: &str| -> String {
            s.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect()
        };
        let known: Vec<Vec<String>> = vocab
            .terms()
            .iter()
            .map(|t| {
                let mut v: Vec<String> = t.forms().map(squash).collect();
                // "message" and "Messages", "page" and "Pages" are the same word.
                let plural: Vec<String> = v
                    .iter()
                    .flat_map(|f| match f.strip_suffix('s') {
                        Some(stem) if stem.len() >= 4 => vec![stem.to_string()],
                        _ => vec![format!("{f}s")],
                    })
                    .collect();
                v.extend(plural);
                v
            })
            .collect();
        // Spans that already spell a term. Any candidate that overlaps one is dropped, except a
        // span that starts with "VS" ("VS Xcode" around the installed app Xcode is VS Code).
        let mut protected: Vec<(usize, usize)> = Vec::new();
        for start in 0..tokens.len() {
            for len in 1..=self.cfg.max_span.min(tokens.len() - start) {
                let sq = squash(
                    &tokens[start..start + len]
                        .iter()
                        .map(|t| t.core.as_str())
                        .collect::<String>(),
                );
                if sq.len() >= 3 && known.iter().any(|k| k.contains(&sq)) {
                    protected.push((start, len));
                }
            }
        }
        let mut cands: Vec<Candidate> = Vec::new();
        for start in 0..tokens.len() {
            for len in 1..=self.cfg.max_span.min(tokens.len() - start) {
                let span = &tokens[start..start + len];
                if span.iter().any(|t| t.core.is_empty()) {
                    break;
                }
                // No clause break inside a span.
                if span.iter().skip(1).any(|t| t.barrier_before) {
                    break;
                }
                if !VS_PARTICLES.contains(&tokens[start].core.as_str())
                    && protected
                        .iter()
                        .any(|&(ps, pl)| start < ps + pl && ps < start + len)
                {
                    continue;
                }
                let in_verbatim = start >= verbatim_from;
                let words: Vec<String> = span.iter().map(|t| t.core.clone()).collect();
                let sp = Phrase::from_words(words.clone());
                if sp.is_filler() || sp.has_loose_edge() {
                    continue;
                }
                if len == 1
                    && (COMMAND.contains(&words[0].as_str()) || words[0].chars().count() < 4)
                {
                    continue;
                }
                if len > 1 && words.iter().any(|w| STOP.contains(&w.as_str())) {
                    continue;
                }
                // A span whose every word is a command word is a command, not a name.
                if words.iter().all(|w| COMMAND.contains(&w.as_str())) {
                    continue;
                }
                let before = if start > 0 {
                    Some(tokens[start - 1].core.as_str())
                } else {
                    None
                };
                let after = tokens.get(start + len).map(|t| t.core.as_str());
                let cue = before.is_some_and(|b| CUE_BEFORE.contains(&b))
                    || after.is_some_and(|a| CUE_AFTER.contains(&a));
                if len == 1 && before.is_some_and(|b| SUBJECTS.contains(&b)) {
                    continue;
                }
                let common = len == 1 && COMMON.contains(&words[0].as_str());
                // Ordinary English ("I don't know", "select", "should", "I'm waiting") is not rewritten
                // into a term (Known, Selected, Sound, Warning) unless a cue says a name is meant:
                // "open ___", "___ browser". A span that already is the term was skipped above.
                // Words of the short COMMON list (shots, comment ...) are the known sound-alikes of names and
                // keep their penalty path instead.
                if !cue
                    && words.iter().all(|w| is_common_word(w))
                    && !words.iter().any(|w| COMMON.contains(&w.as_str()))
                {
                    continue;
                }
                let squashed = squash(&words.concat());
                for (fp, ti, form) in &forms {
                    if known[*ti].contains(&squashed) {
                        continue;
                    }
                    let term = &vocab.terms()[*ti];
                    if in_verbatim && term.source != Source::Chat {
                        continue;
                    }
                    if fp.words == sp.words {
                        continue;
                    }
                    let Some(base) = match_score(&sp, fp) else {
                        continue;
                    };
                    // A short word is a short word: it needs near-identical sound, not a loose match.
                    if !cue && !common && squashed.chars().count() <= 5 && base < SHORT_MIN {
                        continue;
                    }
                    let mut score = base + self.cfg.boosts[term.source.rank() as usize];
                    if cue {
                        score += self.cfg.cue_bonus;
                    }
                    if common && base < 0.97 {
                        score -= self.cfg.common_penalty;
                    }
                    if score >= thr {
                        cands.push(Candidate {
                            start,
                            len,
                            to: (*form).to_string(),
                            source: term.source,
                            score,
                        });
                    }
                }
            }
        }
        if cands.is_empty() {
            return unchanged();
        }
        cands.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then(b.len.cmp(&a.len))
                .then(a.start.cmp(&b.start))
        });
        let mut taken = vec![false; tokens.len()];
        let mut chosen: Vec<Candidate> = Vec::new();
        for c in cands {
            if (c.start..c.start + c.len).any(|i| taken[i]) {
                continue;
            }
            for t in &mut taken[c.start..c.start + c.len] {
                *t = true;
            }
            chosen.push(c);
        }
        chosen.sort_by_key(|c| c.start);
        let mut out: Vec<String> = Vec::new();
        let mut changes = Vec::new();
        let mut i = 0;
        let mut ci = 0;
        while i < tokens.len() {
            if ci < chosen.len() && chosen[ci].start == i {
                let c = &chosen[ci];
                let (lead, _, _) = split_punct(&tokens[i].raw);
                let (_, _, tail) = split_punct(&tokens[i + c.len - 1].raw);
                let from: Vec<&str> = tokens[i..i + c.len]
                    .iter()
                    .map(|t| t.raw.as_str())
                    .collect();
                let from = from.join(" ");
                let poss = tokens[i + c.len - 1].possessive;
                out.push(format!("{lead}{}{poss}{tail}", c.to));
                changes.push(Correction {
                    from: from
                        .trim_matches(|ch: char| !ch.is_alphanumeric())
                        .to_string(),
                    to: c.to.clone(),
                    source: c.source,
                    score: c.score,
                });
                i += c.len;
                ci += 1;
            } else {
                out.push(tokens[i].raw.clone());
                i += 1;
            }
        }
        Corrected {
            text: out.join(" "),
            changes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vocab() -> Vocabulary {
        let mut v = Vocabulary::new();
        v.add("Comet", Source::Running);
        v.add("Visual Studio Code", Source::Running);
        v.add("WhatsApp", Source::Running);
        v.add("Safari", Source::Installed);
        v.add("Chess", Source::Installed);
        v.add("Shorts", Source::Visible);
        v.add("Aryan Bains", Source::Chat);
        v.add("Varadaraj Borkar", Source::Chat);
        v
    }

    fn fix(f: f64, s: &str) -> String {
        Corrector::new(CorrectorConfig {
            fuzziness: f,
            ..Default::default()
        })
        .correct(s, &vocab())
        .text
    }

    #[test]
    fn the_demo_misses_are_repaired() {
        assert_eq!(
            fix(0.6, "Could you open Comment Browser?"),
            "Could you open Comet browser?"
        );
        assert_eq!(
            fix(0.6, "Now please open shots on YouTube."),
            "Now please open Shorts on YouTube."
        );
        assert_eq!(
            fix(0.6, "Could you minimize VS Xcode?"),
            "Could you minimize VS Code?"
        );
        assert_eq!(fix(0.6, "select Arian Bains"), "select Aryan Bains");
        assert_eq!(
            fix(0.6, "Click on the Vardaraj Borkarkar chat."),
            "Click on the Varadaraj Borkar chat."
        );
    }

    #[test]
    fn zero_is_off_and_ordinary_speech_is_left_alone() {
        assert_eq!(
            fix(0.0, "Could you open Comment Browser?"),
            "Could you open Comment Browser?"
        );
        for s in [
            "turn the volume down",
            "could you leave a comment",
            "open the main door",
            "I ate a few chips",
        ] {
            assert_eq!(fix(0.6, s), s);
        }
    }

    #[test]
    fn verbatim_text_is_kept_except_names() {
        let t = "type hey brother send the comment browser shots to Arian Bains";
        let out = fix(0.9, t);
        assert!(out.contains("comment browser shots"), "{out}");
        assert!(out.contains("Aryan Bains"), "{out}");
        let out = fix(0.9, "send a message saying open shots to Arian Bains");
        assert!(out.contains("saying open shots"), "{out}");
    }

    #[test]
    fn changes_are_reported() {
        let r = Corrector::default().correct("open shots on the screen", &vocab());
        assert_eq!(r.changes.len(), 1);
        assert_eq!(r.changes[0].from, "shots");
        assert_eq!(r.changes[0].to, "Shorts");
        assert_eq!(r.changes[0].source, Source::Visible);
    }

    #[test]
    fn a_span_that_already_reads_as_the_term_is_kept() {
        assert_eq!(
            fix(0.9, "Could you minimize VS Code?"),
            "Could you minimize VS Code?"
        );
        assert_eq!(fix(0.9, "Open WhatsApp"), "Open WhatsApp");
        assert_eq!(fix(0.9, "open the message"), "open the message");
        assert_eq!(
            fix(0.9, "Click on Aryan Bains's chat"),
            "Click on Aryan Bains's chat"
        );
        assert_eq!(
            fix(0.9, "click on Arian Bains's chat"),
            "click on Aryan Bains's chat"
        );
        assert_eq!(fix(0.9, "open it on Reddit.com"), "open it on Reddit.com");
        assert_eq!(fix(0.9, "dot com"), "dot com");
    }

    #[test]
    fn punctuation_survives() {
        assert_eq!(fix(0.6, "Open Comment, browser."), "Open Comment, browser.");
        assert_eq!(fix(0.6, "Open comet browser."), "Open comet browser.");
    }
}

#[cfg(test)]
mod common_word_tests {
    use super::*;

    /// Terms like the ones the screen and the installed apps gave the demo of 2026-12-21.
    fn screen_vocab() -> Vocabulary {
        let mut v = Vocabulary::new();
        for t in [
            "Known Networks",
            "Known",
            "Selected",
            "Sound",
            "Warning",
            "Network",
            "Wi-Fi",
        ] {
            v.add(t, Source::Visible);
        }
        v.add("Comet", Source::Running);
        v.add("ComicVerse", Source::Visible);
        v
    }

    fn fix(s: &str) -> String {
        Corrector::default().correct(s, &screen_vocab()).text
    }

    #[test]
    fn the_demo_over_corrections_are_gone() {
        for s in [
            "I don't know why.",
            "Could you please select the other network in known networks?",
            "No, it should read from the screen, right? Obviously.",
            "I'm waiting.",
            "I mean they need to understand this because I'm wiring in the screen",
            "Could you select the other network on known networks?",
        ] {
            assert_eq!(fix(s), s, "{s}");
        }
    }

    #[test]
    fn the_good_corrections_stay() {
        assert_eq!(
            fix("Could you open comment browser?"),
            "Could you open Comet browser?"
        );
        // Already reads as the term (same letters): left as said, the tab matcher squashes both.
        assert_eq!(fix("open Comic Verse tab"), "open Comic Verse tab");
        assert_eq!(fix("please open comic verse"), "please open comic verse");
        assert_eq!(fix("open comicverce tab"), "open ComicVerse tab");
    }

    #[test]
    fn common_words_are_known() {
        for w in ["know", "select", "should", "waiting", "sound", "known"] {
            assert!(is_common_word(w), "{w}");
        }
        assert!(!is_common_word("comicverse"));
        assert!(!is_common_word("varadaraj"));
    }
}
