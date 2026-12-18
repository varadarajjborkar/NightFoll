use nf_core_types::{Platform, ToolCall, ToolOutcome};
use std::fmt::Write;

/// System prompt. Kept static so the server can cache the prefix.
pub const SYSTEM_PROMPT: &str = "You are NightFoll, a voice assistant that controls the user's computer by calling tools.\n\
Rules:\n\
- Fulfil the request with the fewest tool calls. Call tools; do not describe what you would do.\n\
- Pass app names exactly as the user said them. Never invent apps, files or URLs.\n\
- Relative volume or brightness changes use the change tools with a signed delta (down 20 means -20). Absolute levels use the set tools.\n\
- Prefer direct tools. Use ui_* tools only when no direct tool fits.\n\
- If the request is unclear or unsafe to guess, reply with one short question and call no tool.\n\
- If nothing can be done with the available tools, reply with one short sentence saying so.\n\
- Percent values are integers. Reply text must be brief; the user hears it.";

/// One earlier action shown to the model for follow-ups like "undo that" or
/// "a bit more".
#[derive(Debug, Clone, PartialEq)]
pub struct RecentAction {
    /// What was called, for example `audio_set_volume{"percent":30}`.
    pub call: String,
    /// Whether it succeeded.
    pub ok: bool,
    /// The executor's one-line summary.
    pub summary: String,
}

impl RecentAction {
    /// Build from a call and its outcome.
    pub fn from_run(call: &ToolCall, outcome: &ToolOutcome) -> Self {
        Self {
            call: call.brief(),
            ok: outcome.ok,
            summary: outcome.summary.clone(),
        }
    }
}

/// Compact context sent with every request.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanContext {
    /// Operating system.
    pub platform: Platform,
    /// Frontmost application name, if known.
    pub frontmost_app: Option<String>,
    /// Latest actions, oldest first.
    pub recent: Vec<RecentAction>,
}

impl PlanContext {
    /// Context with no app or history.
    pub fn new(platform: Platform) -> Self {
        Self {
            platform,
            frontmost_app: None,
            recent: Vec::new(),
        }
    }

    /// Append an action, keeping at most `keep` of the newest.
    pub fn push_recent(&mut self, a: RecentAction, keep: usize) {
        self.recent.push(a);
        if self.recent.len() > keep {
            let drop = self.recent.len() - keep;
            self.recent.drain(..drop);
        }
    }
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n).collect();
        t.push_str("...");
        t
    }
}

/// Render the user message: a context block, then the transcript.
pub fn build_user_message(ctx: &PlanContext, transcript: &str) -> String {
    let mut s = String::with_capacity(256);
    let _ = writeln!(s, "[context]");
    let _ = writeln!(s, "platform: {}", ctx.platform);
    if let Some(app) = &ctx.frontmost_app {
        let _ = writeln!(s, "frontmost: {}", clip(app, 60));
    }
    if !ctx.recent.is_empty() {
        let _ = writeln!(s, "recent:");
        for a in &ctx.recent {
            let _ = writeln!(
                s,
                "- {} -> {} {}",
                clip(&a.call, 100),
                if a.ok { "ok" } else { "failed" },
                clip(&a.summary, 60)
            );
        }
    }
    let _ = write!(s, "[request]\n{}", transcript.trim());
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn minimal_context() {
        let m = build_user_message(&PlanContext::new(Platform::MacOs), "  turn it up ");
        assert_eq!(m, "[context]\nplatform: macos\n[request]\nturn it up");
    }

    #[test]
    fn full_context_lists_recent_actions() {
        let mut c = PlanContext::new(Platform::Windows);
        c.frontmost_app = Some("Chrome".into());
        let call = ToolCall::new("audio_set_volume", json!({"percent": 30}));
        c.push_recent(
            RecentAction::from_run(&call, &ToolOutcome::success("Volume set to 30")),
            5,
        );
        let m = build_user_message(&c, "a bit more");
        assert!(m.contains("frontmost: Chrome"));
        assert!(m.contains("audio_set_volume{\"percent\":30} -> ok Volume set to 30"));
        assert!(m.ends_with("[request]\na bit more"));
    }

    #[test]
    fn recent_is_capped_keeping_newest() {
        let mut c = PlanContext::new(Platform::MacOs);
        for i in 0..8 {
            c.push_recent(
                RecentAction {
                    call: format!("c{i}"),
                    ok: true,
                    summary: String::new(),
                },
                3,
            );
        }
        assert_eq!(c.recent.len(), 3);
        assert_eq!(c.recent[0].call, "c5");
    }

    #[test]
    fn long_fields_are_clipped() {
        let mut c = PlanContext::new(Platform::MacOs);
        c.push_recent(
            RecentAction {
                call: "x".repeat(500),
                ok: false,
                summary: "y".repeat(500),
            },
            5,
        );
        assert!(build_user_message(&c, "t").len() < 400);
    }
}
