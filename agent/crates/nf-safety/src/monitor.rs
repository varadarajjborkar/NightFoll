use nf_core_types::CancelHub;

/// Keeps a monitor alive; dropping it stops the monitor.
#[allow(dead_code)]
pub struct MonitorHandle(Option<Box<dyn Send>>);

impl MonitorHandle {
    /// Wrap whatever keeps the monitor running (a thread join guard, an OS
    /// hook handle).
    pub fn new(keepalive: Box<dyn Send>) -> Self {
        Self(Some(keepalive))
    }

    /// A handle that holds nothing.
    pub fn empty() -> Self {
        Self(None)
    }
}

/// A source of physical user input events. Implementations live next to the
/// platform code (CGEventTap on macOS, low-level hooks on Windows). They must
/// ignore input the agent itself synthesises, and call `hub.trigger()` when
/// the user touches the mouse or keyboard while a plan runs.
pub trait InputMonitor: Send + Sync {
    /// Name for logs.
    fn name(&self) -> &str;

    /// Start watching. Dropping the handle stops it.
    fn start(&self, hub: CancelHub) -> Result<MonitorHandle, String>;
}

/// Monitor that never fires. Used when no hook is available (tests, text
/// mode).
#[derive(Debug, Default, Clone, Copy)]
pub struct NullMonitor;

impl InputMonitor for NullMonitor {
    fn name(&self) -> &str {
        "null"
    }

    fn start(&self, _hub: CancelHub) -> Result<MonitorHandle, String> {
        Ok(MonitorHandle::empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    struct Trigger;
    impl InputMonitor for Trigger {
        fn name(&self) -> &str {
            "trigger"
        }
        fn start(&self, hub: CancelHub) -> Result<MonitorHandle, String> {
            hub.trigger();
            Ok(MonitorHandle::new(Box::new(())))
        }
    }

    #[test]
    fn monitor_cancels_active_request_through_the_hub() {
        let hub = CancelHub::new();
        let token = hub.arm();
        let m: Arc<dyn InputMonitor> = Arc::new(Trigger);
        let _h = m.start(hub.clone()).unwrap();
        assert!(token.is_cancelled());
    }

    #[test]
    fn null_monitor_does_nothing() {
        let hub = CancelHub::new();
        let t = hub.arm();
        let _h = NullMonitor.start(hub).unwrap();
        assert!(!t.is_cancelled());
    }
}
