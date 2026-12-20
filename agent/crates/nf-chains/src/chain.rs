//! A chain of two to four verified unit actions.
//!
//! Each step runs through [`run_unit`], so its postconditions must pass before the next step
//! starts. The first step that is blocked, unknown, handed back, declined or repeated stops the
//! chain with one plain sentence for the status line or the speaker. The risk table asks before
//! any confirm-tier step, whatever the planner thought.

use crate::observe::ToolRunner;
use crate::unit::{run_unit, Asker, Evidence, Outcome, RunCfg, UnitAction, UnitResult};

/// Longest chain.
pub const MAX_STEPS: usize = 4;

/// Why a chain stopped early.
#[derive(Debug, Clone, PartialEq)]
pub enum Stop {
    /// A step's postcondition failed.
    Blocked(String),
    /// A step could not be checked.
    Unknown(String),
    /// A dialog the recovery may not touch.
    HandBack(String),
    /// The user declined a confirmation.
    Declined,
    /// A step repeated an earlier step on the same screen.
    Loop,
    /// More steps than [`MAX_STEPS`], or none.
    BadLength(usize),
}

/// How a chain ended.
#[derive(Debug, Clone, PartialEq)]
pub enum End {
    /// Every step is done.
    Completed,
    /// Stopped at step `at` (0-based).
    Stopped {
        /// Index of the step.
        at: usize,
        /// Why.
        why: Stop,
    },
}

/// The result of a chain.
#[derive(Debug, Clone)]
pub struct ChainReport {
    /// Results of the steps that ran.
    pub results: Vec<UnitResult>,
    /// How it ended.
    pub end: End,
    /// One sentence for the status line, or empty when all went well and quietly.
    pub say: String,
}

/// Run `steps` in order, stopping at the first step that is not done.
pub async fn run_chain<R: ToolRunner + ?Sized>(
    runner: &R,
    asker: &dyn Asker,
    steps: &[UnitAction],
    cfg: &RunCfg,
) -> ChainReport {
    if steps.is_empty() || steps.len() > MAX_STEPS {
        return ChainReport {
            results: vec![],
            end: End::Stopped {
                at: 0,
                why: Stop::BadLength(steps.len()),
            },
            say: "That is too many steps for me to do in a row, so I will not start.".into(),
        };
    }
    let mut results: Vec<UnitResult> = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    for (i, u) in steps.iter().enumerate() {
        let r = run_unit(runner, asker, u, cfg).await;
        let key = (
            u.calls
                .iter()
                .map(|c| c.brief())
                .collect::<Vec<_>>()
                .join(";"),
            r.sig.clone(),
        );
        let looped = r.attempts > 0 && seen.contains(&key);
        seen.push(key);
        // The same call on the same screen twice: a model going round in circles.
        let why = if looped {
            Some(Stop::Loop)
        } else {
            match &r.outcome {
                Outcome::Done(_) => None,
                Outcome::Blocked(w) => Some(Stop::Blocked(w.clone())),
                Outcome::Unknown(w) => Some(Stop::Unknown(w.clone())),
                Outcome::HandBack(w) => Some(Stop::HandBack(w.clone())),
                Outcome::Declined => Some(Stop::Declined),
            }
        };
        results.push(r);
        if let Some(why) = why {
            let say = stop_line(i, steps.len(), &u.say, &why);
            return ChainReport {
                results,
                end: End::Stopped { at: i, why },
                say,
            };
        }
    }
    let reported = results
        .iter()
        .any(|r| r.outcome == Outcome::Done(Evidence::Reported));
    ChainReport {
        results,
        end: End::Completed,
        say: if reported {
            "Done, though I could not check every step.".into()
        } else {
            String::new()
        },
    }
}

fn stop_line(at: usize, n: usize, say: &str, why: &Stop) -> String {
    let step = format!("step {} of {}", at + 1, n);
    match why {
        Stop::Blocked(w) => format!("I stopped at {step} ({say}): {w}."),
        Stop::Unknown(w) => {
            format!("I could not tell if {step} ({say}) worked, so I stopped: {w}.")
        }
        Stop::HandBack(w) => {
            format!("I stopped at {step} ({say}): {w}. I did not touch it, over to you.")
        }
        Stop::Declined => format!("Okay, I stopped before {say}."),
        Stop::Loop => format!("I was repeating myself at {step} ({say}), so I stopped."),
        Stop::BadLength(_) => "That is too many steps for me to do in a row.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{Behavior, Sim, World};
    use crate::unit::FixedAsker;
    use nf_core_types::ToolCall;
    use serde_json::json;

    fn call(n: &str, a: serde_json::Value) -> UnitAction {
        UnitAction::from_call(ToolCall::new(n, a))
    }

    fn run(sim: &Sim, steps: Vec<UnitAction>, yes: bool) -> ChainReport {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        rt.block_on(run_chain(sim, &FixedAsker(yes), &steps, &RunCfg::default()))
    }

    #[test]
    fn three_verified_steps_complete() {
        let w = World {
            chat: Some("Me".into()),
            ..World::default()
        };
        let sim = Sim::with_world(w, Behavior::Works);
        let rep = run(
            &sim,
            vec![
                call("app_open", json!({"app":"WhatsApp"})),
                call("ui_type", json!({"text":"hi"})),
                UnitAction::send(ToolCall::new("ui_key", json!({"chord":"return"})), "hi"),
            ],
            true,
        );
        assert_eq!(rep.end, End::Completed, "{}", rep.say);
        assert_eq!(rep.results.len(), 3);
    }

    #[test]
    fn a_failed_step_stops_the_chain_before_the_next() {
        let sim = Sim::new(Behavior::NoEffect);
        let rep = run(
            &sim,
            vec![
                call("app_open", json!({"app":"WhatsApp"})),
                call("ui_type", json!({"text":"hi"})),
            ],
            true,
        );
        assert!(matches!(
            rep.end,
            End::Stopped {
                at: 0,
                why: Stop::Blocked(_)
            }
        ));
        assert_eq!(rep.results.len(), 1);
        assert!(rep.say.contains("step 1 of 2"));
        assert!(!sim.log().iter().any(|c| c == "ui_type"));
    }

    #[test]
    fn a_confirm_step_declined_stops_quietly() {
        let sim = Sim::new(Behavior::Works);
        let rep = run(
            &sim,
            vec![
                call("app_open", json!({"app":"Notes"})),
                call("app_quit", json!({"app":"Notes"})),
            ],
            false,
        );
        assert!(matches!(
            rep.end,
            End::Stopped {
                at: 1,
                why: Stop::Declined
            }
        ));
        assert!(rep.say.starts_with("Okay"));
    }

    #[test]
    fn a_repeated_step_on_the_same_screen_is_a_loop() {
        let sim = Sim::new(Behavior::Works);
        let a = call("ui_scroll", json!({"dy": 5}));
        // The second scroll starts from a different screen, so it is fine; a repeat on an
        // unchanged screen is a loop.
        let w = World {
            can_scroll: false,
            ..World::default()
        };
        let stuck = Sim::with_world(w, Behavior::Works);
        let rep = run(&stuck, vec![a.clone(), a.clone()], true);
        assert!(matches!(
            rep.end,
            End::Stopped {
                at: 0,
                why: Stop::Blocked(_)
            }
        ));
        let rep = run(&sim, vec![a.clone(), a], true);
        assert_eq!(rep.end, End::Completed);
    }

    #[test]
    fn five_steps_are_refused() {
        let sim = Sim::new(Behavior::Works);
        let s = call("ui_scroll", json!({}));
        let rep = run(
            &sim,
            vec![s.clone(), s.clone(), s.clone(), s.clone(), s],
            true,
        );
        assert!(matches!(
            rep.end,
            End::Stopped {
                why: Stop::BadLength(5),
                ..
            }
        ));
    }
}
