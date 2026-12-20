//! The inject-nothing gate: cue, candidates from structure, a score, a threshold and a margin.
//!
//! 1. A cue must open the history (see [`crate::cue`]); without one nothing is looked up.
//! 2. Candidates come from SQL (entity aliases, time window, the stack of suspended episodes) and
//!    FTS5 over episode text.
//! 3. Each gets a linear score. A candidate with no structural link (no named entity, no time
//!    overlap, no pending promise and no place on the stack) scores 0, so a shared word alone
//!    never links two episodes.
//! 4. The best one is offered when it clears the threshold with a margin over the second; a close
//!    second makes the host ask the user; otherwise nothing is injected.

use crate::clean::tokens;
use crate::cue::{self, Cue};
use crate::history::History;
use crate::render;
use crate::store::{aliases_of, Result};
use crate::types::{Episode, Status};
use nf_context::{est_tokens, wants, Machine};
use std::collections::BTreeMap;
use std::time::Instant;

/// Weights of the linear score. Hand set on the synthetic set (`evals/context`), to be fitted.
const W_ENTITY: f64 = 0.70;
const W_TIME: f64 = 0.30;
const W_STATE: f64 = 0.22;
const W_RECENT: f64 = 0.30;
const W_FTS: f64 = 0.08;
const W_GOAL: f64 = 0.03;
const W_PENDING: f64 = 0.35;

/// Switches for ablations; all on in production.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gate {
    /// Look up history only when a cue says so.
    pub cue: bool,
    /// Require a structural link (a lexical hit alone scores 0).
    pub structure: bool,
    /// Ask when the second candidate is close.
    pub margin: bool,
}

impl Default for Gate {
    fn default() -> Self {
        Self {
            cue: true,
            structure: true,
            margin: true,
        }
    }
}

/// The features of one candidate.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Features {
    /// Named things and kinds of thing the request shares with the episode.
    pub entity: f64,
    /// The episode overlaps the time the request names.
    pub time: f64,
    /// Suspended with unfinished business (1), merely suspended (0.4), abandoned (0.2).
    pub state: f64,
    /// Place on the stack of unfinished tasks, for a resume cue.
    pub recent: f64,
    /// Full-text rank, scaled to the best candidate.
    pub fts: f64,
    /// The episode began with a request of the user's.
    pub goal: f64,
    /// The user said they would come back to it and the request echoes that.
    pub pending: f64,
    /// The final score.
    pub score: f64,
}

/// One scored episode.
#[derive(Debug, Clone)]
pub struct Candidate {
    /// The episode.
    pub episode: Episode,
    /// Its features and score.
    pub features: Features,
}

/// What the gate decided.
#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    /// Inject nothing, with the reason.
    Nothing(&'static str),
    /// Inject this card.
    Inject {
        /// The episode offered.
        episode: i64,
        /// Its score.
        score: f64,
        /// The card text.
        card: String,
    },
    /// Ask the user which one.
    Ask {
        /// The question to say or show.
        question: String,
        /// The episodes in question.
        episodes: Vec<i64>,
    },
}

impl Features {
    /// Evidence that tells episodes apart given what the request said: everything except how
    /// recently the episode was left.
    pub fn evidence(&self) -> f64 {
        W_ENTITY * self.entity + W_TIME * self.time + W_FTS * self.fts + W_PENDING * self.pending
    }

    /// Whether the request named something (an entity, a time, a promise) this episode matches.
    pub fn named(&self) -> bool {
        self.entity > 0.0 || self.time > 0.0 || self.pending > 0.0
    }
}

impl Decision {
    /// Short name for logs and eval tables.
    pub fn label(&self) -> &'static str {
        match self {
            Decision::Nothing(_) => "nothing",
            Decision::Inject { .. } => "inject",
            Decision::Ask { .. } => "ask",
        }
    }
}

/// Everything history adds to one planner request.
#[derive(Debug, Clone, PartialEq)]
pub struct Injection {
    /// Trail text (empty when none).
    pub trail: String,
    /// Baton card text (empty when none).
    pub card: String,
    /// The baton decision.
    pub decision: Decision,
    /// Estimated tokens of trail plus card.
    pub tokens: usize,
    /// Microseconds spent.
    pub micros: u64,
}

impl Injection {
    /// The block for the prompt: trail then card, one blank-free text. Empty when there is
    /// nothing to say.
    pub fn text(&self) -> String {
        [self.trail.as_str(), self.card.as_str()]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// A question to put to the user instead of calling the planner.
    pub fn question(&self) -> Option<&str> {
        match &self.decision {
            Decision::Ask { question, .. } => Some(question),
            _ => None,
        }
    }
}

fn kind_hit(ep: &Episode, kinds: &[String]) -> bool {
    if kinds.is_empty() {
        return false;
    }
    let mut hay: Vec<String> = ep.entities.iter().flat_map(aliases_of).collect();
    hay.extend(tokens(&ep.text));
    kinds.iter().any(|k| hay.iter().any(|h| h == k))
}

fn named_hits(ep: &Episode, terms: &[String]) -> usize {
    let hay: Vec<String> = ep.entities.iter().flat_map(aliases_of).collect();
    terms.iter().filter(|t| hay.contains(t)).count()
}

impl History {
    /// Score candidate episodes for `request` and decide. `now` is unix seconds.
    pub fn decide(
        &self,
        request: &str,
        now: i64,
        gate: Gate,
    ) -> Result<(Decision, Vec<Candidate>)> {
        let mut cue = cue::detect(request, now, self.utc_offset_s);
        if !gate.cue {
            cue.specified = false;
            cue.resume = true;
        }
        if !cue.any() {
            let why = if cue.specified {
                "names its target"
            } else {
                "no cue"
            };
            return Ok((Decision::Nothing(why), Vec::new()));
        }
        let cands = self.candidates(request, &cue, gate, now)?;
        let cfg = &self.cfg;
        let Some(best) = cands.first() else {
            return Ok((Decision::Nothing("no candidate"), cands));
        };
        if best.features.score < cfg.baton_threshold {
            return Ok((Decision::Nothing("below threshold"), cands));
        }
        if gate.margin {
            if let Some(second) = cands.get(1) {
                // Two episodes that match what the request named equally well differ only in
                // how recent they are, which is not a reason to pick one.
                let (b, s2) = (&best.features, &second.features);
                let tied = b.named()
                    && s2.named()
                    && (b.evidence() - s2.evidence()).abs() < cfg.baton_margin;
                let close = second.features.score >= cfg.baton_threshold * 0.8
                    && (b.score - s2.score < cfg.baton_margin || tied);
                if close {
                    let question = format!(
                        "Do you mean {} or {}?",
                        render::name(&best.episode, now),
                        render::name(&second.episode, now)
                    );
                    let ids = vec![best.episode.id, second.episode.id];
                    return Ok((
                        Decision::Ask {
                            question,
                            episodes: ids,
                        },
                        cands,
                    ));
                }
            }
        }
        let events = self.store.events_of(best.episode.id, 40)?;
        let text = render::card(
            &best.episode,
            &events,
            now,
            self.utc_offset_s,
            cfg.baton_budget_tokens,
        );
        let d = Decision::Inject {
            episode: best.episode.id,
            score: best.features.score,
            card: text,
        };
        Ok((d, cands))
    }

    fn candidates(&self, request: &str, cue: &Cue, gate: Gate, now: i64) -> Result<Vec<Candidate>> {
        let idle = i64::from(self.cfg.idle_gap_min) * 60;
        let mut ids: BTreeMap<i64, ()> = BTreeMap::new();
        let mut stack = self.store.stack(12)?;
        // The task the user was in when they went quiet counts as set aside.
        let mut cur = None;
        let mut stale: Option<Episode> = None;
        if let Some(c) = &self.cur {
            if c.state() == Status::Active {
                if now - c.end_ts > idle {
                    let mut s = c.clone();
                    s.open_loop = self.is_substantial(&s);
                    s.status = Some(if s.open_loop {
                        Status::Suspended
                    } else {
                        Status::Abandoned
                    });
                    if s.goal.is_empty() {
                        s.goal = crate::history::label(&s);
                    }
                    if s.open_loop {
                        stack.insert(0, s.clone());
                    }
                    stale = Some(s);
                } else {
                    cur = Some(c.id);
                }
            }
        }
        let rank: BTreeMap<i64, usize> = stack.iter().enumerate().map(|(i, e)| (e.id, i)).collect();
        for e in &stack {
            ids.insert(e.id, ());
        }
        for e in self.store.resumable(20)? {
            ids.insert(e.id, ());
        }
        if let Some(s) = &stale {
            ids.insert(s.id, ());
        }
        if let Some(t) = &cue.time {
            for e in self.store.overlapping(t.from, t.to, 30)? {
                ids.insert(e.id, ());
            }
        }
        let mut aliases: Vec<String> = cue.terms.clone();
        aliases.extend(cue.kinds.iter().cloned());
        for (id, _) in self.store.by_aliases(&aliases, 20)? {
            ids.insert(id, ());
        }
        let mut words = cue.terms.clone();
        words.extend(
            tokens(request)
                .into_iter()
                .filter(|w| !cue.terms.contains(w)),
        );
        let fts: BTreeMap<i64, f64> = self.store.fts(&words, 20)?.into_iter().collect();
        for id in fts.keys() {
            ids.insert(*id, ());
        }
        let best_fts = fts.values().cloned().fold(0.0_f64, f64::max);
        let req_tokens = tokens(request);

        let mut out: Vec<Candidate> = Vec::new();
        for id in ids.keys() {
            if Some(*id) == cur {
                continue;
            }
            let Some(ep) = (match stale.as_ref().filter(|s| s.id == *id) {
                Some(s) => Some(s.clone()),
                None => self.store.episode(*id)?,
            }) else {
                continue;
            };
            if ep.state() == Status::Active {
                continue;
            }
            let mut f = Features::default();
            let named = named_hits(&ep, &cue.terms);
            let kind = kind_hit(&ep, &cue.kinds);
            let e_named: f64 = match named {
                0 => 0.0,
                1 => 0.6,
                _ => 1.0,
            };
            f.entity = (e_named + if kind { 0.5 } else { 0.0 }).min(1.0);
            if let Some(t) = &cue.time {
                f.time = f64::from(u8::from(ep.end_ts >= t.from && ep.start_ts <= t.to));
                if f.time == 0.0 && gate.structure {
                    continue;
                }
            }
            f.state = match ep.state() {
                Status::Suspended if ep.open_loop => 1.0,
                Status::Suspended => 0.4,
                Status::Abandoned => 0.2,
                // Finished, but the user named it: as good as set aside.
                Status::Done if named > 0 => 0.4,
                _ => 0.0,
            };
            if cue.resume {
                if let Some(r) = rank.get(&ep.id) {
                    f.recent = 1.0 / (1.0 + 0.5 * *r as f64);
                }
            }
            if best_fts > 0.0 {
                f.fts = fts.get(&ep.id).map_or(0.0, |s| s / best_fts);
            }
            f.goal = f64::from(u8::from(ep.n_requests > 0));
            if !ep.pending.is_empty() {
                let p = tokens(&ep.pending);
                let generic = [
                    "later", "need", "remind", "tomorrow", "tonight", "back", "come", "forget",
                ];
                if req_tokens
                    .iter()
                    .any(|t| p.contains(t) && !generic.contains(&t.as_str()))
                {
                    f.pending = 1.0;
                }
            }
            if ep.state() == Status::Done && named == 0 {
                continue;
            }
            // An episode with nothing left open is not "a task you left open": only a pointer
            // to its time (the thing from this morning) can bring it back.
            if ep.state() == Status::Abandoned && f.time == 0.0 {
                continue;
            }
            let structural = f.entity > 0.0
                || f.time > 0.0
                || f.pending > 0.0
                || (cue.resume && f.state >= 0.4 && f.recent > 0.0);
            if gate.structure && !structural {
                continue;
            }
            f.score = (W_ENTITY * f.entity
                + W_TIME * f.time
                + W_STATE * f.state
                + W_RECENT * f.recent
                + W_FTS * f.fts
                + W_GOAL * f.goal
                + W_PENDING * f.pending)
                .min(1.0);
            out.push(Candidate {
                episode: ep,
                features: f,
            });
        }
        out.sort_by(|a, b| {
            b.features
                .score
                .partial_cmp(&a.features.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(b.episode.end_ts.cmp(&a.episode.end_ts))
        });
        Ok(out)
    }

    /// Which of the two episodes of the last question the user means ("the first one", "the
    /// arxiv one"), when the answer comes within three minutes and picks exactly one.
    fn resolve_answer(&self, request: &str, now: i64) -> Result<Option<Episode>> {
        let Some((ts, ids)) = &self.asked else {
            return Ok(None);
        };
        if now - ts > 180 || ids.len() < 2 {
            return Ok(None);
        }
        let words: Vec<String> = request
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect();
        let has = |ws: &[&str]| words.iter().any(|w| ws.contains(&w.as_str()));
        let pick = if has(&["first", "former"]) && !has(&["second", "latter"]) {
            Some(ids[0])
        } else if has(&["second", "latter", "other"]) && !has(&["first", "former"]) {
            Some(ids[1])
        } else {
            let terms = tokens(request);
            let mut scored: Vec<(usize, i64)> = Vec::new();
            for id in ids {
                if let Some(e) = self.store.episode(*id)? {
                    let mut hay: Vec<String> = e.entities.iter().flat_map(aliases_of).collect();
                    hay.extend(tokens(&e.goal));
                    hay.extend(tokens(&e.text));
                    scored.push((terms.iter().filter(|t| hay.contains(t)).count(), *id));
                }
            }
            scored.sort_by(|a, b| b.cmp(a));
            match scored.as_slice() {
                [(a, id), (b, _), ..] if *a > 0 && a > b => Some(*id),
                [(a, id)] if *a > 0 => Some(*id),
                _ => None,
            }
        };
        match pick {
            Some(id) => self.store.episode(id),
            None => Ok(None),
        }
    }

    /// The trail and baton for one planner request. Nothing but the diary is read, so this is
    /// safe to call on every request. A question put to the user is remembered for three
    /// minutes so that "the first one" or "the arxiv one" is understood.
    pub fn context(&mut self, request: &str, now: i64) -> Result<Injection> {
        let t0 = Instant::now();
        let answered = self.resolve_answer(request, now)?;
        let decision = match answered {
            Some(ep) => {
                self.asked = None;
                let events = self.store.events_of(ep.id, 40)?;
                Decision::Inject {
                    episode: ep.id,
                    score: 1.0,
                    card: render::card(
                        &ep,
                        &events,
                        now,
                        self.utc_offset_s,
                        self.cfg.baton_budget_tokens,
                    ),
                }
            }
            None => {
                let (d, _) = self.decide(request, now, Gate::default())?;
                self.asked = match &d {
                    Decision::Ask { episodes, .. } => Some((now, episodes.clone())),
                    _ => None,
                };
                d
            }
        };
        let cue_any = answered_or_cue(
            request,
            now,
            self.utc_offset_s,
            matches!(decision, Decision::Inject { .. }),
        );
        let w = wants(request, &Machine::default());
        let mut trail = String::new();
        if (w.memory || cue_any) && self.cfg.trail_budget_tokens > 0 {
            let events = self.store.recent_events(60)?;
            let reqs = self.store.recent_requests(self.cfg.trail_requests)?;
            trail = render::trail(
                &events,
                &reqs,
                now,
                self.utc_offset_s,
                self.cfg.trail_budget_tokens,
                self.cfg.trail_windows,
                self.cfg.trail_requests,
            );
        }
        let card = match &decision {
            Decision::Inject { card, .. } => card.clone(),
            _ => String::new(),
        };
        let tokens = est_tokens(&trail) + est_tokens(&card);
        Ok(Injection {
            trail,
            card,
            decision,
            tokens,
            micros: t0.elapsed().as_micros() as u64,
        })
    }
}

fn answered_or_cue(request: &str, now: i64, off: i64, injected: bool) -> bool {
    injected || cue::detect(request, now, off).any()
}
