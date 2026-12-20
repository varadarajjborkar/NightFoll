//! Spoken names for settings panes, mapped to the canonical ids of
//! `spec/tools.json` (`settings_open.pane`).

/// Aliases that unambiguously mean a settings pane even without the word
/// "settings" ("open bluetooth").
const STRONG: &[(&str, &str)] = &[
    ("bluetooth", "bluetooth"),
    ("wifi", "wifi"),
    ("displays", "displays"),
    ("display", "displays"),
    ("sound", "sound"),
    ("battery", "battery"),
    ("keyboard", "keyboard"),
    ("trackpad", "trackpad"),
    ("touchpad", "trackpad"),
    ("mouse", "mouse"),
    ("notifications", "notifications"),
    ("notification", "notifications"),
    ("printers", "printers"),
    ("storage", "storage"),
    ("accessibility", "accessibility"),
    ("software update", "software_update"),
];

/// Aliases that are only panes when the user says "settings" or similar.
const WEAK: &[(&str, &str)] = &[
    ("network", "network"),
    ("internet", "network"),
    ("wireless", "wifi"),
    ("wi fi", "wifi"),
    ("screen", "displays"),
    ("monitor", "displays"),
    ("monitors", "displays"),
    ("audio", "sound"),
    ("volume", "sound"),
    ("focus", "focus"),
    ("do not disturb", "focus"),
    ("power", "battery"),
    ("privacy", "privacy"),
    ("privacy and security", "privacy"),
    ("security", "privacy"),
    ("camera privacy", "privacy_camera"),
    ("camera permissions", "privacy_camera"),
    ("camera permission", "privacy_camera"),
    ("privacy camera", "privacy_camera"),
    ("microphone privacy", "privacy_microphone"),
    ("microphone permissions", "privacy_microphone"),
    ("microphone permission", "privacy_microphone"),
    ("privacy microphone", "privacy_microphone"),
    ("screen recording", "privacy_screen_recording"),
    ("screen recording permissions", "privacy_screen_recording"),
    ("privacy screen recording", "privacy_screen_recording"),
    ("appearance", "appearance"),
    ("theme", "appearance"),
    ("desktop and dock", "desktop_dock"),
    ("dock", "desktop_dock"),
    ("taskbar", "desktop_dock"),
    ("general", "general"),
    ("system", "general"),
    ("updates", "software_update"),
    ("update", "software_update"),
    ("system update", "software_update"),
    ("windows update", "software_update"),
    ("users", "users"),
    ("users and groups", "users"),
    ("accounts", "users"),
    ("date and time", "date_time"),
    ("time and date", "date_time"),
    ("language and region", "language_region"),
    ("language", "language_region"),
    ("region", "language_region"),
    ("printers and scanners", "printers"),
    ("track pad", "trackpad"),
    ("blue tooth", "bluetooth"),
];

fn find(table: &[(&str, &'static str)], name: &str) -> Option<&'static str> {
    let n = name.trim().to_lowercase();
    table.iter().find(|(k, _)| *k == n).map(|(_, v)| *v)
}

/// Canonical pane for a spoken name used together with "settings".
pub fn pane_for(name: &str) -> Option<&'static str> {
    find(STRONG, name)
        .or_else(|| find(WEAK, name))
        .or_else(|| crate::guidata::pane(name, false))
}

/// Canonical pane for a bare name ("open bluetooth"). Only strong aliases.
pub fn strong_pane_for(name: &str) -> Option<&'static str> {
    find(STRONG, name).or_else(|| crate::guidata::pane(name, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_aliases() {
        assert_eq!(pane_for("Bluetooth"), Some("bluetooth"));
        assert_eq!(pane_for("wi fi"), Some("wifi"));
        assert_eq!(pane_for("camera privacy"), Some("privacy_camera"));
        assert_eq!(pane_for("nonsense"), None);
        assert_eq!(strong_pane_for("network"), None);
        assert_eq!(strong_pane_for("sound"), Some("sound"));
    }

    #[test]
    fn every_target_is_a_known_pane() {
        let known = [
            "bluetooth",
            "wifi",
            "network",
            "displays",
            "sound",
            "notifications",
            "focus",
            "battery",
            "keyboard",
            "mouse",
            "trackpad",
            "privacy",
            "privacy_camera",
            "privacy_microphone",
            "privacy_screen_recording",
            "accessibility",
            "appearance",
            "desktop_dock",
            "general",
            "software_update",
            "storage",
            "users",
            "date_time",
            "language_region",
            "printers",
        ];
        for (_, v) in STRONG.iter().chain(WEAK) {
            assert!(known.contains(v), "{v} is not in the spec pane list");
        }
    }
}
