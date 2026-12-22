use crate::client::{ChatClient, ChatResult, RawToolCall, Usage};
use crate::context::{build_user_message, system_prompt, PlanContext};
use crate::error::PlannerError;
use crate::inline::parse_inline_tool_calls;
use crate::tools::ToolSet;
use nf_core_types::{Platform, ToolCall, ToolOutcome};
use nf_osterms::OsTerms;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Instant;

/// A call that already ran in this request, with its result. Used for the
/// one bounded retry after an executor failure and for multi-step plans.
#[derive(Debug, Clone)]
pub struct PriorStep {
    /// The call that ran.
    pub call: ToolCall,
    /// What it returned.
    pub outcome: ToolOutcome,
}

/// Input of one planning step.
#[derive(Debug, Clone, Copy)]
pub struct PlanRequest<'a> {
    /// The user's words.
    pub transcript: &'a str,
    /// Compact context.
    pub context: &'a PlanContext,
    /// Steps already executed for this transcript.
    pub prior: &'a [PriorStep],
}

/// Result of planning.
#[derive(Debug, Clone, Default)]
pub struct PlanOutput {
    /// Validated calls, in the order the model gave them. Empty when the model
    /// replied with text.
    pub calls: Vec<ToolCall>,
    /// Short text reply (a clarifying question or "cannot do"), when no calls.
    pub reply: Option<String>,
    /// Whether a repair retry was needed.
    pub repaired: bool,
    /// Model requests made (1 or 2).
    pub attempts: u32,
    /// Time to first token of the final attempt, in milliseconds.
    pub ttft_ms: Option<f64>,
    /// Total time in the model host across attempts, in milliseconds.
    pub llm_ms: f64,
    /// Time spent validating arguments, in microseconds.
    pub validate_us: u64,
    /// Token usage summed over attempts.
    pub usage: Usage,
    /// HTTP-level retries (connect errors, 429, 5xx) summed over attempts.
    pub http_retries: u32,
    /// Log probability of each token of the last reply, when the client asked for them.
    pub token_logprobs: Vec<(String, f64)>,
}

/// The planner: model client plus tool set plus repair policy.
pub struct Planner {
    client: ChatClient,
    tools: Arc<ToolSet>,
    repair_retries: u32,
    prompt_version: u32,
    order6: crate::context::Order6,
    os: Option<&'static OsTerms>,
    notes: Option<&'static str>,
}

/// Longest extra `os terms:` section added to a request, in characters (about 250 tokens).
const OS_LOOKUP_CHARS: usize = 900;

/// The question of [`Planner::asks`].
const ASKS_PROMPT: &str = "A person is talking while a computer assistant listens. Decide whether this utterance asks the assistant to do something on the computer right now.
Not asking: complaints, praise, thanks, \"okay\", thinking aloud, explaining how it should work, plans for later, questions about why something happened.
Asking: a command or request for an action now, also when it is buried after a complaint or said as a question.
words: copy from the utterance the exact words that ask, or \"\" when nothing is asked.";

/// Added when a task is under way, so that a short sentence is read as part of it.
const ASKS_CHAIN: &str = "A task is under way. A short sentence that moves it on (further down, more, the next one, that one, go back, the second, a thing that is in front of them) is asking, even with no \"please\" and no command word. A remark about how it is going is still not asking.";

impl Planner {
    /// Create a planner offering `tools`.
    pub fn new(client: ChatClient, tools: Arc<ToolSet>, repair_retries: u32) -> Self {
        Self {
            client,
            tools,
            repair_retries,
            prompt_version: 3,
            order6: crate::context::Order6::Near,
            os: None,
            notes: None,
        }
    }

    /// Ask the host for the log probability of every generated token (the confidence gate).
    pub fn with_logprobs(mut self) -> Self {
        self.client = self.client.with_logprobs();
        self
    }

    /// Add the `[os]` section of `platform` to the system prompt (the always-on terms, byte
    /// identical between requests so the server keeps it cached) and let each request carry
    /// an `os terms:` line for terms the request names that the section does not cover.
    pub fn with_os_knowledge(mut self, platform: Platform) -> Self {
        self.os = Some(OsTerms::embedded(platform));
        self
    }

    /// Add the notes for a platform that the shared prompt does not fit (the phone). Appended
    /// after everything else, so the prompt of every other platform stays byte identical.
    pub fn with_platform_notes(mut self, platform: Platform) -> Self {
        self.notes = crate::context::platform_notes(platform);
        self
    }

    /// The system prompt this planner sends.
    pub fn system_text(&self) -> String {
        let base = system_prompt(self.prompt_version);
        let mut text = match self.os {
            // Prompt v6 has no always-on glossary: the terms a request names go in its own section.
            Some(os) if self.prompt_version != 6 => format!("{base}\n\n{}", os.core_block()),
            _ => base.to_string(),
        };
        if let Some(n) = self.notes {
            text.push_str("\n\n");
            text.push_str(n);
        }
        text
    }

    /// Section order of the v6 user message (see [`crate::context::Order6`]).
    pub fn with_order6(mut self, order: crate::context::Order6) -> Self {
        self.order6 = order;
        self
    }

    /// Use the system prompt of this version (2 to 6, default 3).
    pub fn with_prompt_version(mut self, version: u32) -> Self {
        self.prompt_version = version;
        self
    }

    /// The request the model would get for `req`: the messages and the tool definitions
    /// (`only` restricts them as in [`Planner::plan_with_tools`]). For evals and token counts.
    pub fn request_for(
        &self,
        req: &PlanRequest<'_>,
        only: Option<&[String]>,
    ) -> (Vec<Value>, Vec<Value>) {
        let tools = match only.filter(|o| !o.is_empty()) {
            Some(o) => self.tools.openai_subset(o),
            None => self.tools.openai_tools().to_vec(),
        };
        (self.initial_messages(req), tools)
    }

    /// The tools offered.
    pub fn tools(&self) -> &ToolSet {
        &self.tools
    }

    /// The underlying client (for health checks).
    pub fn client(&self) -> &ChatClient {
        &self.client
    }

    /// Whether what was said asks for anything to be done now, judged by a short call of its own.
    /// The second value is the words that ask. `None` when the model did not answer in form.
    /// `before` tells what was just asked and done and what is in front, while a task is under way.
    pub async fn asks(&self, utterance: &str, before: Option<&str>) -> Option<(bool, String)> {
        let (system, user) = match before {
            Some(b) => (
                format!("{ASKS_PROMPT}\n{ASKS_CHAIN}"),
                format!("{b}\nThey now say: {utterance}"),
            ),
            None => (ASKS_PROMPT.to_string(), utterance.to_string()),
        };
        let messages = [
            serde_json::json!({"role": "system", "content": system}),
            serde_json::json!({"role": "user", "content": user}),
        ];
        let schema = serde_json::json!({"type": "object",
            "properties": {"words": {"type": "string"}, "asks": {"type": "boolean"}},
            "required": ["words", "asks"], "additionalProperties": false});
        let reply = self
            .client
            .with_schema(schema)
            .complete(&messages, &[])
            .await;
        let v: serde_json::Value = serde_json::from_str(reply.ok()?.content.trim()).ok()?;
        let words = v.get("words").and_then(|w| w.as_str()).unwrap_or("");
        Some((v.get("asks")?.as_bool()?, words.to_string()))
    }

    /// Turn a request into validated tool calls, or a short text reply.
    pub async fn plan(&self, req: PlanRequest<'_>) -> Result<PlanOutput, PlannerError> {
        self.plan_with_tools(req, None).await
    }

    /// Like [`Planner::plan`], offering only the tools named in `only` to the model (the
    /// validator still knows every tool, so a call outside the subset is checked as usual).
    /// `None` or an empty set offers every tool.
    pub async fn plan_with_tools(
        &self,
        req: PlanRequest<'_>,
        only: Option<&[String]>,
    ) -> Result<PlanOutput, PlannerError> {
        let offered: Option<Vec<Value>> = only
            .filter(|o| !o.is_empty())
            .map(|o| self.tools.openai_subset(o));
        let tools: &[Value] = offered
            .as_deref()
            .unwrap_or_else(|| self.tools.openai_tools());
        let mut messages = self.initial_messages(&req);
        let mut out = PlanOutput::default();
        let max_attempts = 1 + self.repair_retries;
        let mut last_problem = String::new();
        for attempt in 0..max_attempts {
            out.attempts = attempt + 1;
            let res = self.client.complete(&messages, tools).await?;
            out.llm_ms += res.elapsed.as_secs_f64() * 1000.0;
            out.http_retries += res.retries;
            out.ttft_ms = res.ttft.map(|d| d.as_secs_f64() * 1000.0);
            out.token_logprobs = res.token_logprobs.clone();
            out.usage.prompt_tokens += res.usage.prompt_tokens;
            out.usage.completion_tokens += res.usage.completion_tokens;

            let (raw, text) = self.collect_calls(&res);
            let t0 = Instant::now();
            let checked = self.check(&raw);
            out.validate_us += t0.elapsed().as_micros() as u64;

            if raw.is_empty() {
                if !text.is_empty() {
                    out.reply = Some(text);
                    return Ok(out);
                }
                last_problem = "the model returned neither a tool call nor text".into();
                messages.push(json!({"role": "assistant", "content": ""}));
                messages.push(json!({"role": "user", "content":
                    "That was empty. Call a tool or ask one short question."}));
                continue;
            }
            match checked {
                Ok(calls) => {
                    out.calls = calls;
                    out.repaired = attempt > 0;
                    return Ok(out);
                }
                Err(problems) => {
                    last_problem = problems
                        .iter()
                        .map(|(i, errs)| format!("{}: {}", raw[*i].name, errs.join(", ")))
                        .collect::<Vec<_>>()
                        .join("; ");
                    tracing::warn!(attempt, problem = %last_problem, "planner returned invalid calls");
                    messages.extend(repair_messages(&raw, &problems));
                }
            }
        }
        Err(PlannerError::InvalidCalls(last_problem))
    }

    fn initial_messages(&self, req: &PlanRequest<'_>) -> Vec<Value> {
        let user = if self.prompt_version == 6 {
            let os = self
                .os
                .and_then(|os| os.lookup_named(req.transcript, OS_LOOKUP_CHARS));
            crate::context::build_user_message_v6(
                req.context,
                os.as_deref(),
                req.transcript,
                self.order6,
            )
        } else {
            self.initial_user(req)
        };
        self.messages_with(req, user)
    }

    fn initial_user(&self, req: &PlanRequest<'_>) -> String {
        match self
            .os
            .and_then(|os| os.lookup(req.transcript, OS_LOOKUP_CHARS))
        {
            Some(extra) => {
                let mut ctx = req.context.clone();
                ctx.context_block = Some(match ctx.context_block.take() {
                    Some(b) if !b.trim().is_empty() => format!("{}\n{extra}", b.trim_end()),
                    _ => extra,
                });
                build_user_message(&ctx, req.transcript)
            }
            None => build_user_message(req.context, req.transcript),
        }
    }

    fn messages_with(&self, req: &PlanRequest<'_>, user: String) -> Vec<Value> {
        let mut m = vec![
            json!({"role": "system", "content": self.system_text()}),
            json!({"role": "user", "content": user}),
        ];
        if !req.prior.is_empty() {
            let calls: Vec<Value> = req
                .prior
                .iter()
                .map(|p| {
                    json!({"id": p.call.id, "type": "function",
                        "function": {"name": p.call.name, "arguments": p.call.arguments.to_string()}})
                })
                .collect();
            m.push(json!({"role": "assistant", "content": null, "tool_calls": calls}));
            for p in req.prior {
                m.push(json!({"role": "tool", "tool_call_id": p.call.id,
                    "content": p.outcome.to_value().to_string()}));
            }
        }
        m
    }

    /// Structured calls first; if the server returned none, recover calls
    /// printed in the text. Returns the calls and the leftover text.
    fn collect_calls(&self, res: &ChatResult) -> (Vec<RawToolCall>, String) {
        if !res.tool_calls.is_empty() {
            return (res.tool_calls.clone(), res.content.trim().to_string());
        }
        let lookup = |t: &str, p: &str| self.tools.param_type(t, p);
        let (inline, text) = parse_inline_tool_calls(&res.content, &lookup);
        if !inline.is_empty() {
            tracing::debug!(n = inline.len(), "recovered inline tool calls from text");
        }
        (inline, text)
    }

    /// Parse and validate. `Err` lists (index, problems) for every bad call.
    #[allow(clippy::type_complexity)]
    fn check(&self, raw: &[RawToolCall]) -> Result<Vec<ToolCall>, Vec<(usize, Vec<String>)>> {
        let mut calls = Vec::with_capacity(raw.len());
        let mut problems = Vec::new();
        for (i, r) in raw.iter().enumerate() {
            let args: Value = if r.arguments.trim().is_empty() {
                json!({})
            } else {
                match serde_json::from_str(&r.arguments) {
                    Ok(v) => v,
                    Err(e) => {
                        problems.push((i, vec![format!("arguments are not valid JSON: {e}")]));
                        continue;
                    }
                }
            };
            let mut call = ToolCall::new(r.name.clone(), args);
            if !r.id.is_empty() {
                call.id = r.id.clone();
            }
            match self.tools.validate(&call) {
                Ok(()) => calls.push(call),
                Err(errs) => problems.push((i, errs)),
            }
        }
        if problems.is_empty() {
            Ok(calls)
        } else {
            Err(problems)
        }
    }
}

/// Messages that show the model its invalid calls and why, in tool-calling
/// protocol form: the assistant turn, then one tool message per call.
#[allow(clippy::type_complexity)]
fn repair_messages(raw: &[RawToolCall], problems: &[(usize, Vec<String>)]) -> Vec<Value> {
    let ids: Vec<String> = raw
        .iter()
        .enumerate()
        .map(|(i, r)| {
            if r.id.is_empty() {
                format!("call_{i}")
            } else {
                r.id.clone()
            }
        })
        .collect();
    let calls: Vec<Value> = raw
        .iter()
        .zip(&ids)
        .map(|(r, id)| {
            json!({"id": id, "type": "function",
                "function": {"name": r.name, "arguments": r.arguments}})
        })
        .collect();
    let mut m = vec![json!({"role": "assistant", "content": null, "tool_calls": calls})];
    for (i, id) in ids.iter().enumerate() {
        let content = match problems.iter().find(|(pi, _)| *pi == i) {
            Some((_, errs)) => json!({"ok": false, "error": format!(
                "invalid call, nothing was run: {}. Fix the arguments using the tool schema.",
                errs.join("; "))}),
            None => json!({"ok": false, "error":
                "not run because another call in this batch was invalid; send it again"}),
        };
        m.push(json!({"role": "tool", "tool_call_id": id, "content": content.to_string()}));
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::ToolSetOptions;
    use nf_config::PlannerConfig;
    use nf_core_types::{Platform, ToolCatalog};

    fn planner(cfg: PlannerConfig) -> Planner {
        let tools = Arc::new(
            ToolSet::new(
                &ToolCatalog::embedded(),
                &ToolSetOptions::for_platform(Platform::MacOs),
            )
            .unwrap(),
        );
        Planner::new(ChatClient::new(&cfg).unwrap(), tools, cfg.repair_retries)
    }

    #[test]
    fn check_flags_bad_json_and_schema_errors_by_index() {
        let p = planner(PlannerConfig::default());
        let raw = vec![
            RawToolCall {
                id: "a".into(),
                name: "audio_mute".into(),
                arguments: "{\"muted\":true}".into(),
            },
            RawToolCall {
                id: "b".into(),
                name: "audio_set_volume".into(),
                arguments: "{\"percent\":\"x\"}".into(),
            },
            RawToolCall {
                id: "c".into(),
                name: "audio_mute".into(),
                arguments: "{oops".into(),
            },
        ];
        let problems = p.check(&raw).unwrap_err();
        assert_eq!(
            problems.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
            vec![1, 2]
        );
    }

    #[test]
    fn empty_arguments_mean_empty_object() {
        let p = planner(PlannerConfig::default());
        let raw = vec![RawToolCall {
            id: String::new(),
            name: "app_list_running".into(),
            arguments: String::new(),
        }];
        let calls = p.check(&raw).unwrap();
        assert_eq!(calls[0].arguments, json!({}));
        assert!(calls[0].id.starts_with("call_"));
    }

    #[test]
    fn repair_messages_cover_every_call() {
        let raw = vec![
            RawToolCall {
                id: "a".into(),
                name: "x".into(),
                arguments: "{}".into(),
            },
            RawToolCall {
                id: String::new(),
                name: "y".into(),
                arguments: "{}".into(),
            },
        ];
        let m = repair_messages(&raw, &[(1, vec!["bad".into()])]);
        assert_eq!(m.len(), 3);
        assert_eq!(m[0]["role"], "assistant");
        assert!(m[1]["content"]
            .as_str()
            .unwrap()
            .contains("not run because"));
        assert!(m[2]["content"].as_str().unwrap().contains("bad"));
        assert_eq!(m[2]["tool_call_id"], "call_1");
    }

    #[test]
    fn os_knowledge_section_is_added_only_when_asked_and_is_cacheable() {
        let p = planner(PlannerConfig::default());
        let ctx = PlanContext::new(Platform::MacOs);
        let req = PlanRequest {
            transcript: "open the garbage",
            context: &ctx,
            prior: &[],
        };
        let off = p.initial_messages(&req);
        assert_eq!(off[0]["content"], system_prompt(3));
        assert!(!off[1]["content"].as_str().unwrap().contains("os terms:"));
        let on = planner(PlannerConfig::default()).with_os_knowledge(Platform::MacOs);
        let m = on.initial_messages(&req);
        let sys = m[0]["content"].as_str().unwrap();
        assert!(sys.starts_with(system_prompt(3)) && sys.contains("[os] macOS"));
        // the system text never depends on the request
        let other = PlanRequest {
            transcript: "what is two plus two",
            ..req
        };
        assert_eq!(on.initial_messages(&other)[0]["content"], m[0]["content"]);
        // a name the section does not show comes as a lookup line in the user message
        let user = m[1]["content"].as_str().unwrap();
        assert!(
            user.contains("os terms:\n- \"garbage\" means Trash."),
            "{user}"
        );
        assert!(!on.initial_messages(&other)[1]["content"]
            .as_str()
            .unwrap()
            .contains("os terms:"));
    }

    #[test]
    fn phone_notes_are_appended_only_for_android() {
        let mac = planner(PlannerConfig::default())
            .with_os_knowledge(Platform::MacOs)
            .with_platform_notes(Platform::MacOs);
        let plain = planner(PlannerConfig::default()).with_os_knowledge(Platform::MacOs);
        assert_eq!(
            mac.system_text(),
            plain.system_text(),
            "mac prompt unchanged"
        );
        let phone = planner(PlannerConfig::default())
            .with_os_knowledge(Platform::Android)
            .with_platform_notes(Platform::Android);
        let t = phone.system_text();
        assert!(t.starts_with(system_prompt(3)));
        assert!(t.contains("[os] Android"), "{t}");
        assert!(t.ends_with(crate::context::ANDROID_NOTES));
        assert!(!t.contains('\u{2014}'));
    }

    #[test]
    fn prior_steps_become_assistant_and_tool_messages() {
        let p = planner(PlannerConfig::default());
        let ctx = PlanContext::new(Platform::MacOs);
        let call = ToolCall::new("app_quit", json!({"app": "Slack"}));
        let prior = vec![PriorStep {
            call: call.clone(),
            outcome: ToolOutcome::failure(
                nf_core_types::ErrorCode::NotFound,
                "Slack is not running",
            ),
        }];
        let m = p.initial_messages(&PlanRequest {
            transcript: "quit slack",
            context: &ctx,
            prior: &prior,
        });
        assert_eq!(m.len(), 4);
        assert_eq!(m[2]["tool_calls"][0]["id"], call.id);
        assert_eq!(m[3]["tool_call_id"], call.id);
        assert!(m[3]["content"].as_str().unwrap().contains("not_found"));
    }
}
