import CoreGraphics
import Foundation
import MCP
import XCTest
@testable import NFExecCore

final class AliasTests: XCTestCase {
    func testNormalize() {
        XCTAssertEqual(Fuzzy.normalize("Google Chrome.app"), "google chrome")
        XCTAssertEqual(Fuzzy.normalize("  The  Calculator App "), "calculator")
        XCTAssertEqual(Fuzzy.normalize("Visual-Studio_Code"), "visual studio code")
        XCTAssertEqual(Fuzzy.squash("Photo Booth"), "photobooth")
    }

    func testAliasTable() {
        XCTAssertEqual(AppAliases.canonical("chrome"), "Google Chrome")
        XCTAssertEqual(AppAliases.canonical("Settings"), "System Settings")
        XCTAssertEqual(AppAliases.canonical("the settings app"), "System Settings")
        XCTAssertEqual(AppAliases.canonical("VS Code"), "Visual Studio Code")
        XCTAssertEqual(AppAliases.canonical("camera"), "Photo Booth")
        XCTAssertEqual(AppAliases.canonical("whats app"), "WhatsApp")
        XCTAssertNil(AppAliases.canonical("zzzz"))
    }

    func testJaroWinkler() {
        XCTAssertEqual(Fuzzy.jaroWinkler("abc", "abc"), 1)
        XCTAssertGreaterThan(Fuzzy.jaroWinkler("whatsap", "whatsapp"), 0.95)
        XCTAssertLessThan(Fuzzy.jaroWinkler("safari", "calculator"), 0.6)
    }

    private func app(_ n: String, _ b: String? = nil, pid: pid_t? = nil) -> AppInfo {
        AppInfo(name: n, bundleID: b ?? "test.\(Fuzzy.squash(n))", url: URL(fileURLWithPath: "/Applications/\(n).app"), pid: pid)
    }

    func testResolveAgainstPool() throws {
        let pool = [app("Google Chrome"), app("System Settings"), app("Visual Studio Code"), app("Photo Booth"), app("Safari"),
                    app("Calculator"), app("WhatsApp"), app("Microsoft Word"), app("Microsoft Excel"), app("Notes")]
        func r(_ q: String) throws -> String { try AppResolver.resolve(q, in: pool).name }
        XCTAssertEqual(try r("chrome"), "Google Chrome")
        XCTAssertEqual(try r("Google"), "Google Chrome")
        XCTAssertEqual(try r("settings"), "System Settings")
        XCTAssertEqual(try r("system settings"), "System Settings")
        XCTAssertEqual(try r("vs code"), "Visual Studio Code")
        XCTAssertEqual(try r("camera"), "Photo Booth")
        XCTAssertEqual(try r("photo booth"), "Photo Booth")
        XCTAssertEqual(try r("whatsapp"), "WhatsApp")
        XCTAssertEqual(try r("whatsap"), "WhatsApp")
        XCTAssertEqual(try r("word"), "Microsoft Word")
        XCTAssertEqual(try r("excel"), "Microsoft Excel")
        XCTAssertEqual(try r("safari"), "Safari")
        XCTAssertEqual(try r("calc"), "Calculator")
        XCTAssertEqual(try r("notes"), "Notes")
    }

    func testResolveNotFoundAndAmbiguous() {
        let pool = [app("Microsoft Word"), app("Microsoft Excel"), app("Safari")]
        XCTAssertThrowsError(try AppResolver.resolve("zzzzzz", in: pool)) {
            XCTAssertEqual(($0 as? ToolFailure)?.code, .notFound)
        }
        XCTAssertThrowsError(try AppResolver.resolve("microsoft", in: pool)) {
            XCTAssertEqual(($0 as? ToolFailure)?.code, .ambiguous)
        }
    }

    func testSystemBackgroundProcessesAreNeverAFuzzyAnswer() {
        // Demo 2026-12-20: "open one server" brought SystemUIServer to the front.
        let sys = AppInfo(name: "SystemUIServer", bundleID: "com.apple.systemuiserver",
                          url: URL(fileURLWithPath: "/System/Library/CoreServices/SystemUIServer.app"), pid: 99)
        let pool = [sys, app("Safari"), app("Notes")]
        XCTAssertThrowsError(try AppResolver.resolve("Server", in: pool)) {
            XCTAssertEqual(($0 as? ToolFailure)?.code, .notFound)
        }
        XCTAssertThrowsError(try AppResolver.resolve("system ui", in: pool))
        XCTAssertEqual(try AppResolver.resolve("SystemUIServer", in: pool).name, "SystemUIServer")
    }

    func testOneOrTwoLettersNeverPrefixMatchAnApp() throws {
        // Demo 2026-12-21: a bare "X" opened Xcode. Short queries find an app only by its exact name.
        let pool = [app("Xcode"), app("Safari"), app("Zoom"), app("Slack"), app("X")]
        XCTAssertEqual(try AppResolver.resolve("X", in: pool).name, "X")
        let without = [app("Xcode"), app("Safari"), app("Zoom"), app("Slack")]
        for q in ["X", "x", "Z", "sa", "Sl"] {
            XCTAssertThrowsError(try AppResolver.resolve(q, in: without), q) {
                XCTAssertEqual(($0 as? ToolFailure)?.code, .notFound)
            }
        }
        XCTAssertEqual(try AppResolver.resolve("zoo", in: without).name, "Zoom")
    }

    func testRunningWinsOverInstalledDuplicate() throws {
        let a = AppInfo(name: "Notes", bundleID: "com.apple.Notes", url: URL(fileURLWithPath: "/System/Applications/Notes.app"), pid: 10)
        let b = AppInfo(name: "Notes Pro", bundleID: "x.notespro", url: URL(fileURLWithPath: "/Applications/Notes Pro.app"), pid: nil)
        XCTAssertEqual(try AppResolver.resolve("notes", in: [b, a]).name, "Notes")
    }
}

final class KeyboardParseTests: XCTestCase {
    func testChords() throws {
        var c = try Keyboard.parse(chord: "cmd+w")
        XCTAssertEqual(c.keyCode, 13); XCTAssertEqual(c.flags, .maskCommand)
        c = try Keyboard.parse(chord: "ctrl+shift+t")
        XCTAssertEqual(c.flags, [.maskControl, .maskShift]); XCTAssertEqual(c.keyCode, 17)
        c = try Keyboard.parse(chord: "Enter"); XCTAssertEqual(c.keyCode, 36); XCTAssertTrue(c.flags.isEmpty)
        c = try Keyboard.parse(chord: "esc"); XCTAssertEqual(c.keyCode, 53)
        c = try Keyboard.parse(chord: "command+option+left"); XCTAssertEqual(c.keyCode, 123); XCTAssertEqual(c.flags, [.maskCommand, .maskAlternate])
        c = try Keyboard.parse(chord: "cmd+plus"); XCTAssertEqual(c.keyCode, 24)
        c = try Keyboard.parse(chord: "cmd++"); XCTAssertEqual(c.keyCode, 24)
        c = try Keyboard.parse(chord: "cmd-shift-4"); XCTAssertEqual(c.keyCode, 21); XCTAssertEqual(c.flags, [.maskCommand, .maskShift])
        c = try Keyboard.parse(chord: "cmd+-"); XCTAssertEqual(c.keyCode, 27)
        c = try Keyboard.parse(chord: "F11"); XCTAssertEqual(c.keyCode, 103)
        c = try Keyboard.parse(chord: "space"); XCTAssertEqual(c.keyCode, 49)
    }

    func testBadChords() {
        for bad in ["", "cmd+shift", "a+b", "cmd+nonsense"] {
            XCTAssertThrowsError(try Keyboard.parse(chord: bad), bad)
        }
    }
}

final class BrowserParseTests: XCTestCase {
    let tabs = [
        BrowserKit.Tab(index: 1, title: "Inbox - Gmail", url: "https://mail.google.com/", active: false),
        BrowserKit.Tab(index: 2, title: "YouTube", url: "https://www.youtube.com/watch?v=1", active: true),
        BrowserKit.Tab(index: 3, title: "GitHub", url: "https://github.com/x/y", active: false),
        BrowserKit.Tab(index: 4, title: "GitHub Issues", url: "https://github.com/x/y/issues", active: false),
    ]

    func testParseTabs() {
        let raw = "1\u{1F}A\u{1F}https://a\u{1F}false\u{1E}2\u{1F}B C\u{1F}https://b\u{1F}true\u{1E}"
        let t = BrowserKit.parseTabs(raw)
        XCTAssertEqual(t.count, 2)
        XCTAssertEqual(t[1].title, "B C"); XCTAssertTrue(t[1].active); XCTAssertEqual(t[0].url, "https://a")
    }

    func testSelect() throws {
        XCTAssertEqual(try BrowserKit.select(tabs, index: 3, match: nil).first?.title, "GitHub")
        XCTAssertEqual(try BrowserKit.select(tabs, index: -1, match: nil).first?.index, 4)
        XCTAssertEqual(try BrowserKit.select(tabs, index: nil, match: "youtube").first?.index, 2)
        XCTAssertEqual(try BrowserKit.select(tabs, index: nil, match: "github.com").count, 2)
        XCTAssertEqual(try BrowserKit.select(tabs, index: nil, match: nil).first?.index, 2)
        XCTAssertThrowsError(try BrowserKit.select(tabs, index: 9, match: nil))
        XCTAssertThrowsError(try BrowserKit.select(tabs, index: nil, match: "twitter")) {
            XCTAssertEqual(($0 as? ToolFailure)?.code, .notFound)
        }
    }

    func testRelativeTabs() throws {
        XCTAssertEqual(try BrowserKit.relative(tabs, "next").index, 3)
        XCTAssertEqual(try BrowserKit.relative(tabs, "previous").index, 1)
        let last = tabs.map { BrowserKit.Tab(index: $0.index, title: $0.title, url: $0.url, active: $0.index == 4) }
        XCTAssertEqual(try BrowserKit.relative(last, "next").index, 1)
        let first = tabs.map { BrowserKit.Tab(index: $0.index, title: $0.title, url: $0.url, active: $0.index == 1) }
        XCTAssertEqual(try BrowserKit.relative(first, "previous").index, 4)
        XCTAssertThrowsError(try BrowserKit.relative([], "next"))
        XCTAssertThrowsError(try BrowserKit.relative(tabs, "sideways"))
    }

    func testNormalizeURL() throws {
        XCTAssertEqual(try BrowserKit.normalizeURL("youtube.com").absoluteString, "https://youtube.com")
        XCTAssertEqual(try BrowserKit.normalizeURL("https://a.b/c?d=1").absoluteString, "https://a.b/c?d=1")
        XCTAssertTrue(try BrowserKit.normalizeURL("best pizza near me").absoluteString.hasPrefix("https://www.google.com/search?q=best"))
        XCTAssertThrowsError(try BrowserKit.normalizeURL("javascript:alert(1)"))
        XCTAssertThrowsError(try BrowserKit.normalizeURL(""))
    }
}

final class SettingsPaneTests: XCTestCase {
    func testResolution() {
        XCTAssertEqual(SettingsPanes.resolve("bluetooth"), "bluetooth")
        XCTAssertEqual(SettingsPanes.resolve("Wi-Fi"), "wifi")
        XCTAssertEqual(SettingsPanes.resolve("privacy_camera"), "privacy_camera")
        XCTAssertEqual(SettingsPanes.resolve("camera permissions"), "privacy_camera")
        XCTAssertEqual(SettingsPanes.resolve("dark mode"), "appearance")
        XCTAssertEqual(SettingsPanes.resolve("the sound settings"), "sound")
        XCTAssertEqual(SettingsPanes.resolve("open display settings"), "displays")
        XCTAssertEqual(SettingsPanes.resolve("software update"), "software_update")
        XCTAssertEqual(SettingsPanes.resolve("blutooth"), "bluetooth")
        XCTAssertNil(SettingsPanes.resolve("flux capacitor"))
    }

    func testEveryCanonicalPaneHasAURL() {
        for key in SettingsPanes.map.keys { XCTAssertNotNil(SettingsPanes.url(for: key), key) }
        for id in ["bluetooth", "wifi", "displays", "sound", "notifications", "focus", "battery", "keyboard", "mouse", "trackpad", "privacy",
                   "privacy_camera", "privacy_microphone", "privacy_screen_recording", "accessibility", "appearance", "desktop_dock",
                   "general", "software_update", "storage", "users", "date_time", "language_region", "printers", "network"] {
            XCTAssertNotNil(SettingsPanes.map[id], "spec pane \(id) is missing")
        }
    }
}

final class DockMatchTests: XCTestCase {
    let items = [
        DockItem(section: "persistent-apps", index: 0, label: "Google Chrome", bundleID: "com.google.Chrome", path: "/Applications/Google Chrome.app"),
        DockItem(section: "persistent-apps", index: 1, label: "Safari", bundleID: "com.apple.Safari", path: "/Applications/Safari.app"),
        DockItem(section: "persistent-apps", index: 2, label: "Visual Studio Code", bundleID: "com.microsoft.VSCode", path: "/Applications/Visual Studio Code.app"),
        DockItem(section: "persistent-apps", index: 3, label: "System Settings", bundleID: "com.apple.systempreferences", path: "/System/Applications/System Settings.app"),
    ]

    func testMatches() throws {
        XCTAssertEqual(try DockKit.match("chrome", in: items).label, "Google Chrome")
        XCTAssertEqual(try DockKit.match("safari", in: items).label, "Safari")
        XCTAssertEqual(try DockKit.match("vs code", in: items).label, "Visual Studio Code")
        XCTAssertEqual(try DockKit.match("settings", in: items).label, "System Settings")
        XCTAssertThrowsError(try DockKit.match("slack", in: items)) { XCTAssertEqual(($0 as? ToolFailure)?.code, .notFound) }
    }
}

final class MiscParseTests: XCTestCase {
    func testDryRunNeverChangesVolume() async throws {
        let reg = TestEnv.registry(dry: true)
        let before = await TestEnv.call(reg, "audio_get_volume")
        guard before["ok"]?.boolValue == true else { return }
        let v = before["volume"]?.intValue ?? 0
        let target = v >= 50 ? v - 10 : v + 10
        let r = await TestEnv.call(reg, "audio_set_volume", ["percent": .int(target)])
        XCTAssertEqual(r["dry_run"]?.boolValue, true)
        let after = await TestEnv.call(reg, "audio_get_volume")
        XCTAssertEqual(after["volume"]?.intValue, v)
    }

    func testEveryMutatingToolHasADryRun() async throws {
        let reg = TestEnv.registry(dry: true)
        let probes: [(String, [String: Value])] = [
            ("audio_set_volume", ["percent": .int(30)]), ("audio_change_volume", ["delta": .int(-5)]), ("audio_mute", ["muted": .bool(true)]),
            ("display_set_brightness", ["percent": .int(50)]), ("display_change_brightness", ["delta": .int(-5)]),
            ("display_set_dark_mode", ["enabled": .bool(true)]), ("display_set_night_light", ["enabled": .bool(true)]),
            ("system_toggle", ["feature": "wifi", "enabled": .bool(false)]), ("system_toggle", ["feature": "bluetooth", "enabled": .bool(false)]),
            ("system_toggle", ["feature": "airplane_mode", "enabled": .bool(true)]), ("system_lock", [:]), ("system_sleep", [:]),
            ("system_screenshot", [:]), ("settings_open", ["pane": "bluetooth"]), ("media_play_pause", [:]), ("media_next", [:]),
            ("media_previous", [:]), ("camera_open", [:]), ("file_open", ["path": "/tmp"]), ("file_reveal", ["path": "/tmp"]),
            ("browser_open_url", ["url": "example.com"]), ("browser_tab_new", ["url": "example.com"]),
            ("ui_click", ["x": .int(5), "y": .int(5)]), ("ui_type", ["text": "hi"]), ("ui_key", ["chord": "cmd+w"]), ("ui_scroll", ["dy": .int(3)]),
        ]
        for (name, args) in probes {
            let r = await TestEnv.call(reg, name, args)
            if r["ok"]?.boolValue == true {
                // A tool that finds nothing to change (already in the requested state) may report changed:false.
                XCTAssertTrue(r["dry_run"]?.boolValue == true || r["changed"]?.boolValue == false, "\(name) did not report dry_run: \(r)")
            } else {
                // Only unsupported hardware may fail in dry-run (for example no brightness on a desktop).
                XCTAssertEqual(r["error"]?.objectValue?["code"]?.stringValue, "unsupported", "\(name): \(r)")
            }
        }
    }
}

final class ToggleStateTests: XCTestCase {
    func testFocusAssertions() {
        let on = #"{"data":[{"storeAssertionRecords":[{"assertionUUID":"x"}]}]}"#
        let off = #"{"data":[{"storeAssertionRecords":[]}]}"#
        XCTAssertEqual(ToggleState.parseFocusAssertions(Data(on.utf8)), true)
        XCTAssertEqual(ToggleState.parseFocusAssertions(Data(off.utf8)), false)
        XCTAssertNil(ToggleState.parseFocusAssertions(Data("not json".utf8)))
    }

    func testAirplane() {
        XCTAssertEqual(ToggleState.airplane(wifi: false, bluetooth: false, restorePending: false), true)
        XCTAssertEqual(ToggleState.airplane(wifi: true, bluetooth: false, restorePending: false), false)
        XCTAssertEqual(ToggleState.airplane(wifi: true, bluetooth: true, restorePending: true), true)
        XCTAssertNil(ToggleState.airplane(wifi: nil, bluetooth: false, restorePending: false))
    }
}

final class WindowChoiceTests: XCTestCase {
    func testSameFrameToleratesAFewPoints() {
        let a = CGRect(x: 10, y: 20, width: 800, height: 600)
        XCTAssertTrue(WindowTools.sameFrame(a, CGRect(x: 12, y: 18, width: 803, height: 598)))
        XCTAssertFalse(WindowTools.sameFrame(a, CGRect(x: 10, y: 20, width: 900, height: 600)))
        XCTAssertFalse(WindowTools.sameFrame(a, CGRect(x: 50, y: 20, width: 800, height: 600)))
    }

    func testSpokenAddressMatchesTheTabTitleWithoutItsDomainEnding() throws {
        let tabs = [
            BrowserKit.Tab(index: 1, title: "Google", url: "", active: false),
            BrowserKit.Tab(index: 2, title: "Instagram", url: "", active: true),
        ]
        XCTAssertEqual(try BrowserAX.select(tabs, index: nil, match: "instagram dot com").map(\.index), [2])
        XCTAssertEqual(try BrowserAX.select(tabs, index: nil, match: "Instagram").map(\.index), [2])
        XCTAssertEqual(try BrowserAX.select(tabs, index: 1, match: nil).map(\.index), [1])
        XCTAssertThrowsError(try BrowserAX.select(tabs, index: nil, match: "reddit dot com"))
    }
}

final class FrameSanityTests: XCTestCase {
    func testAFrameNoScreenHasIsDropped() {
        XCTAssertNotNil(CGRect(x: -40, y: -75, width: 800, height: 600).sane)
        XCTAssertNil(CGRect(x: CGFloat.infinity, y: 0, width: 1, height: 1).sane)
        XCTAssertNil(CGRect(x: 0, y: 0, width: CGFloat.greatestFiniteMagnitude, height: 1).sane)
        XCTAssertNil(CGRect(x: 0, y: CGFloat.nan, width: 1, height: 1).sane)
    }
}
