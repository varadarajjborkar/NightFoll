//! Fuzzy matching of spoken names, shared by on-screen target matching (`nf-screen`), app
//! names (`nf-fastpath`) and the OS term lookup (`nf-planner`).
//!
//! Speech-to-text turns "Dock" into "dok" or "the dog" and "Control Center" into "contrl
//! centre", so a name is compared in layers: exact words, the same letters run together or
//! split ("launch pad"), the same sound ([`sound_key`], Indian-English folds included), and a
//! bounded edit distance that must also keep the consonant [`skeleton`]. Guards keep it from
//! guessing: a name under four letters matches exactly only, the first sound must agree, and
//! two close candidates are the caller's to turn into a question.

/// Spelling-free key of a spoken or written name: Indian-English aspirates and doubled
/// letters fold ("bh" to "b", "aa" to "a"), "w" is "v", "y" and "ee" are "i", and a silent
/// "gh" goes ("Naughty" sounds like "Nauti").
pub fn sound_key(s: &str) -> String {
    let s: String = s
        .chars()
        .filter(|c| c.is_alphabetic())
        .collect::<String>()
        .to_lowercase();
    let mut t = s
        .replace("augh", "au")
        .replace("ough", "ou")
        .replace("igh", "i")
        .replace("ee", "i")
        .replace("oo", "u")
        .replace("ph", "f");
    for (a, b) in [
        ("bh", "b"),
        ("dh", "d"),
        ("th", "t"),
        ("kh", "k"),
        ("gh", "g"),
        ("jh", "j"),
        ("sh", "s"),
        ("ch", "c"),
        ("w", "v"),
        ("y", "i"),
        ("z", "j"),
        ("q", "k"),
        ("ck", "k"),
    ] {
        t = t.replace(a, b);
    }
    let mut out = String::with_capacity(t.len());
    for c in t.chars() {
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

/// The consonant skeleton of a key, first letter kept ("vaibavnautial" to "vbvntl").
pub fn skeleton(k: &str) -> String {
    let mut out = String::new();
    for (i, c) in k.chars().enumerate() {
        if (i == 0 || !"aeiou".contains(c)) && !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

/// A phonetic key for one name word, tuned for names said in English and Indian English: vowel
/// runs collapse to one `A` (aa, a, ee, i, oo, u and the final a or ah are the same), `th dh bh kh
/// gh jh sh ph ch` fold to their plain consonant, `w` is `v`, `z` is `j`, a silent `h` and doubled
/// letters vanish, `c` is `s` before e, i, y and `k` elsewhere, `y` is a vowel except before a vowel
/// at the start ("Yash"), and `que` and `qui` inside a name are a plain k ("Marques", "Enrique"),
/// at its start kv ("Quentin"). Two words with the same key sound alike for a listener who does not
/// know the spelling.
pub fn name_key(word: &str) -> String {
    let w: String = word
        .chars()
        .filter(|c| c.is_alphabetic())
        .flat_map(char::to_lowercase)
        .collect();
    let mut t = w;
    if let Some((first, rest)) = t.char_indices().nth(1).map(|(i, _)| t.split_at(i)) {
        t = format!("{first}{}", rest.replace("que", "ke").replace("qui", "ki"));
    }
    for (a, b) in [
        ("tch", "C"),
        ("ch", "C"),
        ("sh", "s"),
        ("ph", "f"),
        ("bh", "b"),
        ("dh", "d"),
        ("th", "t"),
        ("kh", "k"),
        ("gh", "g"),
        ("jh", "j"),
        ("ck", "k"),
        ("wr", "r"),
        ("kn", "n"),
        ("qu", "kv"),
        ("x", "ks"),
        ("q", "k"),
        ("z", "j"),
        ("w", "v"),
    ] {
        t = t.replace(a, b);
    }
    let cs: Vec<char> = t.chars().collect();
    let is_v = |c: char| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u');
    let mut out = String::new();
    for (i, &c) in cs.iter().enumerate() {
        let prev = i.checked_sub(1).map(|j| cs[j]);
        let next = cs.get(i + 1).copied();
        let ch = match c {
            c if is_v(c) => 'A',
            'y' if i == 0 && next.is_some_and(is_v) => 'y',
            'y' => 'A',
            // A silent h after a vowel or between consonants; an initial h is dropped too.
            'h' => continue,
            'c' if matches!(next, Some('e' | 'i' | 'y')) => 's',
            'c' => 'k',
            'C' => 'c',
            c => c,
        };
        let _ = prev;
        if out.ends_with(ch) {
            continue;
        }
        out.push(ch);
    }
    out
}

fn cons_skeleton(k: &str) -> String {
    k.chars().filter(|c| *c != 'A').collect()
}

/// How alike a heard name sounds to a name on the screen, 0 to 100, or `None`. Spoken words and
/// name words may be split differently ("R in Bains", "Aaryan Bains"; "Me Jet", "MeJet"): the
/// keys are compared joined. The first syllable may be dropped or changed when the rest matches
/// at length ("Anshu Verma", "Priyanshu Verma"). Short names need the same key; a near key counts
/// only when the consonants are the same. Callers match against the visible candidates only (a
/// closed set) and keep their margin rule, so a sound match never beats an exact or a clearly
/// better label.
pub fn phonetic_score(spoken: &[String], name: &[String]) -> Option<u32> {
    let sk: String = spoken.iter().map(|w| name_key(w)).collect();
    let nk: String = name.iter().map(|w| name_key(w)).collect();
    let (sl, nl) = (sk.chars().count(), nk.chars().count());
    if sl < 3 || nl < 3 {
        return None;
    }
    if sk == nk {
        return Some(82);
    }
    // A leading vowel run is the part people drop or add ("Ryan" for "Aaryan").
    let strip = |k: &str| k.strip_prefix('A').unwrap_or(k).to_string();
    let (a, b) = (strip(&sk), strip(&nk));
    if a == b && a.chars().count() >= 4 {
        return Some(78);
    }
    // The first syllable dropped: what is left must be long and equal.
    let tail = |long: &str, short: &str| {
        long.ends_with(short)
            && long.chars().count() - short.chars().count() <= 3
            && short.chars().count() >= 7
    };
    if tail(&nk, &sk) {
        return Some(74);
    }
    if tail(&sk, &nk) {
        return Some(70);
    }
    // The first sound changed ("Bavya" for "Bhavya" is the same key; "Davya" is one sound off).
    let (c1, c2): (Vec<char>, Vec<char>) = (sk.chars().collect(), nk.chars().collect());
    if c1.len() == c2.len() && c1.len() >= 7 && c1[1..] == c2[1..] && c1[0] != 'A' && c2[0] != 'A' {
        return Some(72);
    }
    // Near keys with the same consonants (the vowels differ).
    if sl.min(nl) >= 8
        && similarity(&sk, &nk) >= 0.85
        && similarity(&cons_skeleton(&sk), &cons_skeleton(&nk)) >= 0.97
    {
        return Some(76);
    }
    None
}

/// Edit distance (insert, delete, substitute) in letters.
pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            cur[j + 1] = sub.min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// 1.0 for equal strings down to 0.0, by edit distance over the longer length.
pub fn similarity(a: &str, b: &str) -> f64 {
    let n = a.chars().count().max(b.chars().count());
    if n == 0 {
        return 0.0;
    }
    1.0 - levenshtein(a, b) as f64 / n as f64
}

/// Lowercase alphanumeric words of a text; every other character separates.
pub fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Small words that never make a name on their own.
const FILLER: &[&str] = &[
    "the", "a", "an", "my", "me", "to", "of", "in", "on", "at", "it", "is", "and", "or", "for",
    "open", "show", "go", "please", "can", "you", "i", "this", "that", "up", "down", "off",
];

/// A name prepared for matching: its words, the letters run together, and the sound keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Phrase {
    /// Lowercase words.
    pub words: Vec<String>,
    /// All letters and digits run together.
    pub squash: String,
    key: String,
    skel: String,
}

impl Phrase {
    /// Prepare a name or a span of words.
    pub fn new(s: &str) -> Self {
        Self::from_words(words(s))
    }

    /// Prepare already split words.
    pub fn from_words(words: Vec<String>) -> Self {
        let squash: String = words.concat();
        let key = sound_key(&squash);
        let skel = skeleton(&key);
        Self {
            words,
            squash,
            key,
            skel,
        }
    }

    /// Whether the span starts or ends on a filler word or a single letter ("t search" cut
    /// from "didn't search"): such a span is not trusted for a fuzzy match.
    pub fn has_loose_edge(&self) -> bool {
        let loose = |w: &String| w.chars().count() < 2 || FILLER.contains(&w.as_str());
        self.words.first().is_some_and(loose) || self.words.last().is_some_and(loose)
    }

    /// Whether every word is filler ("the", "open").
    pub fn is_filler(&self) -> bool {
        self.words.iter().all(|w| FILLER.contains(&w.as_str()))
    }
}

/// How a spoken span matched a name. The numbers are scores, higher is better.
pub mod score {
    /// The same words.
    pub const EXACT: u32 = 100;
    /// The same letters once the spaces are ignored ("launch pad", "launchpad").
    pub const JOINED: u32 = 95;
    /// The same sound key.
    pub const SOUND: u32 = 85;
    /// A few letters off with the same consonants; 80 minus 3 per edit.
    pub const EDIT: u32 = 80;
    /// Nearly the same sound key and consonants.
    pub const NEAR: u32 = 70;
}

/// Letters of difference allowed for a name of `n` letters.
fn allowed_edits(n: usize) -> usize {
    match n {
        0..=6 => 1,
        7..=10 => 2,
        _ => 3,
    }
}

/// Score a spoken span against a name, or `None`. A name under four letters, or a span of
/// fewer than three, matches only exactly; the first sound must agree for anything fuzzy.
pub fn score_phrase(spoken: &Phrase, name: &Phrase) -> Option<u32> {
    if spoken.words.is_empty() || name.words.is_empty() {
        return None;
    }
    if spoken.words == name.words {
        return Some(score::EXACT);
    }
    let (sn, nn) = (spoken.squash.chars().count(), name.squash.chars().count());
    if spoken.squash == name.squash {
        return Some(score::JOINED);
    }
    if nn < 4 || sn < 3 || spoken.is_filler() || spoken.has_loose_edge() {
        return None;
    }
    if spoken.key.chars().next() != name.key.chars().next() {
        return None;
    }
    if spoken.key == name.key {
        return Some(score::SOUND);
    }
    let n = sn.max(nn);
    // A whole word added or dropped ("all my apps" for "all apps") is a different phrase.
    let same_shape =
        spoken.words.len() == name.words.len() || spoken.words.len() == 1 || name.words.len() == 1;
    if !same_shape {
        return None;
    }
    if sn.abs_diff(nn) <= allowed_edits(n) && sn >= 4 {
        let d = levenshtein(&spoken.squash, &name.squash);
        if d <= allowed_edits(n) && similarity(&spoken.skel, &name.skel) >= 0.8 {
            return Some(score::EDIT - 3 * d as u32);
        }
    }
    if n >= 6
        && sn >= 4
        && similarity(&spoken.key, &name.key) >= 0.8
        && similarity(&spoken.skel, &name.skel) >= 0.8
    {
        return Some(score::NEAR);
    }
    None
}

/// Best match of a name inside a request: tries spans of the request's words that are one
/// word shorter to one longer than the name. Returns the score and the span (start, length).
pub fn best_span(request: &[String], name: &Phrase) -> Option<(u32, usize, usize)> {
    let n = name.words.len();
    let mut best: Option<(u32, usize, usize)> = None;
    for len in n.saturating_sub(1).max(1)..=(n + 1).min(request.len()) {
        for start in 0..=request.len() - len {
            let span = Phrase::from_words(request[start..start + len].to_vec());
            if let Some(s) = score_phrase(&span, name) {
                if best.is_none_or(|b| s > b.0) {
                    best = Some((s, start, len));
                }
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(a: &str, b: &str) -> Option<u32> {
        score_phrase(&Phrase::new(a), &Phrase::new(b))
    }

    #[test]
    fn layers_in_order() {
        assert_eq!(s("control center", "control center"), Some(score::EXACT));
        assert_eq!(s("launch pad", "launchpad"), Some(score::JOINED));
        assert_eq!(s("dok", "dock"), Some(score::SOUND));
        assert_eq!(s("contrl centre", "control center"), Some(score::EDIT - 9));
        assert!(s("mission controller", "mission control").is_some());
        assert!(s("recycling been", "recycling bin").is_some());
    }

    #[test]
    fn guards_hold() {
        // Under four letters: exact only.
        assert_eq!(s("ben", "bin"), None);
        assert_eq!(s("bin", "bin"), Some(score::EXACT));
        // The first sound must agree.
        assert_eq!(s("lock", "dock"), None);
        assert_eq!(s("crash", "trash"), None);
        // Different words, similar spelling, different consonants.
        assert_eq!(s("smart", "start"), None);
        assert_eq!(s("dark", "dock"), None);
        // Filler is never a name, and a span cut at a filler or a single letter is not trusted.
        assert_eq!(s("the", "dock"), None);
        assert_eq!(s("t search", "the search"), None);
        assert_eq!(s("the dok", "dock"), None);
        assert_eq!(s("all my apps", "all apps"), None);
    }

    #[test]
    fn span_search_finds_the_name_inside_a_request() {
        let req = words("please open the contrl centre for me");
        let (sc, start, len) = best_span(&req, &Phrase::new("control center")).unwrap();
        assert!(sc >= 70);
        assert_eq!((start, len), (3, 2));
        assert!(best_span(&req, &Phrase::new("mission control")).is_none());
    }

    #[test]
    fn edit_distance_basics() {
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert_eq!(levenshtein("", "abc"), 3);
        assert!(similarity("abc", "abc") > 0.99);
        assert_eq!(sound_key("Vaibhav"), sound_key("Vaibav"));
        assert_eq!(skeleton("vaibav"), "vbv");
    }

    fn ph(a: &str, b: &str) -> Option<u32> {
        phonetic_score(&words(a), &words(b))
    }

    #[test]
    fn names_that_sound_alike_match() {
        for (a, b) in [
            ("Ryan Bains", "Aaryan Bains"),
            ("R in Bains", "Aaryan Bains"),
            ("Me Jet", "MeJet"),
            ("Mi Jet", "MeJet"),
            ("my jet", "MeJet"),
            ("Atarov Sarav", "Atharv Sarav"),
            ("Anshu Verma", "Priyanshu Verma"),
            ("Avya Kapoor", "Bhavya Kapoor"),
            ("Bavya Kapoor", "Bhavya Kapoor"),
            ("Dhruv Malhotra", "Druv Malhotra"),
            ("Pooja Sharma", "Puja Sharma"),
            ("Kavitha Rao", "Kavita Rao"),
            ("Shreya Iyer", "Sreya Iyer"),
            ("Phalguni Shah", "Falguni Shah"),
            ("Neeraj Chopra", "Niraj Chopra"),
            ("Sandeep Nair", "Sandip Nair"),
            ("Zoya Khan", "Joya Khan"),
            ("Wasim Akram", "Vasim Akram"),
            ("Muhammad Ali", "Mohammed Ali"),
            ("Siddharth Menon", "Sidharth Menon"),
            ("Rajesh Kumar", "Rajesh Kumaar"),
            ("Vaibhav Naudiyal", "Vybhav Naudial"),
            ("Katherine Lee", "Catherine Lee"),
            ("Marcus Brownley", "Marques Brownlee"),
            ("Enrike Soto", "Enrique Soto"),
            ("Rakel Dias", "Raquel Dias"),
            ("Kwentin Hale", "Quentin Hale"),
        ] {
            assert!(ph(a, b).is_some(), "{a} should sound like {b}");
        }
    }

    #[test]
    fn different_names_do_not_match() {
        for (a, b) in [
            ("Aaryan Bains", "Vikram Bains"),
            ("Priya Nair", "Riya Nair"),
            ("Priya", "Riya"),
            ("Rahul Sharma", "Rohan Sharma"),
            ("Ankit Jain", "Anjali Jain"),
            ("Neha Gupta", "Nitin Gupta"),
            ("Karan Johar", "Karan Arora"),
            ("Vikram Rao", "Vikas Rao"),
            ("Aarav Mehta", "Arav Mehra"),
            ("Deepak Roy", "Dipika Roy"),
            ("Sam Lee", "Tom Lee"),
            ("Anita Desai", "Amit Desai"),
            ("Ishaan", "Ishita"),
            ("Mohan Das", "Mohit Das"),
            ("Kentin Hale", "Quentin Hale"),
            ("Marcus Brown", "Marques Bailey"),
        ] {
            assert!(ph(a, b).is_none(), "{a} must not match {b}: {:?}", ph(a, b));
        }
    }
}
