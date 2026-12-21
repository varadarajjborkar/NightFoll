//! Screen perception for NightFoll.
//!
//! Pure logic, no I/O: parse the executor's change events, keep a live
//! [`ScreenState`], parse and rank the accessibility elements of the focused
//! window, render a token-budgeted `[screen]` block, match "click the Varad
//! profile" to an element ref, and plan the wait for the screen to settle.
//! Window titles and element labels pass through here as data; nothing in
//! this crate logs or stores them beyond the in-memory state.

mod afford;
mod aim;
mod bubble;
pub mod cascade;
mod comments;
mod drag;
mod dupes;
mod events;
mod like;
mod names;
mod phone_tap;
mod render;
mod request;
mod route;
mod settle;
mod skills;
mod state;
mod text;
mod tree;

pub use afford::{
    classify, controls_line, Affordance, Analysis, Classified, MenuAction, ALL as ALL_AFFORDANCES,
};
pub use aim::{
    centre, check_grounded, describe, describe_area, element_at, is_vague, label_fit, off_capture,
    vet_point, Check, Vet,
};
pub use bubble::{
    bubbles_of, match_message, parse_bubble, parse_message_query, Author, Bubble, MessageQuery,
    MsgPick, Parsed, Which,
};
pub use comments::{
    find_comment_button, parse_comments, read_comments, sheet_open, spoken as spoken_comments,
    unsafe_spot, Comment, CommentsAction, DEFAULT_N as DEFAULT_COMMENTS,
};
pub use drag::{parse_drag, DragIntent, End};
pub use dupes::{
    choices_of, is_risky, listing, question as ambiguity_question, risky_duplicates, same_name,
    Choice, DELETE_VERBS, REACH_VERBS, SEND_VERBS,
};
pub use events::{ChangeEvent, Kind, Poll, PollState};
pub use like::{find_like, like_label_state, parse_like, LikeIntent, LikeState};
pub use phone_tap::{in_system_bar, match_phone, parse_phone_tap, tappable, PhoneTap};
pub use render::{est_tokens, render_block, BlockOpts, Rendered};
pub use request::{is_verbatim_span, plan_request, Decision, Plan, WordTime, PAUSE_MS};
pub use route::{
    has_verb, is_screen_request, match_target, open_on_screen, parse_target, Pick, Quantifier,
    Target,
};
pub use settle::{SettleCfg, SettleResult, Settler, Step};
pub use skills::{ActResult, Do, Draft, Next, Runner, Scene, Scope, SendHow, Skill, Who};
pub use state::{ScreenState, Surface};
pub use tree::{parse_tree, Element};
