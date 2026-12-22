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

mod apps;
mod bookmarks;
mod engine;
mod guidata;
mod guirules;
mod inputrules;
mod instant;
mod layout;
mod macintent;
mod norm;
mod osrules;
mod panes;
mod phonerules;
mod psl;
mod resolve;
mod rules;
mod sites;
mod spoken;
mod webrules;

pub use apps::{scan_installed, AppHit, AppIndex, AppTier};
pub use bookmarks::{parse_bookmarks, scan_bookmarks, Bookmarks};
pub use engine::{Decision, DeferReason, FastContext, FastMatch, FastPath};
pub use macintent::{
    parse_close_target, parse_extent, parse_media_view, parse_open_site, parse_pane_scroll,
    parse_tab_request, CloseTarget, Extent, MediaView, OpenSite, PaneRole, PaneScroll, TabRef,
    TabRequest,
};
pub use norm::{normalize, numberize, split_compound};
pub use phonerules::{split_device, PhoneDecision, PhoneRules, PhoneStep};
pub use resolve::{Resolution, Resolver};
pub use sites::{known_domain, lookup as lookup_site, SiteHit, SiteTier};
pub use spoken::{parse as parse_spoken_url, SpokenUrl};
pub use webrules::{browser_of_app, browsers_named};
