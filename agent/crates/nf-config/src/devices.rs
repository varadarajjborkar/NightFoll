//! `[devices]`: the phone as a second executor next to the host's.

use serde::{Deserialize, Serialize};

/// Where requests go and how the phone executor is started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DevicesConfig {
    /// Where a request goes when it names no device: `host` or `phone`. `--target` overrides it.
    pub default: String,
    /// The phone.
    pub phone: PhoneConfig,
}

impl Default for DevicesConfig {
    fn default() -> Self {
        Self {
            default: "host".into(),
            phone: PhoneConfig::default(),
        }
    }
}

/// The Android phone, driven by `nf-exec-android` over ADB.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PhoneConfig {
    /// Allow requests for the phone at all. The executor starts on the first one, never earlier.
    pub enabled: bool,
    /// Route "on my phone ...", "phone: ..." and "... on my phone" to the phone.
    pub spoken: bool,
    /// Path to `nf-exec-android`. Empty: next to the agent binary, then `PATH`.
    pub executor: String,
    /// ADB serial (`adb devices`; wireless is `host:port`). Empty: the only connected device.
    pub serial: String,
    /// Extra arguments for the executor (`--mock` runs the fake phone).
    pub args: Vec<String>,
    /// Likes on a playing Short or Reel: the like button is not in the accessibility tree, so
    /// the screenshot goes to the grounder, the tap is verified by a second screenshot and the
    /// skill gives up when unsure.
    pub vision_like: bool,
    /// Smallest change of the like button's pixels (0 to 1) that counts as the like having
    /// registered.
    pub like_min_change: f64,
    /// Reuse a `ui_tree` read this young (ms) for a follow-up on the same screen. 0 turns it off.
    pub tree_cache_ms: u64,
    /// After a request that named the phone ("on my phone, ..."), requests that name no device
    /// stay on the phone for this many seconds ("on my phone open YouTube", then "next reel").
    /// "On my mac, ..." ends it at once. 0 turns it off.
    pub sticky_s: u64,
    /// Steps of the volume key per volume request when the request names no number.
    pub volume_step: u32,
}

impl Default for PhoneConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            spoken: true,
            executor: String::new(),
            serial: String::new(),
            args: Vec::new(),
            vision_like: true,
            like_min_change: 0.08,
            tree_cache_ms: 1500,
            sticky_s: 90,
            volume_step: 10,
        }
    }
}

impl DevicesConfig {
    /// Problems with the values, for `Config::validate`.
    pub fn problems(&self) -> Vec<String> {
        let mut e = Vec::new();
        if !matches!(self.default.as_str(), "host" | "phone") {
            e.push("devices.default must be \"host\" or \"phone\"".into());
        }
        let p = &self.phone;
        if !(0.0..=1.0).contains(&p.like_min_change) {
            e.push("devices.phone.like_min_change must be within 0.0..=1.0".into());
        }
        if p.tree_cache_ms > 60_000 {
            e.push("devices.phone.tree_cache_ms must be at most 60000".into());
        }
        if p.sticky_s > 3600 {
            e.push("devices.phone.sticky_s must be at most 3600".into());
        }
        if !(1..=100).contains(&p.volume_step) {
            e.push("devices.phone.volume_step must be within 1..=100".into());
        }
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_host_first() {
        let d = DevicesConfig::default();
        assert!(d.problems().is_empty());
        assert_eq!(d.default, "host");
        assert!(d.phone.enabled && d.phone.spoken && d.phone.vision_like);
    }

    #[test]
    fn bad_values_are_reported() {
        let mut d = DevicesConfig {
            default: "tablet".into(),
            ..Default::default()
        };
        d.phone.like_min_change = 2.0;
        d.phone.volume_step = 0;
        assert_eq!(d.problems().len(), 3);
    }
}
