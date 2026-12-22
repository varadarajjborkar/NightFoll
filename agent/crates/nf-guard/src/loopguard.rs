//! Loop and no-progress guard. Repeating one action on one target while nothing changes, or a run
//! of actions that changed nothing, is "stuck": stop and say where, never click forever. Reading
//! the screen, listing and waiting are a stall (allowed, never counted).

use nf_core_types::{ToolCall, ToolOutcome};
use nf_screen::Element;
use serde_json::Value;
use std::collections::VecDeque;

/// What an action did to the screen, as far as the executor could tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// The screen or the target changed.
    Changed,
    /// Proof that nothing changed.
    Unchanged,
    /// No evidence either way.
    Unknown,
}

/// Limits.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Identical actions with proof of no change that may already have run: the next is stopped.
    pub same_unchanged: usize,
    /// Identical actions with no evidence either way that may already have run.
    pub same_unknown: usize,
    /// A run of actions of any kind that all changed nothing.
    pub run_unchanged: usize,
    /// Older entries are forgotten after this many milliseconds.
    pub window_ms: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            same_unchanged: 2,
            same_unknown: 4,
            run_unchanged: 4,
            window_ms: 90_000,
        }
    }
}

#[derive(Debug, Clone)]
struct Entry {
    key: String,
    said: String,
    at: u64,
    effect: Effect,
}

/// What to do with the next action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Run it.
    Go,
    /// Do not run it: this is where it is stuck.
    Stuck(String),
}

/// The recent actions of the agent.
#[derive(Debug, Default)]
pub struct LoopGuard {
    limits: Limits,
    recent: VecDeque<Entry>,
}

fn is_stall(tool: &str) -> bool {
    tool.contains("_list")
        || tool.contains("_get")
        || tool.contains("wait")
        || matches!(
            tool,
            "ui_tree" | "screen_capture" | "perception_poll" | "attention_read" | "ui_move"
        )
}

fn grid(v: f64) -> i64 {
    (v / 12.0).round() as i64
}

/// The identity of an action: the tool and its target. `None` for a stall. A ref is named by the
/// element's role and label (refs are renumbered on every read), a point by a coarse grid cell.
pub fn key_of(call: &ToolCall, els: &[Element]) -> Option<(String, String)> {
    if is_stall(&call.name) {
        return None;
    }
    let a = &call.arguments;
    let s = |k: &str| a.get(k).and_then(Value::as_str);
    let n = |k: &str| a.get(k).and_then(Value::as_f64);
    let target = if let Some(r) = s("ref") {
        match els.iter().find(|e| e.r#ref == r) {
            Some(e) => format!("{} \"{}\"", e.role, e.lead()),
            None => format!("ref {r}"),
        }
    } else if let (Some(x), Some(y)) = (n("x"), n("y")) {
        format!("point {},{}", grid(x), grid(y))
    } else {
        String::new()
    };
    let extra = [
        s("text").map(|t| format!("text {t}")),
        s("chord").map(|c| format!("key {c}")),
        s("app").map(|c| format!("app {c}")),
        s("url").map(|c| format!("url {c}")),
        n("dy").map(|d| format!("dy {}", d.signum())),
        n("dx").map(|d| format!("dx {}", d.signum())),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ");
    let key = format!("{}|{}|{}", call.name, target, extra);
    let said = match (target.is_empty(), s("chord"), s("text")) {
        (false, _, _) => format!("{} on {}", call.name.replace('_', " "), target),
        (true, Some(c), _) => format!("pressing {c}"),
        (true, _, Some(_)) => "typing the same text".to_string(),
        _ => call.name.replace('_', " "),
    };
    Some((key, said))
}

/// What the executor's answer says about the screen.
pub fn effect_of(tool: &str, outcome: &ToolOutcome) -> Effect {
    if !outcome.ok {
        // A refused pointer or key action did nothing; any other failure says nothing of the screen.
        return if tool.starts_with("ui_") {
            Effect::Unchanged
        } else {
            Effect::Unknown
        };
    }
    let b = |k: &str| outcome.data.get(k).and_then(Value::as_bool);
    if b("click_took_effect") == Some(false)
        || b("value_changed") == Some(false)
        || b("scroll_moved") == Some(false)
        || b("scroll_at_edge") == Some(true)
    {
        return Effect::Unchanged;
    }
    if b("click_took_effect") == Some(true)
        || b("value_changed") == Some(true)
        || b("scroll_moved") == Some(true)
    {
        return Effect::Changed;
    }
    Effect::Unknown
}

impl LoopGuard {
    /// A guard with these limits.
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            recent: VecDeque::new(),
        }
    }

    fn forget(&mut self, now: u64) {
        while self
            .recent
            .front()
            .is_some_and(|e| now.saturating_sub(e.at) > self.limits.window_ms)
        {
            self.recent.pop_front();
        }
    }

    /// Whether the action may run. `place` says where the user is ("Safari, Login"), for the
    /// sentence.
    pub fn check(&mut self, call: &ToolCall, els: &[Element], place: &str, now: u64) -> Verdict {
        self.forget(now);
        let Some((key, said)) = key_of(call, els) else {
            return Verdict::Go;
        };
        let (mut unchanged, mut unknown) = (0, 0);
        for e in self.recent.iter().rev() {
            if e.key != key || e.effect == Effect::Changed {
                break;
            }
            if e.effect == Effect::Unchanged {
                unchanged += 1;
            } else {
                unknown += 1;
            }
        }
        let run = self
            .recent
            .iter()
            .rev()
            .take_while(|e| e.effect == Effect::Unchanged)
            .count();
        let where_ = if place.trim().is_empty() {
            String::new()
        } else {
            format!(" I am in {place}.")
        };
        if unchanged >= self.limits.same_unchanged {
            return Verdict::Stuck(format!(
                "I did {said} {} times and nothing changed, so I stopped.{where_} What should I try instead?",
                unchanged
            ));
        }
        // Without proof, only clicks count: scrolling, arrow keys and typing repeat on purpose.
        if call.name == "ui_click" && unchanged + unknown >= self.limits.same_unknown {
            return Verdict::Stuck(format!(
                "I already did {said} {} times in a row. Should I keep going?{where_}",
                unchanged + unknown
            ));
        }
        if run >= self.limits.run_unchanged {
            let last = self
                .recent
                .back()
                .map(|e| e.said.clone())
                .unwrap_or_default();
            return Verdict::Stuck(format!(
                "The last {run} actions changed nothing (the latest was {last}), so I stopped.{where_} What should I try instead?"
            ));
        }
        Verdict::Go
    }

    /// Record what an action that ran did.
    pub fn record(&mut self, call: &ToolCall, els: &[Element], effect: Effect, now: u64) {
        let Some((key, said)) = key_of(call, els) else {
            return;
        };
        // A scroll the executor could not judge is taken as moving: "scroll all the way down" is
        // many identical scrolls.
        let effect = if call.name == "ui_scroll" && effect == Effect::Unknown {
            Effect::Changed
        } else {
            effect
        };
        self.forget(now);
        self.recent.push_back(Entry {
            key,
            said,
            at: now,
            effect,
        });
        while self.recent.len() > 16 {
            self.recent.pop_front();
        }
    }

    /// The user said something new that is not a repeat: older failures no longer count.
    pub fn clear(&mut self) {
        self.recent.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_core_types::ErrorCode;
    use serde_json::json;

    fn click(r: &str) -> ToolCall {
        ToolCall::new("ui_click", json!({ "ref": r }))
    }

    #[test]
    fn the_third_identical_click_with_no_change_is_stopped() {
        let mut g = LoopGuard::default();
        let c = click("e4");
        for t in 0..2 {
            assert_eq!(g.check(&c, &[], "Safari", t * 1000), Verdict::Go);
            g.record(&c, &[], Effect::Unchanged, t * 1000);
        }
        match g.check(&c, &[], "Safari, Login", 3000) {
            Verdict::Stuck(m) => {
                assert!(m.contains("nothing changed"), "{m}");
                assert!(m.contains("Safari, Login"), "{m}");
            }
            v => panic!("{v:?}"),
        }
    }

    #[test]
    fn a_change_resets_the_count_and_reads_are_never_counted() {
        let mut g = LoopGuard::default();
        let c = click("e4");
        g.record(&c, &[], Effect::Unchanged, 0);
        g.record(&c, &[], Effect::Changed, 100);
        g.record(&c, &[], Effect::Unchanged, 200);
        assert_eq!(g.check(&c, &[], "", 300), Verdict::Go);
        let tree = ToolCall::new("ui_tree", json!({}));
        for t in 0..10 {
            assert_eq!(g.check(&tree, &[], "", 400 + t), Verdict::Go);
            g.record(&tree, &[], Effect::Unchanged, 400 + t);
        }
        assert_eq!(g.check(&c, &[], "", 500), Verdict::Go);
    }

    #[test]
    fn a_run_of_different_actions_that_changed_nothing_stops() {
        let mut g = LoopGuard::default();
        for (i, r) in ["e1", "e2", "e3", "e4"].iter().enumerate() {
            let c = click(r);
            assert_eq!(g.check(&c, &[], "", i as u64), Verdict::Go);
            g.record(&c, &[], Effect::Unchanged, i as u64);
        }
        assert!(
            matches!(g.check(&click("e5"), &[], "", 9), Verdict::Stuck(m) if m.contains("last 4"))
        );
    }

    #[test]
    fn unknown_effect_gets_more_rope_then_asks() {
        let mut g = LoopGuard::default();
        let c = click("e9");
        for t in 0..4 {
            assert_eq!(g.check(&c, &[], "", t), Verdict::Go);
            g.record(&c, &[], Effect::Unknown, t);
        }
        assert!(
            matches!(g.check(&c, &[], "", 5), Verdict::Stuck(m) if m.contains("Should I keep going"))
        );
    }

    #[test]
    fn scrolls_and_keys_repeat_on_purpose_unless_the_executor_says_nothing_moved() {
        let mut g = LoopGuard::default();
        let s = ToolCall::new("ui_scroll", json!({"dy": 400}));
        let k = ToolCall::new("ui_key", json!({"chord": "down"}));
        for t in 0..8 {
            assert_eq!(g.check(&s, &[], "", t), Verdict::Go);
            g.record(&s, &[], Effect::Unknown, t);
            assert_eq!(g.check(&k, &[], "", t), Verdict::Go);
            g.record(&k, &[], Effect::Unknown, t);
        }
        g.record(&s, &[], Effect::Unchanged, 20);
        g.record(&s, &[], Effect::Unchanged, 21);
        assert!(matches!(g.check(&s, &[], "", 22), Verdict::Stuck(_)));
    }

    #[test]
    fn old_entries_are_forgotten() {
        let mut g = LoopGuard::default();
        let c = click("e4");
        g.record(&c, &[], Effect::Unchanged, 0);
        g.record(&c, &[], Effect::Unchanged, 10);
        assert_eq!(g.check(&c, &[], "", 200_000), Verdict::Go);
    }

    #[test]
    fn a_ref_is_named_by_its_label_so_renumbering_does_not_hide_a_loop() {
        let a = nf_screen::parse_tree("e4 Button \"Next\" @0,0,10,10");
        let b = nf_screen::parse_tree("e9 Button \"Next\" @0,0,10,10");
        assert_eq!(key_of(&click("e4"), &a), key_of(&click("e9"), &b));
        assert_ne!(key_of(&click("e4"), &a), key_of(&click("e9"), &[]));
    }

    #[test]
    fn the_executor_evidence_is_read() {
        let mut o = ToolOutcome::success("Clicked.");
        assert_eq!(effect_of("ui_click", &o), Effect::Unknown);
        o.data.insert("click_took_effect".into(), json!(false));
        assert_eq!(effect_of("ui_click", &o), Effect::Unchanged);
        o.data.insert("click_took_effect".into(), json!(true));
        assert_eq!(effect_of("ui_click", &o), Effect::Changed);
        let mut s = ToolOutcome::success("Scrolled.");
        s.data.insert("scroll_at_edge".into(), json!(true));
        assert_eq!(effect_of("ui_scroll", &s), Effect::Unchanged);
        assert_eq!(
            effect_of("ui_click", &ToolOutcome::failure(ErrorCode::Failed, "no")),
            Effect::Unchanged
        );
        assert_eq!(
            effect_of("app_open", &ToolOutcome::failure(ErrorCode::NotFound, "no")),
            Effect::Unknown
        );
    }
}
