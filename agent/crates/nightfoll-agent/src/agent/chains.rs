//! Hooks of `nf-chains` into the request pipeline: the command gate, search-then-select, and the
//! postcondition check after each step of a chain. Everything here is switched by `[chains]`.

use super::*;
use async_trait::async_trait;
use nf_chains::observe::{Probe, ToolRunner, Want};
use nf_chains::search::{self, SearchOutcome, SelectReply, SelectSession};
use nf_chains::unit::{judge, Asker, RunCfg, UnitAction, UnitKind};
use nf_chains::{gate, post::Verdict};
use nf_core_types::ToolOutcome;

/// How long an unanswered "which one?" stays open.
const SELECT_TTL: Duration = Duration::from_secs(90);

/// Runs tools through the agent's MCP client.
struct McpRunner<'a> {
    mcp: &'a McpClient,
    cancel: &'a CancelToken,
}

#[async_trait]
impl ToolRunner for McpRunner<'_> {
    async fn run(&self, call: &ToolCall) -> ToolOutcome {
        match self
            .mcp
            .call_tool(
                &call.name,
                call.arguments.clone(),
                Agent::call_opts(self.cancel, 4000),
            )
            .await
        {
            Ok(o) => o,
            Err(e) => ToolOutcome::failure(ErrorCode::Failed, e.to_string()),
        }
    }

    async fn settle(&self, ms: u64) {
        Agent::nap(Duration::from_millis(ms), self.cancel).await;
    }
}

/// Asks through the agent's confirmer.
struct ConfirmAsker<'a> {
    confirmer: &'a dyn Confirmer,
    cancel: &'a CancelToken,
    timeout: Duration,
}

#[async_trait]
impl Asker for ConfirmAsker<'_> {
    async fn ask(&self, question: &str) -> bool {
        let prompt = nf_safety::ConfirmPrompt {
            text: question.to_string(),
            items: vec![question.to_string()],
        };
        matches!(
            self.confirmer
                .confirm(&prompt, self.timeout, self.cancel)
                .await,
            nf_safety::Answer::Yes
        )
    }
}

/// The question the user has not answered yet.
pub(super) struct Pending {
    session: SelectSession,
    asked: Instant,
}

/// State of the chains layer.
#[derive(Default)]
pub(super) struct ChainState {
    pending: Mutex<Option<Pending>>,
    /// When the agent last ran a tool for a request.
    last_act: Mutex<Option<Instant>>,
    /// The request in hand is a question about state: it may read the screen, never change it.
    pub(super) question: std::sync::atomic::AtomicBool,
}

impl Agent {
    fn say(rep: &mut RequestReport, text: String) {
        rep.route = Route::Reply;
        rep.message = text.clone();
        rep.reply = Some(text);
    }

    /// A remark with no request in it: nothing to do. `true` when the request is finished.
    pub(super) fn gate_remark(&self, tr: &Transcript, rep: &mut RequestReport) -> bool {
        if !self.cfg.chains.gate {
            return false;
        }
        let recent = self
            .chains
            .last_act
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some_and(|t| t.elapsed() < Duration::from_secs(60));
        let g = gate::classify_in(&tr.text, None, self.cfg.chains.min_logprob, recent);
        self.chains.question.store(
            g.kind == gate::Kind::Question && gate::is_state_question(&tr.text),
            std::sync::atomic::Ordering::SeqCst,
        );
        if g.kind != gate::Kind::Remark {
            return false;
        }
        rep.rules.push(format!("gate_remark:{}", g.why));
        rep.route = Route::Ignored;
        rep.message = "That sounded like a comment, not a request, so I did nothing.".into();
        true
    }

    /// Whether the request in hand is a state question (set by the gate, cleared by the next).
    pub(super) fn is_question_only(&self) -> bool {
        self.chains
            .question
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Remember that this request ran tools (a short statement after it is a follow-up).
    pub(super) fn note_request(&self, rep: &RequestReport) {
        if !rep.calls.is_empty() {
            *self
                .chains
                .last_act
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
    }

    /// A request that describes its target: search, rank, ask. `true` when it took the request.
    pub(super) async fn search_open_ended(
        &self,
        tr: &Transcript,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> bool {
        if !self.cfg.chains.search {
            return false;
        }
        let apps = self.fast.resolver().apps().clone();
        let named = |n: &str| {
            apps.resolve(n, false).is_some() || nf_fastpath::lookup_site(n, true).is_some()
        };
        let sites = search::adapters::site_names();
        let host = |n: &str| nf_fastpath::lookup_site(n, true).map(|h| h.domain);
        let Some(oe) = search::detect_with(&tr.text, &sites, &named, &host) else {
            return false;
        };
        rep.rules.push("search_then_select".into());
        let runner = McpRunner {
            mcp: &self.mcp,
            cancel,
        };
        let asker = self.asker(cancel);
        let cfg = self.run_cfg(&tr.text);
        match search::search(&runner, &asker, &oe, unix_now() as i64, &cfg).await {
            SearchOutcome::Asked {
                session,
                question,
                adapter,
            } => {
                rep.rules.push(format!("search:{adapter}"));
                self.note_results(&session.list);
                *self
                    .chains
                    .pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = Some(Pending {
                    session: *session,
                    asked: Instant::now(),
                });
                Self::say(rep, question);
            }
            SearchOutcome::NoMatch { say } | SearchOutcome::Failed { say } => Self::say(rep, say),
        }
        true
    }

    /// Register the list just presented in the entity store, so "the second one" and "that
    /// video" resolve against it even after the standing question has lapsed. An item that is
    /// opened by a click keeps its ref (used while the screen is unchanged); the others resolve
    /// by their title.
    fn note_results(&self, list: &search::ResultList) {
        let items = list
            .items
            .iter()
            .map(|c| nf_context::entities::Item {
                label: c.title.clone(),
                r#ref: match &c.open {
                    search::Open::Click(r) => Some(r.clone()),
                    _ => None,
                },
            })
            .collect();
        self.ents
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_list(unix_now(), self.px.epoch(), items);
    }

    /// The answer to a standing "which one?". `true` when the words were taken as the answer.
    pub(super) async fn continue_select(
        &self,
        tr: &Transcript,
        cancel: &CancelToken,
        rep: &mut RequestReport,
    ) -> bool {
        let mut pending = {
            let mut g = self
                .chains
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            match g.take() {
                Some(p) if p.asked.elapsed() < SELECT_TTL => p,
                _ => return false,
            }
        };
        // A new full request is not an answer.
        if tr.text.split_whitespace().count() > 10 {
            return false;
        }
        match pending.session.reply(&tr.text) {
            SelectReply::Open(c) => {
                let runner = McpRunner {
                    mcp: &self.mcp,
                    cancel,
                };
                let asker = self.asker(cancel);
                let cfg = self.run_cfg(&tr.text);
                let r = search::open_candidate(&runner, &asker, &c, &cfg).await;
                rep.rules.push("select_open".into());
                if r.say.is_empty() {
                    rep.route = Route::Fast;
                    rep.message = format!("Opened {}.", c.title);
                } else {
                    Self::say(rep, r.say);
                }
            }
            SelectReply::Say(t) => {
                pending.asked = Instant::now();
                *self
                    .chains
                    .pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = Some(pending);
                Self::say(rep, t);
            }
            SelectReply::Stop(t) => Self::say(rep, t),
        }
        true
    }

    fn asker<'a>(&'a self, cancel: &'a CancelToken) -> ConfirmAsker<'a> {
        ConfirmAsker {
            confirmer: self.confirmer.as_ref(),
            cancel,
            timeout: Duration::from_secs(self.cfg.safety.confirm_timeout_s),
        }
    }

    fn run_cfg(&self, request: &str) -> RunCfg {
        RunCfg {
            settle_ms: self.cfg.chains.settle_ms,
            request: request.to_string(),
        }
    }

    /// Read the screen facts before a chain step (when `[chains] verify` is on).
    pub(super) async fn chain_before(
        &self,
        cancel: &CancelToken,
    ) -> Option<nf_chains::observe::Observation> {
        if !self.cfg.chains.verify {
            return None;
        }
        let runner = McpRunner {
            mcp: &self.mcp,
            cancel,
        };
        Some(Probe::new(&runner).observe(Want::ALL).await)
    }

    /// Check a finished chain step against the screen. `Some(sentence)` when it must stop the
    /// chain: the screen contradicts the step, or could not be read.
    pub(super) async fn chain_after(
        &self,
        before: Option<nf_chains::observe::Observation>,
        sub: &RequestReport,
        cancel: &CancelToken,
    ) -> Option<String> {
        let before = before?;
        let unit = sub
            .calls
            .iter()
            .rev()
            .filter(|c| c.ok == Some(true))
            .map(|c| ToolCall::new(c.tool.clone(), c.args.clone()))
            .map(UnitAction::from_call)
            // A setting counts when a getter proves it outright; relative changes need a reading
            // from before the step, and settings with no getter have no screen fact.
            .find(|u| {
                u.kind != UnitKind::SystemSetting
                    || (!u.posts.is_empty()
                        && !u
                            .posts
                            .iter()
                            .any(|p| matches!(p, nf_chains::post::Post::ReadingMoved { .. })))
            })?;
        let runner = McpRunner {
            mcp: &self.mcp,
            cancel,
        };
        runner.settle(self.cfg.chains.settle_ms).await;
        let after = Probe::new(&runner)
            .observe_with(Want::ALL, &unit.reads)
            .await;
        match judge(&unit, &before, &after) {
            Verdict::Verified(_) => None,
            Verdict::Blocked(w) => Some(format!("I stopped: {} ({w}).", unit.say)),
            Verdict::Unknown(w) => Some(format!(
                "I could not tell if \"{}\" worked, so I stopped: {w}.",
                unit.say
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_uses_the_same_ramble_limits_as_the_guard() {
        assert_eq!(
            (gate::LONG_UTTERANCE, gate::TAIL_WORDS),
            (guard::LONG_UTTERANCE, guard::TAIL_WORDS)
        );
    }
}
