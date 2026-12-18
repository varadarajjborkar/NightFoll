import AppKit
import Foundation
import MCP

/// Canonical pane ids -> System Settings extension ids (and optional anchor), verified on macOS 27
/// by opening each URL and reading `id of current pane` from System Settings.
public enum SettingsPanes {
    public static let map: [String: String] = [
        "wifi": "com.apple.wifi-settings-extension", "bluetooth": "com.apple.BluetoothSettings",
        "network": "com.apple.Network-Settings.extension", "vpn": "com.apple.Network-Settings.extension",
        "battery": "com.apple.Battery-Settings.extension", "general": "com.apple.systempreferences.GeneralSettings",
        "accessibility": "com.apple.Accessibility-Settings.extension", "appearance": "com.apple.Appearance-Settings.extension",
        "desktop_dock": "com.apple.Desktop-Settings.extension", "displays": "com.apple.Displays-Settings.extension",
        "control_center": "com.apple.ControlCenter-Settings.extension", "menu_bar": "com.apple.ControlCenter-Settings.extension",
        "siri": "com.apple.Siri-Settings.extension", "spotlight": "com.apple.Spotlight-Settings.extension",
        "wallpaper": "com.apple.Wallpaper-Settings.extension", "notifications": "com.apple.Notifications-Settings.extension",
        "sound": "com.apple.Sound-Settings.extension", "focus": "com.apple.Focus-Settings.extension",
        "screen_time": "com.apple.Screen-Time-Settings.extension", "lock_screen": "com.apple.Lock-Screen-Settings.extension",
        "privacy": "com.apple.settings.PrivacySecurity.extension", "security": "com.apple.settings.PrivacySecurity.extension?Security",
        "touch_id": "com.apple.Touch-ID-Settings.extension", "users": "com.apple.Users-Groups-Settings.extension",
        "game_center": "com.apple.Game-Center-Settings.extension", "apple_id": "com.apple.systempreferences.AppleIDSettings",
        "icloud": "com.apple.systempreferences.AppleIDSettings?icloud",
        "internet_accounts": "com.apple.Internet-Accounts-Settings.extension", "wallet": "com.apple.WalletSettingsExtension",
        "keyboard": "com.apple.Keyboard-Settings.extension", "trackpad": "com.apple.Trackpad-Settings.extension",
        "mouse": "com.apple.Mouse-Settings.extension", "printers": "com.apple.Print-Scan-Settings.extension",
        "software_update": "com.apple.Software-Update-Settings.extension", "storage": "com.apple.settings.Storage",
        "date_time": "com.apple.Date-Time-Settings.extension", "language_region": "com.apple.Localization-Settings.extension",
        "sharing": "com.apple.Sharing-Settings.extension", "time_machine": "com.apple.Time-Machine-Settings.extension",
        "login_items": "com.apple.LoginItems-Settings.extension", "transfer_reset": "com.apple.Transfer-Reset-Settings.extension",
        "about": "com.apple.SystemProfiler.AboutExtension", "startup_disk": "com.apple.Startup-Disk-Settings.extension",
        "profiles": "com.apple.Profiles-Settings.extension", "airdrop_handoff": "com.apple.AirDrop-Handoff-Settings.extension",
        "privacy_camera": "com.apple.settings.PrivacySecurity.extension?Privacy_Camera",
        "privacy_microphone": "com.apple.settings.PrivacySecurity.extension?Privacy_Microphone",
        "privacy_screen_recording": "com.apple.settings.PrivacySecurity.extension?Privacy_ScreenCapture",
        "privacy_accessibility": "com.apple.settings.PrivacySecurity.extension?Privacy_Accessibility",
        "privacy_automation": "com.apple.settings.PrivacySecurity.extension?Privacy_Automation",
        "privacy_full_disk": "com.apple.settings.PrivacySecurity.extension?Privacy_AllFiles",
        "privacy_location": "com.apple.settings.PrivacySecurity.extension?Privacy_LocationServices",
        "privacy_input_monitoring": "com.apple.settings.PrivacySecurity.extension?Privacy_ListenEvent",
        "privacy_files_folders": "com.apple.settings.PrivacySecurity.extension?Privacy_FilesAndFolders",
        "privacy_contacts": "com.apple.settings.PrivacySecurity.extension?Privacy_Contacts",
        "privacy_calendars": "com.apple.settings.PrivacySecurity.extension?Privacy_Calendars",
        "privacy_photos": "com.apple.settings.PrivacySecurity.extension?Privacy_Photos",
        "privacy_bluetooth": "com.apple.settings.PrivacySecurity.extension?Privacy_Bluetooth",
    ]

    /// Spoken forms (normalized) -> canonical id.
    static let synonyms: [String: String] = [
        "wi fi": "wifi", "wifi": "wifi", "wireless": "wifi", "internet": "wifi", "wlan": "wifi",
        "bluetooth": "bluetooth", "blue tooth": "bluetooth",
        "network": "network", "networking": "network", "ethernet": "network", "vpn": "vpn",
        "display": "displays", "displays": "displays", "screen": "displays", "monitor": "displays", "monitors": "displays",
        "brightness": "displays", "resolution": "displays", "night shift": "displays", "true tone": "displays", "night light": "displays",
        "sound": "sound", "sounds": "sound", "audio": "sound", "volume": "sound", "speaker": "sound", "speakers": "sound",
        "output": "sound", "input": "sound",
        "appearance": "appearance", "dark mode": "appearance", "theme": "appearance", "light mode": "appearance", "accent color": "appearance",
        "dock": "desktop_dock", "desktop dock": "desktop_dock", "desktop and dock": "desktop_dock", "desktop": "desktop_dock",
        "stage manager": "desktop_dock", "hot corners": "desktop_dock", "mission control": "desktop_dock",
        "notification": "notifications", "notifications": "notifications",
        "focus": "focus", "do not disturb": "focus", "dnd": "focus",
        "battery": "battery", "power": "battery", "energy": "battery", "energy saver": "battery", "low power mode": "battery",
        "keyboard": "keyboard", "shortcuts": "keyboard", "keyboard shortcuts": "keyboard", "dictation": "keyboard",
        "mouse": "mouse", "trackpad": "trackpad", "track pad": "trackpad", "touchpad": "trackpad", "gestures": "trackpad",
        "printers": "printers", "printer": "printers", "printers and scanners": "printers", "scanner": "printers",
        "privacy": "privacy", "privacy and security": "privacy", "security": "security",
        "camera": "privacy_camera", "camera permissions": "privacy_camera", "camera access": "privacy_camera",
        "microphone": "privacy_microphone", "mic": "privacy_microphone", "microphone access": "privacy_microphone",
        "screen recording": "privacy_screen_recording", "screen capture": "privacy_screen_recording",
        "screen and system audio recording": "privacy_screen_recording",
        "accessibility permissions": "privacy_accessibility", "location": "privacy_location", "location services": "privacy_location",
        "full disk access": "privacy_full_disk", "automation": "privacy_automation", "input monitoring": "privacy_input_monitoring",
        "files and folders": "privacy_files_folders", "contacts access": "privacy_contacts", "photos access": "privacy_photos",
        "accessibility": "accessibility", "voiceover": "accessibility", "zoom": "accessibility",
        "general": "general", "software update": "software_update", "update": "software_update", "updates": "software_update",
        "system update": "software_update", "macos update": "software_update",
        "storage": "storage", "disk space": "storage", "about": "about", "about this mac": "about", "serial number": "about",
        "users": "users", "users and groups": "users", "accounts": "users", "user accounts": "users",
        "date and time": "date_time", "date time": "date_time", "date": "date_time", "time": "date_time", "clock": "date_time",
        "time zone": "date_time", "timezone": "date_time",
        "language": "language_region", "language and region": "language_region", "region": "language_region", "languages": "language_region",
        "wallpaper": "wallpaper", "background": "wallpaper", "screen saver": "wallpaper", "screensaver": "wallpaper",
        "lock screen": "lock_screen", "login window": "lock_screen",
        "touch id": "touch_id", "fingerprint": "touch_id", "touch id and password": "touch_id",
        "siri": "siri", "spotlight": "spotlight", "control center": "control_center", "menu bar": "menu_bar",
        "screen time": "screen_time", "apple id": "apple_id", "apple account": "apple_id", "icloud": "icloud",
        "internet accounts": "internet_accounts", "wallet": "wallet", "game center": "game_center",
        "sharing": "sharing", "file sharing": "sharing", "airdrop": "airdrop_handoff", "handoff": "airdrop_handoff",
        "time machine": "time_machine", "backup": "time_machine", "login items": "login_items", "startup items": "login_items",
        "transfer or reset": "transfer_reset", "reset": "transfer_reset", "startup disk": "startup_disk", "profiles": "profiles",
        "settings": "general", "system settings": "general", "preferences": "general", "system preferences": "general",
    ]

    /// Resolves a spoken or canonical pane name to a canonical id, or nil.
    public static func resolve(_ raw: String) -> String? {
        let key = raw.lowercased().trimmingCharacters(in: .whitespacesAndNewlines)
        if map[key] != nil { return key }
        var stripped = Fuzzy.normalize(key.replacingOccurrences(of: "_", with: " "))
        if let s = synonyms[stripped] { return s }
        for prefix in ["open ", "show me ", "show ", "go to ", "the "] where stripped.hasPrefix(prefix) { stripped = String(stripped.dropFirst(prefix.count)) }
        for suffix in [" settings pane", " settings", " preferences", " pane", " page"] where stripped.hasSuffix(suffix) {
            stripped = String(stripped.dropLast(suffix.count))
        }
        if let s = synonyms[stripped] { return s }
        let underscored = stripped.replacingOccurrences(of: " ", with: "_")
        if map[underscored] != nil { return underscored }
        let candidates = Set(synonyms.keys).union(map.keys.map { $0.replacingOccurrences(of: "_", with: " ") })
        if let b = candidates.map({ ($0, Fuzzy.jaroWinkler(stripped, $0)) }).max(by: { $0.1 < $1.1 }), b.1 >= 0.92 {
            return synonyms[b.0] ?? b.0.replacingOccurrences(of: " ", with: "_")
        }
        return nil
    }

    public static func url(for canonical: String) -> URL? {
        guard let target = map[canonical] else { return nil }
        return URL(string: "x-apple.systempreferences:\(target)")
    }
}

extension ToolRegistry {
    func registerSettings() {
        register("settings_open") { args in
            let raw = args.string("pane").flatMap { $0.trimmingCharacters(in: .whitespaces).isEmpty ? nil : $0 } ?? "general"
            var url: URL?
            var canonical = ""
            if raw.hasPrefix("x-apple.systempreferences:") {
                url = URL(string: raw); canonical = "deep_link"
            } else if raw.hasPrefix("com.apple."), raw.lowercased().contains("settings") {
                url = URL(string: "x-apple.systempreferences:\(raw)"); canonical = raw
            } else if let c = SettingsPanes.resolve(raw) {
                url = SettingsPanes.url(for: c); canonical = c
            }
            guard let u = url else {
                throw ToolFailure(.notFound, "no settings pane matches '\(raw)'", extra: ["panes": .strings(SettingsPanes.map.keys.sorted())])
            }
            let label = canonical.replacingOccurrences(of: "_", with: " ")
            if args.dry { return args.wouldDo("open System Settings at \(label)", ["pane": .string(canonical), "url": .string(u.absoluteString)]) }
            guard let settingsURL = NSWorkspace.shared.urlForApplication(withBundleIdentifier: "com.apple.systempreferences") else {
                throw ToolFailure(.failed, "System Settings is not installed")
            }
            let cfg = NSWorkspace.OpenConfiguration()
            cfg.activates = true
            do { _ = try await NSWorkspace.shared.open([u], withApplicationAt: settingsURL, configuration: cfg) } catch {
                throw ToolFailure(.failed, "could not open settings: \(error.localizedDescription)")
            }
            return ToolOutput("Opened System Settings at \(label).", ["pane": .string(canonical), "url": .string(u.absoluteString)])
        }
    }
}
