use serde::{Deserialize, Serialize};
use std::fmt;

/// Operating system the agent core runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    /// Apple macOS.
    #[serde(rename = "macos")]
    MacOs,
    /// Microsoft Windows.
    Windows,
    /// Linux. Not a product target; used so CI and tests can run anywhere.
    Linux,
    /// Android phone, driven over ADB (and later the accessibility app). Never the platform the
    /// agent core itself runs on: see [`DeviceTarget`].
    Android,
}

impl Platform {
    /// Platform of the running process.
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Platform::MacOs
        } else if cfg!(target_os = "windows") {
            Platform::Windows
        } else {
            Platform::Linux
        }
    }

    /// Identifier used in `spec/tools.json` and in prompts.
    pub fn as_str(self) -> &'static str {
        match self {
            Platform::MacOs => "macos",
            Platform::Windows => "windows",
            Platform::Linux => "linux",
            Platform::Android => "android",
        }
    }

    /// Parse the identifier used in `spec/tools.json`.
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "macos" | "mac" | "darwin" => Some(Platform::MacOs),
            "windows" | "win" => Some(Platform::Windows),
            "linux" => Some(Platform::Linux),
            "android" => Some(Platform::Android),
            _ => None,
        }
    }

    /// File name of the platform's executor binary.
    pub fn executor_binary(self) -> &'static str {
        match self {
            Platform::Windows => "nf-exec-win.exe",
            Platform::MacOs => "nf-exec-mac",
            Platform::Linux => "nf-exec-mock",
            Platform::Android => "nf-exec-android",
        }
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Which machine a request is for. The agent core runs on the host (the Mac); the phone is a
/// second executor it can drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceTarget {
    /// The computer the agent runs on.
    #[default]
    Host,
    /// The paired Android phone.
    Phone,
}

impl DeviceTarget {
    /// Parse `host`, `mac`, `computer`, `phone`, `android`; `auto` is not a target (use `None`).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "host" | "mac" | "macos" | "computer" | "laptop" | "pc" | "windows" => {
                Some(DeviceTarget::Host)
            }
            "phone" | "android" | "mobile" => Some(DeviceTarget::Phone),
            _ => None,
        }
    }

    /// The platform of the executor that serves this target when the host is `host`.
    pub fn platform(self, host: Platform) -> Platform {
        match self {
            DeviceTarget::Host => host,
            DeviceTarget::Phone => Platform::Android,
        }
    }
}

/// Risk class of a tool, from `spec/tools.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Risk {
    /// Runs without asking.
    Safe,
    /// Needs an explicit confirmation before it runs.
    Confirm,
}

impl Risk {
    /// Parse `safe` or `confirm`.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "safe" => Some(Risk::Safe),
            "confirm" => Some(Risk::Confirm),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_roundtrip() {
        for p in [
            Platform::MacOs,
            Platform::Windows,
            Platform::Linux,
            Platform::Android,
        ] {
            assert_eq!(Platform::parse(p.as_str()), Some(p));
        }
        assert_eq!(Platform::parse("plan9"), None);
    }

    #[test]
    fn risk_orders_confirm_above_safe() {
        assert!(Risk::Confirm > Risk::Safe);
        assert_eq!(Risk::parse("confirm"), Some(Risk::Confirm));
    }

    #[test]
    fn device_targets_parse_and_map_to_platforms() {
        assert_eq!(DeviceTarget::parse("Phone"), Some(DeviceTarget::Phone));
        assert_eq!(DeviceTarget::parse("mac"), Some(DeviceTarget::Host));
        assert_eq!(DeviceTarget::parse("auto"), None);
        assert_eq!(
            DeviceTarget::Phone.platform(Platform::MacOs),
            Platform::Android
        );
        assert_eq!(
            DeviceTarget::Host.platform(Platform::MacOs),
            Platform::MacOs
        );
        assert_eq!(Platform::Android.executor_binary(), "nf-exec-android");
    }

    #[test]
    fn executor_names() {
        assert_eq!(Platform::Windows.executor_binary(), "nf-exec-win.exe");
        assert_eq!(Platform::MacOs.executor_binary(), "nf-exec-mac");
    }
}
