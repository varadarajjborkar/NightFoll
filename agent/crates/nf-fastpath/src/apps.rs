//! The set of application names the fast path may act on: a seed table of
//! well-known spoken names, the apps installed on this machine, and the apps
//! running now. A spoken name resolves when it matches one of them, or when the
//! shared snapper (`nf-lexicon`, also used after speech recognition) maps a
//! near miss onto exactly one. Anything else is not an app as far as the fast
//! path is concerned.

use nf_lexicon::Lexicon;
use std::collections::HashMap;

const SEED: &str = include_str!("../data/apps_seed.tsv");

/// How an app name was resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppTier {
    /// Spoken name equals an installed or running app.
    Installed,
    /// Spoken name equals a known alias.
    Alias,
    /// A near miss snapped onto a known name.
    Snapped,
}

/// A resolved application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppHit {
    /// Name to hand to the executor.
    pub name: String,
    /// How it matched.
    pub tier: AppTier,
}

/// Names the fast path may open, quit, hide or focus.
#[derive(Debug, Clone)]
pub struct AppIndex {
    installed: HashMap<String, String>,
    alias: HashMap<String, (String, String)>,
    lex: Lexicon,
    with_and: Vec<String>,
}

/// Lowercase words joined by single spaces, punctuation turned into spaces.
pub(crate) fn key(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut sep = true;
    for ch in s.chars() {
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
            sep = false;
        } else if !sep {
            out.push(' ');
            sep = true;
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

fn squash(k: &str) -> String {
    k.chars().filter(|c| *c != ' ').collect()
}

impl Default for AppIndex {
    fn default() -> Self {
        Self::new(std::iter::empty::<String>())
    }
}

impl AppIndex {
    /// Index the seed table plus `installed` display names.
    pub fn new<S: AsRef<str>>(installed: impl IntoIterator<Item = S>) -> Self {
        let mut alias = HashMap::new();
        for line in SEED.lines() {
            if let Some((spoken, canon)) = line.split_once('\t') {
                let k = key(spoken);
                alias.insert(squash(&k), (k, canon.to_string()));
            }
        }
        let mut inst = HashMap::new();
        for n in installed {
            let n = n.as_ref().trim();
            if n.is_empty() {
                continue;
            }
            let k = key(n);
            inst.entry(squash(&k)).or_insert_with(|| n.to_string());
        }
        let mut names: Vec<String> = inst.values().cloned().collect();
        names.extend(alias.values().map(|(_, c)| c.clone()));
        names.sort();
        names.dedup();
        // The snapper also learns the spoken aliases ("chrome", "vs code").
        let mut lex_names = names.clone();
        lex_names.extend(alias.values().map(|(k, _)| k.clone()));
        lex_names.sort();
        lex_names.dedup();
        let with_and = names
            .iter()
            .filter(|n| key(n).split(' ').any(|w| w == "and"))
            .cloned()
            .collect();
        let lex = Lexicon::new(&lex_names);
        Self {
            installed: inst,
            alias,
            lex,
            with_and,
        }
    }

    /// Number of installed or running names (not counting the seed).
    pub fn installed_count(&self) -> usize {
        self.installed.len()
    }

    /// The display names of the installed apps, as scanned (no aliases).
    pub fn installed_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.installed.values().cloned().collect();
        v.sort();
        v.dedup();
        v
    }

    /// Names that contain the word "and", for the compound splitter.
    pub fn names_with_and(&self) -> &[String] {
        &self.with_and
    }

    /// Every name that stands for the same app as `name`: the name itself, the installed display
    /// name, the canonical name and every spoken alias that maps to it ("Code" gives "Visual
    /// Studio Code", "vs code", "v s code"). Only the name itself when the app is unknown.
    pub fn names_for(&self, name: &str) -> Vec<String> {
        let name = name.trim();
        let sq = squash(&key(name));
        let mut out = vec![name.to_string()];
        let canon = self
            .alias
            .get(&sq)
            .map(|(_, c)| c.clone())
            .or_else(|| self.installed.get(&sq).cloned());
        let Some(canon) = canon else {
            return out;
        };
        let csq = squash(&key(&canon));
        out.push(canon.clone());
        for (k, c) in self.alias.values() {
            if squash(&key(c)) == csq {
                out.push(k.clone());
            }
        }
        out.sort_by_key(|s| s.to_lowercase());
        out.dedup_by_key(|s| s.to_lowercase());
        out
    }

    /// Whether `spoken` names an app that is on this machine: an installed or running name, or
    /// an alias of one ("chrome"). Never snapped to a look-alike.
    pub fn is_installed(&self, spoken: &str) -> bool {
        self.resolve(spoken, false).is_some()
            && self
                .names_for(strip_browser_word(spoken).unwrap_or(spoken))
                .iter()
                .any(|n| self.installed.contains_key(&squash(&key(n))))
    }

    /// Resolve a spoken app name. `snap` allows near-miss snapping.
    pub fn resolve(&self, spoken: &str, snap: bool) -> Option<AppHit> {
        let spoken = spoken.trim();
        // "the chrome browser": the word browser is noise when the rest is an app.
        if let Some(head) = strip_browser_word(spoken) {
            if let Some(h) = self
                .resolve_exact(head)
                .or_else(|| snap.then(|| self.resolve_snap(head)).flatten())
                .or_else(|| snap.then(|| self.resolve_browser_sound(head)).flatten())
            {
                return Some(h);
            }
        }
        self.resolve_exact(spoken).or_else(|| {
            if snap {
                self.resolve_snap(spoken)
            } else {
                None
            }
        })
    }

    fn resolve_exact(&self, spoken: &str) -> Option<AppHit> {
        let sq = squash(&key(spoken));
        if sq.is_empty() {
            return None;
        }
        // Exact and alias hits keep the user's words: the executor resolves
        // them the same way. Snapped hits carry the corrected name.
        if self.installed.contains_key(&sq) {
            return Some(AppHit {
                name: spoken.to_string(),
                tier: AppTier::Installed,
            });
        }
        if let Some((_, canon)) = self.alias.get(&sq) {
            // A one-word alias is left as spoken (the executors resolve those);
            // a phrase ("whats up") is replaced by the app's own name.
            // A one-word alias of an app that is installed under its own name uses that name
            // when the spoken word is not an app on this machine ("notepad" is TextEdit on a Mac).
            let installed_canon = self.installed.get(&squash(&key(canon))).cloned();
            let name = if spoken.split_whitespace().count() >= 2 {
                canon.clone()
            } else if let Some(own) = installed_canon.filter(|_| {
                // a different name altogether ("notepad" for TextEdit), not a short form of the
                // same one ("chrome" for Google Chrome), which the executors resolve themselves
                let c = squash(&key(canon));
                !c.contains(&sq) && !sq.contains(&c)
            }) {
                own
            } else {
                spoken.to_string()
            };
            return Some(AppHit {
                name,
                tier: AppTier::Alias,
            });
        }
        None
    }

    /// "Comment browser" for Comet: the user said the word browser, so only installed browsers
    /// compete, and one close sound (same first sound, one or two edits between the sound
    /// keys) is enough. Two candidates is no answer.
    fn resolve_browser_sound(&self, spoken: &str) -> Option<AppHit> {
        let sk = nf_fuzzy::sound_key(spoken);
        if sk.chars().count() < 4 {
            return None;
        }
        let allowed = if sk.chars().count() <= 6 { 1 } else { 2 };
        let mut hits = self.installed.values().filter(|n| {
            crate::webrules::browser_of_app(n).is_some() && {
                let nk = nf_fuzzy::sound_key(n.trim_end_matches(" Browser"));
                nk.chars().count() >= 4
                    && nk.chars().next() == sk.chars().next()
                    && nf_fuzzy::levenshtein(&sk, &nk) <= allowed
            }
        });
        let first = hits.next()?;
        hits.next().is_none().then(|| AppHit {
            name: first.clone(),
            tier: AppTier::Snapped,
        })
    }

    fn resolve_snap(&self, spoken: &str) -> Option<AppHit> {
        if squash(&key(spoken)).len() < 4 {
            return None;
        }
        let fixed = self.lex.correct(spoken);
        let fk = if fixed.eq_ignore_ascii_case(spoken) {
            // Speech recognition often splits one name into several words
            // ("spot a fy", "whats up"); the snapper works word by word, so
            // look for a single name that the joined words nearly spell.
            self.nearest_joined(spoken)?
        } else {
            squash(&key(&fixed))
        };
        // The snapper is tuned for recall after speech recognition. Acting on
        // a guess needs more: same first letter and a small letter edit
        // distance (one edit up to 8 letters, two beyond), measured in the
        // eval as the false-match rate of this tier.
        let sq = squash(&key(spoken));
        let allowed = if fk.chars().count() <= 8 { 1 } else { 2 };
        if sq.chars().next() != fk.chars().next() || nf_fuzzy::levenshtein(&sq, &fk) > allowed {
            return None;
        }
        // Short names are only snapped when the user's word is the name with
        // a letter more or less at the end ("figmah"), not a look-alike.
        if fk.chars().count() <= 5 && !(sq.starts_with(&fk) || fk.starts_with(&sq)) {
            return None;
        }
        if let Some(n) = self.installed.get(&fk) {
            return Some(AppHit {
                name: n.clone(),
                tier: AppTier::Snapped,
            });
        }
        self.alias.get(&fk).map(|(_, c)| AppHit {
            name: c.clone(),
            tier: AppTier::Snapped,
        })
    }
}

/// Words that are also app aliases ("files" is the file manager) but, inside
/// a request, almost always mean the thing and not the app.
const GENERIC_WORDS: &[&str] = &[
    "files", "file", "settings", "window", "windows", "tab", "tabs", "screen", "display", "other",
    "app", "apps", "close", "open", "show", "hide", "quit", "start",
];

impl AppIndex {
    /// The apps a request names: every run of one to three words that is
    /// exactly an installed, running or seed-alias name, longest run first
    /// and without reusing words. Nothing is snapped, so a mishearing names
    /// no app. Returns the spoken words, lowercased.
    pub fn named_apps(&self, text: &str) -> Vec<String> {
        let words: Vec<String> = key(text)
            .split(' ')
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect();
        let mut used = vec![false; words.len()];
        let mut out = Vec::new();
        for n in (1..=3usize).rev() {
            if words.len() < n {
                continue;
            }
            for i in 0..=words.len() - n {
                if used[i..i + n].iter().any(|u| *u) {
                    continue;
                }
                let gram = words[i..i + n].join(" ");
                if n == 1 && (GENERIC_WORDS.contains(&gram.as_str()) || gram.len() < 3) {
                    continue;
                }
                if self.resolve_exact(&gram).is_some() {
                    used[i..i + n].iter_mut().for_each(|u| *u = true);
                    out.push(gram);
                }
            }
        }
        out
    }

    /// The one known name (installed first, then alias) whose spelling is
    /// within one letter of the spoken words run together. Only for names the
    /// user said as several words, and only when exactly one name qualifies.
    fn nearest_joined(&self, spoken: &str) -> Option<String> {
        let k = key(spoken);
        if !k.contains(' ') {
            return None;
        }
        let sq = squash(&k);
        let n = sq.chars().count();
        if n < 6 {
            return None;
        }
        let first = sq.chars().next()?;
        let mut found: Option<&String> = None;
        for cand in self.installed.keys().chain(self.alias.keys()) {
            if !cand.starts_with(first) || cand.chars().count().abs_diff(n) > 1 {
                continue;
            }
            if nf_fuzzy::levenshtein(&sq, cand) <= 1 {
                if found.is_some_and(|f| f != cand) {
                    return None;
                }
                found = Some(cand);
            }
        }
        found.cloned()
    }
}

fn strip_browser_word(s: &str) -> Option<&str> {
    let l = s.to_ascii_lowercase();
    l.ends_with(" browser")
        .then(|| s[..s.len() - " browser".len()].trim())
}

/// Installed application names of this machine, read from the usual folders.
/// Names only, no bundle files are opened. Empty on other systems.
pub fn scan_installed() -> Vec<String> {
    let mut out = Vec::new();
    #[cfg(target_os = "macos")]
    {
        let mut dirs: Vec<(String, u8)> = vec![
            ("/Applications".into(), 1),
            ("/Applications/Utilities".into(), 0),
            ("/System/Applications".into(), 0),
            ("/System/Applications/Utilities".into(), 0),
            ("/System/Cryptexes/App/System/Applications".into(), 0),
            ("/System/Library/CoreServices".into(), 0),
            ("/System/Library/CoreServices/Applications".into(), 0),
        ];
        if let Some(h) = std::env::var_os("HOME") {
            dirs.push((format!("{}/Applications", h.to_string_lossy()), 1));
        }
        for (d, depth) in dirs {
            scan_dir(std::path::Path::new(&d), depth, "app", &mut out);
        }
    }
    #[cfg(target_os = "windows")]
    {
        for var in ["ProgramData", "APPDATA"] {
            if let Some(base) = std::env::var_os(var) {
                let p = std::path::Path::new(&base).join(r"Microsoft\Windows\Start Menu\Programs");
                scan_dir(&p, 3, "lnk", &mut out);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

#[allow(dead_code)]
fn scan_dir(dir: &std::path::Path, depth: u8, ext: &str, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        if p.extension().is_some_and(|x| x.eq_ignore_ascii_case(ext)) {
            if let Some(stem) = p.file_stem() {
                out.push(stem.to_string_lossy().to_string());
            }
        } else if depth > 0 && p.is_dir() {
            scan_dir(&p, depth - 1, ext, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_apps_finds_installed_and_seed_names_without_generic_words() {
        let i = idx();
        assert_eq!(i.named_apps("force close Word"), vec!["word".to_string()]);
        assert_eq!(
            i.named_apps("close the other safari window"),
            vec!["safari".to_string()]
        );
        assert_eq!(
            i.named_apps("open visual studio code"),
            vec!["visual studio code".to_string()]
        );
        assert!(i.named_apps("close the other window").is_empty());
        assert!(i.named_apps("open files and settings").is_empty());
        assert!(i.named_apps("turn the volume down").is_empty());
    }

    fn idx() -> AppIndex {
        AppIndex::new([
            "Safari",
            "Spotify",
            "Notes",
            "Visual Studio Code",
            "Pages and Numbers",
        ])
    }

    #[test]
    fn a_one_word_alias_uses_the_installed_app_it_stands_for() {
        let idx = AppIndex::new(["TextEdit", "Safari"]);
        // "notepad" is not an app on this machine; its alias, TextEdit, is
        assert_eq!(idx.resolve("notepad", false).unwrap().name, "TextEdit");
        // an app that is installed under the spoken name keeps it
        let idx = AppIndex::new(["Notepad", "TextEdit"]);
        assert_eq!(idx.resolve("notepad", false).unwrap().name, "notepad");
    }

    #[test]
    fn exact_alias_and_snapped() {
        let i = idx();
        let h = i.resolve("safari", true).unwrap();
        assert_eq!((h.name.as_str(), h.tier), ("safari", AppTier::Installed));
        let h = i.resolve("chrome", true).unwrap();
        assert_eq!(h.tier, AppTier::Alias);
        let h = i.resolve("spot a fy", true).unwrap();
        assert_eq!((h.name.as_str(), h.tier), ("Spotify", AppTier::Snapped));
        assert!(i.resolve("spot a fy", false).is_none());
    }

    #[test]
    fn unknown_words_do_not_resolve() {
        let i = idx();
        for w in [
            "door",
            "the door",
            "lights",
            "volume up",
            "xyzzy",
            "my homework",
        ] {
            assert!(i.resolve(w, true).is_none(), "{w}");
        }
    }

    #[test]
    fn names_with_and_are_listed() {
        assert_eq!(idx().names_with_and(), ["Pages and Numbers".to_string()]);
    }
}
