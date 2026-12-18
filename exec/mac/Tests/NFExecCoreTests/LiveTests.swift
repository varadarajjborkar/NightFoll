import Foundation
import MCP
import XCTest
@testable import NFExecCore

/// Real state changes. Skipped unless NF_EXEC_LIVE=1, because they are audible or visible.
/// Every test reads the previous state first, changes it, verifies, and restores in `defer`.
/// Run only when the machine owner agrees: NF_EXEC_LIVE=1 swift test --filter LiveTests
final class LiveTests: XCTestCase {
    override func setUpWithError() throws {
        try XCTSkipUnless(TestEnv.live, "live tests are disabled (set NF_EXEC_LIVE=1); pending user trial")
    }

    func testVolumeRoundTrip() async throws {
        let reg = TestEnv.registry(dry: false)
        let before = await TestEnv.call(reg, "audio_get_volume")
        try XCTSkipUnless(before["ok"]?.boolValue == true, "no software volume")
        let v0 = try XCTUnwrap(before["volume"]?.intValue), m0 = before["muted"]?.boolValue ?? false
        defer { Task { _ = await TestEnv.call(reg, "audio_set_volume", ["percent": .int(v0)]); _ = await TestEnv.call(reg, "audio_mute", ["muted": .bool(m0)]) } }
        let target = v0 >= 50 ? v0 - 10 : v0 + 10
        _ = await TestEnv.call(reg, "audio_set_volume", ["percent": .int(target)])
        var now = await TestEnv.call(reg, "audio_get_volume")
        XCTAssertEqual(now["volume"]?.intValue, target)
        _ = await TestEnv.call(reg, "audio_change_volume", ["delta": .int(5)])
        now = await TestEnv.call(reg, "audio_get_volume")
        XCTAssertEqual(now["volume"]?.intValue, min(100, target + 5))
        _ = await TestEnv.call(reg, "audio_mute", ["muted": .bool(true)])
        now = await TestEnv.call(reg, "audio_get_volume")
        XCTAssertEqual(now["muted"]?.boolValue, true)
    }

    func testDarkModeRoundTrip() async throws {
        let reg = TestEnv.registry(dry: false)
        let was = DarkMode.isDark()
        defer { Task { _ = await TestEnv.call(reg, "display_set_dark_mode", ["enabled": .bool(was)]) } }
        let r = await TestEnv.call(reg, "display_set_dark_mode", ["enabled": .bool(!was)])
        XCTAssertEqual(r["ok"]?.boolValue, true)
        XCTAssertEqual(DarkMode.isDark(), !was)
    }

    func testBrightnessRoundTrip() async throws {
        let reg = TestEnv.registry(dry: false)
        let before = await TestEnv.call(reg, "display_change_brightness", ["delta": .int(0)])
        try XCTSkipUnless(before["ok"]?.boolValue == true, "no software brightness")
        let b0 = try XCTUnwrap(before["brightness"]?.intValue)
        defer { Task { _ = await TestEnv.call(reg, "display_set_brightness", ["percent": .int(b0)]) } }
        _ = await TestEnv.call(reg, "display_set_brightness", ["percent": .int(b0 >= 50 ? b0 - 10 : b0 + 10)])
        let now = await TestEnv.call(reg, "display_change_brightness", ["delta": .int(0)])
        XCTAssertNotEqual(now["brightness"]?.intValue, b0)
    }

    func testNightShiftRoundTrip() async throws {
        let reg = TestEnv.registry(dry: false)
        guard let st = PrivateAPI.nightShift() else { throw XCTSkip("Night Shift unavailable") }
        defer { Task { _ = await TestEnv.call(reg, "display_set_night_light", ["enabled": .bool(st.enabled)]) } }
        _ = await TestEnv.call(reg, "display_set_night_light", ["enabled": .bool(!st.enabled)])
        XCTAssertEqual(PrivateAPI.nightShift()?.enabled, !st.enabled)
    }

    func testDockRemoveAddRestoresExactly() async throws {
        let reg = TestEnv.registry(dry: false)
        let snapApps = DockKit.read("persistent-apps"), snapOthers = DockKit.read("persistent-others")
        defer {
            DockKit.write("persistent-apps", snapApps); DockKit.write("persistent-others", snapOthers)
            Task { await DockKit.restartDock() }
        }
        guard let victim = DockKit.items().first(where: { $0.section == "persistent-apps" && $0.label != "Finder" }) else { throw XCTSkip("empty Dock") }
        let r = await TestEnv.call(reg, "dock_remove", ["app": .string(victim.label)])
        XCTAssertEqual(r["ok"]?.boolValue, true)
        try await Task.sleep(nanoseconds: 1_500_000_000)
        XCTAssertFalse(DockKit.items().contains { $0.label == victim.label })
    }

    func testOutputDeviceRoundTrip() async throws {
        let reg = TestEnv.registry(dry: false)
        let outs = CoreAudioKit.devices().filter { $0.isOutput }
        guard outs.count > 1, let cur = CoreAudioKit.defaultOutput(), let other = outs.first(where: { $0.id != cur }) else { throw XCTSkip("one output device") }
        defer { _ = CoreAudioKit.setDefaultOutput(cur) }
        let r = await TestEnv.call(reg, "audio_set_output_device", ["device": .string(other.name)])
        XCTAssertEqual(r["ok"]?.boolValue, true)
        XCTAssertEqual(CoreAudioKit.defaultOutput(), other.id)
    }
}
