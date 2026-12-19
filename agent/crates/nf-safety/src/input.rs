//! Physical-input awareness for the safety floor.
//!
//! * [`InputSource`] is what the platform can tell us without posting anything: how long ago the
//!   last input event of any kind happened, and whether Escape is held. The real sources live in
//!   the `nf-input` crate (macOS `CGEventSource` counters, Windows `GetLastInputInfo`); tests use
//!   [`ScriptedInput`].
//! * The operating system counts the input we synthesise too. [`ActivityTracker`] therefore keeps
//!   the span of our own synthetic activity and decides whether the latest event was ours
//!   ([`real_idle`]). That is how the user's hand is told apart from our own tagged events.
//! * [`EscDetector`] turns key-state samples into a double-Escape abort and [`spawn_abort_watch`]
//!   polls a source and triggers the cancel hub.

use nf_core_types::CancelHub;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A passive view of the user's physical input. Implementations must not post events, ask for
/// permissions with a dialog or bring anything to the front.
pub trait InputSource: Send + Sync {
    /// Name for logs.
    fn name(&self) -> &str;

    /// Time since the last input event of any origin (hardware or synthetic), if known.
    fn idle(&self) -> Option<Duration>;

    /// Whether the Escape key is down right now, if the platform can tell.
    fn escape_down(&self) -> Option<bool>;
}

/// Slack when comparing the operating system's idle clock with ours.
const SLACK: Duration = Duration::from_millis(60);

/// The span of our own synthetic input.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SyntheticSpan {
    /// A synthetic call is running right now.
    pub active: bool,
    /// When the last synthetic call ended.
    pub last_end: Option<Instant>,
}

/// The idle time of the user's real input, or `None` when the latest event on the machine was
/// ours (or the user has been idle for longer than we have been quiet).
///
/// `source_idle` is the operating system's time since the latest event of any origin.
pub fn real_idle(source_idle: Duration, span: SyntheticSpan, now: Instant) -> Option<Duration> {
    if span.active {
        // Our own events are being posted: the counter says nothing about the user.
        return None;
    }
    match span.last_end {
        Some(end) => {
            let since_ours = now.saturating_duration_since(end);
            if source_idle + SLACK >= since_ours {
                // The latest event is at or before the end of our call: not the user.
                None
            } else {
                Some(source_idle)
            }
        }
        None => Some(source_idle),
    }
}

/// Holds the input source and the span of our own activity.
#[derive(Default)]
pub struct ActivityTracker {
    source: Mutex<Option<Arc<dyn InputSource>>>,
    span: Mutex<SyntheticSpan>,
}

impl ActivityTracker {
    /// A tracker without a source.
    pub fn new() -> Self {
        Self::default()
    }

    /// Install the platform source.
    pub fn set_source(&self, source: Arc<dyn InputSource>) {
        *self.source.lock().unwrap_or_else(|e| e.into_inner()) = Some(source);
    }

    /// The installed source, if any.
    pub fn source(&self) -> Option<Arc<dyn InputSource>> {
        self.source
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Call right before a tool call that may post input.
    pub fn begin_synthetic(&self) {
        self.span.lock().unwrap_or_else(|e| e.into_inner()).active = true;
    }

    /// Call right after it returned.
    pub fn end_synthetic(&self) {
        let mut s = self.span.lock().unwrap_or_else(|e| e.into_inner());
        s.active = false;
        s.last_end = Some(Instant::now());
    }

    /// Whether synthetic input is being posted now.
    pub fn synthetic_active(&self) -> bool {
        self.span.lock().unwrap_or_else(|e| e.into_inner()).active
    }

    /// Idle time of the user's real input; `None` when unknown or when the latest event was ours.
    pub fn user_idle(&self) -> Option<Duration> {
        let src = self.source()?;
        let idle = src.idle()?;
        let span = *self.span.lock().unwrap_or_else(|e| e.into_inner());
        real_idle(idle, span, Instant::now())
    }
}

/// Detects two Escape presses within a window.
#[derive(Debug)]
pub struct EscDetector {
    window: Duration,
    was_down: bool,
    first: Option<Instant>,
}

impl EscDetector {
    /// A detector with this largest gap between the presses.
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            was_down: false,
            first: None,
        }
    }

    /// Feed one sample of the key state. Returns true on the second press.
    pub fn feed(&mut self, down: bool, now: Instant) -> bool {
        let edge = down && !self.was_down;
        self.was_down = down;
        if !edge {
            return false;
        }
        match self.first {
            Some(t) if now.saturating_duration_since(t) <= self.window => {
                self.first = None;
                true
            }
            _ => {
                self.first = Some(now);
                false
            }
        }
    }

    /// Forget a half-finished chord (for example when a synthetic key was pressed).
    pub fn reset(&mut self) {
        self.was_down = false;
        self.first = None;
    }
}

/// Stops the watch thread when dropped.
pub struct AbortWatch {
    stop: Arc<AtomicBool>,
}

impl Drop for AbortWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Poll the Escape key of the tracker's source every `poll` and trigger `hub` on a double press.
/// Escape pressed by our own `ui_key` is ignored. Returns `None` when there is no source or it
/// cannot report key state.
pub fn spawn_abort_watch(
    tracker: Arc<ActivityTracker>,
    hub: CancelHub,
    window: Duration,
    poll: Duration,
) -> Option<AbortWatch> {
    let source = tracker.source()?;
    source.escape_down()?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::Builder::new()
        .name("nf-esc-watch".into())
        .spawn(move || {
            let mut det = EscDetector::new(window);
            while !flag.load(Ordering::SeqCst) {
                if tracker.synthetic_active() {
                    det.reset();
                } else if let Some(down) = source.escape_down() {
                    if det.feed(down, Instant::now()) {
                        tracing::warn!(code = crate::codes::USER_ABORT, "emergency abort");
                        hub.trigger();
                    }
                }
                std::thread::sleep(poll);
            }
        })
        .ok()?;
    Some(AbortWatch { stop })
}

/// A source whose answers a test sets by hand.
#[derive(Debug, Default)]
pub struct ScriptedInput {
    idle_ms: Mutex<Option<u64>>,
    esc: Mutex<Option<bool>>,
}

impl ScriptedInput {
    /// A source that reports no idle time and no key state until told otherwise.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the idle time the source reports.
    pub fn set_idle(&self, ms: Option<u64>) {
        *self.idle_ms.lock().unwrap_or_else(|e| e.into_inner()) = ms;
    }

    /// Set the Escape key state the source reports.
    pub fn set_escape(&self, down: Option<bool>) {
        *self.esc.lock().unwrap_or_else(|e| e.into_inner()) = down;
    }
}

impl InputSource for ScriptedInput {
    fn name(&self) -> &str {
        "scripted"
    }

    fn idle(&self) -> Option<Duration> {
        self.idle_ms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .map(Duration::from_millis)
    }

    fn escape_down(&self) -> Option<bool> {
        *self.esc.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn real_input_after_our_call_is_the_users() {
        let now = Instant::now();
        let span = SyntheticSpan {
            active: false,
            last_end: Some(now - ms(2000)),
        };
        // the latest event was 300 ms ago, our call ended 2 s ago: the user moved the mouse
        assert_eq!(real_idle(ms(300), span, now), Some(ms(300)));
    }

    #[test]
    fn the_event_of_our_own_call_is_not_the_users() {
        let now = Instant::now();
        let span = SyntheticSpan {
            active: false,
            last_end: Some(now - ms(500)),
        };
        // latest event 480 ms ago, our call ended 500 ms ago: that event was ours
        assert_eq!(real_idle(ms(480), span, now), None);
        // an older event than our call
        assert_eq!(real_idle(ms(5000), span, now), None);
    }

    #[test]
    fn nothing_is_the_users_while_we_post_input() {
        let now = Instant::now();
        let span = SyntheticSpan {
            active: true,
            last_end: None,
        };
        assert_eq!(real_idle(ms(10), span, now), None);
    }

    #[test]
    fn without_a_synthetic_call_the_counter_is_the_users() {
        assert_eq!(
            real_idle(ms(40), SyntheticSpan::default(), Instant::now()),
            Some(ms(40))
        );
    }

    #[test]
    fn tracker_combines_source_and_span() {
        let t = ActivityTracker::new();
        assert_eq!(t.user_idle(), None);
        let src = Arc::new(ScriptedInput::new());
        t.set_source(src.clone());
        assert_eq!(t.user_idle(), None, "no reading yet");
        src.set_idle(Some(100));
        assert_eq!(t.user_idle(), Some(ms(100)));
        t.begin_synthetic();
        assert_eq!(t.user_idle(), None);
        t.end_synthetic();
        // our call just ended and the latest event is as old as that
        src.set_idle(Some(5));
        assert_eq!(t.user_idle(), None);
        std::thread::sleep(ms(150));
        src.set_idle(Some(20));
        assert_eq!(t.user_idle(), Some(ms(20)));
    }

    #[test]
    fn double_escape_inside_the_window_fires_once() {
        let mut d = EscDetector::new(ms(600));
        let t = Instant::now();
        assert!(!d.feed(true, t));
        assert!(!d.feed(true, t + ms(30)), "held key is one press");
        assert!(!d.feed(false, t + ms(60)));
        assert!(d.feed(true, t + ms(300)));
        assert!(!d.feed(false, t + ms(340)));
        // the chord was consumed: one more press starts a new one
        assert!(!d.feed(true, t + ms(400)));
    }

    #[test]
    fn slow_or_single_escape_does_not_fire() {
        let mut d = EscDetector::new(ms(600));
        let t = Instant::now();
        assert!(!d.feed(true, t));
        assert!(!d.feed(false, t + ms(50)));
        assert!(!d.feed(true, t + ms(900)), "second press too late");
        d.reset();
        assert!(!d.feed(false, t + ms(1000)));
    }

    #[test]
    fn abort_watch_triggers_the_hub_and_ignores_our_own_escape() {
        let hub = CancelHub::new();
        let token = hub.arm();
        let tracker = Arc::new(ActivityTracker::new());
        let src = Arc::new(ScriptedInput::new());
        src.set_escape(Some(false));
        tracker.set_source(src.clone());
        let _w = spawn_abort_watch(tracker.clone(), hub.clone(), ms(600), ms(5)).unwrap();
        // our own ui_key escape twice: ignored
        tracker.begin_synthetic();
        for _ in 0..2 {
            src.set_escape(Some(true));
            std::thread::sleep(ms(20));
            src.set_escape(Some(false));
            std::thread::sleep(ms(20));
        }
        tracker.end_synthetic();
        assert!(!token.is_cancelled());
        // the user's double press
        for _ in 0..2 {
            src.set_escape(Some(true));
            std::thread::sleep(ms(25));
            src.set_escape(Some(false));
            std::thread::sleep(ms(25));
        }
        std::thread::sleep(ms(40));
        assert!(token.is_cancelled());
    }

    #[test]
    fn no_source_or_no_key_state_means_no_watch() {
        let hub = CancelHub::new();
        let tracker = Arc::new(ActivityTracker::new());
        assert!(spawn_abort_watch(tracker.clone(), hub.clone(), ms(600), ms(5)).is_none());
        tracker.set_source(Arc::new(ScriptedInput::new()));
        assert!(spawn_abort_watch(tracker, hub, ms(600), ms(5)).is_none());
    }
}
