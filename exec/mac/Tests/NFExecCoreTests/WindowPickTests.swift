import CoreGraphics
import Foundation
import XCTest
@testable import NFExecCore

/// Window lists shaped like the one read on the demo Mac (macOS 27, 1440 x 900): the Dock owns a transparent
/// window the size of the screen at layer 20, the menu bar is a Window Server window at layer 24, the desktop
/// has Finder and wallpaper windows at very negative layers. Nothing here reads the real window server.
final class WindowPickTests: XCTestCase {
    typealias W = WindowProbe.WindowRecord
    let screen = CGRect(x: 0, y: 0, width: 1440, height: 900)
    let cometPid: pid_t = 5001
    let dockPid: pid_t = 644
    let me: pid_t = 9000

    func rec(_ pid: pid_t, _ n: Int, _ layer: Int, _ owner: String, _ r: CGRect, alpha: Double = 1) -> W {
        W(pid: pid, number: n, layer: layer, owner: owner, bounds: r, alpha: alpha)
    }

    /// Front to back, as CGWindowListCopyWindowInfo returns it.
    func demoList(extra: [W] = []) -> [W] {
        extra + [
            rec(100, 10, 24, "Window Server", CGRect(x: 0, y: 0, width: 1440, height: 30)),
            rec(dockPid, 11, 20, "Dock", screen),
            rec(cometPid, 12, 0, "Comet", CGRect(x: 0, y: 30, width: 1440, height: 870)),
            rec(100, 13, -2147483602, "Window Server", CGRect(x: 0, y: 0, width: 1440, height: 76)),
            rec(300, 14, -2147483603, "Finder", screen),
            rec(301, 15, -2147483624, "WindowManager", screen),
            rec(100, 16, -2147483626, "Window Server", screen),
        ]
    }

    func pick(_ p: CGPoint, _ list: [W], ax: [String] = [], front: pid_t? = nil) -> W? {
        WindowProbe.pick(at: p, in: list, displays: [screen], me: me, frontPid: front ?? cometPid, axRoles: { _ in ax })
    }

    func testAClickInTheBrowserSkipsTheDocksFullScreenWindow() {
        let w = pick(CGPoint(x: 710, y: 51), demoList())
        XCTAssertEqual(w?.owner, "Comet", "the log said Dock for every click in Comet")
        XCTAssertEqual(w?.layer, 0)
        XCTAssertEqual(w?.number, 12)
    }

    func testAScrollAtTheMiddleOfTheScreenFindsTheBrowserToo() {
        XCTAssertEqual(pick(CGPoint(x: 720, y: 421), demoList())?.owner, "Comet")
    }

    func testARealDockIconStillGoesToTheDock() {
        let w = pick(CGPoint(x: 700, y: 880), demoList(), ax: ["AXDockItem", "AXList"])
        XCTAssertEqual(w?.owner, "Dock")
        XCTAssertEqual(w?.layer, 20)
    }

    func testTheEmptyDockStripBelowTheWindowIsNotADockClick() {
        // Nothing real under the point: the Dock's window is a see-through sheet, so the app below gets it.
        XCTAssertEqual(pick(CGPoint(x: 700, y: 880), demoList(), ax: ["AXGroup"])?.owner, "Comet")
    }

    func testTheMenuBarStaysTheMenuBarAndIsNeverTheAppBelow() {
        let w = pick(CGPoint(x: 700, y: 12), demoList())
        XCTAssertEqual(w?.owner, "Window Server")
        XCTAssertEqual(w?.layer, 24)
    }

    func testAPopupMenuOfTheFrontAppStays() {
        let menu = rec(cometPid, 20, 101, "Comet", CGRect(x: 300, y: 60, width: 220, height: 300))
        let w = pick(CGPoint(x: 350, y: 100), demoList(extra: [menu]))
        XCTAssertEqual(w?.number, 20)
        XCTAssertEqual(w?.layer, 101)
    }

    func testControlCenterPanelIsAClickTargetButItsFullScreenCatcherIsNot() {
        let catcher = rec(647, 30, 25, "Control Center", screen)
        let panel = rec(647, 31, 25, "Control Center", CGRect(x: 1100, y: 40, width: 320, height: 420))
        // front to back: panel, catcher, then the rest
        let list = demoList(extra: [panel, catcher])
        XCTAssertEqual(pick(CGPoint(x: 1200, y: 200), list)?.number, 31)
        XCTAssertEqual(pick(CGPoint(x: 300, y: 300), list)?.owner, "Comet", "outside the panel the catcher is skipped")
    }

    func testBritishNamedSystemOwnersAreOverlaysToo() {
        let nc = rec(777, 40, 23, "Notification Centre", screen)
        XCTAssertEqual(pick(CGPoint(x: 300, y: 300), demoList(extra: [nc]))?.owner, "Comet")
    }

    func testAFullScreenOverlayOfAnotherAppAboveTheAppLayerIsSkipped() {
        let util = rec(4444, 41, 100, "SomeUtility", screen)
        XCTAssertEqual(pick(CGPoint(x: 300, y: 300), demoList(extra: [util]))?.owner, "Comet")
    }

    func testAFullScreenWindowOfTheFrontAppIsTheTarget() {
        let game = rec(cometPid, 42, 0, "Comet", screen)
        let list = [rec(dockPid, 11, 20, "Dock", screen), game]
        XCTAssertEqual(pick(CGPoint(x: 300, y: 300), list)?.number, 42)
    }

    func testOurOwnOverlayAndInvisibleWindowsNeverCount() {
        let ours = rec(me, 50, 2147483631, "nf-exec-mac", screen)
        let ghost = rec(4445, 51, 3, "Ghost", CGRect(x: 0, y: 0, width: 800, height: 600), alpha: 0.0)
        let w = pick(CGPoint(x: 300, y: 300), demoList(extra: [ours, ghost]))
        XCTAssertEqual(w?.owner, "Comet")
    }

    func testTheDesktopPictureAloneIsNoTarget() {
        let list = [rec(100, 16, -2147483626, "Window Server", screen), rec(301, 15, -2147483624, "WindowManager", screen)]
        XCTAssertNil(pick(CGPoint(x: 300, y: 300), list))
    }

    func testTheAccessibilityLookupRunsOnlyWhenAnOverlayIsOnTop() {
        var asked = 0
        let w = WindowProbe.pick(at: CGPoint(x: 300, y: 300), in: [rec(cometPid, 12, 0, "Comet", screen)], displays: [screen], me: me, frontPid: cometPid,
                                 axRoles: { _ in asked += 1; return [] })
        XCTAssertEqual(w?.owner, "Comet")
        XCTAssertEqual(asked, 0)
        _ = WindowProbe.pick(at: CGPoint(x: 300, y: 300), in: demoList(), displays: [screen], me: me, frontPid: cometPid, axRoles: { _ in asked += 1; return [] })
        XCTAssertEqual(asked, 1, "asked once, however many overlays lie above")
    }

    func testRecordsReadTheWindowServerDictionaries() {
        let d: [String: Any] = [
            kCGWindowOwnerPID as String: NSNumber(value: 644), kCGWindowNumber as String: NSNumber(value: 11),
            kCGWindowLayer as String: NSNumber(value: 20), kCGWindowOwnerName as String: "Dock", kCGWindowAlpha as String: NSNumber(value: 1.0),
            kCGWindowBounds as String: ["X": NSNumber(value: 0), "Y": NSNumber(value: 0), "Width": NSNumber(value: 1440), "Height": NSNumber(value: 900)],
        ]
        let bad: [String: Any] = [kCGWindowOwnerName as String: "NoPid"]
        let r = WindowProbe.records(from: [d, bad])
        XCTAssertEqual(r, [rec(644, 11, 20, "Dock", screen)])
    }

    func testTheProbeEndToEndPicksTheBrowserAndTheRoutePolicyThenReportsWhyPidIsNotUsed() {
        defer { WindowProbe.listOverride = nil; WindowProbe.frontPidOverride = nil; Displays.overrideBounds = nil }
        Displays.overrideBounds = [screen]
        WindowProbe.listOverride = demoList()
        WindowProbe.frontPidOverride = cometPid
        let t = WindowProbe.window(at: CGPoint(x: 710, y: 51))
        XCTAssertEqual(t?.owner, "Comet")
        XCTAssertEqual(t?.layer, 0)
        XCTAssertEqual(t?.isFrontmostApp, true)
        XCTAssertEqual(t?.origin, CGPoint(x: 0, y: 30), "the window's top-left, for the window-local stamp of a Chromium click")
        // an unknown-toolkit native app in front gets the per-process route
        XCTAssertEqual(RoutePolicy.decide(config: CursorConfig(), target: t).route, .pid)
        // the same window as a Chromium browser: honest reason, not "system_layer, Dock"
        var chromium = t!
        chromium.toolkit = .chromium
        let plan = RoutePolicy.decide(config: CursorConfig(), target: chromium)
        XCTAssertEqual(plan.route, .hid)
        XCTAssertEqual(plan.reason, "chromium_drops_pid_events")
        var opted = CursorConfig(); opted.chromiumPid = true
        XCTAssertEqual(RoutePolicy.decide(config: opted, target: chromium).route, .pid)
        XCTAssertEqual(RoutePolicy.decide(config: opted, target: chromium).windowOrigin, CGPoint(x: 0, y: 30))
    }
}

final class ToolkitClassifyTests: XCTestCase {
    func testCometIsChromiumByBundleId() {
        XCTAssertEqual(AppToolkit.classify(bundleID: "ai.perplexity.comet", owner: "Comet", frameworks: []), .chromium)
    }

    func testAChromiumBrowserUnderAnyNameIsFoundByItsFrameworkAndHelpers() {
        let fw = ["Comet Framework.framework", "Comet Helper.app", "Comet Helper (Renderer).app", "Sparkle.framework"]
        XCTAssertEqual(AppToolkit.classify(bundleID: "org.example.newbrowser", owner: "NewBrowser", frameworks: fw), .chromium)
    }

    func testANativeAppWithAFrameworkIsNotChromium() {
        XCTAssertEqual(AppToolkit.classify(bundleID: "com.apple.Notes", owner: "Notes", frameworks: ["Sparkle.framework", "Foo Framework.framework"]), .appkit)
        XCTAssertEqual(AppToolkit.classify(bundleID: "com.microsoft.VSCode", owner: "Code", frameworks: ["Electron Framework.framework", "Code Helper.app"]), .electron)
    }

    /// Helium: not in any list, its helpers inside the framework. Its scrolls and clicks were lost.
    func testAChromiumBrowserIsKnownByWhatIsInItsFramework() throws {
        let app = FileManager.default.temporaryDirectory.appendingPathComponent("nf-\(UUID().uuidString)/New.app")
        defer { try? FileManager.default.removeItem(at: app.deletingLastPathComponent()) }
        let inside = app.appendingPathComponent("Contents/Frameworks/New Framework.framework/Resources")
        try FileManager.default.createDirectory(at: inside, withIntermediateDirectories: true)
        func kind() -> AppToolkit { AppToolkit.classify(bundleID: "net.example.new", owner: "New", frameworks: AppToolkit.frameworks(of: app)) }
        XCTAssertEqual(kind(), .appkit)
        try Data().write(to: inside.appendingPathComponent("icudtl.dat"))
        XCTAssertEqual(kind(), .chromium)
    }
}
