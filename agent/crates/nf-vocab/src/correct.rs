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

use nf_fuzzy::{levenshtein, name_key, phonetic_score, similarity, skeleton, sound_key, Phrase};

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
    /// Two different names that fit the same words within this score of each other leave the
    /// words alone: the resolver asks which one was meant.
    pub margin: f64,
    /// Score taken off a match against one word of a longer name ("Aaryan" of "Aaryan Bains").
    pub part_penalty: f64,
}

impl Default for CorrectorConfig {
    fn default() -> Self {
        Self {
            fuzziness: 0.6,
            boosts: [0.10, 0.06, 0.04, 0.04, 0.0, -0.02],
            cue_bonus: 0.04,
            common_penalty: 0.10,
            max_span: 3,
            margin: 0.03,
            part_penalty: 0.05,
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
    /// Spans that two or more names fit about equally: left as heard.
    pub ambiguous: Vec<Ambiguous>,
}

/// Words that more than one name fits about equally; the text keeps them as they were heard.
#[derive(Debug, Clone, PartialEq)]
pub struct Ambiguous {
    /// The words as recognised.
    pub from: String,
    /// The names that fit, best first.
    pub names: Vec<String>,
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

/// Words a sound-only match never starts or ends on: hesitations, joiners, articles and
/// prepositions belong to the sentence, not to a name ("uh R in" is not a name, "R in Bains" is).
const EDGE_BAD: &[&str] = &[
    "uh", "um", "er", "ah", "hmm", "mm", "and", "or", "but", "so", "then", "the", "a", "an", "to",
    "of", "on", "in", "at", "for", "with", "from", "by", "is", "it", "that", "this", "okay",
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
    /// Index of the term in the vocabulary (two forms of one term never compete).
    term: usize,
    source: Source,
    score: f64,
    /// Least lead over a different name that overlaps (a kind-noun reading needs a wide one).
    margin: f64,
}

/// Words of a number or a preposition that sound like one: "two tab" is the second tab, not the
/// label "To" and the kind "tab".
const NUMBERISH: &[&str] = &[
    "one", "won", "two", "to", "too", "three", "four", "for", "fore", "five", "six", "seven",
    "eight", "ate", "nine", "ten", "first", "second", "third", "last", "next", "previous",
];

/// Words that make "<word> chat" a possession, not a label ("my chat").
const POSSESSIVE: &[&str] = &["my", "your", "our", "his", "her", "their", "its"];

/// A word as a listener hears it: vowels collapsed, and the pairs a recogniser swaps (j and ch,
/// p and b, t and d, k and g, f and v, s and z) folded, so "jet" and "chat", "tap" and "tab" agree.
fn heard(word: &str) -> String {
    name_key(word)
        .chars()
        .map(|c| match c {
            'c' | 's' | 'z' => 'j',
            'p' => 'b',
            't' => 'd',
            'k' => 'g',
            'f' => 'v',
            c => c,
        })
        .collect()
}

/// Sources whose names are on the screen or in the talk: a closed set a sound match may use even
/// where the words around the span look like speech ("my jet" for "MeJet").
fn closed_set(s: Source) -> bool {
    matches!(s, Source::Visible | Source::Chat)
}

/// A sound-key match of a spoken span against a name, as a base score. Spans and names may be
/// split differently ("R in Bains", "Aaryan Bains").
fn phonetic_base(spoken: &[String], name: &Phrase) -> Option<f64> {
    phonetic_score(spoken, &name.words).map(|p| 0.55 + 0.45 * f64::from(p) / 100.0)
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
            ambiguous: Vec::new(),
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
                if sq.len() >= 3
                    && known
                        .iter()
                        .zip(vocab.terms())
                        .any(|(k, t)| !t.part && k.contains(&sq))
                {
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
                // Words that already spell a name are not matched against other names; only the
                // label-and-kind reading below may use them ("to do" in "to do node").
                let blocked = !VS_PARTICLES.contains(&tokens[start].core.as_str())
                    && protected
                        .iter()
                        .any(|&(ps, pl)| start < ps + pl && ps < start + len);
                let in_verbatim = start >= verbatim_from;
                let words: Vec<String> = span.iter().map(|t| t.core.clone()).collect();
                let sp = Phrase::from_words(words.clone());
                if len == 1
                    && (COMMAND.contains(&words[0].as_str()) || words[0].chars().count() < 4)
                {
                    continue;
                }
                // The usual guards: no filler, no loose edge, no function word inside. A span
                // that fails them is still tried against the names on the screen by sound alone
                // ("my jet" for "MeJet", "R in Bains" for "Aaryan Bains").
                let plain_ok = !(sp.is_filler()
                    || sp.has_loose_edge()
                    || (len > 1 && words.iter().any(|w| STOP.contains(&w.as_str()))));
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
                let speech = !cue
                    && words.iter().all(|w| is_common_word(w))
                    && !words.iter().any(|w| COMMON.contains(&w.as_str()));
                let squashed = squash(&words.concat());
                // A short label said with the kind of thing it labels ("my jet" for the chat "Me":
                // the label "Me" and the noun "chat"). Only after a cue word, and it has to win by
                // a wide margin, since short labels sound like many things.
                // The verb may sit before an article: "click on the to do node".
                let kind_cue = cue
                    || (start >= 2
                        && matches!(before, Some("the" | "a" | "an" | "that" | "this"))
                        && CUE_BEFORE.contains(&tokens[start - 2].core.as_str()));
                if len >= 2
                    && kind_cue
                    && !in_verbatim
                    && !NUMBERISH.contains(&words[len - 1].as_str())
                {
                    let (lead, kind_said) = (&words[..len - 1], &words[len - 1]);
                    for (ti, term) in vocab.terms().iter().enumerate() {
                        if term.kinds.is_empty() || !closed_set(term.source) {
                            continue;
                        }
                        let label: Vec<String> = nf_fuzzy::words(&term.text);
                        if label.len() != lead.len() || label.concat().chars().count() > 5 {
                            continue;
                        }
                        // One short word that sounds like a number ("two tab", "for tab") is the
                        // number; a label of several words ("To do") is not.
                        if label.len() == 1
                            && (NUMBERISH.contains(&label[0].as_str())
                                || NUMBERISH.contains(&lead[0].as_str()))
                        {
                            continue;
                        }
                        // The label sounds the same and is at most one letter off ("my" for "Me",
                        // not "send" for "Sound"): a short label is not guessed at.
                        if !label
                            .iter()
                            .zip(lead)
                            .all(|(l, w)| heard(l) == heard(w) && levenshtein(l, w) <= 1)
                        {
                            continue;
                        }
                        for kind in &term.kinds {
                            if heard(kind) != heard(kind_said) {
                                continue;
                            }
                            let exact =
                                label.iter().zip(lead).all(|(l, w)| l == w) && kind == kind_said;
                            let possessive = kind == kind_said
                                && lead.len() == 1
                                && POSSESSIVE.contains(&lead[0].as_str());
                            if exact || possessive {
                                continue;
                            }
                            // "open mi jet chat": the kind noun said twice is one.
                            let twice = tokens.get(start + len).is_some_and(|t| t.core == *kind);
                            cands.push(Candidate {
                                start,
                                len: len + usize::from(twice),
                                to: format!("{} {kind}", term.text),
                                term: ti,
                                source: term.source,
                                score: 0.90 + self.cfg.boosts[term.source.rank() as usize],
                                margin: 0.10,
                            });
                        }
                    }
                }
                if blocked || speech {
                    continue;
                }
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
                    // One ordinary word that makes sense ("cancel") is not traded for another
                    // ordinary word that only sounds close ("channel"). The short list of
                    // known sound-alikes keeps its own penalty path.
                    if len == 1
                        && fp.words.len() == 1
                        && !common
                        && is_common_word(&words[0])
                        && is_common_word(&fp.words[0])
                        && sound_key(&words[0]) != sound_key(&fp.words[0])
                    {
                        continue;
                    }
                    let plain = if plain_ok { match_score(&sp, fp) } else { None };
                    // By sound alone only for two or more spoken words against a name that is not
                    // an ordinary English word ("my jet" for MeJet, never "meant on" for Month).
                    let sound = if len >= 2
                        && !EDGE_BAD.contains(&words[0].as_str())
                        && !EDGE_BAD.contains(&words[len - 1].as_str())
                        && closed_set(term.source)
                        && !is_filler_run(&words)
                        && !fp.words.iter().all(|w| is_common_word(w))
                    {
                        phonetic_base(&words, fp)
                    } else {
                        None
                    };
                    let Some(base) = plain.into_iter().chain(sound).reduce(f64::max) else {
                        continue;
                    };
                    // A short word is a short word: it needs near-identical sound, not a loose match.
                    if !cue && !common && squashed.chars().count() <= 5 && base < SHORT_MIN {
                        continue;
                    }
                    let mut score = base + self.cfg.boosts[term.source.rank() as usize];
                    // One word of a longer name is weaker evidence than the whole name.
                    if term.part {
                        score -= self.cfg.part_penalty;
                    }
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
                            term: *ti,
                            source: term.source,
                            score,
                            margin: 0.0,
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
        let mut ambiguous: Vec<Ambiguous> = Vec::new();
        let overlap =
            |a: &Candidate, b: &Candidate| a.start < b.start + b.len && b.start < a.start + a.len;
        // `o` covers all of `c`'s words and more: it explains at least as much.
        let contains = |o: &Candidate, c: &Candidate| {
            o.start <= c.start
                && o.start + o.len >= c.start + c.len
                && o.len > c.len
                && o.to.split_whitespace().count() > c.to.split_whitespace().count()
        };
        for (i, c) in cands.iter().enumerate() {
            if (c.start..c.start + c.len).any(|i| taken[i]) {
                continue;
            }
            // A longer span that fits nearly as well wins ("Ryan Bains" over "Ryan").
            if cands
                .iter()
                .any(|o| contains(o, c) && o.score >= c.score - 0.10)
            {
                continue;
            }
            // Another name that fits these words about as well: leave them as heard.
            let rivals: Vec<&Candidate> = cands
                .iter()
                .enumerate()
                .filter(|(j, o)| {
                    *j != i
                        && o.term != c.term
                        && overlap(c, o)
                        && !contains(c, o)
                        && !same_letters(&o.to, &c.to)
                        // A word cut out of the winning name is the name, not a rival.
                        && !(vocab.terms()[o.term].part
                            && c.to.to_lowercase().contains(&o.to.to_lowercase()))
                        && c.score - o.score < self.cfg.margin.max(c.margin).max(o.margin)
                })
                .map(|(_, o)| o)
                .collect();
            for t in &mut taken[c.start..c.start + c.len] {
                *t = true;
            }
            if !rivals.is_empty() {
                let mut names = vec![c.to.clone()];
                for r in rivals {
                    if !names.iter().any(|n| same_letters(n, &r.to)) {
                        names.push(r.to.clone());
                    }
                }
                let from: Vec<&str> = tokens[c.start..c.start + c.len]
                    .iter()
                    .map(|t| t.raw.as_str())
                    .collect();
                ambiguous.push(Ambiguous {
                    from: from
                        .join(" ")
                        .trim_matches(|ch: char| !ch.is_alphanumeric())
                        .to_string(),
                    names,
                });
                continue;
            }
            chosen.push(Candidate {
                start: c.start,
                len: c.len,
                to: c.to.clone(),
                term: c.term,
                source: c.source,
                score: c.score,
                margin: c.margin,
            });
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
            ambiguous,
        }
    }
}

/// Whether two spoken forms are the same letters ("Whats App", "WhatsApp").
fn same_letters(a: &str, b: &str) -> bool {
    let sq = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    sq(a) == sq(b)
}

/// Whether every word is a function word, so a sound match would be speech, not a name.
fn is_filler_run(words: &[String]) -> bool {
    words
        .iter()
        .all(|w| STOP.contains(&w.as_str()) || COMMAND.contains(&w.as_str()))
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
