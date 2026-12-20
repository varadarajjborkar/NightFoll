//! Canonical Settings pane ids (spec/tools.json settings_open) mapped to
//! Windows 11 `ms-settings:` URIs, plus spoken aliases.

use crate::fuzzy;

pub struct Pane {
    pub id: &'static str,
    pub uri: &'static str,
    pub title: &'static str,
    pub aliases: &'static [&'static str],
}

pub const PANES: &[Pane] = &[
    Pane { id: "bluetooth", uri: "ms-settings:bluetooth", title: "Bluetooth & devices", aliases: &["bt", "bluetooth devices", "devices", "bluetooth and devices"] },
    Pane { id: "wifi", uri: "ms-settings:network-wifi", title: "Wi-Fi", aliases: &["wi-fi", "wi fi", "wireless", "wlan", "internet", "wifi networks"] },
    Pane { id: "network", uri: "ms-settings:network-status", title: "Network & internet", aliases: &["network and internet", "ethernet", "networking", "connections"] },
    Pane { id: "displays", uri: "ms-settings:display", title: "Display", aliases: &["display", "screen", "monitor", "monitors", "resolution", "brightness", "screens"] },
    Pane { id: "sound", uri: "ms-settings:sound", title: "Sound", aliases: &["audio", "volume", "speaker", "speakers", "sounds", "microphone input"] },
    Pane { id: "notifications", uri: "ms-settings:notifications", title: "Notifications", aliases: &["notification", "alerts"] },
    Pane { id: "focus", uri: "ms-settings:quietmomentshome", title: "Focus", aliases: &["do not disturb", "dnd", "focus assist", "quiet hours", "focus mode"] },
    Pane { id: "battery", uri: "ms-settings:batterysaver", title: "Power & battery", aliases: &["power", "power and battery", "battery saver", "energy", "sleep"] },
    Pane { id: "keyboard", uri: "ms-settings:typing", title: "Typing", aliases: &["keyboards", "typing", "text input"] },
    Pane { id: "mouse", uri: "ms-settings:mousetouchpad", title: "Mouse", aliases: &["pointer", "mouse pointer", "cursor"] },
    Pane { id: "trackpad", uri: "ms-settings:devices-touchpad", title: "Touchpad", aliases: &["touchpad", "touch pad", "track pad"] },
    Pane { id: "privacy", uri: "ms-settings:privacy", title: "Privacy & security", aliases: &["privacy and security", "security", "permissions"] },
    Pane { id: "privacy_camera", uri: "ms-settings:privacy-webcam", title: "Camera privacy", aliases: &["camera privacy", "camera permissions", "webcam privacy", "camera access"] },
    Pane { id: "privacy_microphone", uri: "ms-settings:privacy-microphone", title: "Microphone privacy", aliases: &["microphone privacy", "mic privacy", "microphone permissions", "microphone access", "mic access"] },
    Pane { id: "privacy_screen_recording", uri: "ms-settings:privacy-graphicscaptureprogrammatic", title: "Screen capture privacy", aliases: &["screen capture", "screen recording", "screen recording privacy", "screen capture privacy"] },
    Pane { id: "accessibility", uri: "ms-settings:easeofaccess", title: "Accessibility", aliases: &["ease of access", "a11y"] },
    Pane { id: "appearance", uri: "ms-settings:personalization-colors", title: "Colors", aliases: &["colors", "colours", "theme", "themes", "dark mode", "light mode", "personalization", "personalisation"] },
    Pane { id: "desktop_dock", uri: "ms-settings:taskbar", title: "Taskbar", aliases: &["taskbar", "dock", "start menu", "task bar"] },
    Pane { id: "general", uri: "ms-settings:about", title: "About", aliases: &["about", "about this pc", "system", "system info", "system information"] },
    Pane { id: "software_update", uri: "ms-settings:windowsupdate", title: "Windows Update", aliases: &["windows update", "updates", "update", "software updates", "system update"] },
    Pane { id: "storage", uri: "ms-settings:storagesense", title: "Storage", aliases: &["disk", "disk space", "storage sense"] },
    Pane { id: "users", uri: "ms-settings:otherusers", title: "Other users", aliases: &["accounts", "account", "other users", "family", "users and groups", "user accounts"] },
    Pane { id: "date_time", uri: "ms-settings:dateandtime", title: "Date & time", aliases: &["date and time", "time", "clock", "time zone", "timezone", "date"] },
    Pane { id: "language_region", uri: "ms-settings:regionlanguage", title: "Language & region", aliases: &["language", "region", "language and region", "languages", "locale"] },
    Pane { id: "printers", uri: "ms-settings:printers", title: "Printers & scanners", aliases: &["printer", "scanners", "printers and scanners", "printing"] },
    // extra panes beyond the spec's canonical list
    Pane { id: "night_light", uri: "ms-settings:nightlight", title: "Night light", aliases: &["night mode", "blue light", "night shift"] },
    Pane { id: "airplane_mode", uri: "ms-settings:network-airplanemode", title: "Airplane mode", aliases: &["airplane", "aeroplane", "flight mode"] },
    Pane { id: "hotspot", uri: "ms-settings:network-mobilehotspot", title: "Mobile hotspot", aliases: &["mobile hotspot", "tethering"] },
    Pane { id: "vpn", uri: "ms-settings:network-vpn", title: "VPN", aliases: &["virtual private network"] },
    Pane { id: "proxy", uri: "ms-settings:network-proxy", title: "Proxy", aliases: &["proxy settings"] },
    Pane { id: "apps", uri: "ms-settings:appsfeatures", title: "Installed apps", aliases: &["installed apps", "apps and features", "programs", "uninstall"] },
    Pane { id: "default_apps", uri: "ms-settings:defaultapps", title: "Default apps", aliases: &["default programs", "default browser"] },
    Pane { id: "startup_apps", uri: "ms-settings:startupapps", title: "Startup apps", aliases: &["startup", "autostart", "login items"] },
    Pane { id: "background", uri: "ms-settings:personalization-background", title: "Background", aliases: &["wallpaper", "desktop background", "desktop picture"] },
    Pane { id: "lock_screen", uri: "ms-settings:lockscreen", title: "Lock screen", aliases: &["lockscreen"] },
    Pane { id: "sign_in", uri: "ms-settings:signinoptions", title: "Sign-in options", aliases: &["sign in options", "login options", "password", "windows hello", "pin"] },
    Pane { id: "your_info", uri: "ms-settings:yourinfo", title: "Your info", aliases: &["profile", "my account"] },
    Pane { id: "power_sleep", uri: "ms-settings:powersleep", title: "Power & sleep", aliases: &["screen and sleep", "power mode", "power plan"] },
    Pane { id: "gaming", uri: "ms-settings:gaming-gamebar", title: "Game Bar", aliases: &["game bar", "game mode", "games"] },
    Pane { id: "multitasking", uri: "ms-settings:multitasking", title: "Multitasking", aliases: &["snap", "snap layouts", "virtual desktops"] },
    Pane { id: "clipboard", uri: "ms-settings:clipboard", title: "Clipboard", aliases: &["clipboard history"] },
    Pane { id: "speech", uri: "ms-settings:speech", title: "Speech", aliases: &["voice", "speech settings"] },
    Pane { id: "privacy_location", uri: "ms-settings:privacy-location", title: "Location privacy", aliases: &["location", "location privacy", "location services"] },
    Pane { id: "recovery", uri: "ms-settings:recovery", title: "Recovery", aliases: &["reset pc", "reset this pc"] },
    Pane { id: "troubleshoot", uri: "ms-settings:troubleshoot", title: "Troubleshoot", aliases: &["troubleshooting", "fix problems"] },
    Pane { id: "home", uri: "ms-settings:", title: "Settings", aliases: &["settings", "main", "home", "windows settings", "system settings"] },
];

#[derive(Debug, Clone, PartialEq)]
pub enum PaneMatch {
    Found { id: String, uri: String, title: String },
    Ambiguous(Vec<String>),
    NotFound(Vec<String>),
}

fn normalize_id(s: &str) -> String {
    fuzzy::normalize(&s.replace('_', " "))
}

/// Resolve a pane id as sent by the planner (canonical id, spoken alias,
/// or a raw `ms-settings:` URI) to a launchable URI.
pub fn resolve_pane(input: &str) -> PaneMatch {
    let raw = input.trim();
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("ms-settings:") {
        let rest = &lower["ms-settings:".len()..];
        if rest.chars().all(|c| c.is_ascii_alphanumeric() || "-_=&?%./".contains(c)) {
            return PaneMatch::Found {
                id: "uri".into(),
                uri: lower,
                title: "custom pane".into(),
            };
        }
        return PaneMatch::NotFound(vec![]);
    }
    let q = normalize_id(raw);
    if q.is_empty() {
        return PaneMatch::Found {
            id: "home".into(),
            uri: "ms-settings:".into(),
            title: "Settings".into(),
        };
    }
    let mut names: Vec<(String, usize)> = Vec::new();
    for (i, p) in PANES.iter().enumerate() {
        names.push((normalize_id(p.id), i));
        names.push((normalize_id(p.title), i));
        for a in p.aliases {
            names.push((normalize_id(a), i));
        }
    }
    // exact id, title or alias
    if let Some((_, i)) = names.iter().find(|(n, _)| *n == q) {
        return found(*i);
    }
    // "<pane> settings" and "open <pane>" noise
    let trimmed = q
        .trim_start_matches("open ")
        .trim_end_matches(" settings")
        .trim_end_matches(" setting")
        .trim_end_matches(" pane")
        .trim_end_matches(" preferences")
        .trim()
        .to_string();
    if trimmed != q {
        if let Some((_, i)) = names.iter().find(|(n, _)| *n == trimmed) {
            return found(*i);
        }
    }
    let flat: Vec<&str> = names.iter().map(|(n, _)| n.as_str()).collect();
    match fuzzy::pick(&trimmed, &flat) {
        fuzzy::Pick::One { index, .. } => found(names[index].1),
        fuzzy::Pick::Ambiguous(v) => {
            let mut ids: Vec<String> = v.iter().map(|(i, _)| PANES[names[*i].1].id.to_string()).collect();
            ids.sort();
            ids.dedup();
            if ids.len() == 1 {
                found(names[v[0].0].1)
            } else {
                PaneMatch::Ambiguous(ids)
            }
        }
        fuzzy::Pick::None => PaneMatch::NotFound(
            PANES.iter().take(25).map(|p| p.id.to_string()).collect(),
        ),
    }
}

fn found(i: usize) -> PaneMatch {
    let p = &PANES[i];
    PaneMatch::Found {
        id: p.id.to_string(),
        uri: p.uri.to_string(),
        title: p.title.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uri(s: &str) -> String {
        match resolve_pane(s) {
            PaneMatch::Found { uri, .. } => uri,
            other => panic!("{s}: {other:?}"),
        }
    }

    #[test]
    fn every_canonical_pane_in_the_spec_resolves() {
        let spec = crate::spec::spec();
        let desc = spec["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "settings_open")
            .unwrap()["input_schema"]["properties"]["pane"]["description"]
            .as_str()
            .unwrap()
            .to_string();
        let list = desc.split("e.g. ").nth(1).unwrap().split(". ").next().unwrap();
        let ids: Vec<&str> = list.split(',').map(|s| s.trim()).collect();
        assert!(ids.len() >= 25, "{ids:?}");
        // ids that only exist on macOS: the spec lists them for the shared tool
        const MAC_ONLY: &[&str] = &[
            "battery_health", "privacy_accessibility", "privacy_full_disk", "privacy_location",
            "accessibility_display", "accessibility_zoom", "control_center", "spotlight", "siri",
            "lock_screen", "touch_id", "time_machine", "login_items", "screen_time", "apple_id",
            "icloud", "game_center", "family", "wallpaper", "sharing", "about", "desktop_dock",
        ];
        for id in ids {
            if MAC_ONLY.contains(&id) {
                continue;
            }
            match resolve_pane(id) {
                PaneMatch::Found { id: got, uri, .. } => {
                    assert_eq!(got, id, "{id} resolved to {got}");
                    assert!(uri.starts_with("ms-settings:"));
                }
                other => panic!("{id}: {other:?}"),
            }
        }
    }

    #[test]
    fn spoken_forms() {
        assert_eq!(uri("Wi-Fi"), "ms-settings:network-wifi");
        assert_eq!(uri("bluetooth settings"), "ms-settings:bluetooth");
        assert_eq!(uri("display"), "ms-settings:display");
        assert_eq!(uri("do not disturb"), "ms-settings:quietmomentshome");
        assert_eq!(uri("camera privacy"), "ms-settings:privacy-webcam");
        assert_eq!(uri("Windows Update"), "ms-settings:windowsupdate");
        assert_eq!(uri("night light"), "ms-settings:nightlight");
        assert_eq!(uri(""), "ms-settings:");
    }

    #[test]
    fn raw_uri_passes_through_but_not_injection() {
        assert_eq!(uri("ms-settings:privacy-webcam"), "ms-settings:privacy-webcam");
        assert!(matches!(
            resolve_pane("ms-settings:x y;calc"),
            PaneMatch::NotFound(_)
        ));
    }

    #[test]
    fn unknown_pane_lists_suggestions() {
        match resolve_pane("flux capacitor") {
            PaneMatch::NotFound(s) => assert!(!s.is_empty()),
            other => panic!("{other:?}"),
        }
    }
}
