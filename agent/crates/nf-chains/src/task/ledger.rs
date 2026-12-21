//! The task ledger: one object for a running multi-step request.
//!
//! It holds the goal in the user's words, the ordered steps with their status and evidence, the
//! values collected so far (a read step puts one in, a later step uses it) and the step budget.
//! The planner sees a compact `task:` block of it ([`Ledger::block`]); the user hears one short
//! line at the end and gets a log block per step ([`Ledger::log_block`]).

use super::bind::Binding;
use super::steps::{classify, Kind};

/// Most steps a task may hold; a longer request goes to the planner whole.
pub const MAX_STEPS: usize = 8;

/// Where a step stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Not started.
    Pending,
    /// The step in hand.
    Running,
    /// Done, and the screen shows it.
    Done,
    /// Done as far as the tool said, but nothing on screen could prove it.
    Unchecked,
    /// Did not work.
    Failed,
    /// Never started because an earlier step stopped the task.
    Skipped,
}

impl Status {
    /// Word for logs.
    pub fn word(self) -> &'static str {
        match self {
            Status::Pending => "pending",
            Status::Running => "running",
            Status::Done => "done",
            Status::Unchecked => "unchecked",
            Status::Failed => "failed",
            Status::Skipped => "skipped",
        }
    }
}

/// One step of a task.
#[derive(Debug, Clone)]
pub struct Step {
    /// What the user said for it (after any correction).
    pub text: String,
    /// What kind of step it is.
    pub kind: Kind,
    /// Where it stands.
    pub status: Status,
    /// Short phrase for what was done ("opened TextEdit"), set when it ends.
    pub did: String,
    /// What was checked ("front app is TextEdit").
    pub check: String,
    /// The evidence read from the screen, one line.
    pub evidence: String,
    /// Why it failed, for a failed step.
    pub reason: String,
    /// How many attempts it took (2 means one replan).
    pub attempts: u8,
    /// Why the first attempt failed, when a replan was needed.
    pub retried: String,
}

/// Where a collected value came from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Source {
    /// The app in front.
    pub app: String,
    /// The window title.
    pub window: String,
    /// The page address, when there is one.
    pub url: String,
}

/// A value a read step collected.
#[derive(Debug, Clone, PartialEq)]
pub struct Value {
    /// What it is ("pricing", "address").
    pub name: String,
    /// The text.
    pub text: String,
    /// Where it was read.
    pub source: Source,
}

/// The ledger of one task.
#[derive(Debug, Clone)]
pub struct Ledger {
    /// The request in the user's words.
    pub goal: String,
    /// The steps in order.
    pub steps: Vec<Step>,
    /// Values collected so far.
    pub values: Vec<Value>,
    /// Most steps allowed.
    pub budget: usize,
    /// The site or app the last open step left: searches and selections belong to it.
    pub bound: Option<Binding>,
}

fn clip(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n {
        s
    } else {
        let mut t: String = s.chars().take(n).collect();
        t.push_str("...");
        t
    }
}

impl Ledger {
    /// A ledger for `goal` with these step texts.
    pub fn new(goal: &str, texts: &[String]) -> Ledger {
        let steps = texts
            .iter()
            .map(|t| Step {
                text: t.trim().to_string(),
                kind: classify(t),
                status: Status::Pending,
                did: String::new(),
                check: String::new(),
                evidence: String::new(),
                reason: String::new(),
                attempts: 0,
                retried: String::new(),
            })
            .collect();
        Ledger {
            goal: goal.trim().to_string(),
            steps,
            values: Vec::new(),
            budget: MAX_STEPS,
            bound: None,
        }
    }

    /// Index of the first step that is not finished.
    pub fn current(&self) -> Option<usize> {
        self.steps
            .iter()
            .position(|s| matches!(s.status, Status::Pending | Status::Running))
    }

    /// Mark step `i` as the one in hand.
    pub fn start(&mut self, i: usize) {
        if let Some(s) = self.steps.get_mut(i) {
            s.status = Status::Running;
        }
    }

    /// Step `i` is done. `checked` is false when only the tool's report backs it.
    pub fn finish(&mut self, i: usize, did: &str, check: &str, evidence: &str, checked: bool) {
        if let Some(s) = self.steps.get_mut(i) {
            s.status = if checked {
                Status::Done
            } else {
                Status::Unchecked
            };
            s.did = did.to_string();
            s.check = check.to_string();
            s.evidence = evidence.to_string();
        }
    }

    /// Step `i` failed, and every later step is skipped.
    pub fn fail(&mut self, i: usize, reason: &str) {
        if let Some(s) = self.steps.get_mut(i) {
            s.status = Status::Failed;
            s.reason = reason.to_string();
        }
        for s in self.steps.iter_mut().skip(i + 1) {
            if s.status == Status::Pending {
                s.status = Status::Skipped;
            }
        }
    }

    /// Keep a value for later steps. A value of the same name is replaced.
    pub fn keep(&mut self, v: Value) {
        self.values.retain(|x| x.name != v.name);
        self.values.push(v);
    }

    /// The value a step should use: the newest one when the step does not name it.
    pub fn value_for(&self, want: &str) -> Option<&Value> {
        let w = want.to_lowercase();
        self.values
            .iter()
            .rev()
            .find(|v| {
                !w.is_empty()
                    && (v.name.to_lowercase().contains(&w) || w.contains(&v.name.to_lowercase()))
            })
            .or_else(|| self.values.last())
    }

    /// Replace the text of step `i` (a correction) and retype it. A finished step is not touched.
    pub fn amend(&mut self, i: usize, text: &str) -> bool {
        match self.steps.get_mut(i) {
            Some(s) if matches!(s.status, Status::Pending | Status::Running) => {
                s.text = text.trim().to_string();
                s.kind = classify(&s.text);
                true
            }
            _ => false,
        }
    }

    /// Steps that finished (done or unchecked).
    pub fn finished(&self) -> usize {
        self.steps
            .iter()
            .filter(|s| matches!(s.status, Status::Done | Status::Unchecked))
            .count()
    }

    /// Whether every step is finished.
    pub fn complete(&self) -> bool {
        !self.steps.is_empty() && self.finished() == self.steps.len()
    }

    /// The compact `task:` block for the planner: the goal, the done steps with one line of
    /// evidence each, the step in hand and the next one. Nothing else.
    pub fn block(&self) -> String {
        let n = self.steps.len();
        let cur = self.current();
        let mut out = String::new();
        out.push_str(&format!(
            "task: \"{}\" ({} steps)\n",
            clip(&self.goal, 140),
            n
        ));
        for (i, s) in self.steps.iter().enumerate() {
            if matches!(s.status, Status::Done | Status::Unchecked) {
                let tag = if s.status == Status::Unchecked {
                    " (not checked)"
                } else {
                    ""
                };
                out.push_str(&format!(
                    "done {}: {} -> {}{tag}\n",
                    i + 1,
                    clip(&s.did, 50),
                    clip(&s.evidence, 70)
                ));
            }
        }
        if let Some(i) = cur {
            out.push_str(&format!(
                "now {} of {}: {}\n",
                i + 1,
                n,
                clip(&self.steps[i].text, 120)
            ));
            if let Some(next) = self.steps.get(i + 1) {
                out.push_str(&format!("next: {}\n", clip(&next.text, 80)));
            }
        }
        if let Some(b) = &self.bound {
            out.push_str(&format!(
                "where: {} is open; searches and picks happen there unless the step names another place\n",
                b.label()
            ));
        }
        if let Some(v) = self.values.last() {
            out.push_str(&format!(
                "have: {} = \"{}\" (from {})\n",
                v.name,
                clip(&v.text, 80),
                if v.source.window.is_empty() {
                    v.source.app.clone()
                } else {
                    format!("{} \"{}\"", v.source.app, clip(&v.source.window, 40))
                }
            ));
        }
        out.trim_end().to_string()
    }

    /// What was done so far, as a phrase list: "opened TextEdit, typed the text".
    pub fn done_so_far(&self) -> String {
        self.steps
            .iter()
            .filter(|s| matches!(s.status, Status::Done | Status::Unchecked))
            .map(|s| s.did.clone())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The line to say when the task stopped at step `i`: where, why, and what was done.
    pub fn stop_line(&self, i: usize, reason: &str) -> String {
        let n = self.steps.len();
        let what = clip(self.steps.get(i).map_or("", |s| s.text.as_str()), 60);
        let reason = reason.trim().trim_end_matches('.');
        let done = self.done_so_far();
        if done.is_empty() {
            format!(
                "Stopped at step {} of {n} ({what}): {reason}. Nothing was done before it.",
                i + 1
            )
        } else {
            format!(
                "Stopped at step {} of {n} ({what}): {reason}. Done so far: {done}.",
                i + 1
            )
        }
    }

    /// One short spoken line for a task that went through.
    pub fn done_line(&self) -> String {
        let n = self.steps.len();
        let un = self
            .steps
            .iter()
            .filter(|s| s.status == Status::Unchecked)
            .count();
        let mut s = format!("Done, all {n} steps");
        if un > 0 {
            s.push_str(&format!(", but I could not check {un} of them on screen"));
        }
        s.push('.');
        if let Some(v) = self.values.last() {
            s.push_str(&format!(" I read the {} from {}.", v.name, v.source.app));
        }
        s
    }

    /// The log block: one line per step with its action, check and evidence.
    pub fn log_block(&self) -> String {
        let mut out = format!("task \"{}\"\n", clip(&self.goal, 160));
        for (i, s) in self.steps.iter().enumerate() {
            let tail = match s.status {
                Status::Failed => format!("reason: {}", s.reason),
                Status::Skipped => "not started".to_string(),
                Status::Pending | Status::Running => "not finished".to_string(),
                _ => format!("evidence: {}", s.evidence),
            };
            let check = if s.check.is_empty() {
                "none".to_string()
            } else {
                s.check.clone()
            };
            let retry = if s.retried.is_empty() {
                String::new()
            } else {
                format!(" | replanned after: {}", s.retried)
            };
            out.push_str(&format!(
                "  step {}/{} [{}] action: {} | check: {} | {}{}\n",
                i + 1,
                self.steps.len(),
                s.status.word(),
                if s.did.is_empty() { &s.text } else { &s.did },
                check,
                tail,
                retry
            ));
        }
        out.trim_end().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn led() -> Ledger {
        Ledger::new(
            "open TextEdit, type hello, save it",
            &[
                "open TextEdit".into(),
                "type hello".into(),
                "save it".into(),
            ],
        )
    }

    #[test]
    fn the_block_shows_done_steps_with_evidence_and_the_current_one() {
        let mut l = led();
        l.start(0);
        l.finish(
            0,
            "opened TextEdit",
            "front app",
            "TextEdit is in front",
            true,
        );
        l.start(1);
        let b = l.block();
        assert!(b.starts_with("task: \"open TextEdit, type hello, save it\" (3 steps)"));
        assert!(b.contains("done 1: opened TextEdit -> TextEdit is in front"));
        assert!(b.contains("now 2 of 3: type hello"));
        assert!(b.contains("next: save it"));
        assert!(b.lines().count() <= 6);
    }

    #[test]
    fn a_failed_step_skips_the_rest_and_the_stop_line_names_it() {
        let mut l = led();
        l.finish(0, "opened TextEdit", "front", "front", true);
        l.finish(1, "typed the text", "field", "field holds hello", true);
        l.fail(2, "the save dialog did not close");
        assert_eq!(l.steps[2].status, Status::Failed);
        let line = l.stop_line(2, "the save dialog did not close");
        assert_eq!(
            line,
            "Stopped at step 3 of 3 (save it): the save dialog did not close. Done so far: opened TextEdit, typed the text."
        );
        assert!(!l.complete());
    }

    #[test]
    fn an_unchecked_step_is_never_reported_as_done() {
        let mut l = led();
        l.finish(0, "opened TextEdit", "none", "the tool said ok", false);
        assert_eq!(l.steps[0].status, Status::Unchecked);
        assert!(l.block().contains("(not checked)"));
        assert!(l.log_block().contains("[unchecked]"));
        let mut l2 = led();
        for i in 0..3 {
            l2.finish(i, "x", "c", "e", i != 1);
        }
        assert!(l2.done_line().contains("could not check 1"));
    }

    #[test]
    fn a_collected_value_is_kept_and_found_again() {
        let mut l = led();
        l.keep(Value {
            name: "pricing".into(),
            text: "Model A $1 per million".into(),
            source: Source {
                app: "Chrome".into(),
                window: "Pricing".into(),
                url: "https://x.example/pricing".into(),
            },
        });
        assert_eq!(l.value_for("price").unwrap().name, "pricing");
        assert_eq!(l.value_for("").unwrap().name, "pricing");
        assert!(l.block().contains("have: pricing"));
    }

    #[test]
    fn amend_changes_only_a_step_that_has_not_finished() {
        let mut l = led();
        l.finish(0, "a", "b", "c", true);
        assert!(!l.amend(0, "open Notes"));
        assert!(l.amend(1, "type goodbye"));
        assert_eq!(l.steps[1].text, "type goodbye");
    }
}
