//! Screen perception for NightFoll.
//!
//! Pure logic, no I/O: parse the executor's change events, keep a live
//! [`ScreenState`], parse and rank the accessibility elements of the focused
//! window, render a token-budgeted `[screen]` block, match "click the Varad
//! profile" to an element ref, and plan the wait for the screen to settle.
//! Window titles and element labels pass through here as data; nothing in
//! this crate logs or stores them beyond the in-memory state.

mod events;
mod render;
mod route;
mod settle;
mod state;
mod tree;

pub use events::{ChangeEvent, Kind, Poll, PollState};
pub use render::{est_tokens, render_block, BlockOpts, Rendered};
pub use route::{
    has_verb, is_screen_request, match_target, parse_target, Pick, Quantifier, Target,
};
pub use settle::{SettleCfg, SettleResult, Settler, Step};
pub use state::{ScreenState, Surface};
pub use tree::{parse_tree, Element};
