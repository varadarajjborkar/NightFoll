import CoreGraphics
import Foundation
import MCP
import XCTest
@testable import NFExecCore

/// A backend that posts nothing: it records what would have been posted and where the pointer would be.
final class MockBackend: PointerBackend {
    let isReal = false
    struct Pid { var event: CGEvent; var pid: pid_t; var skylight: Bool }
    private(set) var pidPosts: [Pid] = []
    private(set) var hidPosts: [CGEvent] = []
    private(set) var warps: [CGPoint] = []
    private(set) var associations: [Bool] = []
    private(set) var sleeps: [Int] = []
    var pointer = CGPoint(x: 500, y: 400)
    var clock = 100.0
    /// Seconds since the user moved the mouse; `activeUntil` makes it small until that clock time.
    var idleSeconds = 100.0
    var activeUntil: Double?

    func post(_ event: CGEvent, toPid pid: pid_t, skylight: Bool) { pidPosts.append(Pid(event: event, pid: pid, skylight: skylight)) }
    func postHID(_ event: CGEvent) {
        hidPosts.append(event)
        pointer = event.location  // a HID event moves the real pointer
    }
    func pointerLocation() -> CGPoint { pointer }
    func warp(to p: CGPoint) { warps.append(p); pointer = p }
    func associateMouseAndCursor(_ on: Bool) { associations.append(on) }
    func secondsSinceUserMouse() -> Double {
        if let t = activeUntil, clock < t { return 0.05 }
        return idleSeconds
    }
    func now() -> Double { clock }
    func sleep(ms: Int) { sleeps.append(ms); clock += Double(ms) / 1000 }
}

/// A cursor renderer that records calls and draws nothing.
final class RecordingCursor: CursorRenderer {
    enum Op: Equatable {
        case glide(CGPoint, Int), follow(CGPoint), press(CGPoint), release(CGPoint), pulse(CGPoint), touch(Int), hide, caption(String, CGPoint, Int), busy(Bool, CGPoint), lead(CGPoint, Int), sweep(CGPoint, Int, Int)
    }
    private(set) var ops: [Op] = []
    private(set) var position: CGPoint?
    func glide(to p: CGPoint, durationMs: Int) { position = p; ops.append(.glide(p, durationMs)) }
    func lead(to p: CGPoint, durationMs: Int) { position = p; ops.append(.lead(p, durationMs)) }
    func sweep(at p: CGPoint, dx: Int, dy: Int) { position = p; ops.append(.sweep(p, dx, dy)) }
    func follow(to p: CGPoint) { position = p; ops.append(.follow(p)) }
    func press(at p: CGPoint) { position = p; ops.append(.press(p)) }
    func release(at p: CGPoint) { position = p; ops.append(.release(p)) }
    func pulse(at p: CGPoint) { position = p; ops.append(.pulse(p)) }
    func touch(idleMs: Int) { ops.append(.touch(idleMs)) }
    func hide() { ops.append(.hide) }
    func showCaption(_ text: String, at p: CGPoint, holdMs: Int) { if position == nil { position = p }; ops.append(.caption(text, p, holdMs)) }
    func busy(_ on: Bool, at p: CGPoint) { ops.append(.busy(on, p)) }
}

func appWindow(pid: pid_t = 4242, toolkit: AppToolkit = .appkit, layer: Int = 0, front: Bool = true, owner: String = "Notes") -> PointerTargetWindow {
    PointerTargetWindow(pid: pid, windowNumber: 777, layer: layer, owner: owner, toolkit: toolkit, isFrontmostApp: front)
}

final class CursorLeadTests: XCTestCase {
    func testTheCursorSetsOffAndTheActionNeedNotWaitForAllOfTheWay() {
        let cursor = AgentCursor(), r = RecordingCursor()
        cursor.configure(CursorConfig(), renderer: r)
        r.follow(to: CGPoint(x: 0, y: 0))
        let t = Date()
        cursor.lead(to: CGPoint(x: 900, y: 0))
        XCTAssertEqual(r.ops.suffix(2), [.lead(CGPoint(x: 900, y: 0), 420), .touch(4000)])
        XCTAssertLessThan(Date().timeIntervalSince(t), 0.4)
    }

    func testAScrollSweepsTheWayThePageGoes() {
        let r = RecordingCursor(), p = CGPoint(x: 5, y: 5)
        let s = CursorSink(base: RecordingSink(), renderer: r, idleMs: 100)
        s.post(.mouseMove(p, []))
        s.post(.scroll(dy: -300, dx: 0))
        XCTAssertEqual(r.ops.last, .sweep(p, 0, 300))
    }

    func testOnlyWhatHasNoPointerOfItsOwnIsLed() {
        XCTAssertTrue(CursorGuide.movesByItself("ui_click"))
        XCTAssertFalse(CursorGuide.movesByItself("browser_tab_switch"))
        XCTAssertEqual(GuideText.plain("\u{200E}Chat "), "chat")
    }
}

final class BusyMarkTests: XCTestCase {
    func testTheMarkFollowsTheCursorSettingAndNotTheCaptionOne() {
        let cursor = AgentCursor()
        let r = RecordingCursor()
        var c = CursorConfig()
        c.caption = false
        cursor.configure(c, renderer: r)
        r.follow(to: CGPoint(x: 40, y: 50))
        cursor.busy(true)
        cursor.busy(false)
        XCTAssertEqual(r.ops.suffix(2), [.busy(true, CGPoint(x: 40, y: 50)), .busy(false, CGPoint(x: 40, y: 50))])
        c.enabled = false
        cursor.configure(c, renderer: r)
        cursor.busy(true)
        XCTAssertEqual(r.ops.count, 3)
    }
}

final class CursorConfigTests: XCTestCase {
    func testDefaults() {
        let c = CursorConfig()
        XCTAssertTrue(c.enabled)
        XCTAssertEqual(c.glideMs, 420)
        XCTAssertEqual(c.idleFadeMs, 4000)
        XCTAssertEqual(c.route, .auto)
        XCTAssertFalse(c.chromiumPid)
        XCTAssertFalse(c.backgroundPid)
    }

    func testEnvironmentOverrides() {
        let c = CursorConfig.fromEnvironment([
            "NIGHTFOLL_AGENT_CURSOR": "0", "NIGHTFOLL_CURSOR_MS": "999", "NIGHTFOLL_CURSOR_IDLE_MS": "100",
            "NIGHTFOLL_INPUT_ROUTE": " HID ", "NIGHTFOLL_CURSOR_CHROMIUM_PID": "1", "NIGHTFOLL_CURSOR_BACKGROUND_PID": "true",
            "NIGHTFOLL_CURSOR_HID_FREEZE": "yes",
        ])
        XCTAssertFalse(c.enabled)
        XCTAssertEqual(c.glideMs, 800, "clamped")
        XCTAssertEqual(c.idleFadeMs, 300, "clamped")
        XCTAssertEqual(c.route, .hid)
        XCTAssertTrue(c.chromiumPid && c.backgroundPid && c.hidFreeze)
        let bad = CursorConfig.fromEnvironment(["NIGHTFOLL_INPUT_ROUTE": "teleport", "NIGHTFOLL_AGENT_CURSOR": "maybe", "NIGHTFOLL_CURSOR_MS": "x"])
        XCTAssertEqual(bad, CursorConfig(), "unreadable values keep the defaults")
    }

    func testSwitchingTheCursorOffRestoresTheOldRouteUnlessOneWasChosen() {
        var c = CursorConfig()
        c.enabled = false
        XCTAssertEqual(c.effectiveRoute, .legacy)
        c.route = .pid
        XCTAssertEqual(c.effectiveRoute, .pid)
        c.enabled = true
        c.route = .auto
        XCTAssertEqual(c.effectiveRoute, .auto)
    }

    func testTheOverlayIsNeverInstalledUnderTestsOrInDryRun() {
        XCTAssertFalse(AgentCursorSetup.start(dryRun: true, environment: [:]))
        XCTAssertFalse(AgentCursorSetup.start(dryRun: false, environment: ["XCTestConfigurationFilePath": "x"]))
        XCTAssertFalse(AgentCursorSetup.start(dryRun: false, environment: ["NIGHTFOLL_AGENT_CURSOR": "0"]))
        AgentCursor.shared.configure(CursorConfig())
    }
}

final class CursorMotionTests: XCTestCase {
    func testGlideTimeScalesWithDistanceAndStaysUnderTheBudget() {
        XCTAssertEqual(CursorMotion.glideMs(distance: 3, configured: 160), 0, "a hop under 6 points needs no glide")
        XCTAssertEqual(CursorMotion.glideMs(distance: 450, configured: 420), 294)
        XCTAssertEqual(CursorMotion.glideMs(distance: 5000, configured: 420), 420)
        XCTAssertEqual(CursorMotion.glideMs(distance: 5000, configured: 900), 700, "never above 700 ms")
        XCTAssertEqual(CursorMotion.glideMs(distance: 500, configured: 0), 0, "0 turns the glide off")
        XCTAssertGreaterThanOrEqual(CursorMotion.glideMs(distance: 10, configured: 420), 120)
        // The way is a slight arc, and a short hop is straight.
        XCTAssertNil(CursorMotion.bend(CGPoint(x: 0, y: 0), CGPoint(x: 40, y: 0)))
        XCTAssertEqual(CursorMotion.bend(CGPoint(x: 0, y: 100), CGPoint(x: 400, y: 100))?.y ?? 0, 52, accuracy: 1)
    }

    func testEaseOutIsMonotonicAndFastAtFirst() {
        XCTAssertEqual(CursorMotion.easeOut(0), 0)
        XCTAssertEqual(CursorMotion.easeOut(1), 1)
        XCTAssertGreaterThan(CursorMotion.easeOut(0.5), 0.8)
        var last = 0.0
        for i in 0...20 {
            let v = CursorMotion.easeOut(Double(i) / 20)
            XCTAssertGreaterThanOrEqual(v, last)
            last = v
        }
    }
}

final class RoutePolicyTests: XCTestCase {
    func decide(_ t: PointerTargetWindow?, _ edit: (inout CursorConfig) -> Void = { _ in }) -> PointerPlan {
        var c = CursorConfig()
        edit(&c)
        return RoutePolicy.decide(config: c, target: t)
    }

    func testAppKitAppInFrontGetsPerProcessEvents() {
        let p = decide(appWindow())
        XCTAssertEqual(p.route, .pid)
        XCTAssertEqual(p.pid, 4242)
        XCTAssertEqual(p.windowNumber, 777)
        XCTAssertFalse(p.skylight)
        XCTAssertEqual(p.reason, "pid_ok")
    }

    func testAppsThatIgnorePidEventsFallBackToTheHIDPointer() {
        XCTAssertEqual(decide(appWindow(toolkit: .chromium)).reason, "chromium_drops_pid_events")
        XCTAssertEqual(decide(appWindow(toolkit: .electron)).route, .hid)
        XCTAssertEqual(decide(appWindow(toolkit: .canvas)).reason, "canvas_app")
        XCTAssertEqual(decide(appWindow(toolkit: .system, owner: "Dock")).reason, "system_app")
        XCTAssertEqual(decide(appWindow(layer: 101)).reason, "system_layer", "menus and the menu bar")
        XCTAssertEqual(decide(nil).reason, "no_window_under_point")
        XCTAssertEqual(decide(appWindow(front: false)).reason, "background_app")
    }

    func testChromiumPerProcessIsOptInAndUsesSkyLight() {
        let p = decide(appWindow(toolkit: .chromium)) { $0.chromiumPid = true }
        XCTAssertEqual(p.route, .pid)
        XCTAssertTrue(p.skylight)
    }

    func testBackgroundAppsCanBeSwitchedOn() {
        XCTAssertEqual(decide(appWindow(front: false)) { $0.backgroundPid = true }.route, .pid)
    }

    func testForcedRoutes() {
        XCTAssertEqual(decide(appWindow()) { $0.route = .hid }.route, .hid)
        XCTAssertEqual(decide(appWindow(toolkit: .canvas)) { $0.route = .pid }.route, .pid, "forced pid ignores the app profile")
        XCTAssertEqual(decide(nil) { $0.route = .pid }.route, .hid, "nothing to send to")
        XCTAssertEqual(decide(appWindow()) { $0.route = .legacy }.route, .legacy)
        XCTAssertEqual(decide(appWindow()) { $0.enabled = false }.route, .legacy, "cursor off is the old behaviour")
    }

    func testToolkitClassification() {
        func k(_ id: String?, _ frameworks: [String] = [], owner: String? = nil) -> AppToolkit {
            AppToolkit.classify(bundleID: id, owner: owner, frameworks: frameworks)
        }
        XCTAssertEqual(k("com.google.Chrome"), .chromium)
        XCTAssertEqual(k("com.google.Chrome.beta"), .chromium)
        XCTAssertEqual(k("company.thebrowser.Browser"), .chromium)
        XCTAssertEqual(k("com.tinyspeck.slackmacgap", ["Electron Framework.framework", "Squirrel.framework"]), .electron)
        XCTAssertEqual(k("com.example.game", ["SDL2.framework"]), .canvas)
        XCTAssertEqual(k("org.blenderfoundation.blender"), .canvas)
        XCTAssertEqual(k("com.apple.dock", owner: "Dock"), .system)
        XCTAssertEqual(k("com.apple.Notes"), .appkit)
        XCTAssertEqual(k("com.apple.Safari"), .appkit)
        XCTAssertEqual(k(nil), .appkit)
    }

    func testAccessibilityChoicePicksTheInnermostPressableControl() {
        let label = SnapCandidate(role: "AXStaticText", label: "OK", frame: CGRect(x: 10, y: 10, width: 20, height: 10))
        let button = SnapCandidate(role: "AXButton", label: "OK", frame: CGRect(x: 0, y: 0, width: 60, height: 30))
        let group = SnapCandidate(role: "AXGroup", label: "", frame: CGRect(x: 0, y: 0, width: 300, height: 200))
        XCTAssertEqual(AXRoute.choose([label, button, group], at: CGPoint(x: 15, y: 12)), button)
        XCTAssertNil(AXRoute.choose([label, group], at: CGPoint(x: 15, y: 12)), "text and containers are not pressed")
        XCTAssertNil(AXRoute.choose([button], at: CGPoint(x: 100, y: 100)), "the point must be inside the control")
        var off = button
        off.enabled = false
        XCTAssertNil(AXRoute.choose([off], at: CGPoint(x: 15, y: 12)))
        let huge = SnapCandidate(role: "AXButton", label: "", frame: CGRect(x: 0, y: 0, width: 900, height: 600))
        XCTAssertNil(AXRoute.choose([huge], at: CGPoint(x: 15, y: 12)), "a huge pressable is a container")
    }
}

final class UserActivityTests: XCTestCase {
    func testTheUserIsMovingOnlyWhenTheLastMouseEventWasNotOurs() {
        XCTAssertFalse(UserActivity.isMoving(secondsSinceMouse: 5, sinceOurPost: nil))
        XCTAssertTrue(UserActivity.isMoving(secondsSinceMouse: 0.1, sinceOurPost: nil))
        XCTAssertFalse(UserActivity.isMoving(secondsSinceMouse: 0.1, sinceOurPost: 0.12), "that event was our own post")
        XCTAssertFalse(UserActivity.isMoving(secondsSinceMouse: 0.1, sinceOurPost: 0.1))
        XCTAssertTrue(UserActivity.isMoving(secondsSinceMouse: 0.1, sinceOurPost: 5), "newer than our last post: the user")
    }

    func testWaitsUntilTheUserStopsThenGoes() {
        let b = MockBackend()
        b.activeUntil = b.clock + 0.1
        let r = UserActivity.waitUntilIdle(backend: b, sinceOurPost: { nil })
        XCTAssertFalse(r.stillMoving)
        XCTAssertEqual(r.waitedMs, 100)
        XCTAssertEqual(b.sleeps, [25, 25, 25, 25])
    }

    func testGivesUpAfterAboutFourHundredMilliseconds() {
        let b = MockBackend()
        b.activeUntil = b.clock + 60
        let r = UserActivity.waitUntilIdle(backend: b, sinceOurPost: { nil })
        XCTAssertTrue(r.stillMoving)
        XCTAssertEqual(r.waitedMs, 400)
    }

    func testAnIdleUserIsNotWaitedFor() {
        let b = MockBackend()
        XCTAssertEqual(UserActivity.waitUntilIdle(backend: b, sinceOurPost: { nil }).waitedMs, 0)
        XCTAssertTrue(b.sleeps.isEmpty)
    }
}

final class HIDRestoreTests: XCTestCase {
    func testThePointerIsPutBackAfterTheBody() {
        let b = MockBackend()
        b.pointer = CGPoint(x: 321, y: 123)
        let (_, rep) = HIDRestore.run(backend: b, sinceOurPost: { nil }) {
            b.pointer = CGPoint(x: 900, y: 700)  // the gesture moved the real pointer
        }
        XCTAssertEqual(rep.restoredTo, CGPoint(x: 321, y: 123))
        XCTAssertEqual(b.pointer, CGPoint(x: 321, y: 123))
        XCTAssertEqual(b.warps, [CGPoint(x: 321, y: 123)])
        XCTAssertEqual(b.hidPosts.count, 1, "one mouseMoved so apps under the pointer update")
        XCTAssertEqual(b.hidPosts.first?.type, .mouseMoved)
        XCTAssertTrue(b.associations.isEmpty, "the mouse is not frozen unless asked")
    }

    func testFreezeBracketsTheBodyAndAlwaysReassociates() {
        let b = MockBackend()
        _ = HIDRestore.run(backend: b, sinceOurPost: { nil }, freeze: true) {}
        XCTAssertEqual(b.associations, [false, true])
    }

    func testRestoresEvenWhenTheBodyThrows() {
        struct Boom: Error {}
        let b = MockBackend()
        b.pointer = CGPoint(x: 5, y: 6)
        XCTAssertThrowsError(try HIDRestore.run(backend: b, sinceOurPost: { nil }, freeze: true) { throw Boom() })
        XCTAssertEqual(b.warps, [CGPoint(x: 5, y: 6)])
        XCTAssertEqual(b.associations.last, true)
    }
}

/// Runs gestures through a real `SystemSink` on a mock backend: events are built for real and posted nowhere.
class RoutedInputTestCase: XCTestCase {
    var backend = MockBackend()
    var cursor = RecordingCursor()
    private var savedSink: EventSink!
    private var savedBackend: PointerBackend!

    override func setUp() {
        super.setUp()
        savedSink = InputSystem.sink
        savedBackend = InputSystem.backend
        backend = MockBackend()
        cursor = RecordingCursor()
        InputSystem.noteHIDPost(nil)
        InputSystem.backend = backend
        InputSystem.sink = SystemSink(backend: backend)
        AgentCursor.shared.configure(CursorConfig(), renderer: cursor)
        Displays.overrideBounds = [CGRect(x: 0, y: 0, width: 1000, height: 800)]
        WindowProbe.override = { _ in appWindow() }
    }

    override func tearDown() {
        InputSystem.sink = savedSink
        InputSystem.backend = savedBackend
        AgentCursor.shared.configure(CursorConfig(), renderer: NullCursorRenderer())
        Displays.overrideBounds = nil
        WindowProbe.override = nil
        super.tearDown()
    }

    func configure(_ edit: (inout CursorConfig) -> Void) {
        var c = CursorConfig()
        edit(&c)
        AgentCursor.shared.configure(c)
    }

    var pidTypes: [CGEventType] { backend.pidPosts.map(\.event.type) }
}

final class PidRouteTests: RoutedInputTestCase {
    func testAClickGoesToTheAppAndTheUsersPointerNeverMoves() throws {
        let before = backend.pointer
        let r = try Mouse.click(at: CGPoint(x: 120, y: 340))
        XCTAssertEqual(r.route, .pid)
        XCTAssertEqual(pidTypes, [.mouseMoved, .leftMouseDown, .leftMouseUp])
        XCTAssertTrue(backend.pidPosts.allSatisfy { $0.pid == 4242 && !$0.skylight })
        XCTAssertTrue(backend.pidPosts.allSatisfy { $0.event.location == CGPoint(x: 120, y: 340) }, "the event carries the target point")
        XCTAssertEqual(backend.pidPosts[1].event.getIntegerValueField(.mouseEventWindowUnderMousePointer), 777)
        XCTAssertEqual(backend.pidPosts[1].event.getIntegerValueField(.mouseEventClickState), 1)
        XCTAssertTrue(backend.hidPosts.isEmpty, "nothing reached the HID stream")
        XCTAssertTrue(backend.warps.isEmpty)
        XCTAssertEqual(backend.pointer, before)
    }

    func testTheAgentCursorGlidesFirstThenPressesAndReleases() throws {
        try Mouse.click(at: CGPoint(x: 300, y: 300))
        guard case .glide(let p, let ms) = cursor.ops.first else { return XCTFail("first op must be the glide: \(cursor.ops)") }
        XCTAssertEqual(p, CGPoint(x: 300, y: 300))
        XCTAssertGreaterThan(ms, 0)
        XCTAssertLessThanOrEqual(ms, CursorMotion.longest)
        let rest = cursor.ops.dropFirst()
        XCTAssertTrue(rest.contains(.press(CGPoint(x: 300, y: 300))))
        let pressAt = rest.firstIndex(of: .press(CGPoint(x: 300, y: 300)))!
        let releaseAt = rest.firstIndex(of: .release(CGPoint(x: 300, y: 300)))!
        XCTAssertLessThan(pressAt, releaseAt)
    }

    func testAScrollCarriesAPosition() throws {
        let r = try Mouse.scroll(dx: 0, dy: 120, at: CGPoint(x: 250, y: 260))
        XCTAssertEqual(r.route, .pid)
        let wheel = try XCTUnwrap(backend.pidPosts.last { $0.event.type == .scrollWheel })
        XCTAssertEqual(wheel.event.location, CGPoint(x: 250, y: 260))
        XCTAssertEqual(wheel.pid, 4242)
        XCTAssertTrue(backend.hidPosts.isEmpty)
    }

    func testADragIsPerProcessWithAHeldButton() throws {
        configure { $0.route = .pid }
        let r = try Mouse.drag(from: CGPoint(x: 100, y: 100), to: CGPoint(x: 300, y: 100), path: [], button: "left", flags: [], durationMs: 100, holdMs: 0)
        XCTAssertEqual(r.route, .pid)
        XCTAssertEqual(pidTypes.first, .mouseMoved)
        XCTAssertEqual(pidTypes.filter { $0 == .leftMouseDown }.count, 1)
        XCTAssertEqual(pidTypes.last, .leftMouseUp)
        XCTAssertTrue(pidTypes.contains(.leftMouseDragged))
        XCTAssertEqual(backend.pidPosts.last?.event.location, CGPoint(x: 300, y: 100))
        XCTAssertTrue(backend.hidPosts.isEmpty)
    }

    func testChromiumByPidUsesSkyLightAndAPrimerClickOffScreen() throws {
        configure { $0.chromiumPid = true }
        WindowProbe.override = { _ in appWindow(toolkit: .chromium) }
        let r = try Mouse.click(at: CGPoint(x: 50, y: 60))
        XCTAssertEqual(r.route, .pid)
        XCTAssertTrue(backend.pidPosts.allSatisfy(\.skylight))
        XCTAssertEqual(pidTypes, [.mouseMoved, .leftMouseDown, .leftMouseUp, .leftMouseDown, .leftMouseUp])
        XCTAssertEqual(backend.pidPosts[1].event.location, CGPoint(x: -1, y: -1), "the primer comes before the real press")
        XCTAssertEqual(backend.pidPosts[3].event.location, CGPoint(x: 50, y: 60))
    }
}

final class HIDFallbackTests: RoutedInputTestCase {
    func testAnAppThatIgnoresPidEventsGetsHIDAndTheUsersPointerComesBack() throws {
        WindowProbe.override = { _ in appWindow(toolkit: .canvas, owner: "Blender") }
        backend.pointer = CGPoint(x: 640, y: 480)
        let r = try Mouse.click(at: CGPoint(x: 120, y: 340))
        XCTAssertEqual(r.route, .hid)
        XCTAssertEqual(r.reason, "canvas_app")
        XCTAssertEqual(r.restored, CGPoint(x: 640, y: 480))
        XCTAssertTrue(backend.pidPosts.isEmpty)
        XCTAssertEqual(backend.hidPosts.map(\.type).prefix(3), [.mouseMoved, .leftMouseDown, .leftMouseUp])
        XCTAssertEqual(backend.warps, [CGPoint(x: 640, y: 480)])
        XCTAssertEqual(backend.pointer, CGPoint(x: 640, y: 480), "back where the user had it")
    }

    func testItWaitsBrieflyWhileTheUserIsMovingTheMouse() throws {
        WindowProbe.override = { _ in nil }
        backend.activeUntil = backend.clock + 0.2
        let r = try Mouse.click(at: CGPoint(x: 10, y: 10))
        XCTAssertEqual(r.route, .hid)
        XCTAssertEqual(r.waitedMs, 200)
        XCTAssertFalse(r.userStillMoving)
        XCTAssertEqual(backend.sleeps.prefix(8).reduce(0, +), 200)
    }

    func testItGoesAheadAfterTheWaitEvenIfTheUserKeepsMoving() throws {
        WindowProbe.override = { _ in nil }
        backend.activeUntil = backend.clock + 60
        let r = try Mouse.click(at: CGPoint(x: 10, y: 10))
        XCTAssertEqual(r.waitedMs, 400)
        XCTAssertTrue(r.userStillMoving)
        XCTAssertEqual(backend.hidPosts.count, 4, "move, down, up and the restoring move")
    }

    func testBackToBackActionsDoNotWaitOnTheirOwnEvents() throws {
        WindowProbe.override = { _ in nil }
        _ = try Mouse.click(at: CGPoint(x: 10, y: 10))
        // The next call sees a mouse event 0.05 s old: it is ours, not the user's.
        backend.activeUntil = backend.clock + 10
        InputSystem.noteHIDPost(backend.clock - 0.05)
        let r = try Mouse.click(at: CGPoint(x: 20, y: 20))
        XCTAssertEqual(r.waitedMs, 0)
    }

    func testLongDragCanFreezeThePhysicalMouse() throws {
        WindowProbe.override = { _ in nil }
        configure { $0.hidFreeze = true }
        _ = try Mouse.drag(from: CGPoint(x: 100, y: 100), to: CGPoint(x: 200, y: 100), path: [], button: "left", flags: [], durationMs: 100, holdMs: 0)
        XCTAssertEqual(backend.associations, [false, true])
        XCTAssertEqual(backend.hidPosts.filter { $0.type == .leftMouseUp }.count, 1)
    }

    func testForcedHIDStillRestores() throws {
        configure { $0.route = .hid }
        backend.pointer = CGPoint(x: 1, y: 2)
        let r = try Mouse.click(at: CGPoint(x: 300, y: 300))
        XCTAssertEqual(r.reason, "forced_hid")
        XCTAssertEqual(backend.pointer, CGPoint(x: 1, y: 2))
    }

    func testCursorOffIsTheOldBehaviourWithNoRestore() throws {
        configure { $0.enabled = false }
        backend.pointer = CGPoint(x: 1, y: 2)
        let r = try Mouse.click(at: CGPoint(x: 300, y: 300))
        XCTAssertEqual(r.route, .legacy)
        XCTAssertNil(r.restored)
        XCTAssertTrue(backend.warps.isEmpty)
        XCTAssertEqual(backend.pointer, CGPoint(x: 300, y: 300), "the pointer is left where the click was")
        XCTAssertTrue(cursor.ops.isEmpty, "nothing is drawn")
    }
}

final class RouteReportTests: XCTestCase {
    func testFields() {
        var r = RouteReport(route: .hid, reason: "canvas_app", app: "Blender", restored: CGPoint(x: 10.4, y: 20.6), waitedMs: 50, userStillMoving: true)
        let f = r.fields
        XCTAssertEqual(f["input_route"], .string("hid"))
        XCTAssertEqual(f["input_route_reason"], .string("canvas_app"))
        XCTAssertEqual(f["input_route_app"], .string("Blender"))
        XCTAssertEqual(f["pointer_restored_x"], .int(10))
        XCTAssertEqual(f["pointer_restored_y"], .int(21))
        XCTAssertEqual(f["pointer_wait_ms"], .int(50))
        XCTAssertEqual(f["user_was_moving"], .bool(true))
        r = RouteReport(route: .pid, reason: "pid_ok", app: nil)
        XCTAssertEqual(Set(r.fields.keys), ["input_route", "input_route_reason"])
    }
}

final class CursorSinkTests: XCTestCase {
    func testMouseEventsAreMirroredAndKeysAreNot() {
        let rec = RecordingSink()
        let cur = RecordingCursor()
        let s = CursorSink(base: rec, renderer: cur, idleMs: 1500)
        let p = CGPoint(x: 5, y: 6)
        s.post(.mouseMove(p, []))
        s.post(.mouseDown(.left, p, [], 1))
        s.post(.mouseDrag(.left, CGPoint(x: 9, y: 9), []))
        s.post(.mouseUp(.left, CGPoint(x: 9, y: 9), [], 1))
        s.post(.key(0, true, []))
        XCTAssertEqual(cur.ops, [.follow(p), .press(p), .follow(CGPoint(x: 9, y: 9)), .release(CGPoint(x: 9, y: 9)), .touch(1500)])
        XCTAssertEqual(rec.events.count, 5, "every event still reaches the real sink")
    }
}

final class CursorArtTests: XCTestCase {
    func testTheCursorImageIsDrawnAndNotTheSystemArrow() throws {
        let img = try XCTUnwrap(CursorArt.image(scale: 2))
        XCTAssertEqual(img.width, Int(CursorArt.size.width) * 2)
        XCTAssertEqual(img.height, Int(CursorArt.size.height) * 2)
        let data = try XCTUnwrap(img.dataProvider?.data as Data?)
        func pixel(_ x: Int, _ y: Int) -> (r: UInt8, g: UInt8, b: UInt8, a: UInt8) {
            let i = y * img.bytesPerRow + x * 4
            return (data[i], data[i + 1], data[i + 2], data[i + 3])
        }
        func at(_ p: CGPoint) -> (r: UInt8, g: UInt8, b: UInt8, a: UInt8) {
            let q = CursorArt.place(p)
            return pixel(Int(q.x * 2), Int(q.y * 2))
        }
        // The body is white, the outline and the eyes are black, the light in an eye is white.
        let body = at(CGPoint(x: 700, y: 620))
        XCTAssertGreaterThan(body.a, 250)
        XCTAssertGreaterThan(body.g, 240)
        for p in [CGPoint(x: 692, y: 700), CGPoint(x: 688, y: 510), CGPoint(x: 778, y: 505)] {
            XCTAssertGreaterThan(at(p).a, 240)
            XCTAssertLessThan(at(p).g, 60)
        }
        // The corners are empty.
        XCTAssertEqual(pixel(img.width - 2, 2).a, 0)
        XCTAssertLessThan(pixel(img.width - 2, img.height - 2).a, 30)
        // The tip points: what is up and left of it is empty, what is just inside is the outline.
        XCTAssertLessThan(pixel(4, 4).a, 90)
        XCTAssertGreaterThan(at(CGPoint(x: 540, y: 385)).a, 240)
    }

    func testTheEyesAreLayersThatCanBlinkAndTheImageUnderThemHasNone() throws {
        let img = try XCTUnwrap(CursorArt.image(scale: 2, eyes: false))
        let data = try XCTUnwrap(img.dataProvider?.data as Data?)
        let q = CursorArt.place(CGPoint(x: 688, y: 510))
        XCTAssertGreaterThan(data[Int(q.y * 2) * img.bytesPerRow + Int(q.x * 2) * 4], 240, "white where the eye goes")
        let eyes = CursorLife.eyeLayers()
        XCTAssertEqual(eyes.count, 2)
        for e in eyes { XCTAssertTrue(CGRect(origin: .zero, size: CursorArt.size).contains(e.frame)) }
        CursorLife.blink(eyes, times: 2)
        XCTAssertNotNil(eyes[0].animation(forKey: "blink"))
        let l = CALayer()
        CursorLife.hop(l)
        XCTAssertNotNil(l.animation(forKey: "hop"))
        XCTAssertTrue((15...20).contains(CursorLife.hopEvery))
    }

    func testTheBlinksKeepNoSteadyBeat() {
        XCTAssertEqual(CursorLife.pause(0), 1.8, accuracy: 0.01)
        XCTAssertEqual(CursorLife.pause(1), 6.5, accuracy: 0.01)
        XCTAssertGreaterThan(Set((0..<20).map { _ in Int(CursorLife.pause() * 100) }).count, 5)
        XCTAssertTrue(CursorLife.twice(0.1))
        XCTAssertFalse(CursorLife.twice(0.5))
    }

    func testPanelFlagsNeverTakeFocusAndPassClicksThrough() {
        let p = OverlayPanel.make(frame: CGRect(x: 0, y: 0, width: 100, height: 100), screen: nil)
        XCTAssertFalse(p.canBecomeKey)
        XCTAssertFalse(p.canBecomeMain)
        XCTAssertTrue(p.ignoresMouseEvents)
        XCTAssertFalse(p.hasShadow)
        XCTAssertFalse(p.isOpaque)
        XCTAssertTrue(p.styleMask.contains(.nonactivatingPanel))
        XCTAssertTrue(p.styleMask.contains(.borderless))
        XCTAssertEqual(p.level, .screenSaver)
        XCTAssertTrue(p.collectionBehavior.isSuperset(of: [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary]))
        // A demo can be filmed with the cursor in it; the agent's own pictures leave it out by window.
        XCTAssertEqual(OverlayPanel.sharing([:]), .readOnly)
        XCTAssertEqual(OverlayPanel.sharing(["NIGHTFOLL_CURSOR_IN_RECORDINGS": "0"]), .none)
        XCTAssertFalse(p.isVisible, "creating the panel shows nothing")
    }
}
