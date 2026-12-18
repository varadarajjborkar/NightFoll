//! Fast path: deterministic matching of unambiguous, frequent commands.
//!
//! The fast path exists to skip the planner LLM for requests whose meaning is
//! fixed ("turn the volume down 20 percent", "mute", "open Safari", "dark mode
//! off"). Its contract is strict: **exact or defer**. A transcript either
//! matches exactly one rule in full (anchored patterns, no fuzzy scoring) and
//! yields the tool calls, or the result is [`Decision::Defer`] and the planner
//! handles it. It never guesses:
//!
//! * pronouns ("turn it up"), vague amounts ("a lot") and unknown words defer;
//! * numbers outside the tool's schema range defer;
//! * two rules matching with different results defer ([`DeferReason::Ambiguous`]);
//! * app names containing concept words ("open dark mode") defer;
//! * compound commands ("open Safari and mute") match only when every part
//!   matches on its own.
//!
//! Matching works on a normalised view of the text ([`normalize`]): filler
//! ("please", "can you", "hey nightfoll") is stripped, punctuation removed,
//! number words become digits ("twenty five" becomes 25) and "%" becomes
//! "percent".

mod engine;
mod norm;
mod panes;
mod rules;

pub use engine::{Decision, DeferReason, FastContext, FastMatch, FastPath};
pub use norm::{normalize, numberize, split_compound};
