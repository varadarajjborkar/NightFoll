use crate::norm::{normalize, numberize, split_compound};
use crate::rules::{all_rules, Built, Env, Rule, View};
use nf_config::FastPathConfig;
use nf_core_types::ToolCall;
use regex::Captures;
use std::collections::HashSet;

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

/// Information the fast path may use from the environment.
#[derive(Debug, Clone, Default)]
pub struct FastContext {
    /// Frontmost application name, if known.
    pub frontmost_app: Option<String>,
}

/// A successful, exact match.
#[derive(Debug, Clone)]
pub struct FastMatch {
    /// Tool calls to run, in order.
    pub calls: Vec<ToolCall>,
    /// Names of the rules that matched, one per clause.
    pub rules: Vec<&'static str>,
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
}

enum Clause {
    Match(Vec<ToolCall>, &'static str),
    Defer(DeferReason),
}

impl FastPath {
    /// Compile the rules.
    pub fn new(cfg: &FastPathConfig) -> Self {
        Self {
            rules: all_rules(),
            enabled: cfg.enabled,
            step: i64::from(cfg.default_step),
            available: None,
        }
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

    /// Decide whether `text` is an exact fast-path command.
    pub fn decide(&self, text: &str, ctx: &FastContext) -> Decision {
        if !self.enabled {
            return Decision::Defer(DeferReason::Disabled);
        }
        if text.chars().count() > MAX_CHARS {
            return Decision::Defer(DeferReason::NoMatch);
        }
        let plain = normalize(text);
        if plain.is_empty() {
            return Decision::Defer(DeferReason::Empty);
        }
        let outcome = match self.clause(&plain, ctx) {
            Clause::Match(calls, rule) => Ok((calls, vec![rule])),
            Clause::Defer(DeferReason::NoMatch) => self.compound(&plain, ctx),
            Clause::Defer(r) => Err(r),
        };
        match outcome {
            Ok((calls, rules)) => {
                if let Some(avail) = &self.available {
                    if calls.iter().any(|c| !avail.contains(&c.name)) {
                        return Decision::Defer(DeferReason::ToolUnavailable);
                    }
                }
                Decision::Match(FastMatch { calls, rules })
            }
            Err(r) => Decision::Defer(r),
        }
    }

    fn compound(
        &self,
        plain: &str,
        ctx: &FastContext,
    ) -> Result<(Vec<ToolCall>, Vec<&'static str>), DeferReason> {
        let parts = split_compound(plain);
        if parts.len() < 2 {
            return Err(DeferReason::NoMatch);
        }
        if parts.len() > 3 {
            return Err(DeferReason::CompoundPartial);
        }
        let mut calls = Vec::new();
        let mut rules = Vec::new();
        for p in &parts {
            match self.clause(&normalize(p), ctx) {
                Clause::Match(c, r) => {
                    calls.extend(c);
                    rules.push(r);
                }
                Clause::Defer(DeferReason::NoMatch) => return Err(DeferReason::CompoundPartial),
                Clause::Defer(r) => return Err(r),
            }
        }
        Ok((calls, rules))
    }

    /// Match one clause against every rule, tier by tier. Within a tier any
    /// deferral wins, two different results are ambiguous, and exactly one
    /// result is a match.
    fn clause(&self, plain: &str, ctx: &FastContext) -> Clause {
        let numeric = numberize(plain);
        let env = Env {
            step: self.step,
            ctx,
        };
        for tier in 0..=1u8 {
            let mut found: Vec<(Vec<ToolCall>, &'static str)> = Vec::new();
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
                    Built::Calls(c) => {
                        let same = found.iter().any(|(f, _)| same_calls(f, &c));
                        if !same {
                            found.push((c, rule.name));
                        }
                    }
                }
            }
            if let Some(r) = defer {
                return Clause::Defer(r);
            }
            match found.len() {
                0 => continue,
                1 => {
                    let (c, n) = found.remove(0);
                    return Clause::Match(c, n);
                }
                _ => return Clause::Defer(DeferReason::Ambiguous),
            }
        }
        Clause::Defer(DeferReason::NoMatch)
    }
}

fn same_calls(a: &[ToolCall], b: &[ToolCall]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.name == y.name && x.arguments == y.arguments)
}
