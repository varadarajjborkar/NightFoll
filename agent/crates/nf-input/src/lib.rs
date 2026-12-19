//! Passive input sources for the safety floor.
//!
//! Both implementations only read counters the operating system keeps anyway:
//!
//! * macOS: `CGEventSourceSecondsSinceLastEventType` and `CGEventSourceKeyState`. Neither needs a
//!   permission, neither creates an event tap, neither posts or shows anything.
//! * Windows: `GetLastInputInfo` and `GetAsyncKeyState`.
//!
//! The counters include the input NightFoll synthesises; `nf_safety::ActivityTracker` subtracts
//! our own spans. Whether the counters behave as documented on a given OS version is a user
//! trial item (see `docs/design/safety-floor.md`).

use nf_safety::InputSource;
use std::sync::Arc;
use std::time::Duration;

/// The platform source, or `None` on a platform without one.
pub fn system_source() -> Option<Arc<dyn InputSource>> {
    imp::source()
}

/// Seconds as a [`Duration`], rejecting negative, NaN and absurd values.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn secs(s: f64) -> Option<Duration> {
    (s.is_finite() && (0.0..1.0e7).contains(&s)).then(|| Duration::from_secs_f64(s))
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state_id: i32, event_type: u32) -> f64;
        fn CGEventSourceKeyState(state_id: i32, key: u16) -> bool;
    }

    /// `kCGEventSourceStateHIDSystemState`.
    const HID_SYSTEM_STATE: i32 = 1;
    /// `kCGAnyInputEventType`, all ones.
    const ANY_INPUT_EVENT: u32 = u32::MAX;
    /// Virtual key code of Escape.
    const KEY_ESCAPE: u16 = 53;

    struct Mac;

    impl InputSource for Mac {
        fn name(&self) -> &str {
            "macos-cgeventsource"
        }

        fn idle(&self) -> Option<Duration> {
            // SAFETY: a plain read of a system counter; no pointers, no side effects.
            let s = unsafe {
                CGEventSourceSecondsSinceLastEventType(HID_SYSTEM_STATE, ANY_INPUT_EVENT)
            };
            secs(s)
        }

        fn escape_down(&self) -> Option<bool> {
            // SAFETY: a plain read of the key state table; no pointers, no side effects.
            Some(unsafe { CGEventSourceKeyState(HID_SYSTEM_STATE, KEY_ESCAPE) })
        }
    }

    pub fn source() -> Option<Arc<dyn InputSource>> {
        Some(Arc::new(Mac))
    }
}

#[cfg(windows)]
mod imp {
    use super::*;

    #[repr(C)]
    struct LastInputInfo {
        cb_size: u32,
        dw_time: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetLastInputInfo(plii: *mut LastInputInfo) -> i32;
        fn GetAsyncKeyState(vkey: i32) -> i16;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount() -> u32;
    }

    const VK_ESCAPE: i32 = 0x1B;

    struct Win;

    impl InputSource for Win {
        fn name(&self) -> &str {
            "windows-getlastinputinfo"
        }

        fn idle(&self) -> Option<Duration> {
            let mut info = LastInputInfo {
                cb_size: std::mem::size_of::<LastInputInfo>() as u32,
                dw_time: 0,
            };
            // SAFETY: `info` is a valid, correctly sized LASTINPUTINFO that lives for the call.
            let ok = unsafe { GetLastInputInfo(&mut info) };
            if ok == 0 {
                return None;
            }
            // SAFETY: a plain read of the tick counter.
            let now = unsafe { GetTickCount() };
            Some(Duration::from_millis(u64::from(
                now.wrapping_sub(info.dw_time),
            )))
        }

        fn escape_down(&self) -> Option<bool> {
            // SAFETY: a plain read of the async key state table.
            let state = unsafe { GetAsyncKeyState(VK_ESCAPE) };
            Some((state as u16) & 0x8000 != 0)
        }
    }

    pub fn source() -> Option<Arc<dyn InputSource>> {
        Some(Arc::new(Win))
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    use super::*;

    pub fn source() -> Option<Arc<dyn InputSource>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secs_rejects_nonsense() {
        assert_eq!(secs(1.5), Some(Duration::from_millis(1500)));
        assert_eq!(secs(0.0), Some(Duration::ZERO));
        assert_eq!(secs(-1.0), None);
        assert_eq!(secs(f64::NAN), None);
        assert_eq!(secs(f64::INFINITY), None);
        assert_eq!(secs(1.0e12), None);
    }

    /// Reads two counters and nothing else; it posts no event and shows nothing.
    #[test]
    #[cfg(any(target_os = "macos", windows))]
    fn the_system_source_answers_without_side_effects() {
        let s = system_source().expect("a source on this platform");
        let idle = s.idle();
        assert!(idle.is_some(), "idle time should be readable");
        assert!(s.escape_down().is_some());
    }
}
