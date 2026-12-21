//! Verified unit actions and the chains built from them.
//!
//! Layers, in the order a request meets them:
//!
//! 0. [`cancel`]: "no wait, don't send" drops what was cancelled before anything is read.
//! 1. [`gate`]: verbs, requests, state questions and corrections read from one utterance.
//! 2. [`risk`]: the one table of which actions ask first.
//! 3. [`observe`] and [`post`]: typed facts read from the screen and the exact checks on them.
//! 4. [`unit`]: one action, run, checked, with allow-listed recovery and at most two retries.
//! 5. [`chain`]: two to four verified units in a row, stopping at the first that fails.
//! 6. [`search`]: open-ended requests as search, candidates, ranking and one question.
//! 7. [`task`]: three to eight steps with a ledger, verified steps, one replan, a final report.
//!
//! Nothing here touches the machine: tools run through [`observe::ToolRunner`].

pub mod cancel;
pub mod chain;
pub mod gate;
pub mod observe;
pub mod post;
pub mod risk;
pub mod search;
pub mod sim;
pub mod task;
pub mod unit;
