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
        "icloud": "com.apple.systempreferences.AppleIDSettings?iCloud",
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
        "privacy_reminders": "com.apple.settings.PrivacySecurity.extension?Privacy_Reminders",
        "privacy_speech_recognition": "com.apple.settings.PrivacySecurity.extension?Privacy_SpeechRecognition",
        "privacy_media": "com.apple.settings.PrivacySecurity.extension?Privacy_Media",
        "privacy_motion": "com.apple.settings.PrivacySecurity.extension?Privacy_Motion",
        "privacy_homekit": "com.apple.settings.PrivacySecurity.extension?Privacy_HomeKit",
        "privacy_focus": "com.apple.settings.PrivacySecurity.extension?Privacy_Focus",
        "privacy_passkeys": "com.apple.settings.PrivacySecurity.extension?Privacy_PasskeyAccess",
        "privacy_app_management": "com.apple.settings.PrivacySecurity.extension?Privacy_AppBundles",
        "privacy_remote_desktop": "com.apple.settings.PrivacySecurity.extension?Privacy_RemoteDesktop",
        "privacy_developer_tools": "com.apple.settings.PrivacySecurity.extension?Privacy_DevTools",
        "privacy_advertising": "com.apple.settings.PrivacySecurity.extension?Privacy_Advertising",
        "privacy_analytics": "com.apple.settings.PrivacySecurity.extension?Privacy_Analytics",
        "filevault": "com.apple.settings.PrivacySecurity.extension?FileVault",
        "lockdown_mode": "com.apple.settings.PrivacySecurity.extension?LockdownMode",
        "family": "com.apple.Family-Settings.extension",
        "headphones": "com.apple.HeadphoneSettings",
        "game_controllers": "com.apple.Game-Controller-Settings.extension",
        "coverage": "com.apple.Coverage-Settings.extension",
        "security_improvements": "com.apple.SecurityImprovements-Settings.extension",
        "battery_health": "com.apple.Battery-Settings.extension?batteryhealth",
        "battery_options": "com.apple.Battery-Settings.extension?options",
        "spotlight_search_results": "com.apple.Spotlight-Settings.extension?searchResults",
        "spotlight_privacy": "com.apple.Spotlight-Settings.extension?privacy",
        "time_zone": "com.apple.Date-Time-Settings.extension?TimeZonePref",
        "screen_time_app_limits": "com.apple.Screen-Time-Settings.extension?path=app-limits",
        "screen_time_downtime": "com.apple.Screen-Time-Settings.extension?path=downtime",
        "screen_time_always_allowed": "com.apple.Screen-Time-Settings.extension?path=always-allowed",
        "screen_time_content_privacy": "com.apple.Screen-Time-Settings.extension?path=content-and-privacy",
        "screen_time_communication_limits": "com.apple.Screen-Time-Settings.extension?path=communication-limits",
        "accessibility_display": "com.apple.Accessibility-Settings.extension?display",
        "accessibility_pointer": "com.apple.Accessibility-Settings.extension?pointer",
        "accessibility_zoom": "com.apple.Accessibility-Settings.extension?AX_feature.zoom",
        "accessibility_voiceover": "com.apple.Accessibility-Settings.extension?AX_feature.voiceOver",
        "accessibility_voice_control": "com.apple.Accessibility-Settings.extension?AX_feature.voiceControl",
        "accessibility_switch_control": "com.apple.Accessibility-Settings.extension?AX_feature.switchControl",
        "accessibility_spoken_content": "com.apple.Accessibility-Settings.extension?AX_FEATURE_SPOKENCONTENT",
        "accessibility_captions": "com.apple.Accessibility-Settings.extension?AX_FEATURE_CAPTIONS",
        "accessibility_audio": "com.apple.Accessibility-Settings.extension?AX_FEATURE_AUDIO",
        "accessibility_keyboard": "com.apple.Accessibility-Settings.extension?AX_FEATURE_KEYBOARD",
        "accessibility_shortcut": "com.apple.Accessibility-Settings.extension?AX_FEATURE_SHORTCUT",
    ]

    /// Ids whose pane id was found on disk (macOS 27.0.1, Info.plist of the settings extension) and whose
    /// anchor (the part after `?`) came from the extension's search index or privacy service list but was
    /// not opened and read back. They open the pane at worst. Trial pending.
    public static let anchorsFromIndex: Set<String> = [
        "battery_health", "battery_options", "spotlight_search_results", "spotlight_privacy", "time_zone",
        "screen_time_app_limits", "screen_time_downtime", "screen_time_always_allowed", "screen_time_content_privacy",
        "screen_time_communication_limits", "accessibility_display", "accessibility_pointer", "accessibility_zoom",
        "accessibility_voiceover", "accessibility_voice_control", "accessibility_switch_control",
        "accessibility_spoken_content", "accessibility_captions", "accessibility_audio", "accessibility_keyboard",
        "accessibility_shortcut", "filevault", "lockdown_mode",
    ]

    /// Other extension ids the same pane had on macOS 13 to 15, tried when this Mac does not have the main id.
    static let alternates: [String: [String]] = [
        "com.apple.wifi-settings-extension": ["com.apple.Wi-Fi-Settings.extension", "com.apple.wifi-settings-extension"],
        "com.apple.BluetoothSettings": ["com.apple.Bluetooth-Settings.extension"],
        "com.apple.Desktop-Settings.extension": ["com.apple.Desktop-Settings.extension"],
        "com.apple.ControlCenter-Settings.extension": ["com.apple.ControlCenter-Settings.extension", "com.apple.ControlCenter"],
        "com.apple.Battery-Settings.extension": ["com.apple.Battery-Settings.extension", "com.apple.Battery"],
        "com.apple.Keyboard-Settings.extension": ["com.apple.Keyboard-Settings.extension", "com.apple.Keyboard"],
    ]

    /// Bundle ids of the settings extensions installed on this Mac, read from their Info.plist (cached).
    nonisolated(unsafe) static var installedIDs: Set<String>? = nil

    static func scanInstalled() -> Set<String> {
        if let c = installedIDs { return c }
        var out = Set<String>()
        let root = "/System/Library/ExtensionKit/Extensions"
        for name in (try? FileManager.default.contentsOfDirectory(atPath: root)) ?? [] where name.hasSuffix(".appex") {
            let plist = "\(root)/\(name)/Contents/Info.plist"
            guard let d = NSDictionary(contentsOfFile: plist), let id = d["CFBundleIdentifier"] as? String else { continue }
            out.insert(id)
        }
        installedIDs = out
        return out
    }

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
        "vifi": "wifi", "vi fi": "wifi", "why fi": "wifi", "wi fi settings": "wifi", "wifi settings": "wifi", "wi fi network": "wifi",
        "bluetooth devices": "bluetooth", "airpods": "headphones", "headphones": "headphones", "earphones": "headphones", "earbuds": "headphones",
        "battery health": "battery_health", "battery options": "battery_options", "charging": "battery", "battery percentage": "battery",
        "family": "family", "family sharing": "family", "parental controls": "screen_time", "game controller": "game_controllers",
        "game controllers": "game_controllers", "controllers": "game_controllers", "applecare": "coverage", "warranty": "coverage",
        "screen recording permission": "privacy_screen_recording", "screen recording privacy": "privacy_screen_recording",
        "screen record": "privacy_screen_recording", "screen sharing permission": "privacy_screen_recording",
        "accessibility privacy": "privacy_accessibility", "accessibility access": "privacy_accessibility",
        "location permission": "privacy_location", "location privacy": "privacy_location", "gps": "privacy_location",
        "bluetooth permission": "privacy_bluetooth", "bluetooth privacy": "privacy_bluetooth", "reminders access": "privacy_reminders",
        "calendar access": "privacy_calendars", "calendars access": "privacy_calendars", "speech recognition": "privacy_speech_recognition",
        "app management": "privacy_app_management", "developer tools": "privacy_developer_tools", "remote desktop": "privacy_remote_desktop",
        "advertising": "privacy_advertising", "analytics": "privacy_analytics", "analytics and improvements": "privacy_analytics",
        "filevault": "filevault", "file vault": "filevault", "disk encryption": "filevault", "lockdown mode": "lockdown_mode",
        "passkeys": "privacy_passkeys", "motion and fitness": "privacy_motion", "homekit": "privacy_homekit",
        "display accessibility": "accessibility_display", "accessibility display": "accessibility_display", "reduce motion": "accessibility_display",
        "increase contrast": "accessibility_display", "color filters": "accessibility_display", "zoom accessibility": "accessibility_zoom",
        "voice over": "accessibility_voiceover", "voice control": "accessibility_voice_control", "switch control": "accessibility_switch_control",
        "spoken content": "accessibility_spoken_content", "speak selection": "accessibility_spoken_content", "captions": "accessibility_captions",
        "live captions": "accessibility_captions", "subtitles": "accessibility_captions", "pointer control": "accessibility_pointer",
        "pointer size": "accessibility_pointer", "cursor size": "accessibility_pointer", "accessibility shortcut": "accessibility_shortcut",
        "app limits": "screen_time_app_limits", "downtime": "screen_time_downtime", "always allowed": "screen_time_always_allowed",
        "content and privacy": "screen_time_content_privacy", "communication limits": "screen_time_communication_limits",
        "search results": "spotlight_search_results", "spotlight privacy": "spotlight_privacy",
        "time zone settings": "time_zone", "set time zone": "time_zone", "security improvements": "security_improvements",
        "menu bar settings": "menu_bar", "menu bar items": "menu_bar", "control center settings": "control_center",
        "notification settings": "notifications", "sound settings": "sound", "display settings": "displays",
        "dark mode settings": "appearance", "text size": "accessibility_display",
        "settings": "general", "system settings": "general", "preferences": "general", "system preferences": "general",
    ]

    /// Resolves a spoken or canonical pane name to a canonical id, or nil.
    public static func resolve(_ raw: String) -> String? {
        let key = raw.lowercased().trimmingCharacters(in: .whitespacesAndNewlines)
        if map[key] != nil { return key }
        var stripped = Fuzzy.normalize(key.replacingOccurrences(of: "_", with: " "))
        if let s = synonyms[stripped] { return s }
        for prefix in ["open ", "show me ", "show ", "go to ", "take me to ", "system settings ", "settings for ", "settings ", "the "] where stripped.hasPrefix(prefix) { stripped = String(stripped.dropFirst(prefix.count)) }
        for suffix in [" settings pane", " settings", " preferences", " pane", " page", " section", " tab"] where stripped.hasSuffix(suffix) {
            stripped = String(stripped.dropLast(suffix.count))
        }
        if let s = synonyms[stripped] { return s }
        let underscored = stripped.replacingOccurrences(of: " ", with: "_")
        if map[underscored] != nil { return underscored }
        let candidates = Set(synonyms.keys).union(map.keys.map { $0.replacingOccurrences(of: "_", with: " ") })
        if let b = candidates.map({ ($0, Fuzzy.jaroWinkler(stripped, $0)) }).max(by: { $0.1 < $1.1 }), b.1 >= 0.92 {
            return synonyms[b.0] ?? b.0.replacingOccurrences(of: " ", with: "_")
        }
        // a sound-alike ("blutooth", "notifikations", "baterry"): act only when one canonical id fits
        let alike = Set(candidates.filter { SoundKey.near(stripped, $0) }.map { synonyms[$0] ?? $0.replacingOccurrences(of: " ", with: "_") })
        return alike.count == 1 ? alike.first : nil
    }

    public static func url(for canonical: String, installed: Set<String>? = nil) -> URL? {
        guard var target = map[canonical] else { return nil }
        let parts = target.split(separator: "?", maxSplits: 1).map(String.init)
        let have = installed ?? scanInstalled()
        if !have.isEmpty, !have.contains(parts[0]), let alt = alternates[parts[0]]?.first(where: { have.contains($0) }) {
            target = parts.count > 1 ? "\(alt)?\(parts[1])" : alt
        }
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
            await AppControl.comesForward(AppInfo(name: "System Settings", bundleID: "com.apple.systempreferences", url: settingsURL, pid: nil))
            return ToolOutput("Opened System Settings at \(label).", ["pane": .string(canonical), "url": .string(u.absoluteString), "anchor_verified": .bool(!SettingsPanes.anchorsFromIndex.contains(canonical))])
        }
    }
}
