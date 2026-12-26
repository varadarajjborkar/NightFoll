use crate::apps::AppIndex;
use crate::norm::{normalize, numberize, split_compound};
use crate::resolve::{Resolution, Resolver};
use crate::rules::{all_rules, Built, Env, Rule, View};
use nf_config::FastPathConfig;
use nf_core_types::{ContextSnapshot, Platform, ToolCall};
use regex::Captures;
use std::collections::HashSet;
use std::sync::{Arc, RwLock};

/// Longest transcript (characters) the fast path will look at. Longer
/// requests are not simple commands.
const MAX_CHARS: usize = 160;

/// Why the fast path handed a request to the planner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeferReason {
    /// The fast path is switched off in the config.
    Disabled,
    /// Nothing to match (empty or filler only).
    Empty,
    /// No rule matches the whole utterance.
    NoMatch,
    /// A rule matched but a number is outside the tool's range.
    OutOfRange,
    /// More than one rule matched with different results.
    Ambiguous,
    /// The rule needs context that is not available (for example the
    /// frontmost app is not a browser).
    NeedsContext,
    /// A compound command where at least one part is not a fast-path command.
    CompoundPartial,
    /// The matched tool is not available on this executor.
    ToolUnavailable,
}

/// Information the fast path may use from the environment: the cached
/// context snapshot (front app, window, tab, last target and last action).
pub type FastContext = ContextSnapshot;

/// A successful, exact match.
#[derive(Debug, Clone)]
pub struct FastMatch {
    /// Tool calls to run, in order.
    pub calls: Vec<ToolCall>,
    /// Names of the rules that matched, one per clause.
    pub rules: Vec<&'static str>,
    /// How each name or address was resolved, in order.
    pub resolutions: Vec<Resolution>,
    /// Set when the request was turned into a web search the user did not
    /// name an address for; the UI says "searching the web for ...".
    pub web_search: Option<String>,
}

/// Result of [`FastPath::decide`].
#[derive(Debug, Clone)]
pub enum Decision {
    /// Exact match: run these calls without the planner.
    Match(FastMatch),
    /// Not exact: ask the planner.
    Defer(DeferReason),
}

impl Decision {
    /// The match, if any.
    pub fn matched(&self) -> Option<&FastMatch> {
        match self {
            Decision::Match(m) => Some(m),
            Decision::Defer(_) => None,
        }
    }
}

/// The deterministic matcher. Build once, call [`FastPath::decide`] per request.
pub struct FastPath {
    rules: Vec<Rule>,
    enabled: bool,
    step: i64,
    available: Option<HashSet<String>>,
    resolver: RwLock<Arc<Resolver>>,
    platform: Platform,
}

struct Hit {
    calls: Vec<ToolCall>,
    rule: &'static str,
    res: Vec<Resolution>,
    search: Option<String>,
}

enum Clause {
    Match(Hit),
    Defer(DeferReason),
}

/// Most clauses a compound request may have.
const MAX_PARTS: usize = 4;

impl FastPath {
    /// Compile the rules.
    pub fn new(cfg: &FastPathConfig) -> Self {
        Self {
            rules: all_rules(),
            enabled: cfg.enabled,
            step: i64::from(cfg.default_step),
            available: None,
            resolver: RwLock::new(Arc::new(Resolver::default())),
            platform: Platform::current(),
        }
    }

    /// Use these installed and running app names (plus the built-in aliases)
    /// to decide which names count as apps.
    pub fn with_apps(self, apps: AppIndex) -> Self {
        self.set_apps(apps);
        self
    }

    /// Replace the app names (installed plus running) while the agent runs.
    pub fn set_apps(&self, apps: AppIndex) {
        let bookmarks = self.resolver().bookmarks().clone();
        let r = Arc::new(Resolver::new(apps).with_bookmarks(bookmarks));
        *self.resolver.write().unwrap_or_else(|e| e.into_inner()) = r;
    }

    /// Use the user's bookmarks (see [`crate::scan_bookmarks`]) to resolve site names.
    pub fn with_bookmarks(self, bookmarks: crate::Bookmarks) -> Self {
        let apps = self.resolver().apps().clone();
        let r = Arc::new(Resolver::new(apps).with_bookmarks(bookmarks));
        *self.resolver.write().unwrap_or_else(|e| e.into_inner()) = r;
        self
    }

    /// Match for this platform (key chords and defaults differ).
    pub fn with_platform(mut self, platform: Platform) -> Self {
        self.platform = platform;
        self
    }

    /// The current resolver, for probes and tests.
    pub fn resolver(&self) -> Arc<Resolver> {
        self.resolver
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Restrict matches to tools the executor actually lists; a match that
    /// needs another tool defers with [`DeferReason::ToolUnavailable`].
    pub fn with_available_tools(mut self, names: impl IntoIterator<Item = String>) -> Self {
        self.available = Some(names.into_iter().collect());
        self
    }

    /// Number of compiled rules.
    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }

    /// "Open Chrome", "launch the Notes app": an open verb followed by nothing but the name of an
    /// app on this machine. Such a request means the app, whatever words the window in front
    /// shows; text there counts only when the request says to click or press it, or names a
    /// kind of control ("open the Chrome link").
    pub fn bare_app_open(&self, text: &str) -> Option<String> {
        static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        let re = RE.get_or_init(|| {
            regex::Regex::new(
                r"(?i)^(?:open|launch|start)(?: up)? (?:the )?(?P<a>[a-z0-9][a-z0-9 .+#'-]{0,40}?)(?: app| application)?(?: for me| again| now| first| right away| real quick)*$",
            )
            .expect("bare app open pattern")
        });
        let norm = crate::norm::normalize(text);
        let a = re.captures(&norm)?.name("a")?.as_str().trim();
        self.resolver()
            .apps()
            .is_installed(a)
            .then(|| a.to_string())
    }

    /// "Go to Chrome", "switch to Comet", "go to the Comment browser": the app that name is, when
    /// it is an installed or running app (never snapped to a look-alike). The fast path itself
    /// leaves "switch to X" to the planner because X may be a tab or a pane; the agent uses this to
    /// keep such a request away from the screen route, which would click where the word appears.
    pub fn bare_app_switch(&self, text: &str) -> Option<String> {
        static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        let re = RE.get_or_init(|| {
            regex::Regex::new(
                r"(?i)^(?:switch|go|jump|get|move)(?: (?:back|over|on))? to (?:the )?(?P<a>[a-z0-9][a-z0-9 .+#]{1,38}?(?: browser)?)(?: app| application)?(?: first| right away| real quick)?$",
            )
            .expect("bare app switch pattern")
        });
        let norm = crate::norm::normalize(text);
        // "Go on Chrome", when that is the whole name of an app.
        let onto = norm
            .strip_prefix("go on ")
            .or_else(|| norm.strip_prefix("go onto "))
            .map(|a| a.strip_prefix("the ").unwrap_or(a).trim().to_string())
            .filter(|a| self.resolver().is_app_exactly(a));
        let a = match onto {
            Some(a) => a,
            None => re.captures(&norm)?.name("a")?.as_str().trim().to_string(),
        };
        if a.split_whitespace().any(|w| {
            matches!(
                w.to_lowercase().as_str(),
                "tab"
                    | "tabs"
                    | "window"
                    | "page"
                    | "next"
                    | "previous"
                    | "last"
                    | "first"
                    | "second"
                    | "third"
                    | "left"
                    | "right"
                    | "top"
                    | "bottom"
                    | "it"
                    | "that"
                    | "this"
                    | "back"
            ) || w.chars().all(|c| c.is_ascii_digit())
        }) {
            return None;
        }
        // Saying the word "browser" lets a sound-alike pick among the installed browsers.
        let said_browser = a.to_lowercase().ends_with(" browser");
        let hit = self.resolver().apps().resolve(&a, said_browser)?;
        Some(hit.name)
    }

    /// Decide whether `text` is an exact fast-path command.
    pub fn decide(&self, text: &str, ctx: &FastContext) -> Decision {
        if !self.enabled {
            return Decision::Defer(DeferReason::Disabled);
        }
        if text.chars().count() > MAX_CHARS {
            return Decision::Defer(DeferReason::NoMatch);
        }
        let res = self.resolver();
        let plain = normalize(text);
        if plain.is_empty() {
            return Decision::Defer(DeferReason::Empty);
        }
        if let Some(c) = crate::webrules::written_address(text) {
            if self.available.as_ref().is_none_or(|a| a.contains(&c.name)) {
                return Decision::Match(FastMatch {
                    calls: vec![c],
                    rules: vec!["site.written_address"],
                    resolutions: Vec::new(),
                    web_search: None,
                });
            }
        }
        let outcome = match self.clause(&plain, text, ctx, &res, true) {
            Clause::Match(h) => Ok(vec![h]),
            Clause::Defer(DeferReason::NoMatch) => {
                self.compound(text, ctx, &res).or_else(|first| {
                    // "Yo none of your actions were registered. Could you please scroll it?":
                    // chatter first, one request last.
                    match request_sentence(text).map(|one| {
                        let plain = normalize(&one);
                        self.clause(&plain, &one, ctx, &res, true)
                    }) {
                        Some(Clause::Match(h)) => Ok(vec![h]),
                        // "I just wanted Reddit, not subreddit Reddit": what was wanted, opened.
                        _ => match self.wanted_instead(text, ctx, &res) {
                            Some(h) => Ok(vec![h]),
                            None => Err(first),
                        },
                    }
                })
            }
            Clause::Defer(r) => Err(r),
        };
        match outcome {
            Ok(hits) => {
                let calls: Vec<ToolCall> = hits.iter().flat_map(|h| h.calls.clone()).collect();
                if let Some(avail) = &self.available {
                    if calls.iter().any(|c| !avail.contains(&c.name)) {
                        return Decision::Defer(DeferReason::ToolUnavailable);
                    }
                }
                Decision::Match(FastMatch {
                    calls,
                    rules: hits.iter().map(|h| h.rule).collect(),
                    resolutions: hits.iter().flat_map(|h| h.res.clone()).collect(),
                    web_search: hits.iter().find_map(|h| h.search.clone()),
                })
            }
            Err(r) => Decision::Defer(r),
        }
    }

    /// A correction that says what was wanted instead ("I just wanted Reddit, not subreddit
    /// Reddit"): the thing wanted, opened. Only a site or an installed app counts, so "I wanted
    /// the volume, not the brightness" is left to the planner.
    fn wanted_instead(&self, text: &str, ctx: &FastContext, res: &Resolver) -> Option<Hit> {
        static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        let re = RE.get_or_init(|| {
            regex::Regex::new(
                r"(?i)^(?:no )?(?:i )?(?:just |only )?(?:wanted|meant|want|said) (?P<x>[a-z0-9][a-z0-9 .+#]{1,30}?) not (?:the )?[a-z0-9 .+#]+$",
            )
            .expect("wanted-instead pattern")
        });
        let plain = normalize(text);
        let x = re.captures(&plain)?.name("x")?.as_str().trim().to_string();
        let open = format!("open {x}");
        match self.clause(&open, &open, ctx, res, true) {
            Clause::Match(h)
                if matches!(
                    h.calls.as_slice(),
                    [c] if c.name == "browser_open_url"
                        || (c.name == "app_open" && self.resolver().apps().resolve(&x, false).is_some())
                ) =>
            {
                Some(h)
            }
            _ => None,
        }
    }

    /// Split into clauses and match each one. Every clause must match; if one
    /// does not, the whole request goes to the planner as one unit.
    fn compound(
        &self,
        raw: &str,
        ctx: &FastContext,
        res: &Resolver,
    ) -> Result<Vec<Hit>, DeferReason> {
        let parts = self.split_parts(raw, res);
        if parts.len() < 2 {
            return Err(DeferReason::NoMatch);
        }
        if parts.len() > MAX_PARTS {
            return Err(DeferReason::CompoundPartial);
        }
        let mut hits: Vec<Hit> = Vec::new();
        let mut verb: Option<String> = None;
        for p in &parts {
            let plain = normalize(p);
            match self.clause(&plain, p, ctx, res, false) {
                Clause::Match(h) => {
                    verb = h
                        .rule
                        .starts_with("app.")
                        .then(|| first_word(&plain))
                        .flatten();
                    hits.push(h);
                }
                Clause::Defer(DeferReason::NoMatch) => {
                    // "quit zoom and figma": a bare app name takes the verb of the clause before it.
                    let inherited = verb.as_ref().and_then(|v| {
                        match self.clause(
                            &format!("{v} {plain}"),
                            &format!("{v} {p}"),
                            ctx,
                            res,
                            false,
                        ) {
                            Clause::Match(h) if h.rule.starts_with("app.") => Some(h),
                            _ => None,
                        }
                    });
                    match inherited {
                        Some(h) => hits.push(h),
                        None => return Err(DeferReason::CompoundPartial),
                    }
                }
                Clause::Defer(r) => return Err(r),
            }
        }
        Ok(hits)
    }

    /// Clauses of a request: split on commas and semicolons (not inside
    /// numbers), then on "and", "then", "after that" and "also". Names that
    /// contain "and" ("Pages and Numbers") are kept whole.
    fn split_parts(&self, raw: &str, res: &Resolver) -> Vec<String> {
        let mut segs: Vec<String> = Vec::new();
        let mut cur = String::new();
        let chars: Vec<char> = raw.chars().collect();
        for (i, &c) in chars.iter().enumerate() {
            let between_digits = i > 0
                && chars[i - 1].is_ascii_digit()
                && chars.get(i + 1).is_some_and(char::is_ascii_digit);
            if (c == ',' && !between_digits) || c == ';' {
                segs.push(std::mem::take(&mut cur));
            } else {
                cur.push(c);
            }
        }
        segs.push(cur);
        let protect: Vec<String> = res
            .apps()
            .names_with_and()
            .iter()
            .map(|n| n.to_string())
            .collect();
        let mut out = Vec::new();
        for seg in segs {
            let plain = normalize(&seg);
            if plain.is_empty() {
                continue;
            }
            out.extend(split_compound_protected(&plain, &protect));
        }
        out
    }

    /// Match one clause against every rule, tier by tier. Within a tier any
    /// deferral wins, two different results are ambiguous, and exactly one
    /// result is a match.
    fn clause(
        &self,
        plain: &str,
        raw: &str,
        ctx: &FastContext,
        res: &Resolver,
        whole: bool,
    ) -> Clause {
        let numeric = numberize(plain);
        let env = Env {
            step: self.step,
            ctx,
            res,
            platform: self.platform,
            raw,
            whole,
        };
        for tier in 0..=1u8 {
            let mut found: Vec<Hit> = Vec::new();
            let mut defer: Option<DeferReason> = None;
            for rule in self.rules.iter().filter(|r| r.tier == tier) {
                let hay = match rule.view {
                    View::Plain => plain,
                    View::Numeric => numeric.as_str(),
                };
                let Some(caps): Option<Captures<'_>> = rule.re.captures(hay) else {
                    continue;
                };
                match (rule.build)(&caps, &env) {
                    Built::Skip => {}
                    Built::Defer(r) => defer = defer.or(Some(r)),
                    Built::Calls(c) => push_hit(&mut found, c, rule.name, Vec::new(), None),
                    Built::Rich(c, res, search) => push_hit(&mut found, c, rule.name, res, search),
                }
            }
            if let Some(r) = defer {
                return Clause::Defer(r);
            }
            match found.len() {
                0 => continue,
                1 => return Clause::Match(found.remove(0)),
                _ => return Clause::Defer(DeferReason::Ambiguous),
            }
        }
        Clause::Defer(DeferReason::NoMatch)
    }
}

fn push_hit(
    found: &mut Vec<Hit>,
    calls: Vec<ToolCall>,
    rule: &'static str,
    res: Vec<Resolution>,
    search: Option<String>,
) {
    if !found.iter().any(|f| same_calls(&f.calls, &calls)) {
        found.push(Hit {
            calls,
            rule,
            res,
            search,
        });
    }
}

fn first_word(plain: &str) -> Option<String> {
    let w = plain.split_whitespace().next()?.to_lowercase();
    matches!(
        w.as_str(),
        "open" | "launch" | "start" | "quit" | "exit" | "hide" | "terminate"
    )
    .then_some(w)
}

/// `split_compound` that keeps the listed names (which contain "and") whole.
fn split_compound_protected(plain: &str, protect: &[String]) -> Vec<String> {
    let mut text = plain.to_string();
    let mut swaps: Vec<(String, String)> = Vec::new();
    for (i, name) in protect.iter().enumerate() {
        let lower = text.to_lowercase();
        let n = name.to_lowercase();
        if let Some(pos) = lower.find(&n) {
            let token = format!("zzname{i}zz");
            text.replace_range(pos..pos + n.len(), &token);
            swaps.push((token, name.clone()));
        }
    }
    split_compound(&text)
        .into_iter()
        .map(|mut p| {
            for (t, n) in &swaps {
                p = p.replace(t, n);
            }
            p
        })
        .collect()
}

fn same_calls(a: &[ToolCall], b: &[ToolCall]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.name == y.name && x.arguments == y.arguments)
}

/// Words that make a sentence a command of its own; a sentence before the last one with any of
/// them is not chatter and is never dropped.
const COMMAND_WORDS: &[&str] = &[
    "open",
    "close",
    "quit",
    "exit",
    "launch",
    "start",
    "play",
    "pause",
    "stop",
    "mute",
    "unmute",
    "turn",
    "set",
    "increase",
    "decrease",
    "raise",
    "lower",
    "scroll",
    "click",
    "type",
    "send",
    "search",
    "go",
    "switch",
    "minimize",
    "maximize",
    "hide",
    "show",
    "volume",
    "brightness",
    "remind",
    "text",
    "call",
    "copy",
    "paste",
    "delete",
    "remove",
    "press",
    "save",
    "undo",
    "redo",
    "find",
    "like",
    "reply",
    "tab",
    "window",
];

/// Openers of a sentence that only explains the request before it.
const EXPLAINS: &[&str] = &[
    "i want", "i wanna", "i need", "i would", "i d like", "id like", "because", "so i", "so that",
    "i am", "im", "i can", "i think", "i guess", "i mean", "that way", "cause", "since",
];

/// The sentence of a dictated request that is the command, when the others are chatter before it
/// (no command word, no digit) or an explanation after it ("Scroll it down. I want to view the
/// next one."). `None` for one sentence or when no sentence is clearly the command.
fn request_sentence(text: &str) -> Option<String> {
    let mut sentences: Vec<&str> = Vec::new();
    let mut start = 0;
    let b = text.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        if matches!(c, b'.' | b'?' | b'!') && b.get(i + 1).is_none_or(|n| *n == b' ') {
            sentences.push(text[start..=i].trim());
            start = i + 1;
        }
    }
    if start < text.len() {
        sentences.push(text[start..].trim());
    }
    sentences.retain(|s| !s.is_empty());
    if sentences.len() < 2 {
        return None;
    }
    let chatter = |s: &&str| {
        let plain = normalize(s).to_lowercase();
        !plain.chars().any(|c| c.is_ascii_digit())
            && !plain.split(' ').any(|w| COMMAND_WORDS.contains(&w))
    };
    let (last, before) = sentences.split_last()?;
    if before.iter().all(chatter) && last.split_whitespace().count() >= 2 {
        return Some((*last).to_string());
    }
    let (first, after) = sentences.split_first()?;
    let explains = |s: &&str| {
        let low: String = s
            .to_lowercase()
            .chars()
            .filter(|c| *c != '\'' && *c != '\u{2019}')
            .collect();
        EXPLAINS.iter().any(|e| low.starts_with(e))
    };
    (after.iter().all(explains) && first.split_whitespace().count() >= 2)
        .then(|| (*first).to_string())
}
