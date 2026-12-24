use crate::describe::describe_call;
use async_trait::async_trait;
use nf_config::{ConfirmPolicy, SafetyConfig};
use nf_core_types::{CancelToken, Risk, RiskRule, ToolCall, ToolCatalog};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

/// What the user is asked.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfirmPrompt {
    /// Short sentence suitable for speech, listing the risky actions.
    pub text: String,
    /// One description per risky call.
    pub items: Vec<String>,
}

/// The user's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Run the risky calls.
    Yes,
    /// Do not run them.
    No,
    /// No answer arrived in time (treated as No).
    Timeout,
}

/// Asks the user a yes or no question. Text mode reads stdin; voice mode
/// speaks the prompt and listens for the answer.
#[async_trait]
pub trait Confirmer: Send + Sync {
    /// Ask and wait for the answer. Implementations should return
    /// [`Answer::Timeout`] after `timeout` and stop early when `cancel` fires.
    async fn confirm(
        &self,
        prompt: &ConfirmPrompt,
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Answer;
}

/// A confirmer that always gives the same answer (tests, scripted runs).
#[derive(Debug, Clone, Copy)]
pub struct FixedConfirmer(pub Answer);

#[async_trait]
impl Confirmer for FixedConfirmer {
    async fn confirm(&self, _p: &ConfirmPrompt, _t: Duration, _c: &CancelToken) -> Answer {
        self.0
    }
}

/// Why a call was refused.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    /// The refused call.
    pub call: ToolCall,
    /// Short reason.
    pub reason: String,
}

/// Outcome of reviewing a plan, before asking anyone.
#[derive(Debug, Clone, Default)]
pub struct Review {
    /// Calls that may run without asking.
    pub allowed: Vec<ToolCall>,
    /// Calls that need a yes first.
    pub needs_confirm: Vec<ToolCall>,
    /// Calls that must not run.
    pub refused: Vec<Refusal>,
    /// Original order of the non-refused calls (ids), to rebuild the plan.
    pub order: Vec<String>,
}

/// Extra risk rules for arguments the spec cannot express. Returns
/// [`Risk::Confirm`] for dangerous ones, otherwise `spec_risk`.
///
/// * `app_quit` with `force: true` can lose unsaved work.
/// * `ui_key` chords that force quit, log out, delete permanently or empty the Trash. Plain quit
///   (`cmd+q`, `alt+f4`) and move-to-Trash (`cmd+delete`) are instant (user decision 2026-12-19).
pub fn escalate(call: &ToolCall, spec_risk: Risk) -> Risk {
    if spec_risk == Risk::Confirm {
        return Risk::Confirm;
    }
    match call.name.as_str() {
        "app_quit" if call.arguments.get("force").and_then(Value::as_bool) == Some(true) => {
            Risk::Confirm
        }
        "ui_key" => {
            let chord = call
                .arguments
                .get("chord")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase()
                .replace(' ', "");
            const DANGEROUS: &[&str] = &[
                "cmd+option+esc",
                "ctrl+alt+delete",
                "shift+delete",
                "ctrl+shift+delete",
                "cmd+shift+delete",
                "cmd+opt+q",
                "cmd+shift+q",
            ];
            if DANGEROUS.contains(&chord.as_str()) {
                Risk::Confirm
            } else {
                Risk::Safe
            }
        }
        _ => spec_risk,
    }
}

/// Reviews tool plans against the safety policy.
pub struct SafetyGate {
    policy: SafetyConfig,
    /// `risk_rules` of the tool catalogue by tool name (spec 0.3.0).
    rules: HashMap<String, Vec<RiskRule>>,
}

impl SafetyGate {
    /// Create a gate with the configured policy.
    pub fn new(policy: SafetyConfig) -> Self {
        Self {
            policy,
            rules: HashMap::new(),
        }
    }

    /// Also apply the `risk_rules` of a tool catalogue (force quit, programs and installers,
    /// quit and delete chords). The built-in [`escalate`] rules stay in force.
    pub fn with_catalog(mut self, catalog: &ToolCatalog) -> Self {
        self.rules = catalog
            .tools()
            .iter()
            .filter(|t| !t.risk_rules.is_empty())
            .map(|t| (t.name.clone(), t.risk_rules.clone()))
            .collect();
        self
    }

    /// Risk of a call: the spec risk, raised by [`escalate`] and by the catalogue rules.
    pub fn risk(&self, call: &ToolCall, spec_risk: Risk) -> Risk {
        if escalate(call, spec_risk) == Risk::Confirm || self.rule_reason(call).is_some() {
            Risk::Confirm
        } else {
            Risk::Safe
        }
    }

    fn rule_reason(&self, call: &ToolCall) -> Option<&str> {
        self.rules
            .get(&call.name)?
            .iter()
            .find(|r| r.risk == Risk::Confirm && r.matches(&call.arguments))
            .map(|r| r.reason.as_str())
    }

    /// What the user is asked: the call, plus why when a catalogue rule raised it.
    fn describe(&self, call: &ToolCall) -> String {
        match self.rule_reason(call) {
            Some(why) if !why.is_empty() => format!("{}, {}", describe_call(call), why),
            _ => describe_call(call),
        }
    }

    /// Classify every call. `risk_of` returns the spec risk of an offered
    /// tool, or `None` for tools that are not offered (refused).
    pub fn review(
        &self,
        calls: &[ToolCall],
        risk_of: &(dyn Fn(&str) -> Option<Risk> + Sync),
    ) -> Review {
        let mut review = Review::default();
        // Presses alone ("12 plus 30" on a calculator) take many: twice as many may come at once.
        // Each of them is still looked at below.
        let presses = calls.iter().all(|c| c.name == "ui_click");
        let limit = self.policy.max_calls_per_request * if presses { 2 } else { 1 };
        if calls.len() > limit {
            let reason = format!(
                "that takes {} steps and I do at most {limit} in one go, so ask for it in parts",
                calls.len(),
            );
            review.refused = calls
                .iter()
                .map(|c| Refusal {
                    call: c.clone(),
                    reason: reason.clone(),
                })
                .collect();
            return review;
        }
        for c in calls {
            if self.policy.blocked_tools.contains(&c.name) {
                review.refused.push(Refusal {
                    call: c.clone(),
                    reason: "tool is blocked by policy".into(),
                });
                continue;
            }
            let Some(spec_risk) = risk_of(&c.name) else {
                review.refused.push(Refusal {
                    call: c.clone(),
                    reason: "unknown tool".into(),
                });
                continue;
            };
            review.order.push(c.id.clone());
            match self.risk(c, spec_risk) {
                Risk::Safe => review.allowed.push(c.clone()),
                Risk::Confirm => match self.policy.confirm_policy {
                    ConfirmPolicy::Allow => review.allowed.push(c.clone()),
                    ConfirmPolicy::Deny => {
                        review.order.pop();
                        review.refused.push(Refusal {
                            call: c.clone(),
                            reason: "confirmation-required actions are disabled".into(),
                        });
                    }
                    ConfirmPolicy::Ask => review.needs_confirm.push(c.clone()),
                },
            }
        }
        review
    }

    /// Review, ask once if needed, and return the calls to run in their
    /// original order plus every refusal. A refused or unanswered risky call
    /// is dropped; the safe calls of the same plan still run unless
    /// `all_or_nothing` is set by the caller using the returned refusals.
    pub async fn authorize(
        &self,
        calls: &[ToolCall],
        risk_of: &(dyn Fn(&str) -> Option<Risk> + Sync),
        confirmer: &dyn Confirmer,
        cancel: &CancelToken,
    ) -> (Vec<ToolCall>, Vec<Refusal>) {
        let mut review = self.review(calls, risk_of);
        let mut approved: Vec<ToolCall> = Vec::new();
        if !review.needs_confirm.is_empty() {
            let items: Vec<String> = review
                .needs_confirm
                .iter()
                .map(|c| self.describe(c))
                .collect();
            let text = if items.len() == 1 {
                format!("{}. Should I go ahead?", items[0])
            } else {
                format!("{}. Should I go ahead?", items.join(", then "))
            };
            let prompt = ConfirmPrompt { text, items };
            let answer = confirmer
                .confirm(
                    &prompt,
                    Duration::from_secs(self.policy.confirm_timeout_s),
                    cancel,
                )
                .await;
            tracing::info!(
                ?answer,
                n = review.needs_confirm.len(),
                "confirmation answered"
            );
            match answer {
                Answer::Yes => approved = std::mem::take(&mut review.needs_confirm),
                Answer::No | Answer::Timeout => {
                    let why = if answer == Answer::No {
                        "declined by user"
                    } else {
                        "no answer in time"
                    };
                    for c in review.needs_confirm.drain(..) {
                        review.refused.push(Refusal {
                            call: c,
                            reason: why.into(),
                        });
                    }
                }
            }
        }
        let run: Vec<ToolCall> = review
            .order
            .iter()
            .filter_map(|id| {
                review
                    .allowed
                    .iter()
                    .chain(approved.iter())
                    .find(|c| &c.id == id)
                    .cloned()
            })
            .collect();
        (run, review.refused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_core_types::{Platform, ToolCatalog};
    use serde_json::json;

    fn risk(name: &str) -> Option<Risk> {
        ToolCatalog::embedded()
            .get(name)
            .filter(|t| t.supports(Platform::MacOs))
            .map(|t| t.risk)
    }

    fn gate(policy: ConfirmPolicy) -> SafetyGate {
        SafetyGate::new(SafetyConfig {
            confirm_policy: policy,
            ..SafetyConfig::default()
        })
    }

    fn c(n: &str, a: Value) -> ToolCall {
        ToolCall::new(n, a)
    }

    #[test]
    fn safe_calls_pass_and_confirm_calls_wait() {
        let calls = vec![
            c("audio_mute", json!({"muted": true})),
            c("system_lock", json!({})),
        ];
        let r = gate(ConfirmPolicy::Ask).review(&calls, &risk);
        assert_eq!(r.allowed.len(), 1);
        assert_eq!(r.needs_confirm.len(), 1);
        assert!(r.refused.is_empty());
    }

    #[test]
    fn unknown_and_blocked_tools_are_refused() {
        let policy = SafetyConfig {
            blocked_tools: vec!["file_open".into()],
            ..SafetyConfig::default()
        };
        let g = SafetyGate::new(policy);
        let calls = vec![c("rm_rf", json!({})), c("file_open", json!({"path": "/x"}))];
        let r = g.review(&calls, &risk);
        assert_eq!(r.refused.len(), 2);
        assert!(r.allowed.is_empty());
    }

    #[test]
    fn too_many_calls_refuses_the_whole_plan() {
        let g = SafetyGate::new(SafetyConfig {
            max_calls_per_request: 2,
            ..SafetyConfig::default()
        });
        let calls: Vec<_> = (0..3)
            .map(|_| c("audio_mute", json!({"muted": true})))
            .collect();
        let r = g.review(&calls, &risk);
        assert_eq!(r.refused.len(), 3);
        assert!(r.allowed.is_empty());
    }

    #[test]
    fn force_quit_and_quit_chords_escalate() {
        assert_eq!(
            escalate(
                &c("app_quit", json!({"app": "X", "force": true})),
                Risk::Safe
            ),
            Risk::Confirm
        );
        assert_eq!(
            escalate(&c("app_quit", json!({"app": "X"})), Risk::Safe),
            Risk::Safe
        );
        // quit and move-to-Trash chords are instant, empty Trash and force quit still ask
        for instant in ["Cmd+Q", "alt + f4", "cmd+delete", "cmd+backspace", "ctrl+q"] {
            assert_eq!(
                escalate(&c("ui_key", json!({"chord": instant})), Risk::Safe),
                Risk::Safe,
                "{instant}"
            );
        }
        for asks in [
            "cmd+shift+delete",
            "cmd+option+esc",
            "shift+delete",
            "cmd+shift+q",
        ] {
            assert_eq!(
                escalate(&c("ui_key", json!({"chord": asks})), Risk::Safe),
                Risk::Confirm,
                "{asks}"
            );
        }
        assert_eq!(
            escalate(&c("ui_key", json!({"chord": "ctrl+tab"})), Risk::Safe),
            Risk::Safe
        );
        assert_eq!(
            escalate(&c("audio_mute", json!({"muted": true})), Risk::Confirm),
            Risk::Confirm
        );
    }

    fn catalog_gate() -> SafetyGate {
        SafetyGate::new(SafetyConfig::default()).with_catalog(&ToolCatalog::embedded())
    }

    #[test]
    fn catalogue_rules_raise_programs_and_force_quit() {
        let g = catalog_gate();
        let cases = [
            (
                c("file_open", json!({"path": "~/Downloads/setup.exe"})),
                Risk::Confirm,
            ),
            (
                c("file_open", json!({"path": "/Applications/Foo.app"})),
                Risk::Confirm,
            ),
            (
                c("file_open", json!({"path": "~/Documents/a.pdf"})),
                Risk::Safe,
            ),
            (
                c("app_quit", json!({"app": "Slack", "force": true})),
                Risk::Confirm,
            ),
            (c("app_quit", json!({"app": "Slack"})), Risk::Safe),
            (
                c("ui_key", json!({"chord": "cmd+shift+delete"})),
                Risk::Confirm,
            ),
            (c("ui_key", json!({"chord": "cmd+q"})), Risk::Safe),
            (c("ui_key", json!({"chord": "alt+f4"})), Risk::Safe),
            (c("ui_key", json!({"chord": "cmd+delete"})), Risk::Safe),
            (
                c("ui_key", json!({"chord": "space", "hold_ms": 3000})),
                Risk::Safe,
            ),
            (
                c(
                    "ui_drag",
                    json!({"from_x": 1, "from_y": 1, "to_x": 5, "to_y": 5}),
                ),
                Risk::Safe,
            ),
            (
                c(
                    "ui_click",
                    json!({"x": 1, "y": 1, "modifiers": ["cmd"], "hold_ms": 500}),
                ),
                Risk::Safe,
            ),
            (c("system_lock", json!({})), Risk::Confirm),
            (
                c(
                    "system_toggle",
                    json!({"feature": "wifi", "enabled": false}),
                ),
                Risk::Confirm,
            ),
            (
                c("system_toggle", json!({"feature": "wifi", "enabled": true})),
                Risk::Safe,
            ),
            (
                c(
                    "system_toggle",
                    json!({"feature": "airplane_mode", "enabled": true}),
                ),
                Risk::Confirm,
            ),
            (
                c(
                    "system_toggle",
                    json!({"feature": "airplane_mode", "enabled": false}),
                ),
                Risk::Safe,
            ),
            (
                c(
                    "system_toggle",
                    json!({"feature": "bluetooth", "enabled": false}),
                ),
                Risk::Safe,
            ),
        ];
        for (call, want) in cases {
            let spec = risk(&call.name).unwrap();
            assert_eq!(
                g.risk(&call, spec),
                want,
                "{} {}",
                call.name,
                call.arguments
            );
        }
        // without the catalogue the program rule is not known to the gate
        let plain = gate(ConfirmPolicy::Ask);
        let call = c("file_open", json!({"path": "setup.exe"}));
        assert_eq!(plain.risk(&call, Risk::Safe), Risk::Safe);
    }

    #[tokio::test]
    async fn confirmation_prompt_says_why() {
        use std::sync::Mutex;
        struct Rec(Mutex<Vec<ConfirmPrompt>>);
        #[async_trait]
        impl Confirmer for Rec {
            async fn confirm(&self, p: &ConfirmPrompt, _: Duration, _: &CancelToken) -> Answer {
                self.0.lock().unwrap().push(p.clone());
                Answer::No
            }
        }
        let rec = Rec(Mutex::new(Vec::new()));
        let calls = vec![c("file_open", json!({"path": "~/Downloads/setup.exe"}))];
        let (run, refused) = catalog_gate()
            .authorize(&calls, &risk, &rec, &CancelToken::new())
            .await;
        assert!(run.is_empty());
        assert_eq!(refused.len(), 1);
        let seen = rec.0.lock().unwrap();
        assert!(
            seen[0].items[0].contains("setup.exe"),
            "{:?}",
            seen[0].items
        );
        assert!(
            seen[0].items[0].contains("runs code"),
            "{:?}",
            seen[0].items
        );
    }

    #[tokio::test]
    async fn yes_runs_everything_in_original_order() {
        let calls = vec![
            c("audio_mute", json!({"muted": true})),
            c("system_lock", json!({})),
            c("app_open", json!({"app": "Notes"})),
        ];
        let (run, refused) = gate(ConfirmPolicy::Ask)
            .authorize(
                &calls,
                &risk,
                &FixedConfirmer(Answer::Yes),
                &CancelToken::new(),
            )
            .await;
        assert!(refused.is_empty());
        assert_eq!(
            run.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(),
            ["audio_mute", "system_lock", "app_open"]
        );
    }

    #[tokio::test]
    async fn no_and_timeout_drop_only_the_risky_calls() {
        let calls = vec![
            c("audio_mute", json!({"muted": true})),
            c("system_sleep", json!({})),
        ];
        for a in [Answer::No, Answer::Timeout] {
            let (run, refused) = gate(ConfirmPolicy::Ask)
                .authorize(&calls, &risk, &FixedConfirmer(a), &CancelToken::new())
                .await;
            assert_eq!(run.len(), 1);
            assert_eq!(refused.len(), 1);
            assert_eq!(refused[0].call.name, "system_sleep");
        }
    }

    #[tokio::test]
    async fn deny_policy_never_asks() {
        struct Panics;
        #[async_trait]
        impl Confirmer for Panics {
            async fn confirm(&self, _: &ConfirmPrompt, _: Duration, _: &CancelToken) -> Answer {
                panic!("must not ask");
            }
        }
        let calls = vec![c("system_lock", json!({}))];
        let (run, refused) = gate(ConfirmPolicy::Deny)
            .authorize(&calls, &risk, &Panics, &CancelToken::new())
            .await;
        assert!(run.is_empty());
        assert_eq!(refused.len(), 1);
    }

    #[tokio::test]
    async fn allow_policy_runs_without_asking() {
        let calls = vec![c("system_lock", json!({}))];
        let (run, _) = gate(ConfirmPolicy::Allow)
            .authorize(
                &calls,
                &risk,
                &FixedConfirmer(Answer::No),
                &CancelToken::new(),
            )
            .await;
        assert_eq!(run.len(), 1);
    }

    #[tokio::test]
    async fn prompt_lists_all_risky_actions_once() {
        use std::sync::Mutex;
        struct Rec(Mutex<Vec<ConfirmPrompt>>);
        #[async_trait]
        impl Confirmer for Rec {
            async fn confirm(&self, p: &ConfirmPrompt, _: Duration, _: &CancelToken) -> Answer {
                self.0.lock().unwrap().push(p.clone());
                Answer::Yes
            }
        }
        let rec = Rec(Mutex::new(Vec::new()));
        let calls = vec![
            c("system_lock", json!({})),
            c("app_quit", json!({"app": "Slack", "force": true})),
        ];
        gate(ConfirmPolicy::Ask)
            .authorize(&calls, &risk, &rec, &CancelToken::new())
            .await;
        let seen = rec.0.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].items.len(), 2);
        assert!(seen[0].text.contains("Lock the screen"));
    }
}
