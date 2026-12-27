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
mod cards;
pub mod cascade;
mod choice;
mod comments;
/// What a person points at by kind, name and rough place.
pub mod counted;
mod drag;
mod dupes;
mod echo;
mod events;
/// A form filled in from what stands elsewhere on the page.
pub mod form;
/// The colour of an element, read from the pixels.
pub mod hue;
/// The page after this one, and the neighbour of a thing.
pub mod keypad;
mod like;
mod media;
mod namematch;
mod names;
mod page;
mod panes;
mod phone_nav;
mod phone_tap;
mod region;
mod render;
mod request;
mod route;
mod rowact;
mod scope;
mod search_ask;
pub mod seen;
mod seenline;
mod settle;
mod skills;
pub mod spatial;
mod state;
mod text;
mod tree;
pub mod turn;

pub use afford::{
    classify, controls_line, Affordance, Analysis, Classified, MenuAction, ALL as ALL_AFFORDANCES,
};
pub use aim::{
    centre, check_grounded, describe, describe_area, element_at, is_vague, label_fit,
    names_only_a_kind, off_capture, vet_point, Check, Vet,
};
pub use bubble::{
    bubbles_of, match_message, parse_bubble, parse_message_query, Author, Bubble, MessageQuery,
    MsgPick, Parsed, Which,
};
pub use cards::{count_on, in_reading_order, made_by, titles_by};
pub use choice::{
    parse_choice, pick_row, question as choice_question, rows_of, ChoiceRequest, Row, RowPick,
    Which as ChoiceWhich,
};
pub use comments::{
    find_comment_button, parse_comments, read_comments, sheet_open, spoken as spoken_comments,
    unsafe_spot, Comment, CommentsAction, DEFAULT_N as DEFAULT_COMMENTS,
};
pub use drag::{parse_drag, DragIntent, End};
pub use dupes::{
    choices_of, is_risky, listing, places as choice_places, plain_ones,
    question as ambiguity_question, risky_duplicates, same_name, short_question, Choice,
    DELETE_VERBS, REACH_VERBS, SEND_VERBS,
};
pub use echo::{is_echo, mask_echo, MARK as ECHO_MARK};
pub use events::{ChangeEvent, Kind, Poll, PollState};
pub use like::{find_like, like_label_state, parse_like, LikeIntent, LikeState};
pub use media::{find_fullscreen, text_input_focused};
pub use namematch::{
    decide as decide_name, rank as rank_names, resolve as resolve_name,
    resolve_in as resolve_in_context, score as name_score, strip_decoration, without_badges,
    Candidate as NameCandidate, Context as NameContext, Decision as NameDecision, Kind as NameKind,
    Ranked as NameRanked, Resolution as NameResolution,
};
pub use page::{
    content_elements, content_kind, first_headline, headline_links, headlines_in_view,
    is_address_field, names_the_bars, page_elements, page_first, page_search_box,
};
pub use panes::{named_pane, panes_of, pick_pane, side_point, Place as PanePlace};
pub use phone_nav::{bottom_bar, bottom_tab, parse_bottom_item, pick_bottom, BottomItem, NavPick};
pub use phone_tap::{in_system_bar, match_phone, parse_phone_tap, tappable, PhoneTap};
pub use region::{region, region_scroll, RegionScroll};
pub use render::{est_tokens, render_block, BlockOpts, Rendered};
pub use request::{is_verbatim_span, plan_request, Decision, Plan, WordTime, PAUSE_MS};
pub use route::{
    content_mismatch, has_verb, is_screen_request, looks_like_list, match_placed, match_target,
    open_on_screen, parse_target, Pick, Quantifier, Target,
};
pub use rowact::row_button;
pub use scope::{
    by_place, by_place_among, cut_reasons, lead_request, named_option, place_of,
    scope as scope_request, strip_place, trim_label, Place, Scope as ScopeKind, Scoped,
};
pub use search_ask::{
    real_search_address, search_ask, site_name, site_search_url, spoken_address,
    without_hesitation, SearchAsk,
};
pub use seenline::{line_saying, name_in, SeenLine};
pub use settle::{SettleCfg, SettleResult, Settler, Step};
pub use skills::{ActResult, Do, Draft, Next, Runner, Scene, Scope, SendHow, Skill, Who};
pub use state::{ScreenState, Surface};
pub use tree::{parse_tree, without_marks, Element};
