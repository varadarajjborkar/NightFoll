//! State-bound actions (spec 0.5.0). Every observation (`ui_tree`, `screen_capture`) gets a
//! `state_id`. The executor keeps a resource epoch that advances whenever input may have been
//! dispatched, also when the call failed or timed out, so an observation made before an action
//! is stale for every later one. Before a mutating call runs, a cheap probe (one shell round
//! trip, never a UI dump) checks that the screen is on and unlocked and that the front app,
//! window and geometry are the ones the observation was made in.
//!
//! Pure bookkeeping lives here; the shell calls live in `tools.rs`.

use crate::device::{self, Display};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How long an observation stays usable. The planner and the grounder take a few seconds; a
/// minute is longer than any step.
pub const DEFAULT_TTL: Duration = Duration::from_secs(45);

/// Observations kept per epoch, and ids remembered to tell "old" from "never issued".
const KEEP_LIVE: usize = 8;
const KEEP_ISSUED: usize = 64;

/// The one shell call before a mutating call: display geometry (also refreshes the display
/// cache), wakefulness, the keyguard flags and the focused window. Every grep is a cheap read of
/// a system service; none walks the UI.
pub const PROBE_SCRIPT: &str =
    "wm size; wm density; dumpsys input | grep -m1 -E 'SurfaceOrientation|^ *Orientation:'; \
dumpsys power | grep -m1 mWakefulness=; \
dumpsys window | grep -E 'mCurrentFocus|isKeyguardShowing|mKeyguardShowing|mShowingLockscreen'; \
dumpsys window policy | grep -E '^ *showing=|isKeyguardShowing'; true";

/// What one probe saw. `None` means the phone did not say: it never makes a call stale.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Probe {
    pub screen_on: Option<bool>,
    pub keyguard: Option<bool>,
    pub package: Option<String>,
    pub activity: Option<String>,
    pub display: Option<Display>,
}

pub fn parse_probe(text: &str) -> Probe {
    let focus = device::parse_focus(text);
    let mut screen_on = None;
    let mut keyguard: Option<bool> = None;
    let mut note = |v: bool| {
        // one `true` anywhere wins: the policy dump and the window dump can disagree on a phone
        // that is turning its screen off
        keyguard = Some(keyguard.unwrap_or(false) || v);
    };
    for line in text.lines() {
        let l = line.trim();
        if let Some(w) = l.strip_prefix("mWakefulness=") {
            screen_on = Some(w.trim() == "Awake");
        }
        for key in [
            "isKeyguardShowing=",
            "mKeyguardShowing=",
            "mShowingLockscreen=",
            "showing=",
        ] {
            if let Some(i) = l.find(key) {
                // `showing=` alone is the policy dump; the longer keys end in `Showing=` or
                // `Lockscreen=`, so require a word boundary before the short one
                if key == "showing=" && i > 0 && !l[..i].ends_with(' ') {
                    continue;
                }
                let v = l[i + key.len()..].trim_start();
                if v.starts_with("true") {
                    note(true);
                } else if v.starts_with("false") {
                    note(false);
                }
            }
        }
    }
    if let Some((p, a)) = &focus {
        let w = format!("{p}/{a}");
        if w.contains("Keyguard") || w.contains("Bouncer") {
            note(true);
        }
    }
    Probe {
        screen_on,
        keyguard,
        package: focus.as_ref().map(|f| f.0.clone()),
        activity: focus.map(|f| f.1),
        display: device::parse_display(text),
    }
}

/// An observation as the executor remembers it.
#[derive(Debug, Clone)]
pub struct Observed {
    pub id: String,
    pub epoch: u64,
    pub at: Instant,
    pub kind: &'static str,
    pub package: Option<String>,
    pub activity: Option<String>,
    pub geometry: Option<(i64, i64, i64)>,
}

/// Why a call was refused as stale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stale {
    pub reason: &'static str,
    pub message: String,
}

impl Stale {
    fn new(reason: &'static str, message: impl Into<String>) -> Self {
        Stale {
            reason,
            message: message.into(),
        }
    }
}

/// The epoch and the observations that are still valid in it.
pub struct Book {
    epoch: u64,
    seq: u64,
    nonce: String,
    live: VecDeque<Observed>,
    issued: VecDeque<Observed>,
    /// The epoch the refs of the last `ui_tree` belong to, and the observation that gave them.
    refs: Option<(u64, String)>,
    ttl: Duration,
    /// Refuse a place-targeted call that names no observation and has no refs behind it.
    pub require_state: bool,
}

impl Default for Book {
    fn default() -> Self {
        Self::new()
    }
}

impl Book {
    pub fn new() -> Self {
        // Ids from an earlier executor process must not match: the nonce differs per start.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos() as u64 ^ d.as_secs())
            .unwrap_or(0);
        let ttl = std::env::var("NF_STATE_TTL_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .map(Duration::from_millis)
            .unwrap_or(DEFAULT_TTL);
        let require_state = std::env::var("NF_REQUIRE_STATE")
            .map(|v| v != "0" && !v.is_empty())
            .unwrap_or(false);
        Book {
            epoch: 0,
            seq: 0,
            nonce: format!("{:x}", nanos & 0xfff_ffff),
            live: VecDeque::new(),
            issued: VecDeque::new(),
            refs: None,
            ttl,
            require_state,
        }
    }

    pub fn set_ttl(&mut self, ttl: Duration) {
        self.ttl = ttl;
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Record an observation made in the current epoch and return its id.
    pub fn observe(
        &mut self,
        kind: &'static str,
        probe: &Probe,
        geometry: Option<(i64, i64, i64)>,
    ) -> String {
        self.seq += 1;
        let id = format!("st-{}-{}", self.nonce, self.seq);
        self.live.push_back(Observed {
            id: id.clone(),
            epoch: self.epoch,
            at: Instant::now(),
            kind,
            package: probe.package.clone(),
            activity: probe.activity.clone(),
            geometry: geometry.or_else(|| probe.display.map(|d| (d.w, d.h, d.rotation))),
        });
        while self.live.len() > KEEP_LIVE {
            self.live.pop_front();
        }
        self.issued
            .push_back(self.live.back().cloned().expect("just pushed"));
        while self.issued.len() > KEEP_ISSUED {
            self.issued.pop_front();
        }
        id
    }

    /// The refs of a `ui_tree` read in the current epoch now belong to `id`.
    pub fn bind_refs(&mut self, id: &str) {
        self.refs = Some((self.epoch, id.to_string()));
    }

    /// Input may have been dispatched: every earlier observation is stale from here on.
    /// Returns the epoch before and after.
    pub fn advance(&mut self) -> (u64, u64) {
        let before = self.epoch;
        self.epoch += 1;
        self.live.clear();
        (before, self.epoch)
    }

    /// The freshness check of a mutating call.
    ///
    /// * `explicit`: the `state_id` the caller sent, if any;
    /// * `uses_ref`: the call resolves an element ref from the last `ui_tree`;
    /// * `place`: the call targets a place on the screen (ref or point), so it needs a state
    ///   when `require_state` is on;
    /// * `continues`: the next step of one gesture on one observation (the second click of a
    ///   click-click move): the epoch is not checked, everything else is.
    ///
    /// Returns the id the call is bound to, if any.
    pub fn check(
        &self,
        explicit: Option<&str>,
        uses_ref: bool,
        place: bool,
        continues: bool,
        probe: &Probe,
    ) -> Result<Option<String>, Stale> {
        let mut bound: Option<String> = None;
        if let Some(id) = explicit {
            let (o, old) = self.find(id)?;
            // an observation from before the last action is fine for the next step of a gesture
            if old && !continues {
                return Err(Stale::new(
                    "epoch",
                    "an action ran after this observation was made, so it is out of date; observe again",
                ));
            }
            self.fresh(o, probe)?;
            bound = Some(o.id.clone());
        }
        self.finish(bound, uses_ref, place, continues, probe)
    }

    fn finish(
        &self,
        mut bound: Option<String>,
        uses_ref: bool,
        place: bool,
        continues: bool,
        probe: &Probe,
    ) -> Result<Option<String>, Stale> {
        if uses_ref {
            // refs die with the epoch they were read in, whether or not the caller named a state
            match &self.refs {
                // no tree was ever read: the handler answers not_found for the unknown ref
                None => {}
                Some((e, rid)) => {
                    if *e != self.epoch && !continues {
                        return Err(Stale::new(
                            "epoch",
                            "the screen was acted on since this ref was read; call ui_tree again",
                        ));
                    }
                    if let Some(o) = self.live.iter().find(|o| &o.id == rid) {
                        self.fresh(o, probe)?;
                        bound.get_or_insert_with(|| o.id.clone());
                    }
                }
            }
        }
        if bound.is_none() && place && self.require_state {
            return Err(Stale::new(
                "no_observation",
                "this action names no observation: pass the state_id of the ui_tree or screen_capture it was planned on",
            ));
        }
        Ok(bound)
    }

    /// The observation and whether it is from before the last action.
    fn find(&self, id: &str) -> Result<(&Observed, bool), Stale> {
        if let Some(o) = self.live.iter().find(|o| o.id == id) {
            return Ok((o, false));
        }
        if let Some(o) = self.issued.iter().find(|o| o.id == id) {
            return Ok((o, true));
        }
        Err(Stale::new(
            "unknown_state",
            "this state_id was not issued by this executor (or is too old to remember); observe again",
        ))
    }

    fn fresh(&self, o: &Observed, probe: &Probe) -> Result<(), Stale> {
        if o.at.elapsed() > self.ttl {
            return Err(Stale::new(
                "expired",
                format!(
                    "this observation is {} s old; observe again",
                    o.at.elapsed().as_secs()
                ),
            ));
        }
        if let (Some(a), Some(b)) = (&o.package, &probe.package) {
            if a != b {
                return Err(Stale::new(
                    "app_changed",
                    format!("the front app was {a} when this was observed and is {b} now"),
                ));
            }
        }
        if let (Some(a), Some(b)) = (&o.activity, &probe.activity) {
            if a != b {
                return Err(Stale::new(
                    "window_changed",
                    format!("the front window was {a} when this was observed and is {b} now"),
                ));
            }
        }
        if let (Some(g), Some(d)) = (o.geometry, probe.display) {
            if g != (d.w, d.h, d.rotation) {
                return Err(Stale::new(
                    "geometry_changed",
                    format!(
                        "the screen was {}x{} (rotation {}) when this was observed and is {}x{} (rotation {}) now",
                        g.0, g.1, g.2, d.w, d.h, d.rotation
                    ),
                ));
            }
        }
        Ok(())
    }
}

/// A screen that is off or locked takes no input: the one check every mutating call that needs
/// a screen passes, bound or not.
pub fn screen_ready(probe: &Probe) -> Result<(), Stale> {
    if probe.screen_on == Some(false) {
        return Err(Stale::new(
            "screen_off",
            "the phone's screen is off; nothing was sent. Wake and unlock the phone first",
        ));
    }
    if probe.keyguard == Some(true) {
        return Err(Stale::new(
            "keyguard",
            "the phone is locked (the lock screen is showing); nothing was sent. Unlock the phone first",
        ));
    }
    Ok(())
}

/// The `outcome` object of a result: admission, grounding, dispatch and verification as
/// separate facts. `verified` is always false: native acceptance is not verification.
pub struct Outcome {
    pub status: &'static str,
    pub admitted: bool,
    pub grounded: Option<bool>,
    pub dispatched: Option<bool>,
    pub state_id: Option<String>,
    pub epoch_before: u64,
    pub epoch_after: u64,
    pub reason: Option<&'static str>,
}

impl Outcome {
    pub fn to_value(&self) -> Value {
        let mut v = json!({
            "status": self.status,
            "admitted": self.admitted,
            "grounded": self.grounded,
            "dispatched": self.dispatched,
            "verified": false,
            "state_id": self.state_id,
            "epoch_before": self.epoch_before,
            "epoch_after": self.epoch_after,
        });
        if let Some(r) = self.reason {
            v["reason"] = json!(r);
            v["observe_again"] = json!(true);
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(pkg: &str, act: &str) -> Probe {
        Probe {
            screen_on: Some(true),
            keyguard: Some(false),
            package: Some(pkg.into()),
            activity: Some(act.into()),
            display: Some(Display {
                w: 1080,
                h: 2400,
                dpi: 420,
                rotation: 0,
            }),
        }
    }

    #[test]
    fn the_probe_reads_wakefulness_keyguard_focus_and_geometry() {
        let p = parse_probe(
            "Physical size: 1080x2400\nPhysical density: 420\n  SurfaceOrientation: 0\n  mWakefulness=Awake\n  mCurrentFocus=Window{9a1 u0 com.demo.reels/com.demo.reels.MainActivity}\n  mShowingLockscreen=false\n  isKeyguardShowing=false\n",
        );
        assert_eq!(p.screen_on, Some(true));
        assert_eq!(p.keyguard, Some(false));
        assert_eq!(p.package.as_deref(), Some("com.demo.reels"));
        assert_eq!(p.display.map(|d| (d.w, d.h)), Some((1080, 2400)));
        let off = parse_probe("  mWakefulness=Asleep\n");
        assert_eq!(off.screen_on, Some(false));
        let doze = parse_probe("  mWakefulness=Dozing\n");
        assert_eq!(doze.screen_on, Some(false));
        let locked = parse_probe("  mWakefulness=Awake\n  mShowingLockscreen=true\n");
        assert_eq!(locked.keyguard, Some(true));
        // one true wins over a false from the other dump
        let mixed = parse_probe("  isKeyguardShowing=false\n  showing=true\n");
        assert_eq!(mixed.keyguard, Some(true));
        let bouncer = parse_probe("  mCurrentFocus=Window{1 u0 com.android.systemui/com.android.systemui.keyguard.KeyguardBouncer}\n");
        assert_eq!(bouncer.keyguard, Some(true));
        // a phone that says nothing never makes a call stale
        assert_eq!(parse_probe(""), Probe::default());
        assert!(screen_ready(&Probe::default()).is_ok());
    }

    #[test]
    fn a_screen_that_is_off_or_locked_is_refused() {
        let mut p = probe("a.b", "a.b.Main");
        assert!(screen_ready(&p).is_ok());
        p.screen_on = Some(false);
        assert_eq!(screen_ready(&p).unwrap_err().reason, "screen_off");
        p.screen_on = Some(true);
        p.keyguard = Some(true);
        assert_eq!(screen_ready(&p).unwrap_err().reason, "keyguard");
    }

    #[test]
    fn an_action_makes_every_earlier_observation_stale() {
        let mut b = Book::new();
        let p = probe("a.b", "a.b.Main");
        let id = b.observe("tree", &p, None);
        assert_eq!(
            b.check(Some(&id), false, true, false, &p)
                .unwrap()
                .as_deref(),
            Some(id.as_str())
        );
        // reusable until something may have been dispatched
        assert!(b.check(Some(&id), false, true, false, &p).is_ok());
        let (before, after) = b.advance();
        assert_eq!((before, after), (0, 1));
        assert_eq!(
            b.check(Some(&id), false, true, false, &p)
                .unwrap_err()
                .reason,
            "epoch"
        );
        let fresh = b.observe("screen", &p, None);
        assert!(b.check(Some(&fresh), false, true, false, &p).is_ok());
        assert_eq!(
            b.check(Some("st-nope-9"), false, true, false, &p)
                .unwrap_err()
                .reason,
            "unknown_state"
        );
    }

    #[test]
    fn a_different_front_window_geometry_or_age_is_stale() {
        let mut b = Book::new();
        let p = probe("a.b", "a.b.Main");
        let id = b.observe("tree", &p, None);
        assert_eq!(
            b.check(Some(&id), false, true, false, &probe("c.d", "c.d.Main"))
                .unwrap_err()
                .reason,
            "app_changed"
        );
        assert_eq!(
            b.check(Some(&id), false, true, false, &probe("a.b", "a.b.Other"))
                .unwrap_err()
                .reason,
            "window_changed"
        );
        let mut turned = p.clone();
        turned.display = Some(Display {
            w: 2400,
            h: 1080,
            dpi: 420,
            rotation: 1,
        });
        assert_eq!(
            b.check(Some(&id), false, true, false, &turned)
                .unwrap_err()
                .reason,
            "geometry_changed"
        );
        b.set_ttl(Duration::from_millis(0));
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(
            b.check(Some(&id), false, true, false, &p)
                .unwrap_err()
                .reason,
            "expired"
        );
    }

    #[test]
    fn refs_die_with_the_epoch_they_were_read_in_even_without_a_state_id() {
        let mut b = Book::new();
        let p = probe("a.b", "a.b.Main");
        // no tree was ever read: the handler answers not_found for the unknown ref
        assert!(b.check(None, true, true, false, &p).is_ok());
        let id = b.observe("tree", &p, None);
        b.bind_refs(&id);
        assert_eq!(
            b.check(None, true, true, false, &p).unwrap().as_deref(),
            Some(id.as_str())
        );
        b.advance();
        assert_eq!(
            b.check(None, true, true, false, &p).unwrap_err().reason,
            "epoch"
        );
        // a screenshot taken after the action does not revive the old refs
        let shot = b.observe("screen", &p, None);
        assert_eq!(
            b.check(Some(&shot), true, true, false, &p)
                .unwrap_err()
                .reason,
            "epoch"
        );
    }

    #[test]
    fn the_next_step_of_a_gesture_skips_only_the_epoch_check() {
        let mut b = Book::new();
        let p = probe("a.b", "a.b.Main");
        let id = b.observe("screen", &p, None);
        b.advance();
        assert_eq!(
            b.check(Some(&id), false, true, false, &p)
                .unwrap_err()
                .reason,
            "epoch"
        );
        assert!(b.check(Some(&id), false, true, true, &p).is_ok());
        // everything else still applies
        assert_eq!(
            b.check(Some(&id), false, true, true, &probe("c.d", "c.d.Main"))
                .unwrap_err()
                .reason,
            "app_changed"
        );
        assert_eq!(
            b.check(Some("st-nope-9"), false, true, true, &p)
                .unwrap_err()
                .reason,
            "unknown_state"
        );
    }

    #[test]
    fn a_point_without_a_state_passes_unless_the_state_is_required() {
        let mut b = Book::new();
        let p = probe("a.b", "a.b.Main");
        assert_eq!(b.check(None, false, true, false, &p).unwrap(), None);
        b.require_state = true;
        assert_eq!(
            b.check(None, false, true, false, &p).unwrap_err().reason,
            "no_observation"
        );
        // not a place (a key press): never needs one
        assert!(b.check(None, false, false, false, &p).is_ok());
    }

    #[test]
    fn the_outcome_reports_separate_facts_and_never_claims_verification() {
        let o = Outcome {
            status: "stale_state",
            admitted: false,
            grounded: None,
            dispatched: Some(false),
            state_id: None,
            epoch_before: 3,
            epoch_after: 3,
            reason: Some("epoch"),
        }
        .to_value();
        assert_eq!(o["verified"], false);
        assert_eq!(o["observe_again"], true);
        assert_eq!(o["reason"], "epoch");
        assert_eq!(o["dispatched"], false);
    }
}
