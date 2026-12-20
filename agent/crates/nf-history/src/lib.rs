//! Long-horizon context for NightFoll: an on-device diary of what the user did, grouped into
//! episodes, and two small blocks for the planner prompt.
//!
//! - The diary is SQLite (events, episodes, entities, FTS5). It stores the app, the window title,
//!   the URL host and path, a file path and the user's request text. Never pixels or typed text.
//! - Episodes are cut by rules (idle gap, topic change by site or document); suspended ones form a
//!   stack so a task can be picked up hours later (the baton).
//! - The trail is the last few windows and requests. The baton card is one earlier task, offered
//!   only when the words of the request point backwards (or leave a slot open) and one candidate
//!   clears a threshold with a margin; a tie becomes a question; otherwise nothing is added.
//!
//! The crate is off unless `[history] enabled = true`. See `docs/design/context-engine.md`.

pub mod clean;
pub mod commands;
pub mod cue;
pub mod eval;
pub mod history;
pub mod render;
pub mod retrieve;
pub mod segment;
pub mod store;
pub mod types;

pub use commands::{parse_forget, Forget};
pub use cue::{detect as detect_cue, Cue, TimeWindow};
pub use history::History;
pub use retrieve::{Candidate, Decision, Features, Gate, Injection};
pub use store::{HistoryError, Result, Store};
pub use types::{Entity, Episode, EventRow, Kind, Obs, Status};
