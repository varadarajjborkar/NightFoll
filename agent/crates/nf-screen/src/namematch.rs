//! One name matcher for spoken names against names on the screen: tab titles, window titles, rows,
//! labels and app names.
//!
//! A spoken name differs from the written one by spacing and case ("chat GPT" and "ChatGPT"),
//! by sound ("GeoHotstar" and "JioHotstar") and by decoration the program adds to a title
//! (" - Memory usage - 231 MB" on a Comet tab, " - Google Chrome" on a window). The matcher
//! normalises both sides (case, spaces, punctuation, trailing decoration), scores layer by layer
//! (same letters, prefix, containment, same words, same sound) and answers with one of three
//! results: one clear match, several close ones (the caller asks which), or none with the closest
//! candidates (the caller lists them). It never picks a loser: a name nothing matches is not
//! "the first one" or "the current one".
//!
//! Nothing here knows an app, a site or a phrase of one demo.

use crate::names::{same_word, words};
use nf_fuzzy::{similarity, skeleton, sound_key};

/// A score at or above this is a close match.
pub const CLOSE: u32 = 70;
/// Two close matches within this many points are a question, not a pick.
pub const MARGIN: u32 = 8;
/// A score at or above this makes a candidate worth listing when nothing is close.
const LISTED: u32 = 30;

/// Separators between the parts of a title.
const SEPARATORS: &[&str] = &[
    " - ",
    " | ",
    " \u{2013} ",
    " \u{2014} ",
    " \u{b7} ",
    " \u{2022} ",
    " :: ",
];

/// Browsers and other program names that end a title as decoration.
const PROGRAMS: &[&str] = &[
    "google chrome",
    "chrome",
    "safari",
    "firefox",
    "mozilla firefox",
    "microsoft edge",
    "edge",
    "brave",
    "arc",
    "opera",
    "vivaldi",
    "comet",
    "zen",
    "chromium",
    "orion",
    "helium",
];

/// Whether a trailing title part is decoration of the program and not of the page: a memory
/// figure, a size, a program name, an audio or recording marker.
fn is_decoration(part: &str) -> bool {
    let p = part.trim().to_lowercase();
    if p.is_empty() {
        return true;
    }
    if PROGRAMS.contains(&p.as_str()) {
        return true;
    }
    if p.starts_with("memory usage")
        || p.starts_with("audio playing")
        || p.starts_with("playing audio")
        || p.starts_with("camera recording")
        || p.starts_with("using camera")
        || p.starts_with("using microphone")
        || p.starts_with("sharing your screen")
        || p.starts_with("muted")
    {
        return true;
    }
    // "231 MB", "1.2 GB", "159MB".
    let digits: String = p
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
        .collect();
    let unit = p[digits.len()..].trim();
    !digits.is_empty() && matches!(unit, "kb" | "mb" | "gb" | "tb" | "k" | "m" | "g")
}

/// Split a title at its separators.
fn parts(title: &str) -> Vec<String> {
    let mut out = vec![title.to_string()];
    for sep in SEPARATORS {
        out = out
            .iter()
            .flat_map(|p| p.split(sep).map(str::to_string).collect::<Vec<_>>())
            .collect();
    }
    out.into_iter()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

/// The title without the decoration a program adds at its end: `"Kaggle: The World's AI Proving
/// Ground - Memory usage - 231 MB"` is `"Kaggle: The World's AI Proving Ground"`. A title that is
/// nothing but decoration is returned as it is.
pub fn strip_decoration(title: &str) -> String {
    let mut ps = parts(title);
    while ps.len() > 1 && ps.last().is_some_and(|p| is_decoration(p)) {
        ps.pop();
    }
    ps.join(" - ")
}

/// The texts one title can be called by: the title without decoration, then each of its parts
/// ("Reddit - The heart of the internet" is also "Reddit").
fn forms(title: &str) -> Vec<(String, u32)> {
    let mut ps = parts(title);
    while ps.len() > 1 && ps.last().is_some_and(|p| is_decoration(p)) {
        ps.pop();
    }
    let mut out = vec![(ps.join(" - "), 0)];
    if ps.len() > 1 {
        out.extend(ps.iter().map(|p| (p.clone(), 4)));
    }
    // Counters a program puts in a title ("(3) Inbox", "Inbox [12]") are not part of the name.
    let plain: Vec<(String, u32)> = out
        .iter()
        .filter_map(|(f, pen)| {
            let b = without_badges(f);
            (b != *f && !b.is_empty()).then_some((b, *pen))
        })
        .collect();
    out.extend(plain);
    out
}

/// `s` without bracketed counters: "(3) Inbox" and "Inbox [12]" are "Inbox".
pub fn without_badges(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth_close: Option<char> = None;
    let mut buf = String::new();
    for c in s.chars() {
        match depth_close {
            None => match c {
                '(' => {
                    depth_close = Some(')');
                    buf.clear();
                }
                '[' => {
                    depth_close = Some(']');
                    buf.clear();
                }
                c => out.push(c),
            },
            Some(close) => {
                if c == close {
                    // Only a counter is dropped; "(Beta)" and "[Draft]" stay.
                    let n = buf.trim().trim_end_matches('+');
                    if n.is_empty() || !n.chars().all(|d| d.is_ascii_digit()) {
                        out.push(if close == ')' { '(' } else { '[' });
                        out.push_str(&buf);
                        out.push(c);
                    }
                    depth_close = None;
                } else {
                    buf.push(c);
                }
            }
        }
    }
    if depth_close.is_some() {
        out.push(if depth_close == Some(')') { '(' } else { '[' });
        out.push_str(&buf);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_subsequence(short: &str, long: &str) -> bool {
    let mut it = long.chars();
    short.chars().all(|c| it.any(|l| l == c))
}

/// The words of a name as written, split also inside a run of letters at a case change or
/// a letter-digit change: "YouTube Music" is you, tube, music; "ChatGPT" is chat, gpt.
fn humps(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in name.split(|c: char| !c.is_alphanumeric()) {
        let cs: Vec<char> = w.chars().collect();
        let mut cur = String::new();
        for (i, &c) in cs.iter().enumerate() {
            let prev = i.checked_sub(1).map(|j| cs[j]);
            let next = cs.get(i + 1).copied();
            let split = match prev {
                Some(p) => {
                    (p.is_lowercase() && c.is_uppercase())
                        || (p.is_alphabetic() != c.is_alphabetic())
                        || (p.is_uppercase()
                            && c.is_uppercase()
                            && next.is_some_and(char::is_lowercase))
                }
                None => false,
            };
            if split && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            cur.extend(c.to_lowercase());
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    out
}

/// Whether the spoken letters are the initials and whole words of consecutive words of the
/// name ("vs code" for Visual Studio Code, "yt" for YouTube, "ytm" for YouTube Music).
/// `Some(true)` when the whole name is consumed.
fn abbreviation(spoken: &str, name: &[String]) -> Option<bool> {
    fn go(s: &[char], words: &[Vec<char>], used: usize, partial: bool) -> Option<bool> {
        if s.is_empty() {
            return (used >= 2 && partial).then_some(words.is_empty());
        }
        let (w, rest) = words.split_first()?;
        // A whole word first, then the bare initial.
        if s.len() >= w.len() && s[..w.len()] == w[..] && w.len() > 1 {
            if let Some(r) = go(&s[w.len()..], rest, used + 1, partial) {
                return Some(r);
            }
        }
        if s[0] == w[0] {
            return go(&s[1..], rest, used + 1, partial || w.len() > 1);
        }
        None
    }
    let s: Vec<char> = spoken.chars().collect();
    if s.len() < 2 {
        return None;
    }
    let ws: Vec<Vec<char>> = name.iter().map(|w| w.chars().collect()).collect();
    (0..ws.len()).find_map(|i| go(&s, &ws[i..], 0, false))
}

/// The first sound of a key, with sounds people swap folded together ("Geo" and "Jio", "Kaggle"
/// and "Caggle").
pub(crate) fn first_class(key: &str) -> Option<char> {
    key.chars().next().map(|c| match c {
        'g' | 'j' => 'j',
        'c' | 'k' | 'q' => 'k',
        's' | 'z' => 's',
        c => c,
    })
}

/// Whether two runs of letters sound alike: the same first sound class, and close sound keys and
/// consonant skeletons. Six letters and up only, so a short name is never guessed.
fn sounds_alike(a: &str, b: &str) -> bool {
    let (ka, kb) = (sound_key(a), sound_key(b));
    // The same sound key is the same name said another way ("kaggle", "kagle").
    if ka == kb && ka.chars().count() >= 4 {
        return true;
    }
    if ka.chars().count() < 6 || kb.chars().count() < 6 || first_class(&ka) != first_class(&kb) {
        return false;
    }
    similarity(&ka, &kb) >= 0.8 && similarity(&skeleton(&ka), &skeleton(&kb)) >= 0.8
}

fn form_score(spoken: &[String], form: &str) -> u32 {
    let base = form_score_text(spoken, form);
    if base >= 76 {
        return base;
    }
    // Initials and whole words: "vs code", "ytm".
    let abbr = abbreviation(&spoken.concat(), &humps(form)).map(|all| if all { 76 } else { 72 });
    base.max(abbr.unwrap_or(0))
}

fn form_score_text(spoken: &[String], form: &str) -> u32 {
    let f = words(form);
    if spoken.is_empty() || f.is_empty() {
        return 0;
    }
    let ss: String = spoken.concat();
    let fs: String = f.concat();
    if ss == fs {
        return 100;
    }
    let n = ss.chars().count();
    if n >= 3 && fs.starts_with(&ss) {
        return 90;
    }
    // A short name ("x", "me") is a whole word of the form, never a part of one.
    if n < 3 {
        return if f.contains(&ss) { 88 } else { 0 };
    }
    // Word-aligned containment: the spoken letters begin at a word of the form.
    let aligned = (0..f.len()).any(|i| f[i..].concat().starts_with(&ss));
    if aligned {
        return 84;
    }
    if fs.contains(&ss) {
        return 80;
    }
    // Every spoken word is a form word, as written or as heard.
    if n >= 4 && spoken.iter().all(|s| f.iter().any(|w| same_word(s, w))) {
        return 74;
    }
    // Each spoken word is a form word or the short form of one ("ms excel" for "Microsoft
    // Excel"): same first letter, the rest a subsequence of the word.
    if spoken.len() >= 2 && n >= 4 {
        let short = |t: &str, w: &str| {
            t == w
                || same_word(t, w)
                || (t.chars().count() >= 2
                    && t.chars().count() < w.chars().count()
                    && t.chars().next() == w.chars().next()
                    && is_subsequence(t, w))
        };
        if (0..=f.len().saturating_sub(spoken.len()))
            .filter(|_| f.len() >= spoken.len())
            .any(|i| spoken.iter().zip(&f[i..]).all(|(t, w)| short(t, w)))
        {
            return 73;
        }
    }
    // Names said another way: the same phonetic key joined across word splits, a dropped or
    // changed first syllable ("Ryan Bains" for "Aaryan Bains", "Me Jet" for "MeJet").
    if let Some(p) = nf_fuzzy::phonetic_score(spoken, &f) {
        return p;
    }
    // The same sound: the spoken letters against runs of the form's words.
    for len in 1..=f.len().min(spoken.len() + 1) {
        for start in 0..=f.len() - len {
            if sounds_alike(&ss, &f[start..start + len].concat()) {
                return 72;
            }
        }
    }
    let hit = spoken
        .iter()
        .filter(|s| f.iter().any(|w| same_word(s, w)))
        .count();
    if hit > 0 && hit * 2 >= spoken.len() {
        return 40;
    }
    0
}

/// How well the spoken name fits one title, 0 to 100.
pub fn score(spoken: &str, title: &str) -> u32 {
    let sp = words(spoken);
    let best = forms(title)
        .iter()
        .map(|(f, penalty)| form_score(&sp, f).saturating_sub(*penalty))
        .max()
        .unwrap_or(0);
    // "RDS KLMNP thirty one" for "R&DS KLMNP 31' community": the same signs once marks and
    // spaces are out and numbers are digits.
    let run = in_one(&sp);
    if sp.len() > 1 && run.chars().count() >= 7 && in_one(&words(title)).starts_with(&run) {
        return best.max(92);
    }
    best
}

/// The words as one run of letters and digits, spoken numbers written as digits.
fn in_one(w: &[String]) -> String {
    const ONES: &[&str] = &[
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
    ];
    const TENS: &[&str] = &[
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    let ones = |w: &str| ONES.iter().position(|x| *x == w);
    let mut out = String::new();
    let mut i = 0;
    while i < w.len() {
        if let Some(t) = TENS.iter().position(|x| *x == w[i]) {
            let one = w
                .get(i + 1)
                .and_then(|n| ones(n))
                .filter(|n| (1..10).contains(n));
            out.push_str(&((t + 2) * 10 + one.unwrap_or(0)).to_string());
            i += 1 + usize::from(one.is_some());
            continue;
        }
        match ones(&w[i]) {
            Some(n) => out.push_str(&n.to_string()),
            None => out.extend(w[i].chars().filter(|c| c.is_alphanumeric())),
        }
        i += 1;
    }
    out
}

/// What kind of thing a candidate is, and what the verb of the request wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A browser tab.
    Tab,
    /// A window.
    Window,
    /// An application, running or installed.
    App,
    /// A control or label on the screen.
    Element,
    /// A row of a list: a chat, a contact, a message, a file.
    Row,
    /// Any kind (as a want: no preference).
    Any,
}

/// One thing a spoken name may mean, with what the screen and the conversation say about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The name as written on the screen.
    pub text: String,
    /// What it is.
    pub kind: Kind,
    /// It is the frontmost app, window or selected tab.
    pub frontmost: bool,
    /// It is in view now.
    pub visible: bool,
    /// How recently it was used: 0 is the latest, `None` unknown.
    pub recent: Option<u32>,
    /// It was mentioned or acted on earlier in the conversation ("open his chat").
    pub mentioned: bool,
}

impl Candidate {
    /// A candidate with no context.
    pub fn new(text: impl Into<String>, kind: Kind) -> Self {
        Self {
            text: text.into(),
            kind,
            frontmost: false,
            visible: false,
            recent: None,
            mentioned: false,
        }
    }
}

/// What the request itself says about the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Context {
    /// The kind the verb is aimed at ("close the tab" wants tabs, "open the app" apps).
    pub want: Kind,
}

impl Context {
    /// No preference.
    pub const ANY: Context = Context { want: Kind::Any };
}

/// Context points never lift a poor name match: they only separate candidates that already fit.
const FRONT: u32 = 4;
const VISIBLE: u32 = 3;
const MENTIONED: u32 = 4;
/// Context separates two close candidates when it favours one by at least this many points.
const CONTEXT_GAP: u32 = 3;

/// One candidate, scored.
#[derive(Debug, Clone, PartialEq)]
pub struct Ranked {
    /// Index in the list given.
    pub index: usize,
    /// How well the name fits, 0 to 100, from spelling and sound alone.
    pub text_score: u32,
    /// Points context added (frontmost, visible, recency, mentioned earlier).
    pub context_score: i32,
    /// `text_score` plus `context_score`, at most 100 and at least 0.
    pub score: u32,
    /// How sure the pick is when this candidate leads, 0 to 1 (see [`decide`]).
    pub confidence: f32,
}

fn bonus(c: &Candidate) -> u32 {
    let recent = c.recent.map_or(0, |r| 3u32.saturating_sub(r));
    u32::from(c.frontmost) * FRONT
        + u32::from(c.visible) * VISIBLE
        + u32::from(c.mentioned) * MENTIONED
        + recent
}

/// Rank candidates for a spoken name, best first. Candidates the name does not fit at all are
/// left out. Pure: the caller builds the candidates from the live screen and context.
pub fn rank(spoken: &str, candidates: &[Candidate], ctx: &Context) -> Vec<Ranked> {
    let mut out: Vec<Ranked> = candidates
        .iter()
        .enumerate()
        .filter_map(|(index, c)| {
            // "close the tab" is about tabs: a name that only an app answers to is not it.
            if ctx.want != Kind::Any && c.kind != ctx.want {
                return None;
            }
            let text_score = score(spoken, &c.text);
            if text_score < LISTED {
                return None;
            }
            let ctx_pts = if text_score >= CLOSE {
                bonus(c) as i32
            } else {
                0
            };
            let score = (text_score as i32 + ctx_pts).clamp(0, 100) as u32;
            Some(Ranked {
                index,
                text_score,
                context_score: ctx_pts,
                score,
                confidence: 0.0,
            })
        })
        .collect();
    out.sort_by(|a, b| b.score.cmp(&a.score).then(a.index.cmp(&b.index)));
    let (top, second) = (out.first().map(|r| r.score), out.get(1).map(|r| r.score));
    if let Some(first) = out.first_mut() {
        first.confidence = confidence(top.unwrap_or(0), second);
    }
    out
}

/// A monotone estimate that the leader is the thing meant: 0.5 at the close-match bar rising to
/// 1.0 for an exact name, scaled down while the runner-up is near. Not a fitted probability; the
/// bars it is read against ([`ACT`]) come from the tests.
fn confidence(best: u32, second: Option<u32>) -> f32 {
    if best < CLOSE {
        return best as f32 / CLOSE as f32 * 0.5;
    }
    let base = 0.5 + 0.5 * (best - CLOSE) as f32 / (100 - CLOSE) as f32;
    let sep = match second.filter(|s| *s >= LISTED) {
        Some(s) => (0.5 + best.saturating_sub(s) as f32 / (4 * MARGIN) as f32).min(1.0),
        None => 1.0,
    };
    base * sep
}

/// Confidence at or above which a lone leader is acted on.
pub const ACT: f32 = 0.5;

/// What to do with a ranking.
#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    /// One candidate fits clearly, by its name or by context: act on it.
    Act(Ranked),
    /// Several fit about equally and context does not separate them: ask, listing these.
    Ask(Vec<Ranked>),
    /// Nothing fits: the closest few, possibly none. Never a pick.
    Nothing(Vec<Ranked>),
}

/// Decide on a ranking made by [`rank`]. A leader acts when its name fits and it leads the
/// runner-up by [`MARGIN`] points, or by [`CONTEXT_GAP`] points of context while the names fit
/// equally well. Otherwise the close ones are a question.
pub fn decide(ranked: &[Ranked]) -> Decision {
    let Some(best) = ranked.first() else {
        return Decision::Nothing(Vec::new());
    };
    if best.score < CLOSE || best.text_score < CLOSE {
        return Decision::Nothing(ranked.iter().take(3).cloned().collect());
    }
    let close: Vec<&Ranked> = ranked
        .iter()
        .filter(|r| r.text_score >= CLOSE && best.score - r.score.min(best.score) < MARGIN)
        .collect();
    let rival = close.get(1).copied();
    match rival {
        None => Decision::Act(best.clone()),
        Some(r) => {
            let ctx_lead = best.context_score - r.context_score;
            if ctx_lead >= CONTEXT_GAP as i32 && best.text_score >= r.text_score {
                let mut b = best.clone();
                b.confidence = b.confidence.max(ACT);
                Decision::Act(b)
            } else {
                Decision::Ask(close.into_iter().cloned().collect())
            }
        }
    }
}

/// [`rank`] then [`decide`].
pub fn resolve_in(spoken: &str, candidates: &[Candidate], ctx: &Context) -> Decision {
    decide(&rank(spoken, candidates, ctx))
}

/// What the matcher decided, for callers that have only titles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    /// One candidate clearly fits: its index in the list given.
    One(usize),
    /// Several fit about equally (indexes, best first): ask which.
    Several(Vec<usize>),
    /// Nothing is close: the closest candidates, best first, possibly none.
    Closest(Vec<usize>),
}

/// Match a spoken name against candidate titles, with no context.
pub fn resolve<S: AsRef<str>>(spoken: &str, titles: &[S]) -> Resolution {
    let cands: Vec<Candidate> = titles
        .iter()
        .map(|t| Candidate::new(t.as_ref(), Kind::Any))
        .collect();
    match resolve_in(spoken, &cands, &Context::ANY) {
        Decision::Act(r) => Resolution::One(r.index),
        Decision::Ask(rs) => Resolution::Several(rs.iter().map(|r| r.index).collect()),
        Decision::Nothing(rs) => Resolution::Closest(rs.iter().map(|r| r.index).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_and_numbers_are_heard_as_words() {
        assert!(score("RDS KLMNP thirty one", "R&DS KLMNP 31' community") >= 90);
        assert!(score("RDS KLMNP thirty one", "KLMNP R & DS 2020-2031 Unofficial") < 90);
        assert!(score("rowing club twenty three", "Rowing club 23 Crew") >= 90);
    }

    #[test]
    fn decoration_goes_and_the_page_stays() {
        assert_eq!(
            strip_decoration("Kaggle: The World's AI Proving Ground - Memory usage - 231 MB"),
            "Kaggle: The World's AI Proving Ground"
        );
        assert_eq!(
            strip_decoration("YouTube Music - Memory usage - 280 MB"),
            "YouTube Music"
        );
        assert_eq!(strip_decoration("Inbox (3) - Google Chrome"), "Inbox (3)");
        assert_eq!(strip_decoration("Docs - Notes - Safari"), "Docs - Notes");
        // Nothing but decoration, or a single part: kept.
        assert_eq!(strip_decoration("Comet"), "Comet");
        assert_eq!(strip_decoration("Memory usage - 12 MB"), "Memory usage");
    }

    #[test]
    fn spacing_case_and_decoration_do_not_matter() {
        let tabs = [
            "YouTube Music - Memory usage - 280 MB",
            "ChatGPT - Memory usage - 190 MB",
            "Reddit - The heart of the internet - Memory usage - 120 MB",
        ];
        assert_eq!(resolve("chat GPT", &tabs), Resolution::One(1));
        assert_eq!(resolve("Chat GPT", &tabs), Resolution::One(1));
        assert_eq!(resolve("CHATGPT", &tabs), Resolution::One(1));
        assert_eq!(resolve("reddit", &tabs), Resolution::One(2));
        assert_eq!(resolve("youtube music", &tabs), Resolution::One(0));
        assert_eq!(resolve("you tube music", &tabs), Resolution::One(0));
    }

    #[test]
    fn a_name_heard_wrong_matches_by_sound() {
        let rows = ["JioHotstar", "Netflix", "Prime Video"];
        assert_eq!(resolve("GeoHotstar", &rows), Resolution::One(0));
        assert_eq!(resolve("Geo Hotstar", &rows), Resolution::One(0));
        let labels = ["Kagle - Memory usage - 1 MB", "Gmail"];
        assert_eq!(resolve("Kaggle", &labels[..1]), Resolution::One(0));
    }

    #[test]
    fn two_close_titles_are_a_question() {
        let tabs = ["Kaggle: Datasets", "Kaggle: Notebooks", "New Tab"];
        assert_eq!(resolve("kaggle", &tabs), Resolution::Several(vec![0, 1]));
        let twins = ["New Tab", "New Tab", "Gmail"];
        assert_eq!(resolve("new tab", &twins), Resolution::Several(vec![0, 1]));
    }

    #[test]
    fn a_name_nothing_matches_lists_the_closest_and_picks_none() {
        let tabs = [
            "YouTube Music - Memory usage - 280 MB",
            "Kaggle: The World's AI Proving Ground",
            "Reddit",
        ];
        assert_eq!(resolve("new tab", &tabs), Resolution::Closest(Vec::new()));
        match resolve("music player", &tabs) {
            Resolution::Closest(c) => assert_eq!(c, vec![0]),
            r => panic!("{r:?}"),
        }
    }

    #[test]
    fn short_names_match_whole_words_only() {
        let tabs = ["Home / X", "Maps", "Taxes - Settings"];
        assert_eq!(resolve("x", &tabs), Resolution::One(0));
        assert_eq!(resolve("ma", &tabs), Resolution::Closest(Vec::new()));
    }

    fn c(text: &str, kind: Kind) -> Candidate {
        Candidate::new(text, kind)
    }

    fn picked(spoken: &str, cands: &[Candidate], ctx: &Context) -> Option<usize> {
        match resolve_in(spoken, cands, ctx) {
            Decision::Act(r) => Some(r.index),
            _ => None,
        }
    }

    // None of these names or spoken forms appears in the matcher or in any other test: they check
    // that the signals generalise, not that an example was stored.
    #[test]
    fn initials_and_abbreviations_find_the_longer_name() {
        let apps = [
            c("Adobe Premiere Pro", Kind::App),
            c("Microsoft Excel", Kind::App),
            c("Final Cut Pro", Kind::App),
            c("Notes", Kind::App),
        ];
        let any = Context::ANY;
        assert_eq!(picked("ms excel", &apps, &any), Some(1));
        assert_eq!(picked("fcp", &apps, &any), Some(2));
        assert_eq!(picked("a p p", &apps, &any), Some(0));
        assert_eq!(picked("adobe pp", &apps, &any), Some(0));
        let tabs = [c("DeepSeek Chat", Kind::Tab), c("GitHub", Kind::Tab)];
        assert_eq!(picked("ds chat", &tabs, &any), Some(0));
        // two letters are not enough to guess among unrelated names
        assert_eq!(picked("zq", &tabs, &any), None);
    }

    #[test]
    fn camel_case_and_digits_split_into_words() {
        assert_eq!(humps("YouTube Music"), ["you", "tube", "music"]);
        assert_eq!(humps("ChatGPT"), ["chat", "gpt"]);
        assert_eq!(humps("iPhone15Pro"), ["i", "phone", "15", "pro"]);
        assert_eq!(humps("JioHotstar"), ["jio", "hotstar"]);
    }

    #[test]
    fn counters_in_a_title_are_not_part_of_the_name() {
        assert_eq!(without_badges("(3) Inbox"), "Inbox");
        assert_eq!(without_badges("Inbox [12] - Mail"), "Inbox - Mail");
        assert_eq!(without_badges("Report (Beta)"), "Report (Beta)");
        assert_eq!(without_badges("Chats (99+)"), "Chats");
        let tabs = ["(7) Calendar", "Contacts", "Maps (2)"];
        assert_eq!(resolve("calendar", &tabs), Resolution::One(0));
        assert_eq!(resolve("maps", &tabs), Resolution::One(2));
        assert!(score("maps", "Maps (2)") >= 100 - 4);
    }

    #[test]
    fn mishearings_of_unseen_names_match_by_sound() {
        let rows = [
            c("Zerodha Kite", Kind::Row),
            c("PhonePe", Kind::Row),
            c("Swiggy Instamart", Kind::Row),
        ];
        let any = Context::ANY;
        assert_eq!(picked("Zerodha Kyte", &rows, &any), Some(0));
        assert_eq!(picked("Swiggi Instamart", &rows, &any), Some(2));
        // Same sound as PhonePe, and the only candidate that sounds like it (closed set).
        assert_eq!(picked("phone pay", &rows, &any), Some(1));
        assert_eq!(picked("phone bay", &rows, &any), None);
        assert_eq!(picked("fone pe", &rows, &any), Some(1));
    }

    #[test]
    fn context_separates_names_that_fit_equally() {
        let mut a = c("Notion Calendar", Kind::App);
        let mut b = c("Notion", Kind::App);
        let any = Context::ANY;
        // "notion" is exactly the second name and a prefix of the first
        assert_eq!(picked("notion", &[a.clone(), b.clone()], &any), Some(1));
        // two windows of the same name: the frontmost one wins, else it is a question
        let w1 = c("Draft - Pages", Kind::Window);
        let mut w2 = c("Draft - Pages", Kind::Window);
        assert!(matches!(
            resolve_in("draft", &[w1.clone(), w2.clone()], &any),
            Decision::Ask(_)
        ));
        w2.frontmost = true;
        assert_eq!(picked("draft", &[w1.clone(), w2.clone()], &any), Some(1));
        // a mention earlier in the conversation separates the same way
        a.text = "Kaggle: Datasets".into();
        b.text = "Kaggle: Notebooks".into();
        b.mentioned = true;
        assert_eq!(picked("kaggle", &[a.clone(), b.clone()], &any), Some(1));
        // a candidate that is only visible is not enough against recency of 0 on the other
        a.recent = Some(0);
        b.mentioned = false;
        b.visible = true;
        assert!(matches!(
            resolve_in("kaggle", &[a, b], &any),
            Decision::Act(_) | Decision::Ask(_)
        ));
    }

    #[test]
    fn the_verb_decides_the_kind() {
        let cands = [c("Slack", Kind::App), c("Slack | general", Kind::Tab)];
        let tab = Context { want: Kind::Tab };
        let app = Context { want: Kind::App };
        assert_eq!(picked("slack", &cands, &tab), Some(1));
        assert_eq!(picked("slack", &cands, &app), Some(0));
        // only the wrong kind fits: nothing is picked
        let only_app = [c("Slack", Kind::App)];
        assert!(matches!(
            resolve_in("slack", &only_app, &tab),
            Decision::Nothing(_)
        ));
    }

    #[test]
    fn context_never_rescues_a_name_that_does_not_fit() {
        let mut front = c("Terminal", Kind::App);
        front.frontmost = true;
        front.visible = true;
        front.mentioned = true;
        assert!(matches!(
            resolve_in("spotify", &[front], &Context::ANY),
            Decision::Nothing(v) if v.is_empty()
        ));
    }

    #[test]
    fn confidence_rises_with_the_name_and_falls_with_a_rival() {
        let cands = [c("Figma", Kind::App), c("Figma Dev Mode", Kind::App)];
        let r = rank("figma", &cands, &Context::ANY);
        let lone = rank("figma", &cands[..1], &Context::ANY);
        assert!(lone[0].confidence > r[0].confidence);
        assert!(lone[0].confidence > 0.95);
        let heard = rank("fygma", &cands[..1], &Context::ANY);
        assert!(heard.is_empty() || heard[0].confidence < lone[0].confidence);
    }

    #[test]
    fn heard_names_find_the_visible_name_by_sound() {
        for (spoken, title) in [
            ("Ryan Bains", "Aaryan Bains | okay sending now | 8:02 AM"),
            ("R in Bains", "Aaryan Bains"),
            ("my jet", "MeJet"),
            ("Anshu Verma", "Priyanshu Verma"),
            ("Avya Kapoor", "Bhavya Kapoor"),
            ("Atarov Sarav", "Atharv Sarav"),
        ] {
            assert!(
                score(spoken, title) >= CLOSE,
                "{spoken} vs {title}: {}",
                score(spoken, title)
            );
        }
        for (spoken, title) in [
            ("Aaryan Bains", "Vikram Bains"),
            ("Priya", "Riya"),
            ("Rahul Sharma", "Rohan Sharma"),
            ("Neha Gupta", "Nitin Gupta"),
        ] {
            assert!(
                score(spoken, title) < CLOSE,
                "{spoken} vs {title}: {}",
                score(spoken, title)
            );
        }
        // A sound match never beats the exact label.
        let c = vec![
            Candidate::new("Aaryan Bains", Kind::Row),
            Candidate::new("Ryan Bains", Kind::Row),
        ];
        let r = rank("Ryan Bains", &c, &Context::ANY);
        assert_eq!(r[0].index, 1);
    }
}
