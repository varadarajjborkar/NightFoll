//! The words people use for parts of their operating system, from `spec/os_terms/*.json`.
//!
//! Two uses. The planner gets a short always-on section for the current platform
//! ([`OsTerms::core_block`]) and, per request, a few extra lines for terms the request
//! mentions that the section does not cover ([`OsTerms::lookup`]). The fast path asks which
//! phrases map to one fixed key press ([`OsTerms::fast_calls`]).
//!
//! Names are matched with the shared fuzzy layers of `nf-fuzzy`, because speech-to-text
//! turns "Dock" into "dok" and "Control Center" into "contrl centre".

use nf_core_types::Platform;
use nf_fuzzy::{score, score_phrase, words, Phrase};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::OnceLock;

const MACOS: &str = include_str!("../../../../spec/os_terms/macos.json");
const WINDOWS: &str = include_str!("../../../../spec/os_terms/windows.json");
/// Draft term set of the phone (spec 0.4.0 draft); moves to `spec/os_terms/` with the spec.
const ANDROID: &str = include_str!("../../../../spec/proposals/os_terms_android.json");

/// Synonyms shown next to a term in the always-on section; the rest are found by the lookup.
const SHOWN_SYNONYMS: usize = 3;
/// Pane ids the `settings_open` tool description already lists.
const SPEC_PANES: &[&str] = &[
    "bluetooth",
    "wifi",
    "network",
    "displays",
    "sound",
    "notifications",
    "focus",
    "battery",
    "keyboard",
    "mouse",
    "trackpad",
    "privacy",
    "privacy_camera",
    "privacy_microphone",
    "privacy_screen_recording",
    "accessibility",
    "appearance",
    "desktop_dock",
    "general",
    "software_update",
    "storage",
    "users",
    "date_time",
    "language_region",
    "printers",
];
/// Lowest score a fuzzy hit needs to bring a term line into the request.
const MIN_HIT: u32 = score::NEAR;

#[derive(Debug, Clone)]
struct Tool {
    tool: String,
    args: Value,
}

#[derive(Debug, Clone)]
struct Term {
    id: String,
    name: String,
    kind: String,
    core: bool,
    what: String,
    brief: String,
    place: String,
    synonyms: Vec<String>,
    /// Name, synonyms and mis-hearings, prepared for matching.
    phrases: Vec<(String, Phrase)>,
    tools: Vec<Tool>,
    keys: Vec<(String, String)>,
    fast_names: Vec<String>,
    fast_calls: Vec<Tool>,
    fast_pick: Vec<String>,
    fast_defer: bool,
}

/// One phrase the fast path may answer, with what to do.
#[derive(Debug, Clone, PartialEq)]
pub struct FastEntry {
    /// Lowercase phrase.
    pub name: String,
    /// Calls to make (tool, arguments).
    pub calls: Vec<(String, Value)>,
    /// For an `app_open` entry: app names to try in order; the first that is installed is
    /// opened (Launchpad on macOS 14 to 25, Apps on 26 and later).
    pub pick_installed: Vec<String>,
    /// The phrase names something the fast path must not guess at (a system panel that an
    /// `app_open` would not show): the planner decides.
    pub defer: bool,
}

/// The term set of one platform.
#[derive(Debug, Clone)]
pub struct OsTerms {
    platform: Platform,
    terms: Vec<Term>,
}

/// One term the request mentioned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// Term id.
    pub id: String,
    /// Words of the request that matched.
    pub spoken: String,
    /// Match score (100 exact words, see `nf_fuzzy::score`).
    pub score: u32,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn strings(v: &Value, k: &str) -> Vec<String> {
    v.get(k)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn tools_of(v: Option<&Value>) -> Vec<Tool> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|t| Tool {
                    tool: s(t, "tool"),
                    args: t.get("args").cloned().unwrap_or(Value::Null),
                })
                .collect()
        })
        .unwrap_or_default()
}

impl OsTerms {
    /// The embedded term set of a platform (Linux uses macOS's, it has no executor).
    pub fn embedded(platform: Platform) -> &'static OsTerms {
        static MAC: OnceLock<OsTerms> = OnceLock::new();
        static WIN: OnceLock<OsTerms> = OnceLock::new();
        static DROID: OnceLock<OsTerms> = OnceLock::new();
        match platform {
            Platform::Android => DROID
                .get_or_init(|| Self::parse(Platform::Android, ANDROID).expect("os_terms_android")),
            Platform::Windows => {
                WIN.get_or_init(|| Self::parse(Platform::Windows, WINDOWS).expect("windows.json"))
            }
            _ => MAC.get_or_init(|| Self::parse(Platform::MacOs, MACOS).expect("macos.json")),
        }
    }

    /// Parse a term file.
    pub fn parse(platform: Platform, json: &str) -> Result<Self, String> {
        let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let list = v
            .get("terms")
            .and_then(Value::as_array)
            .ok_or("no terms array")?;
        let mut terms = Vec::with_capacity(list.len());
        for t in list {
            let name = s(t, "name");
            let synonyms = strings(t, "synonyms");
            let mut phrases = vec![(name.to_lowercase(), Phrase::new(&name))];
            for x in synonyms.iter().chain(strings(t, "heard").iter()) {
                phrases.push((x.clone(), Phrase::new(x)));
            }
            let fast = t.get("fast");
            terms.push(Term {
                id: s(t, "id"),
                name,
                kind: s(t, "kind"),
                core: t.get("core").and_then(Value::as_bool).unwrap_or(false),
                what: s(t, "what"),
                brief: s(t, "brief"),
                place: s(t, "where"),
                synonyms,
                phrases,
                tools: tools_of(t.get("tools")),
                keys: t
                    .get("keys")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().map(|k| (s(k, "chord"), s(k, "does"))).collect())
                    .unwrap_or_default(),
                fast_names: fast.map(|f| strings(f, "names")).unwrap_or_default(),
                fast_calls: tools_of(fast.and_then(|f| f.get("calls"))),
                fast_pick: fast
                    .map(|f| strings(f, "pick_installed"))
                    .unwrap_or_default(),
                fast_defer: fast
                    .and_then(|f| f.get("defer"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            });
        }
        Ok(Self { platform, terms })
    }

    /// Platform of this set.
    pub fn platform(&self) -> Platform {
        self.platform
    }

    /// Number of terms.
    pub fn len(&self) -> usize {
        self.terms.len()
    }

    /// Whether there are no terms.
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// Number of terms in the always-on section.
    pub fn core_len(&self) -> usize {
        self.terms.iter().filter(|t| t.core).count()
    }

    /// Ids of every term, in file order.
    pub fn ids(&self) -> Vec<&str> {
        self.terms.iter().map(|t| t.id.as_str()).collect()
    }

    /// The always-on section for the system prompt: the most used terms, terse.
    pub fn core_block(&self) -> String {
        let mut out = String::new();
        let os = match self.platform {
            Platform::Windows => "Windows 10 and 11",
            Platform::Android => "Android (the user's phone)",
            _ => "macOS",
        };
        out.push_str(&format!(
            "[os] {os}. The user says these everyday words for parts of the screen; the name before the brackets is what the system calls it. \
Speech-to-text may garble them, so match sound-alikes. An os terms: line in the context adds more. Panels, overlays and screen parts are not apps: open them with their key (ui_key) or a click, and use app_open only for apps. Tool calls use the name before the brackets, never a word in brackets or another platform's name. For a name not listed here, read the screen first.\n"
        ));
        for t in self.terms.iter().filter(|t| t.core) {
            out.push_str(&line(t, SHOWN_SYNONYMS, true));
            out.push('\n');
        }
        let panes: Vec<String> = self
            .pane_ids()
            .into_iter()
            .filter(|p| !SPEC_PANES.contains(&p.as_str()))
            .collect();
        if !panes.is_empty() {
            out.push_str(&format!(
                "- More settings_open panes besides the listed ones: {}.\n",
                panes.join(" ")
            ));
        }
        if let Some(t) = self.terms.iter().find(|t| t.id == "shortcuts_system") {
            let keys: Vec<String> = t
                .keys
                .iter()
                .take(10)
                .map(|(c, d)| format!("{c} {d}"))
                .collect();
            out.push_str(&format!("- Keys (ui_key chord): {}.\n", keys.join(", ")));
        }
        out.trim_end().to_string()
    }

    fn pane_ids(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut v = Vec::new();
        for t in self.terms.iter().filter(|t| t.kind == "pane") {
            if let Some(p) = t
                .tools
                .iter()
                .find(|c| c.tool == "settings_open")
                .and_then(|c| c.args.get("pane"))
                .and_then(Value::as_str)
            {
                if seen.insert(p.to_string()) {
                    v.push(p.to_string());
                }
            }
        }
        v
    }

    /// Terms a request mentions, best first. A term hits on its name, a synonym or a
    /// mis-hearing, exactly or fuzzily. Two terms that hit the same words with scores close
    /// together are both returned; the caller decides whether that is a question.
    pub fn find(&self, request: &str) -> Vec<Hit> {
        let w = words(request);
        if w.is_empty() {
            return Vec::new();
        }
        let mut spans: Vec<(Phrase, String)> = Vec::new();
        for len in 1..=w.len().min(5) {
            for start in 0..=w.len() - len {
                let slice = w[start..start + len].to_vec();
                spans.push((Phrase::from_words(slice.clone()), slice.join(" ")));
            }
        }
        let mut hits: Vec<Hit> = Vec::new();
        for t in &self.terms {
            let mut best: Option<(u32, &str)> = None;
            for (_, name) in &t.phrases {
                let n = name.words.len();
                for (span, text) in &spans {
                    if span.words.len() + 1 < n || span.words.len() > n + 1 {
                        continue;
                    }
                    if let Some(sc) = score_phrase(span, name) {
                        if sc >= MIN_HIT && best.is_none_or(|b| sc > b.0) {
                            best = Some((sc, text));
                        }
                    }
                }
            }
            if let Some((sc, text)) = best {
                hits.push(Hit {
                    id: t.id.clone(),
                    spoken: text.to_string(),
                    score: sc,
                });
            }
        }
        let pane = |id: &str| self.terms.iter().any(|t| t.id == id && t.kind == "pane");
        hits.sort_by(|a, b| b.score.cmp(&a.score).then(pane(&a.id).cmp(&pane(&b.id))));
        hits
    }

    /// Extra term lines for a request, at most `max_chars` long, or `None` when the request
    /// mentions nothing the always-on section does not already say. A core term is repeated
    /// only as a one-line alias when the words were not among its shown synonyms.
    pub fn lookup(&self, request: &str, max_chars: usize) -> Option<String> {
        self.lookup_with(request, max_chars, true)
    }

    /// Like [`OsTerms::lookup`] for a prompt with no always-on section (prompt v6): every term
    /// the request names gets its line, core terms included.
    pub fn lookup_named(&self, request: &str, max_chars: usize) -> Option<String> {
        self.lookup_with(request, max_chars, false)
    }

    fn lookup_with(&self, request: &str, max_chars: usize, core_shown: bool) -> Option<String> {
        let mut out = String::new();
        let mut used = HashSet::new();
        for h in self.find(request) {
            let Some(t) = self.terms.iter().find(|t| t.id == h.id) else {
                continue;
            };
            // Settings panes are named for the executor, which resolves them itself, and the
            // toggles have tools of their own: neither needs a line of its own.
            if matches!(t.kind.as_str(), "pane" | "setting") || !used.insert(t.id.clone()) {
                continue;
            }
            let l = if t.core && core_shown {
                if self.is_shown(t, &h) || is_plural_of_shown(t, &h) {
                    continue;
                }
                format!("- \"{}\" means {}.", h.spoken, t.name)
            } else {
                line(t, SHOWN_SYNONYMS, false)
            };
            if out.len() + l.len() + 1 > max_chars {
                if out.is_empty() {
                    continue;
                }
                break;
            }
            out.push_str(&l);
            out.push('\n');
        }
        let out = out.trim_end().to_string();
        (!out.is_empty()).then(|| format!("os terms:\n{out}"))
    }

    fn is_shown(&self, t: &Term, h: &Hit) -> bool {
        h.score >= score::JOINED
            && (h.spoken == t.name.to_lowercase()
                || t.synonyms
                    .iter()
                    .take(SHOWN_SYNONYMS)
                    .any(|x| Phrase::new(x).words.join(" ") == h.spoken))
    }

    /// Phrases (lowercase) the fast path may answer on this platform.
    pub fn fast_phrases(&self) -> Vec<FastEntry> {
        let mut v = Vec::new();
        for t in &self.terms {
            if t.fast_calls.is_empty() && !t.fast_defer && t.fast_pick.is_empty() {
                continue;
            }
            let calls: Vec<(String, Value)> = t
                .fast_calls
                .iter()
                .map(|c| (c.tool.clone(), c.args.clone()))
                .collect();
            for n in &t.fast_names {
                v.push(FastEntry {
                    name: n.to_lowercase(),
                    calls: calls.clone(),
                    pick_installed: t.fast_pick.clone(),
                    defer: t.fast_defer,
                });
            }
        }
        v
    }

    /// Term with this id, as (name, what), for tests and reports.
    pub fn describe(&self, id: &str) -> Option<(&str, &str)> {
        self.terms
            .iter()
            .find(|t| t.id == id)
            .map(|t| (t.name.as_str(), t.what.as_str()))
    }
}

/// "setting" for "settings": the model reads that without help.
fn is_plural_of_shown(t: &Term, h: &Hit) -> bool {
    let near = |a: &str, b: &str| a == format!("{b}s") || b == format!("{a}s");
    let spoken = h.spoken.as_str();
    near(spoken, &t.name.to_lowercase())
        || t.synonyms
            .iter()
            .take(SHOWN_SYNONYMS)
            .any(|x| near(spoken, &x.to_lowercase()))
}

fn arg_text(v: &Value) -> String {
    match v {
        Value::String(x) => x.clone(),
        other => other.to_string(),
    }
}

fn tool_hint(c: &Tool) -> Option<String> {
    // Pointer examples carry made-up coordinates; the planner must read real ones.
    if matches!(
        c.tool.as_str(),
        "ui_click" | "ui_drag" | "ui_move" | "ui_scroll"
    ) {
        return None;
    }
    let args = c
        .args
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(k, v)| format!("{k}={}", arg_text(v)))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    Some(if args.is_empty() {
        c.tool.clone()
    } else {
        format!("{} {args}", c.tool)
    })
}

/// One line for a term. `compact` is the always-on form (3 synonyms, 3 tool hints, 2 keys).
fn line(t: &Term, syn: usize, compact: bool) -> String {
    if compact && !t.brief.is_empty() {
        let syns: Vec<&str> = t.synonyms.iter().take(syn).map(String::as_str).collect();
        return format!("- {} ({}): {}", t.name, syns.join(", "), t.brief);
    }
    let syns: Vec<&str> = t.synonyms.iter().take(syn).map(String::as_str).collect();
    let mut l = format!("- {}", t.name);
    if !syns.is_empty() {
        l.push_str(&format!(" ({})", syns.join(", ")));
    }
    l.push_str(&format!(
        ": {} At: {}.",
        t.what.trim_end_matches('.').to_string() + ".",
        t.place
    ));
    let hints: Vec<String> = t
        .tools
        .iter()
        .filter_map(tool_hint)
        .take(if compact { 3 } else { 2 })
        .collect();
    if !hints.is_empty() {
        l.push_str(&format!(" Do: {}.", hints.join("; ")));
    }
    let keys: Vec<String> = t
        .keys
        .iter()
        .take(if compact { 2 } else { 3 })
        .map(|(c, d)| format!("{c} {d}"))
        .collect();
    if !keys.is_empty() {
        l.push_str(&format!(" Keys: {}.", keys.join(", ")));
    }
    l
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac() -> &'static OsTerms {
        OsTerms::embedded(Platform::MacOs)
    }
    fn win() -> &'static OsTerms {
        OsTerms::embedded(Platform::Windows)
    }

    #[test]
    fn always_on_block_stays_inside_the_token_budget() {
        // 900 tokens at the measured 4.06 characters per token (Qwen3.5 vocabulary) is
        // about 3650 characters; the real count is in evals/os_terms/count_tokens.py.
        for os in [mac(), win()] {
            assert!(os.core_block().len() <= 3600, "{}", os.core_block().len());
        }
    }

    #[test]
    fn both_sets_load_with_the_expected_shape() {
        assert!(mac().len() >= 80 && win().len() >= 80);
        assert!((12..=20).contains(&mac().core_len()));
        assert!((12..=20).contains(&win().core_len()));
        assert!(mac().core_block().starts_with("[os] macOS"));
        assert!(win().core_block().contains("Taskbar"));
        assert!(!mac().core_block().contains('\u{2014}'));
    }

    #[test]
    fn everyday_and_cross_platform_words_find_the_term() {
        let id = |t: &OsTerms, req: &str| t.find(req).first().map(|h| h.id.clone());
        assert_eq!(id(mac(), "open the dustbin").as_deref(), Some("trash"));
        assert_eq!(id(mac(), "show the taskbar").as_deref(), Some("dock"));
        assert_eq!(id(mac(), "click the top bar").as_deref(), Some("menu_bar"));
        assert_eq!(id(win(), "open the dock").as_deref(), Some("taskbar"));
        assert_eq!(id(win(), "empty the trash").as_deref(), Some("recycle_bin"));
        assert_eq!(
            id(win(), "open the control centre").as_deref(),
            Some("quick_settings")
        );
    }

    #[test]
    fn speech_errors_still_find_the_term() {
        let id = |t: &OsTerms, req: &str| t.find(req).first().map(|h| h.id.clone());
        assert_eq!(id(mac(), "hide the dok").as_deref(), Some("dock"));
        assert_eq!(id(mac(), "hide the dog").as_deref(), Some("dock"));
        assert_eq!(
            id(mac(), "open contrl centre").as_deref(),
            Some("control_center")
        );
        assert_eq!(id(mac(), "open launch pad").as_deref(), Some("launchpad"));
        assert_eq!(
            id(mac(), "open mission controller").as_deref(),
            Some("mission_control")
        );
        assert_eq!(
            id(win(), "open the recycling been").as_deref(),
            Some("recycle_bin")
        );
    }

    #[test]
    fn unrelated_requests_find_nothing() {
        for r in [
            "turn the volume down",
            "walk my cat",
            "what time is it",
            "a smart idea",
            "play some music",
        ] {
            let f = mac().find(r);
            assert!(f.is_empty(), "{r}: {f:?}");
        }
    }

    #[test]
    fn lookup_skips_what_the_core_says_and_adds_the_rest() {
        // "dock" is shown in the core block, so nothing is added.
        assert_eq!(mac().lookup("hide the dock", 900), None);
        // "dustbin" is a synonym not shown: a one-line alias.
        let l = mac().lookup("open the garbage", 900).unwrap();
        assert!(l.contains("\"garbage\" means Trash"), "{l}");
        // A term outside the core gets its full line.
        let l = mac().lookup("open airdrop", 900).unwrap();
        assert!(l.contains("AirDrop") && l.contains("Wi-Fi"), "{l}");
        // The budget is respected.
        assert!(
            mac()
                .lookup("airdrop and quick look and stage manager and spaces", 600)
                .unwrap()
                .len()
                <= 620
        );
    }

    #[test]
    fn fast_phrases_exist_for_both() {
        assert!(mac().fast_phrases().iter().any(|e| e.name == "spotlight"));
        assert!(win().fast_phrases().iter().any(|e| e.name == "start menu"));
    }

    /// Every phrasing of evals/os_terms/cases.jsonl must bring its term into the request:
    /// the offline half of the understanding evaluation (no model needed).
    #[test]
    fn every_eval_phrasing_finds_its_term() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../evals/os_terms/cases.jsonl"
        );
        let text = std::fs::read_to_string(path).expect("cases.jsonl");
        let mut n = 0;
        let mut misses = Vec::new();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let v: Value = serde_json::from_str(line).unwrap();
            let platform = Platform::parse(v["platform"].as_str().unwrap()).unwrap();
            let t = OsTerms::embedded(platform);
            let Some(want) = v["term"].as_str() else {
                continue;
            };
            let said = v["text"].as_str().unwrap();
            let ids: Vec<String> = t.find(said).into_iter().map(|h| h.id).collect();
            assert!(
                t.ids().contains(&want),
                "{want} is not a term of {platform}"
            );
            n += 1;
            if !ids.iter().any(|i| i == want) {
                misses.push(format!("{platform} {said:?} wants {want}, found {ids:?}"));
            }
        }
        assert!(n >= 60, "{n} cases");
        assert!(misses.is_empty(), "{misses:#?}");
    }
}
