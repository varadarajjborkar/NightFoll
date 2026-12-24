import CoreGraphics
import Foundation
import MCP
import XCTest
@testable import NFExecCore

/// Records events instead of posting them. Never touches the desktop.
final class RecordingSink: EventSink {
    let isReal = false
    private(set) var events: [InputEvent] = []
    private(set) var pauses: [Int] = []
    /// Called on every pause (lets a test act while a gesture is in flight).
    var onPause: ((RecordingSink) -> Void)?

    func post(_ event: InputEvent) { events.append(event) }
    func pause(ms: Int) {
        pauses.append(ms)
        onPause?(self)
    }

    var ups: [InputEvent] { events.filter { if case .mouseUp = $0 { return true }; return false } }
    var downs: [InputEvent] { events.filter { if case .mouseDown = $0 { return true }; return false } }
    var drags: [CGPoint] { events.compactMap { if case let .mouseDrag(_, p, _) = $0 { return p }; return nil } }
}

/// Installs a recording sink and a 1000x800 display for the duration of a test.
class MockInputTestCase: XCTestCase {
    var sink = RecordingSink()
    private var savedSink: EventSink!

    override func setUp() {
        super.setUp()
        savedSink = InputSystem.sink
        sink = RecordingSink()
        InputSystem.sink = sink
        Displays.overrideBounds = [CGRect(x: 0, y: 0, width: 1000, height: 800), CGRect(x: -500, y: 0, width: 500, height: 800)]
    }

    override func tearDown() {
        InputSystem.sink = savedSink
        Displays.overrideBounds = nil
        super.tearDown()
    }

    func run(_ name: String, _ args: [String: Value], dry: Bool = false) async -> [String: Value] {
        await TestEnv.call(TestEnv.registry(dry: dry), name, args)
    }
}

final class GestureMathTests: XCTestCase {
    func testModifierMappingOnMac() throws {
        XCTAssertEqual(try Gesture.flags(["cmd"]), .maskCommand)
        XCTAssertEqual(try Gesture.flags(["win"]), .maskCommand)
        XCTAssertEqual(try Gesture.flags(["super"]), .maskCommand)
        XCTAssertEqual(try Gesture.flags(["ctrl"]), .maskControl)
        XCTAssertEqual(try Gesture.flags(["alt"]), .maskAlternate)
        XCTAssertEqual(try Gesture.flags(["option"]), .maskAlternate)
        XCTAssertEqual(try Gesture.flags(["shift", "cmd"]), [.maskShift, .maskCommand])
        XCTAssertEqual(try Gesture.flags([String]()), [])
        XCTAssertThrowsError(try Gesture.flags(["hyper"]))
    }

    func testRouteVisitsWaypointsAndEndsAtTarget() {
        let pts = Gesture.route(from: CGPoint(x: 0, y: 0), to: CGPoint(x: 100, y: 0), path: [CGPoint(x: 50, y: 50)], steps: 20)
        XCTAssertEqual(pts.last, CGPoint(x: 100, y: 0))
        XCTAssertTrue(pts.contains(CGPoint(x: 50, y: 50)))
        XCTAssertGreaterThanOrEqual(pts.count, 20)
        XCTAssertNotEqual(pts.first, CGPoint(x: 0, y: 0), "the start point is not repeated")
    }

    func testRouteWithZeroLengthStillMoves() {
        let p = CGPoint(x: 10, y: 10)
        XCTAssertEqual(Gesture.route(from: p, to: p, path: [], steps: 5).last, p)
    }

    func testSchemaValidatorChecksArraysAndObjects() throws {
        let spec = try XCTUnwrap(Spec.tools.first { $0.name == "ui_drag" })
        func err(_ a: [String: Value]) -> String? { SchemaValidator.validate(a, against: spec.inputSchema) }
        XCTAssertNil(err(["from_x": 1, "from_y": 1, "to_x": 5, "to_y": 5, "modifiers": ["cmd", "shift"], "path": [["x": 2, "y": 2]]]))
        XCTAssertNotNil(err(["modifiers": ["hyper"]]))
        XCTAssertNotNil(err(["modifiers": "cmd"]))
        XCTAssertNotNil(err(["path": [["x": 2]]]))
        XCTAssertNotNil(err(["path": [1, 2]]))
        XCTAssertNotNil(err(["path": .array(Array(repeating: ["x": 1, "y": 1], count: 201))]))
        XCTAssertNotNil(err(["hold_ms": .int(10001)]))
        XCTAssertNotNil(err(["duration_ms": .int(-1)]))
        XCTAssertNotNil(err(["x": 1]), "unknown argument")
    }
}

final class InputSessionTests: MockInputTestCase {
    func testClickWithModifiersAndLongPress() throws {
        try Mouse.click(at: CGPoint(x: 10, y: 20), button: "left", count: 1, flags: [.maskCommand], holdMs: 700)
        XCTAssertEqual(sink.events, [
            .mouseMove(CGPoint(x: 10, y: 20), .maskCommand),
            .mouseDown(.left, CGPoint(x: 10, y: 20), .maskCommand, 1),
            .mouseUp(.left, CGPoint(x: 10, y: 20), .maskCommand, 1),
        ])
        XCTAssertTrue(sink.pauses.contains(700))
    }

    func testPlainClickKeepsTheOldTimings() throws {
        try Mouse.click(at: CGPoint(x: 5, y: 5), button: "right", count: 2)
        XCTAssertEqual(sink.downs.count, 2)
        XCTAssertEqual(sink.ups.count, 2)
        XCTAssertEqual(sink.pauses, [15, 8, 20, 8, 20])
    }

    func testDragPressesMovesAndReleasesAtTheEnd() throws {
        try Mouse.drag(from: CGPoint(x: 100, y: 100), to: CGPoint(x: 300, y: 100), path: [], button: "left", flags: [], durationMs: 400, holdMs: 0)
        XCTAssertEqual(sink.downs, [.mouseDown(.left, CGPoint(x: 100, y: 100), [], 1)])
        XCTAssertEqual(sink.ups, [.mouseUp(.left, CGPoint(x: 300, y: 100), [], 1)])
        XCTAssertEqual(sink.drags.last, CGPoint(x: 300, y: 100))
        XCTAssertGreaterThan(sink.drags.count, 10)
        XCTAssertEqual(sink.events.last, .mouseUp(.left, CGPoint(x: 300, y: 100), [], 1))
        // the first event is the move to the start, the second the press
        XCTAssertEqual(sink.events.first, .mouseMove(CGPoint(x: 100, y: 100), []))
    }

    func testDragOverAPathAndWithRightButtonAndHold() throws {
        let path = [CGPoint(x: 150, y: 200), CGPoint(x: 220, y: 120)]
        try Mouse.drag(from: CGPoint(x: 100, y: 100), to: CGPoint(x: 300, y: 100), path: path, button: "right", flags: [.maskShift], durationMs: 200, holdMs: 500)
        for p in path { XCTAssertTrue(sink.drags.contains(p), "waypoint \(p) was not visited") }
        XCTAssertEqual(sink.downs, [.mouseDown(.right, CGPoint(x: 100, y: 100), .maskShift, 1)])
        XCTAssertTrue(sink.pauses.contains(500), "press-and-hold before moving")
        for e in sink.events {
            if case let .mouseDrag(b, _, f) = e { XCTAssertEqual(b, .right); XCTAssertEqual(f, .maskShift) }
        }
    }

    func testDragIsPressRestFirstMoveStreamRestRelease() throws {
        // Order of events and rests that apps which ignore a teleporting drag need.
        let a = CGPoint(x: 100, y: 100), b = CGPoint(x: 160, y: 100)
        try Mouse.drag(from: a, to: b, path: [], button: "left", flags: [], durationMs: 300, holdMs: 0)
        guard case .mouseMove = sink.events[0], case .mouseDown = sink.events[1], case .mouseDrag = sink.events[2] else {
            return XCTFail("expected move, press, drag first: \(sink.events.prefix(3))")
        }
        XCTAssertEqual(sink.events.last, .mouseUp(.left, b, [], 1))
        XCTAssertEqual(sink.pauses.first, 60, "the pointer rests on the item before the press")
        XCTAssertEqual(sink.pauses[1], 60, "the press registers before the first move")
        XCTAssertEqual(sink.pauses.last, 80, "rest over the drop target before the release")
        // the first drag event is the threshold nudge, 6 points from the start along the way
        XCTAssertEqual(sink.drags.first, CGPoint(x: 106, y: 100))
        XCTAssertGreaterThanOrEqual(sink.drags.count, 13, "12 steps of the move proper plus the nudge")
        // no teleport: every step is at most a few points on a short drag
        var last = a
        for q in sink.drags {
            XCTAssertLessThanOrEqual(hypot(Double(q.x - last.x), Double(q.y - last.y)), 12, "step \(last) to \(q)")
            last = q
        }
    }

    func testDragTimingParametersChangeTheEventStream() {
        var t = Gesture.DragTiming(durationMs: 1000, holdMs: 250)
        XCTAssertEqual(t.pressMs, 250, "hold_ms sets the rest after the press")
        XCTAssertEqual(t.steps(legs: 1), 100, "1000 ms at 10 ms a step")
        t.stepMs = 50
        XCTAssertEqual(t.steps(legs: 1), 20)
        t.minSteps = 30
        XCTAssertEqual(t.steps(legs: 1), 30, "a short or fast drag still posts the minimum")
        XCTAssertEqual(t.steps(legs: 40), 40, "never fewer events than legs")
        XCTAssertEqual(Gesture.DragTiming(durationMs: 100_000).steps(legs: 1), 400, "capped")
        // and the rests reach the sink
        t = Gesture.DragTiming(durationMs: 200, holdMs: 0)
        t.settleMs = 5; t.pressMs = 7; t.dropMs = 9; t.slopPx = 0; t.minSteps = 4
        InputSystem.withSession { s in
            Gesture.drag(s, from: CGPoint(x: 0, y: 0), to: CGPoint(x: 80, y: 0), path: [], button: .left, flags: [], timing: t)
        }
        XCTAssertEqual(sink.pauses.first, 5)
        XCTAssertEqual(sink.pauses[1], 7)
        XCTAssertEqual(sink.pauses.last, 9)
        XCTAssertEqual(sink.drags.count, 20, "200 ms at 10 ms, no nudge")
        XCTAssertEqual(sink.drags.first, CGPoint(x: 4, y: 0))
    }

    func testAZeroDurationDragStillPostsTheMinimumSteps() throws {
        try Mouse.drag(from: CGPoint(x: 10, y: 10), to: CGPoint(x: 400, y: 10), path: [], button: "left", flags: [], durationMs: 0, holdMs: 0)
        XCTAssertGreaterThanOrEqual(sink.drags.count, 12)
        XCTAssertEqual(sink.drags.last, CGPoint(x: 400, y: 10))
    }

    func testButtonIsReleasedWhenTheBodyThrows() {
        struct Boom: Error {}
        do {
            try InputSystem.withSession { s in
                s.send(.mouseDown(.left, CGPoint(x: 1, y: 2), [], 1))
                s.send(.mouseDrag(.left, CGPoint(x: 5, y: 6), []))
                throw Boom()
            }
            XCTFail("expected the error to propagate")
        } catch {}
        XCTAssertEqual(sink.ups, [.mouseUp(.left, CGPoint(x: 5, y: 6), [], 1)], "released once, at the last position")
    }

    func testKeysAreReleasedInReverseOrder() {
        InputSystem.withSession { s in
            s.send(.key(55, true, []))
            s.send(.key(8, true, .maskCommand))
        }
        XCTAssertEqual(Array(sink.events.suffix(2)), [.key(8, false, .maskCommand), .key(55, false, [])])
    }

    func testStopSignalReleasesAHeldButtonOnce() throws {
        // The SIGTERM handler calls releaseAllActive while a long hold is in flight.
        sink.onPause = { s in
            if s.ups.isEmpty, !s.downs.isEmpty { InputSystem.releaseAllActive() }
        }
        try Mouse.click(at: CGPoint(x: 9, y: 9), button: "left", count: 1, flags: [], holdMs: 5000)
        XCTAssertEqual(sink.ups.count, 1, "no duplicate release from the session that was already released")
        XCTAssertEqual(sink.downs.count, 1)
    }

    func testKeyHoldPressesThenReleasesAfterTheHold() throws {
        try Keyboard.press(chord: "cmd+space", holdMs: 2000)
        // cmd goes down and up as a key of its own, so nothing is left held.
        XCTAssertEqual(sink.events, [.key(55, true, .maskCommand), .key(49, true, .maskCommand), .key(49, false, .maskCommand), .key(55, false, [])])
        XCTAssertEqual(sink.pauses, [4, 2000, 4])
    }

    func testScrollAtAPointMovesFirst() throws {
        try Mouse.scroll(dx: 0, dy: 200, at: CGPoint(x: 400, y: 300))
        XCTAssertEqual(sink.events, [.mouseMove(CGPoint(x: 400, y: 300), []), .scroll(dy: -200, dx: 0)])
    }
}

final class InputToolTests: MockInputTestCase {
    func testDragToolEndToEndOnTheMockSink() async {
        let r = await run("ui_drag", ["from_x": 100, "from_y": 200, "to_x": 400, "to_y": 220, "duration_ms": 120, "modifiers": ["alt"]])
        XCTAssertEqual(r["ok"]?.boolValue, true, "\(r)")
        XCTAssertEqual(sink.downs.count, 1)
        XCTAssertEqual(sink.ups.count, 1)
        XCTAssertEqual(sink.ups.first, .mouseUp(.left, CGPoint(x: 400, y: 220), .maskAlternate, 1))
    }

    func testPointsOutsideEveryDisplayFailBeforeAnyEvent() async {
        for (name, args) in [
            ("ui_click", ["x": 5000, "y": 5] as [String: Value]), ("ui_move", ["x": -900, "y": 5]),
            ("ui_drag", ["from_x": 5, "from_y": 5, "to_x": 5000, "to_y": 5]), ("ui_scroll", ["dy": 3, "x": 2000, "y": 1]),
            ("ui_drag", ["from_x": 5, "from_y": 5, "to_x": 50, "to_y": 5, "path": [["x": 9999, "y": 1]]]),
        ] {
            let r = await run(name, args)
            XCTAssertEqual(r["ok"]?.boolValue, false, "\(name)")
            XCTAssertEqual(r["error"]?.objectValue?["code"]?.stringValue, "failed", "\(name)")
        }
        XCTAssertTrue(sink.events.isEmpty)
    }

    func testSecondaryDisplayWithNegativeCoordinatesIsAccepted() async {
        let r = await run("ui_move", ["x": -250, "y": 100])
        XCTAssertEqual(r["ok"]?.boolValue, true, "\(r)")
        XCTAssertEqual(sink.events.last, .mouseMove(CGPoint(x: -250, y: 100), []))
    }

    func testBadArgumentsAreRejected() async {
        let cases: [(String, [String: Value])] = [
            ("ui_move", [:]), ("ui_move", ["x": 5]), ("ui_drag", ["from_x": 1, "from_y": 1]), ("ui_drag", ["to_x": 1, "to_y": 1]),
            ("ui_click", ["x": 5, "y": 5, "count": 2, "hold_ms": 300]), ("ui_click", ["x": 5, "y": 5, "hold_ms": 10001]),
            ("ui_click", ["x": 5, "y": 5, "modifiers": ["hyper"]]), ("ui_key", ["chord": "a", "hold_ms": 60000]),
            ("ui_scroll", ["dy": 3, "x": 5]), ("ui_move", ["ref": "e999"]),
        ]
        for (name, args) in cases {
            let r = await run(name, args)
            XCTAssertEqual(r["ok"]?.boolValue, false, "\(name) \(args)")
        }
        XCTAssertTrue(sink.events.isEmpty)
    }

    func testModifierClickAndLongPressThroughTheTool() async {
        var r = await run("ui_click", ["x": 20, "y": 30, "modifiers": ["cmd", "shift"], "hold_ms": 300])
        XCTAssertEqual(r["ok"]?.boolValue, true, "\(r)")
        XCTAssertEqual(sink.downs.first, .mouseDown(.left, CGPoint(x: 20, y: 30), [.maskCommand, .maskShift], 1))
        XCTAssertTrue(sink.pauses.contains(300))
        r = await run("ui_key", ["chord": "space", "hold_ms": 1500])
        XCTAssertEqual(r["ok"]?.boolValue, true, "\(r)")
        XCTAssertEqual(sink.events.suffix(2), [.key(49, true, []), .key(49, false, [])])
    }

    func testScrollAtAPointThroughTheTool() async {
        let r = await run("ui_scroll", ["dy": 3, "x": 300, "y": 200])
        XCTAssertEqual(r["ok"]?.boolValue, true, "\(r)")
        XCTAssertEqual(sink.events, [.mouseMove(CGPoint(x: 300, y: 200), []), .scroll(dy: -120, dx: 0)])
    }

    func testDryRunReportsAndPostsNothing() async {
        for (name, args) in [
            ("ui_move", ["x": 10, "y": 10, "hold_ms": 500] as [String: Value]),
            ("ui_drag", ["from_x": 1, "from_y": 1, "to_x": 90, "to_y": 90, "path": [["x": 5, "y": 5]]]),
            ("ui_click", ["x": 10, "y": 10, "modifiers": ["cmd"], "hold_ms": 200]),
            ("ui_scroll", ["dy": 3, "x": 10, "y": 10]), ("ui_key", ["chord": "a", "hold_ms": 100]),
        ] {
            let r = await run(name, args, dry: true)
            XCTAssertEqual(r["ok"]?.boolValue, true, "\(name) \(r)")
            XCTAssertEqual(r["dry_run"]?.boolValue, true, name)
        }
        XCTAssertTrue(sink.events.isEmpty)
    }

    func testScreenCaptureConventionFieldsAreDocumentedInTheSpec() throws {
        let conv = try XCTUnwrap(try TestEnv.specJSON()["conventions"]?.objectValue)
        XCTAssertTrue(conv["coordinates"]?.stringValue?.contains("screen_per_pixel") == true)
    }

    func testAShortcutWithTwoModifiersReleasesBoth() {
        let sink = RecordingSink()
        let s = InputSession(sink: sink)
        Gesture.key(s, code: 17, flags: [.maskCommand, .maskShift], holdMs: 0)
        XCTAssertEqual(sink.events.first, .key(56, true, .maskShift))
        XCTAssertEqual(sink.events.last, .key(56, false, []))
        XCTAssertEqual(sink.events.count, 6)
    }

    func testTypedTextCarriesNoModifier() {
        let src = CGEventSource(stateID: .hidSystemState)
        let e = Keyboard.textEvents(Array("hi".utf16), source: src)
        XCTAssertEqual(e.count, 2)
        XCTAssertTrue(e.allSatisfy { $0.flags.intersection([.maskCommand, .maskShift, .maskControl, .maskAlternate]).isEmpty })
    }
}
