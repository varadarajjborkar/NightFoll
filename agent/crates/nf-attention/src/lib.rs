//! What the user is attending to.
//!
//! Pure logic, no I/O. The executor's `attention_read` reports the frontmost app, the visible
//! windows front to back with their visible share, and the accessibility elements of the top
//! windows; [`Attention`] ranks them (the host terminal last), resolves unnamed referents ("it",
//! "the browser", "the video"), matches a spoken name against the visible labels with the shared
//! fuzzy matcher, and decides short-video and social actions. Design: `docs/design/attention.md`.

mod ask;
mod decide;
mod label;
mod model;
mod social;
mod video;

pub use ask::{parse_ask, parse_referent, Ask, Referent, Verb};
pub use decide::{looks_like_label, plan_open, Fast, OpenPlan};
pub use label::{label_score, name_words, pick_hits, score, Hit};
pub use model::{
    same_app_name, visible_fractions, within, AppState, Attention, Inputs, Rect, Snapshot,
    WindowView,
};
pub use social::{
    comments_open, like_in_view, parse_social, plan_social, save_in_view, verified, Social,
    SocialPlan, SocialStep, Verify,
};
pub use video::{feed_of, is_video_window, parse_step, step_calls, Feed, Step};
