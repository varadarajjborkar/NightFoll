//! The vocabulary of one utterance: names the user is likely to say right now, ranked by how
//! much attention they deserve.
//!
//! A [`Vocabulary`] is built per utterance from what is on screen (labels, window titles),
//! what is running, what is installed, chat and contact names and well-known site names. It
//! feeds two consumers: a recognizer prompt that biases decoding ([`Vocabulary::prompt`]), and
//! the post-recognition [`correct::Corrector`] that repairs near misses ("shots" for "shorts",
//! "VS Xcode" for "VS Code", "Comment browser" for "Comet browser").

pub mod correct;

pub use correct::{Corrected, Correction, Corrector, CorrectorConfig};

/// Where a term came from. The order is the attention order: a term seen on screen outranks a
/// running app, which outranks an installed one, unless the user named something else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    /// Read from the screen now: a control label or a window or tab title.
    Visible,
    /// An application that is running.
    Running,
    /// A chat or contact name.
    Chat,
    /// A well-known site or in-site section ("YouTube Shorts").
    Site,
    /// An installed application.
    Installed,
    /// The fixed command vocabulary.
    Lexicon,
}

impl Source {
    /// Attention rank, 0 is highest.
    pub fn rank(self) -> u8 {
        match self {
            Source::Visible => 0,
            Source::Running => 1,
            Source::Chat => 2,
            Source::Site => 3,
            Source::Installed => 4,
            Source::Lexicon => 5,
        }
    }

    /// Short name for logs and config.
    pub fn name(self) -> &'static str {
        match self {
            Source::Visible => "visible",
            Source::Running => "running",
            Source::Chat => "chat",
            Source::Site => "site",
            Source::Installed => "installed",
            Source::Lexicon => "lexicon",
        }
    }
}

/// One name the user may say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    /// The name as the system knows it ("Visual Studio Code").
    pub text: String,
    /// Other spoken forms ("VS Code"). The first alias is the preferred spoken form.
    pub aliases: Vec<String>,
    /// Where it came from.
    pub source: Source,
    /// A word cut out of a longer name ("Bains" of "Aaryan Bains"): it may be corrected into
    /// its name, but a spoken word that equals it does not protect the words around it.
    pub part: bool,
    /// Kind nouns the user may say after this name ("chat", "tab", "group"): what sort of thing
    /// carries the label on screen. A short label ("Me", "Us", "Home") is found by the sound of
    /// label and kind together ("my jet" for "Me chat").
    pub kinds: Vec<String>,
}

impl Term {
    /// Every form the user might say: the aliases first, then the name itself.
    pub fn forms(&self) -> impl Iterator<Item = &str> {
        self.aliases
            .iter()
            .map(String::as_str)
            .chain(std::iter::once(self.text.as_str()))
    }

    /// The form to write into a transcript: the first alias, else the name.
    pub fn spoken(&self) -> &str {
        self.aliases.first().map_or(self.text.as_str(), |a| a)
    }
}

/// Spoken aliases of a name: a fixed table for names people shorten ("Visual Studio Code" to
/// "VS Code") plus the rule that a vendor prefix and a trailing "app" are optional.
pub fn builtin_aliases(name: &str) -> Vec<String> {
    let lower = name.to_lowercase();
    let mut out: Vec<String> = Vec::new();
    let table: &[(&str, &[&str])] = &[
        ("visual studio code", &["VS Code", "VSCode", "Code"]),
        ("code", &["VS Code"]),
        ("google chrome", &["Chrome"]),
        ("microsoft edge", &["Edge"]),
        ("microsoft word", &["Word"]),
        ("microsoft excel", &["Excel"]),
        ("microsoft powerpoint", &["PowerPoint"]),
        ("microsoft teams", &["Teams"]),
        ("system settings", &["Settings", "System Preferences"]),
        ("activity monitor", &["Task Manager"]),
        ("app store", &["the App Store"]),
        ("whatsapp", &["WhatsApp"]),
        ("youtube shorts", &["Shorts", "YouTube shorts"]),
        ("comet", &["Comet", "Comet browser"]),
    ];
    for (k, v) in table {
        if lower == *k {
            out.extend(v.iter().map(|s| s.to_string()));
        }
    }
    for prefix in ["google ", "microsoft ", "apple ", "adobe "] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            if rest.len() >= 3 {
                out.push(title_case(rest));
            }
        }
    }
    out.retain(|a| !a.eq_ignore_ascii_case(name));
    let mut seen: Vec<String> = Vec::new();
    out.retain(|a| {
        let l = a.to_lowercase();
        if seen.contains(&l) {
            false
        } else {
            seen.push(l);
            true
        }
    });
    out
}

fn title_case(s: &str) -> String {
    s.split_whitespace()
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Sites and sections the user names aloud, with their usual spoken forms.
pub fn site_terms() -> Vec<Term> {
    let t = |text: &str, aliases: &[&str]| Term {
        text: text.into(),
        aliases: aliases.iter().map(|s| s.to_string()).collect(),
        source: Source::Site,
        part: false,
        kinds: Vec::new(),
    };
    vec![
        t("YouTube Shorts", &["Shorts"]),
        t("YouTube", &[]),
        t("Instagram Reels", &["Reels"]),
        t("Instagram", &[]),
        t("Subscriptions", &[]),
        t("Reddit", &[]),
        t("Gmail", &[]),
        t("GitHub", &[]),
        t("LinkedIn", &[]),
        t("Twitter", &[]),
        t("Netflix", &[]),
        t("Spotify", &[]),
        t("WhatsApp Web", &[]),
    ]
}

/// A ranked set of terms for one utterance.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Vocabulary {
    terms: Vec<Term>,
}

impl Vocabulary {
    /// An empty vocabulary.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every term, best source first (stable inside a source).
    pub fn terms(&self) -> &[Term] {
        &self.terms
    }

    /// Number of terms.
    pub fn len(&self) -> usize {
        self.terms.len()
    }

    /// Whether there are no terms.
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// Add a name from `source`. The same name from a stronger source replaces the weaker
    /// entry; a name under two letters is ignored. Built-in aliases are attached.
    pub fn add(&mut self, text: &str, source: Source) {
        let aliases = builtin_aliases(text.trim());
        self.add_term(Term {
            text: text.trim().to_string(),
            aliases,
            source,
            part: false,
            kinds: Vec::new(),
        });
    }

    /// Add a word of a longer name (see [`Term::part`]). A name that is already known whole
    /// keeps its own entry.
    pub fn add_part(&mut self, text: &str, source: Source) {
        let aliases = builtin_aliases(text.trim());
        self.add_term(Term {
            text: text.trim().to_string(),
            aliases,
            source,
            part: true,
            kinds: Vec::new(),
        });
    }

    /// Say what kind of thing the name `text` labels ("chat", "tab"): the nouns a user may add
    /// after it. A name that is not in the vocabulary is left alone.
    pub fn add_kinds(&mut self, text: &str, kinds: &[&str]) {
        let key = text.trim().to_lowercase();
        if let Some(t) = self.terms.iter_mut().find(|t| t.text.to_lowercase() == key) {
            for k in kinds {
                if !t.kinds.iter().any(|x| x == k) {
                    t.kinds.push((*k).to_string());
                }
            }
        }
    }

    /// Add a name with explicit spoken aliases.
    pub fn add_aliased(&mut self, text: &str, aliases: &[&str], source: Source) {
        let mut a: Vec<String> = aliases.iter().map(|s| s.to_string()).collect();
        for b in builtin_aliases(text.trim()) {
            if !a.iter().any(|x| x.eq_ignore_ascii_case(&b)) {
                a.push(b);
            }
        }
        self.add_term(Term {
            text: text.trim().to_string(),
            aliases: a,
            source,
            part: false,
            kinds: Vec::new(),
        });
    }

    /// Add many names from one source.
    pub fn extend<S: AsRef<str>>(&mut self, names: &[S], source: Source) {
        for n in names {
            self.add(n.as_ref(), source);
        }
    }

    /// Add a prepared term.
    pub fn add_term(&mut self, mut term: Term) {
        // "5) Pinterest" is entry five of a list: the number is not part of the name.
        let bare = term.text.trim_start_matches(|c: char| c.is_ascii_digit());
        if bare.len() < term.text.len() && bare.starts_with([')', '.']) {
            term.text = bare[1..].trim().to_string();
        }
        if term.text.chars().filter(|c| c.is_alphanumeric()).count() < 2 {
            return;
        }
        let key = term.text.to_lowercase();
        if let Some(old) = self.terms.iter_mut().find(|t| t.text.to_lowercase() == key) {
            if term.source < old.source {
                old.source = term.source;
            }
            old.part &= term.part;
            for k in term.kinds {
                if !old.kinds.contains(&k) {
                    old.kinds.push(k);
                }
            }
            for a in term.aliases {
                if !old.aliases.iter().any(|x| x.eq_ignore_ascii_case(&a)) {
                    old.aliases.push(a);
                }
            }
            self.terms.sort_by_key(|t| t.source.rank());
            return;
        }
        self.terms.push(term);
        self.terms.sort_by_key(|t| t.source.rank());
    }

    /// Add what a window, tab or page title says: its segments ("YouTube", "Comet" from
    /// "YouTube - Comet") and each longer word of a short segment. Long sentences, URLs and
    /// strings with digits only are skipped; a title is never used whole.
    pub fn add_title(&mut self, title: &str, source: Source) {
        for seg in title.split(['|', '\u{2014}', '\u{2013}', '\u{00b7}', '\u{2022}']) {
            for part in seg.split(" - ") {
                let part = part.trim().trim_matches(|c: char| !c.is_alphanumeric());
                let words: Vec<&str> = part.split_whitespace().collect();
                if words.is_empty() || words.len() > 4 || part.contains("://") {
                    continue;
                }
                if part.chars().filter(|c| c.is_alphabetic()).count() >= 3 {
                    self.add(part, source);
                }
                if words.len() > 1 {
                    for w in words {
                        let w = w.trim_matches(|c: char| !c.is_alphanumeric());
                        if w.chars().count() >= 4 && w.chars().all(|c| c.is_alphabetic()) {
                            self.add_part(w, source);
                        }
                    }
                }
            }
        }
    }

    /// Add the built-in site terms.
    pub fn add_sites(&mut self) {
        for t in site_terms() {
            self.add_term(t);
        }
    }

    /// A recognizer prompt: the spoken forms of the highest ranked terms, comma separated, cut
    /// at about `max_tokens` tokens (a name costs one token per three letters plus one for the
    /// comma). Visible terms come first, so a long installed list never pushes them out.
    pub fn prompt(&self, max_tokens: usize) -> String {
        let mut out = String::new();
        let mut used = 0usize;
        let mut seen: Vec<String> = Vec::new();
        for t in &self.terms {
            let w = t.spoken();
            let key = w.to_lowercase();
            if seen.contains(&key) {
                continue;
            }
            let cost = w.chars().count().div_ceil(3) + 1;
            if used + cost > max_tokens {
                continue;
            }
            if !out.is_empty() {
                out.push_str(", ");
            }
            out.push_str(w);
            used += cost;
            seen.push(key);
        }
        out
    }

    /// Hotword lines for a transducer recognizer, one phrase per line, best terms first, at
    /// most `max` phrases. Phrases are upper-cased letters and spaces only (a transducer
    /// vocabulary has no punctuation).
    pub fn hotword_lines(&self, max: usize) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for t in &self.terms {
            for f in t.forms().take(2) {
                let clean: String = f
                    .chars()
                    .map(|c| if c.is_alphanumeric() { c } else { ' ' })
                    .collect::<String>()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                if clean.chars().count() >= 3 && !out.iter().any(|o| o.eq_ignore_ascii_case(&clean))
                {
                    out.push(clean);
                }
            }
            if out.len() >= max {
                break;
            }
        }
        out.truncate(max);
        out
    }
}

/// Where a vocabulary comes from at utterance time. The agent implements it over its caches
/// (installed and running apps, the front window, the screen labels).
pub trait VocabProvider: Send + Sync {
    /// The vocabulary for an utterance that starts now.
    fn vocabulary(&self) -> Vocabulary;
}

/// A fixed vocabulary.
impl VocabProvider for Vocabulary {
    fn vocabulary(&self) -> Vocabulary {
        self.clone()
    }
}

/// A vocabulary that one thread refreshes (the agent, about once a second) and the voice worker
/// reads at the start of each utterance.
#[derive(Debug, Default)]
pub struct SharedVocab {
    inner: std::sync::RwLock<Vocabulary>,
}

impl SharedVocab {
    /// An empty shared vocabulary.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replace the vocabulary.
    pub fn set(&self, v: Vocabulary) {
        *self.inner.write().unwrap_or_else(|e| e.into_inner()) = v;
    }

    /// A copy of the current vocabulary.
    pub fn get(&self) -> Vocabulary {
        self.inner.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl VocabProvider for SharedVocab {
    fn vocabulary(&self) -> Vocabulary {
        self.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stronger_source_wins_and_order_is_attention() {
        let mut v = Vocabulary::new();
        v.add("Safari", Source::Installed);
        v.add("Comet", Source::Running);
        v.add("Shorts", Source::Visible);
        v.add("safari", Source::Visible);
        let order: Vec<_> = v.terms().iter().map(|t| t.text.as_str()).collect();
        assert_eq!(order, ["Shorts", "Safari", "Comet"]);
        assert_eq!(v.len(), 3);
    }

    #[test]
    fn aliases_come_from_the_table_and_prefix_rule() {
        let a = builtin_aliases("Visual Studio Code");
        assert_eq!(a[0], "VS Code");
        assert!(builtin_aliases("Google Chrome").contains(&"Chrome".to_string()));
        assert!(builtin_aliases("Slack").is_empty());
    }

    #[test]
    fn prompt_is_ranked_and_capped() {
        let mut v = Vocabulary::new();
        v.add("Visual Studio Code", Source::Installed);
        v.add("Comet", Source::Visible);
        for i in 0..200 {
            v.add(&format!("Application{i}"), Source::Installed);
        }
        let p = v.prompt(40);
        assert!(p.starts_with("Comet"));
        assert!(p.contains("VS Code"));
        assert!(p.len() < 200, "{p}");
    }

    #[test]
    fn titles_give_segments_and_words() {
        let mut v = Vocabulary::new();
        v.add_title("Funny cats | YouTube Shorts - Comet", Source::Visible);
        v.add_title("https://example.com/a/b", Source::Visible);
        let t: Vec<_> = v.terms().iter().map(|t| t.text.as_str()).collect();
        assert!(t.contains(&"YouTube Shorts") && t.contains(&"Comet") && t.contains(&"Shorts"));
        assert!(!t.iter().any(|x| x.contains("://")));
        let mut long = Vocabulary::new();
        long.add_title("one two three four five six seven", Source::Visible);
        assert!(long.is_empty());
    }

    #[test]
    fn shared_vocab_is_replaced_whole() {
        let s = SharedVocab::new();
        assert!(s.vocabulary().is_empty());
        let mut v = Vocabulary::new();
        v.add("Comet", Source::Running);
        s.set(v);
        assert_eq!(s.vocabulary().len(), 1);
    }

    #[test]
    fn hotwords_are_clean_phrases() {
        let mut v = Vocabulary::new();
        v.add("Visual Studio Code", Source::Running);
        v.add("Arian Bains", Source::Chat);
        let h = v.hotword_lines(10);
        assert!(h.contains(&"VS Code".to_string()));
        assert!(h.contains(&"Arian Bains".to_string()));
    }
}
