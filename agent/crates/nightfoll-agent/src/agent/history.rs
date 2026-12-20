//! Long-horizon history wired into the request pipeline, behind `[history] enabled`. Off: nothing
//! is opened, recorded or read, and every method here returns at once.

use super::*;
use crate::report::HistoryInfo;
use nf_history::{parse_forget, Decision, Forget, History, Obs};

/// The diary of one agent, when the user turned it on.
pub(super) struct HistoryState {
    inner: Option<Mutex<History>>,
}

/// What history adds to one planner request.
pub(super) struct HistoryBlock {
    /// Trail and baton text for the prompt.
    pub text: Option<String>,
    /// A question to put to the user instead of calling the planner.
    pub question: Option<String>,
    /// What to put in the report.
    pub info: HistoryInfo,
}

/// Local offset from UTC in seconds, from the `date` command (Unix); 0 elsewhere. The config
/// value `history.utc_offset_min` wins.
fn local_offset_s() -> i64 {
    if cfg!(windows) {
        return 0;
    }
    let out = std::process::Command::new("date").arg("+%z").output().ok();
    let s = out
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    if s.len() == 5 && (s.starts_with('+') || s.starts_with('-')) {
        let h: i64 = s[1..3].parse().unwrap_or(0);
        let m: i64 = s[3..5].parse().unwrap_or(0);
        let v = h * 3600 + m * 60;
        return if s.starts_with('-') { -v } else { v };
    }
    0
}

impl HistoryState {
    /// Open the diary when `[history] enabled`; a failure to open turns it off with a warning.
    pub(super) fn open(cfg: &Config) -> Self {
        if !cfg.history.enabled {
            return Self { inner: None };
        }
        match History::open(&cfg.history, &cfg.history_file()) {
            Ok(mut h) => {
                let off = cfg
                    .history
                    .utc_offset_min
                    .map_or_else(local_offset_s, |m| i64::from(m) * 60);
                h.set_utc_offset_s(off);
                if let Err(e) = h.prune(unix_now() as i64) {
                    tracing::warn!(error = %e, "history prune failed");
                }
                tracing::info!(path = %cfg.history_file().display(), "history on");
                Self {
                    inner: Some(Mutex::new(h)),
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, "history could not be opened, it stays off");
                Self { inner: None }
            }
        }
    }

    fn lock(&self) -> Option<std::sync::MutexGuard<'_, History>> {
        self.inner
            .as_ref()
            .map(|m| m.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Record where the user is (front app, window or tab title, URL).
    pub(super) fn observe(&self, snap: &ContextSnapshot, now: i64) {
        let (Some(mut h), Some(app)) = (self.lock(), snap.frontmost_app.as_deref()) else {
            return;
        };
        let title = snap
            .window_title
            .as_deref()
            .or(snap.tab_title.as_deref())
            .unwrap_or("");
        let mut o = Obs::window(now, app, title);
        o.url = snap.browser_url.clone().filter(|u| !u.is_empty());
        if let Err(e) = h.observe(&o) {
            tracing::warn!(error = %e, "history observe failed");
        }
    }

    /// The trail and baton for a request. `None` when history is off.
    pub(super) fn block(&self, request: &str, now: i64) -> Option<HistoryBlock> {
        let mut h = self.lock()?;
        let inj = match h.context(request, now) {
            Ok(i) => i,
            Err(e) => {
                tracing::warn!(error = %e, "history lookup failed");
                return None;
            }
        };
        let reason = match &inj.decision {
            Decision::Nothing(r) => (*r).to_string(),
            _ => String::new(),
        };
        let info = HistoryInfo {
            decision: inj.decision.label().to_string(),
            reason,
            tokens: inj.tokens,
            trail_chars: inj.trail.chars().count(),
            card_chars: inj.card.chars().count(),
            micros: inj.micros,
        };
        let text = inj.text();
        Some(HistoryBlock {
            question: inj.question().map(str::to_string),
            text: (!text.is_empty()).then_some(text),
            info,
        })
    }

    /// Record a handled request.
    pub(super) fn record(&self, request: &str, outcome: &str, now: i64) {
        if let Some(mut h) = self.lock() {
            if let Err(e) = h.record_request(now, request, Some(outcome)) {
                tracing::warn!(error = %e, "history record failed");
            }
        }
    }

    /// "Clear my history", "forget the last hour": do it and return the answer. `None` when
    /// history is off or the words are something else.
    pub(super) fn forget(&self, text: &str, now: i64) -> Option<String> {
        let mut h = self.lock()?;
        let what = parse_forget(text)?;
        let r = match what {
            Forget::All => h.clear().map(|()| "History cleared.".to_string()),
            Forget::Last(s) => h
                .forget_last(now, s)
                .map(|_| "Forgot the last stretch of history.".to_string()),
        };
        match r {
            Ok(m) => Some(m),
            Err(e) => {
                tracing::warn!(error = %e, "history forget failed");
                Some("I could not clear the history.".into())
            }
        }
    }
}

impl Agent {
    /// After a request: note where the user ended up and what they asked.
    pub(super) fn history_record(&self, tr: &Transcript, rep: &RequestReport) {
        if self.history.inner.is_none()
            || matches!(rep.route, Route::Ignored | Route::Cancelled)
            || parse_forget(&tr.text).is_some()
        {
            return;
        }
        let now = unix_now() as i64;
        self.history.observe(&self.context_snapshot(), now);
        let outcome = if rep.succeeded() {
            "done".to_string()
        } else {
            format!("{:?}", rep.route).to_lowercase()
        };
        self.history.record(&tr.text, &outcome, now);
    }
}
