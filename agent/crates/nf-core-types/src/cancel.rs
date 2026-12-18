use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

/// Cancellation signal for one request. Cheap to clone.
///
/// A physical-input monitor (mouse or keyboard hook) triggers it through the
/// [`CancelHub`]; the pipeline checks it between steps and the MCP client
/// aborts the in-flight call when it fires.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(CancellationToken);

impl CancelToken {
    /// A token that is never cancelled unless [`CancelToken::cancel`] is called.
    pub fn new() -> Self {
        Self::default()
    }

    /// Cancel this token.
    pub fn cancel(&self) {
        self.0.cancel();
    }

    /// Whether cancellation was requested.
    pub fn is_cancelled(&self) -> bool {
        self.0.is_cancelled()
    }

    /// Completes when cancellation is requested.
    pub async fn cancelled(&self) {
        self.0.cancelled().await;
    }
}

/// Owns the token of the request currently running. Hand a clone of the hub to
/// any input monitor; calling [`CancelHub::trigger`] cancels the active
/// request and does nothing when idle.
#[derive(Debug, Clone, Default)]
pub struct CancelHub {
    current: Arc<Mutex<Option<CancelToken>>>,
}

impl CancelHub {
    /// Create an idle hub.
    pub fn new() -> Self {
        Self::default()
    }

    /// Start a new request: returns a fresh token and makes it the active one.
    pub fn arm(&self) -> CancelToken {
        let t = CancelToken::new();
        *self.lock() = Some(t.clone());
        t
    }

    /// Mark the request finished so later triggers are ignored.
    pub fn disarm(&self) {
        *self.lock() = None;
    }

    /// Cancel the active request. Returns true when a request was cancelled.
    pub fn trigger(&self) -> bool {
        match self.lock().as_ref() {
            Some(t) => {
                t.cancel();
                true
            }
            None => false,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<CancelToken>> {
        self.current.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_when_idle_is_noop() {
        let hub = CancelHub::new();
        assert!(!hub.trigger());
    }

    #[test]
    fn trigger_cancels_only_active_request() {
        let hub = CancelHub::new();
        let first = hub.arm();
        assert!(hub.trigger());
        assert!(first.is_cancelled());
        let second = hub.arm();
        assert!(!second.is_cancelled());
        hub.disarm();
        assert!(!hub.trigger());
        assert!(!second.is_cancelled());
    }

    #[tokio::test]
    async fn cancelled_future_completes() {
        let t = CancelToken::new();
        let t2 = t.clone();
        let h = tokio::spawn(async move { t2.cancelled().await });
        t.cancel();
        h.await.unwrap();
    }
}
