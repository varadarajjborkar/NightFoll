use crate::events::{Kind, Poll};

/// Timing of one wait for the screen to react and settle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SettleCfg {
    /// How long to wait for the change to start before concluding that the
    /// screen did not react.
    pub start_wait_ms: u64,
    /// Quiet time that counts as settled.
    pub settle_ms: u64,
    /// Hard cap on the whole wait.
    pub cap_ms: u64,
    /// Poll interval.
    pub poll_ms: u64,
    /// Visual changes below this significance are ignored (video, hover).
    pub min_significance: f64,
}

impl Default for SettleCfg {
    fn default() -> Self {
        Self {
            start_wait_ms: 700,
            settle_ms: 250,
            cap_ms: 2500,
            poll_ms: 150,
            min_significance: 0.25,
        }
    }
}

/// How a wait ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettleResult {
    /// A meaningful change happened.
    pub changed: bool,
    /// The screen was quiet at the end (false when the cap ended the wait).
    pub settled: bool,
    /// Meaningful events seen.
    pub events: usize,
}

/// What to do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Poll again after this many milliseconds.
    Wait(u64),
    /// Stop with this result.
    Done(SettleResult),
}

/// Pure planner for the wait after an action. Feed it each poll with the time
/// elapsed since the action.
#[derive(Debug, Clone)]
pub struct Settler {
    cfg: SettleCfg,
    start_wait_ms: u64,
    seen: usize,
}

impl Settler {
    /// New wait. `start_wait_ms` overrides the config for this action (an app
    /// launch needs longer than a click).
    pub fn new(cfg: SettleCfg, start_wait_ms: Option<u64>) -> Self {
        Self {
            start_wait_ms: start_wait_ms.unwrap_or(cfg.start_wait_ms),
            cfg,
            seen: 0,
        }
    }

    /// An event counts when it is a structural change, or a visual change of
    /// enough significance.
    pub fn meaningful(&self, kind: Kind, significance: f64) -> bool {
        match kind {
            Kind::VisualChange => significance >= self.cfg.min_significance,
            Kind::Other => false,
            _ => true,
        }
    }

    /// Decide after a poll made `elapsed_ms` after the action.
    pub fn next(&mut self, elapsed_ms: u64, poll: &Poll) -> Step {
        self.seen += poll
            .events
            .iter()
            .filter(|e| self.meaningful(e.kind, e.significance))
            .count();
        let r = |changed, settled| {
            Step::Done(SettleResult {
                changed,
                settled,
                events: self.seen,
            })
        };
        if self.seen == 0 {
            return if elapsed_ms >= self.start_wait_ms {
                r(false, true)
            } else {
                Step::Wait(self.cfg.poll_ms)
            };
        }
        if poll.state.settled && poll.state.quiet_ms >= self.cfg.settle_ms {
            return r(true, true);
        }
        if elapsed_ms >= self.cfg.cap_ms {
            return r(true, false);
        }
        Step::Wait(self.cfg.poll_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{ChangeEvent, PollState};

    fn p(events: Vec<(Kind, f64)>, quiet: u64, settled: bool) -> Poll {
        Poll {
            seq: 1,
            events: events
                .into_iter()
                .enumerate()
                .map(|(i, (kind, significance))| ChangeEvent {
                    seq: i as u64 + 1,
                    t_ms: 0,
                    kind,
                    app: String::new(),
                    title: String::new(),
                    bbox: None,
                    area: 0.0,
                    significance,
                    detail: String::new(),
                })
                .collect(),
            state: PollState {
                quiet_ms: quiet,
                settled,
                ..PollState::default()
            },
        }
    }

    #[test]
    fn no_event_means_the_screen_did_not_react() {
        let mut s = Settler::new(SettleCfg::default(), None);
        assert_eq!(s.next(0, &p(vec![], 500, true)), Step::Wait(150));
        match s.next(700, &p(vec![], 900, true)) {
            Step::Done(r) => assert!(!r.changed && r.events == 0),
            x => panic!("{x:?}"),
        }
    }

    #[test]
    fn a_window_then_quiet_settles() {
        let mut s = Settler::new(SettleCfg::default(), None);
        assert_eq!(
            s.next(300, &p(vec![(Kind::WindowOpened, 0.9)], 40, false)),
            Step::Wait(150)
        );
        match s.next(450, &p(vec![], 300, true)) {
            Step::Done(r) => assert!(r.changed && r.settled && r.events == 1),
            x => panic!("{x:?}"),
        }
    }

    #[test]
    fn a_video_region_with_low_significance_is_ignored() {
        let mut s = Settler::new(SettleCfg::default(), Some(400));
        assert_eq!(
            s.next(100, &p(vec![(Kind::VisualChange, 0.05)], 10, false)),
            Step::Wait(150)
        );
        match s.next(400, &p(vec![(Kind::VisualChange, 0.1)], 10, false)) {
            Step::Done(r) => assert!(!r.changed),
            x => panic!("{x:?}"),
        }
    }

    #[test]
    fn a_stream_that_never_settles_stops_at_the_cap() {
        let mut s = Settler::new(SettleCfg::default(), None);
        s.next(100, &p(vec![(Kind::VisualChange, 0.9)], 0, false));
        assert_eq!(s.next(2000, &p(vec![], 20, false)), Step::Wait(150));
        match s.next(2500, &p(vec![], 20, false)) {
            Step::Done(r) => assert!(r.changed && !r.settled),
            x => panic!("{x:?}"),
        }
    }

    #[test]
    fn an_app_launch_can_wait_longer_for_the_first_change() {
        let mut s = Settler::new(SettleCfg::default(), Some(1500));
        assert_eq!(s.next(1000, &p(vec![], 1000, true)), Step::Wait(150));
    }
}
