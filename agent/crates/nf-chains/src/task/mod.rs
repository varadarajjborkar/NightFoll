//! Multi-step tasks of three to eight steps that never get lost.
//!
//! - [`ledger`]: the goal, the steps with status and evidence, the values collected, the budget,
//!   and the compact `task:` block the planner sees.
//! - [`split`]: a spoken request into the steps of a task (up to eight).
//! - [`steps`]: what kind of step a piece of a request is (content, back reference, read, use of
//!   a value, send).
//! - [`bind`]: the site or app the step before opened, which a search or select step belongs to.
//! - [`contacts`]: the contact and the message in "send Pranit hi", by name or by sound.
//! - [`read`]: values read off the screen for a later step.
//! - [`run`]: the runner: fresh screen per step, exact checks, one replan, stop and report.
//! - [`during`]: what a new utterance means while a task runs (stop, correction, queue).
//! - [`world`]: a stateful mock machine (editor, browser, chat, social app) for tests and evals.
//! - [`scripted`]: a scripted planner stand-in over the world, for the evals.

pub mod bind;
pub mod contacts;
pub mod during;
pub mod ledger;
pub mod read;
pub mod run;
pub mod scripted;
pub mod split;
pub mod steps;
pub mod world;

pub use bind::Binding;
pub use ledger::{Ledger, Source, Status, Step, Value, MAX_STEPS};
pub use run::{run_task, End, StepCtx, StepDoer, StepDone, TaskCfg, TaskReport};
pub use steps::{classify, Kind};

#[cfg(test)]
mod tests;
