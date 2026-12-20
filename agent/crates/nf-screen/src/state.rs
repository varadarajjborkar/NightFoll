use crate::events::{ChangeEvent, Kind, Poll};
use std::collections::VecDeque;

/// A window, dialog or banner that appeared.
#[derive(Debug, Clone, PartialEq)]
pub struct Surface {
    /// Kind (window opened, dialog or banner).
    pub kind: Kind,
    /// App.
    pub app: String,
    /// Title or banner text.
    pub title: String,
    /// Executor clock when it appeared.
    pub t_ms: u64,
}

/// Words in a window title that mark a chooser the user must answer.
const CHOOSER: &[&str] = &[
    "who's using",
    "who is using",
    "choose a profile",
    "choose your profile",
    "select a profile",
    "pick a profile",
    "choose an account",
    "select an account",
    "choose a user",
    "sign in to continue",
    "choose your",
    "select your",
    "welcome to",
];

fn is_chooser(title: &str) -> bool {
    let t = title.to_lowercase();
    CHOOSER.iter().any(|w| t.contains(w))
}

/// How many surfaces are remembered.
const KEEP: usize = 16;

/// The live picture of the screen, kept from the change events.
#[derive(Debug, Clone, Default)]
pub struct ScreenState {
    front_app: Option<String>,
    window_title: Option<String>,
    cursor: u64,
    clock_ms: u64,
    surfaces: VecDeque<Surface>,
    marked_at: u64,
    last_visual: Option<(u64, f64)>,
    masked_cells: u32,
}

impl ScreenState {
    /// Empty state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sequence number to pass as `since` in the next poll.
    pub fn cursor(&self) -> u64 {
        self.cursor
    }

    /// Front app, if known.
    pub fn front_app(&self) -> Option<&str> {
        self.front_app.as_deref()
    }

    /// Focused window title, if known.
    pub fn window_title(&self) -> Option<&str> {
        self.window_title.as_deref()
    }

    /// Cells the executor ignores as continuously changing.
    pub fn masked_cells(&self) -> u32 {
        self.masked_cells
    }

    /// Settled significance and executor time of the last large visual change.
    pub fn last_visual(&self) -> Option<(u64, f64)> {
        self.last_visual
    }

    /// Fold one poll in. Returns the events that were new. A poll whose `seq`
    /// is below the cursor means the executor restarted: the history is dropped.
    pub fn apply(&mut self, poll: &Poll) -> Vec<ChangeEvent> {
        if poll.seq < self.cursor {
            self.cursor = 0;
            self.surfaces.clear();
            self.marked_at = 0;
            self.last_visual = None;
        }
        if !poll.state.front_app.is_empty() {
            self.front_app = Some(poll.state.front_app.clone());
        }
        if !poll.state.window_title.is_empty() || !poll.state.front_app.is_empty() {
            self.window_title = Some(poll.state.window_title.clone()).filter(|t| !t.is_empty());
        }
        self.masked_cells = poll.state.masked_cells;
        let mut fresh = Vec::new();
        for e in &poll.events {
            if e.seq <= self.cursor {
                continue;
            }
            self.cursor = e.seq;
            self.clock_ms = self.clock_ms.max(e.t_ms);
            match e.kind {
                Kind::AppActivated | Kind::FocusChanged => {
                    if !e.app.is_empty() {
                        self.front_app = Some(e.app.clone());
                    }
                    self.window_title = Some(e.title.clone()).filter(|t| !t.is_empty());
                }
                Kind::TitleChanged => {
                    self.window_title = Some(e.title.clone()).filter(|t| !t.is_empty());
                }
                Kind::WindowOpened | Kind::Dialog | Kind::Banner => {
                    self.surfaces.push_back(Surface {
                        kind: e.kind,
                        app: e.app.clone(),
                        title: e.title.clone(),
                        t_ms: e.t_ms,
                    });
                    if self.surfaces.len() > KEEP {
                        self.surfaces.pop_front();
                    }
                }
                Kind::VisualChange => self.last_visual = Some((e.t_ms, e.significance)),
                Kind::WindowClosed => {
                    // A closed window is no longer "new".
                    self.surfaces.retain(|s| {
                        !(s.app == e.app && s.title == e.title && s.kind != Kind::Banner)
                    });
                }
                Kind::Other => {}
            }
            fresh.push(e.clone());
        }
        fresh
    }

    /// Windows, dialogs and banners that appeared since the last
    /// [`ScreenState::mark_request`], oldest first.
    pub fn new_surfaces(&self) -> Vec<&Surface> {
        self.surfaces
            .iter()
            .filter(|s| s.t_ms >= self.marked_at)
            .collect()
    }

    /// Milliseconds between a surface and the newest event seen.
    pub fn age_ms(&self, s: &Surface) -> u64 {
        self.clock_ms.saturating_sub(s.t_ms)
    }

    /// A dialog, sheet or chooser window that is still open (no close event
    /// has been seen). It stays until the executor reports it closed.
    pub fn blocking_surface(&self) -> Option<&Surface> {
        self.surfaces.iter().rev().find(|s| Self::blocks(s))
    }

    /// Like [`ScreenState::blocking_surface`], but only one that appeared
    /// since the last request was answered.
    pub fn new_blocking_surface(&self) -> Option<&Surface> {
        self.new_surfaces()
            .into_iter()
            .rev()
            .find(|s| Self::blocks(s))
    }

    fn blocks(s: &Surface) -> bool {
        s.kind == Kind::Dialog || (s.kind == Kind::WindowOpened && is_chooser(&s.title))
    }

    /// A banner younger than `max_age_ms` (since the newest event).
    pub fn recent_banner(&self, max_age_ms: u64) -> Option<&Surface> {
        self.surfaces
            .iter()
            .rev()
            .find(|s| s.kind == Kind::Banner && self.age_ms(s) <= max_age_ms)
    }

    /// The request was answered: what is new is no longer new.
    pub fn mark_request(&mut self) {
        self.marked_at = self.clock_ms.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::PollState;

    fn ev(seq: u64, t: u64, kind: Kind, app: &str, title: &str) -> ChangeEvent {
        ChangeEvent {
            seq,
            t_ms: t,
            kind,
            app: app.into(),
            title: title.into(),
            bbox: None,
            area: 0.0,
            significance: 0.5,
            detail: String::new(),
        }
    }

    fn poll(seq: u64, events: Vec<ChangeEvent>, front: &str) -> Poll {
        Poll {
            seq,
            events,
            state: PollState {
                front_app: front.into(),
                ..PollState::default()
            },
        }
    }

    #[test]
    fn a_chooser_window_is_a_blocking_surface_until_the_request_is_marked() {
        let mut s = ScreenState::new();
        s.apply(&poll(
            1,
            vec![ev(
                1,
                100,
                Kind::WindowOpened,
                "Google Chrome",
                "Who's using Chrome?",
            )],
            "Google Chrome",
        ));
        assert_eq!(s.front_app(), Some("Google Chrome"));
        assert!(s.new_blocking_surface().is_some());
        s.mark_request();
        assert!(s.new_blocking_surface().is_none(), "no longer new");
        assert!(s.blocking_surface().is_some(), "but still open");
        assert!(s.new_surfaces().is_empty());
    }

    #[test]
    fn an_ordinary_window_is_new_but_not_blocking() {
        let mut s = ScreenState::new();
        s.apply(&poll(
            1,
            vec![ev(1, 5, Kind::WindowOpened, "Notes", "Todo")],
            "Notes",
        ));
        assert_eq!(s.new_surfaces().len(), 1);
        assert!(s.blocking_surface().is_none());
    }

    #[test]
    fn a_dialog_blocks_and_closing_it_clears_it() {
        let mut s = ScreenState::new();
        s.apply(&poll(
            1,
            vec![ev(1, 5, Kind::Dialog, "Finder", "Replace file?")],
            "Finder",
        ));
        assert!(s.blocking_surface().is_some());
        s.apply(&poll(
            2,
            vec![ev(2, 9, Kind::WindowClosed, "Finder", "Replace file?")],
            "Finder",
        ));
        assert!(s.blocking_surface().is_none());
    }

    #[test]
    fn banners_age_out_and_do_not_block() {
        let mut s = ScreenState::new();
        s.apply(&poll(
            1,
            vec![ev(1, 1000, Kind::Banner, "Messages", "Mum: dinner?")],
            "Safari",
        ));
        assert!(s.recent_banner(5000).is_some());
        assert!(s.blocking_surface().is_none());
        s.apply(&poll(
            2,
            vec![ev(2, 20_000, Kind::TitleChanged, "Safari", "x")],
            "Safari",
        ));
        assert!(s.recent_banner(5000).is_none());
    }

    #[test]
    fn focus_and_title_events_update_the_front() {
        let mut s = ScreenState::new();
        s.apply(&poll(
            1,
            vec![ev(1, 1, Kind::AppActivated, "WhatsApp", "WhatsApp")],
            "",
        ));
        assert_eq!(s.front_app(), Some("WhatsApp"));
        s.apply(&poll(
            2,
            vec![ev(2, 2, Kind::TitleChanged, "WhatsApp", "Me")],
            "",
        ));
        assert_eq!(s.window_title(), Some("Me"));
    }

    #[test]
    fn a_restarted_executor_resets_the_cursor() {
        let mut s = ScreenState::new();
        s.apply(&poll(9, vec![ev(9, 1, Kind::WindowOpened, "A", "x")], "A"));
        assert_eq!(s.cursor(), 9);
        let fresh = s.apply(&poll(2, vec![ev(1, 1, Kind::WindowOpened, "B", "y")], "B"));
        assert_eq!(fresh.len(), 1);
        assert_eq!(s.cursor(), 1);
    }

    #[test]
    fn old_events_are_not_applied_twice() {
        let mut s = ScreenState::new();
        let p = poll(1, vec![ev(1, 1, Kind::WindowOpened, "A", "x")], "A");
        assert_eq!(s.apply(&p).len(), 1);
        assert_eq!(s.apply(&p).len(), 0);
    }
}
