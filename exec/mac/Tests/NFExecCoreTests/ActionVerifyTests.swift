import CoreGraphics
import Foundation
import XCTest
@testable import NFExecCore

/// Answers observations from a script, one per call; the last answer repeats.
final class ScriptedObserver: ActionObserver {
    var scrolls: [ActionSnapshot]
    var toggles: [ActionSnapshot]
    private(set) var scrollCalls = 0
    private(set) var toggleCalls = 0

    init(scrolls: [ActionSnapshot] = [], toggles: [ActionSnapshot] = []) { self.scrolls = scrolls; self.toggles = toggles }

    func scroll(at p: CGPoint?, vertical: Bool) async -> ActionSnapshot {
        defer { scrollCalls += 1 }
        return scrolls[min(scrollCalls, scrolls.count - 1)]
    }

    var focused: [String?] = []
    private var focusCalls = 0
    func focusedValue() -> String? {
        defer { focusCalls += 1 }
        return focused.isEmpty ? nil : focused[min(focusCalls, focused.count - 1)]
    }

    func toggle(at p: CGPoint) -> ActionSnapshot {
        defer { toggleCalls += 1 }
        return toggles[min(toggleCalls, toggles.count - 1)]
    }
}

func bar(_ v: Double) -> ActionSnapshot { ActionSnapshot(bar: v) }
func grid(_ cells: [UInt8]) -> ActionSnapshot { ActionSnapshot(grid: cells) }

final class ActionVerifyMathTests: XCTestCase {
    func testBarsCompareByValue() {
        XCTAssertEqual(ActionVerify.moved(bar(0.2), bar(0.3)), true)
        XCTAssertEqual(ActionVerify.moved(bar(0.2), bar(0.2)), false)
        XCTAssertNil(ActionVerify.moved(bar(0.2), grid([1, 2])))
        XCTAssertNil(ActionVerify.moved(ActionSnapshot(), ActionSnapshot()))
    }

    func testGridsNeedMoreThanNoise() {
        let a = [UInt8](repeating: 100, count: 100)
        var b = a
        b[3] = 140  // one cell: a blinking cursor, not a scroll
        XCTAssertEqual(ActionVerify.moved(grid(a), grid(b)), false)
        for i in 10..<30 { b[i] = 30 }
        XCTAssertEqual(ActionVerify.moved(grid(a), grid(b)), true)
    }

    func testEdgesNeedABar() {
        XCTAssertTrue(ActionVerify.atEdge(bar(1.0), dx: 0, dy: 200))
        XCTAssertFalse(ActionVerify.atEdge(bar(1.0), dx: 0, dy: -200))
        XCTAssertTrue(ActionVerify.atEdge(bar(0.0), dx: 0, dy: -200))
        XCTAssertFalse(ActionVerify.atEdge(grid([1]), dx: 0, dy: 200))
    }
}

final class ActionVerifyRouteTests: RoutedInputTestCase {
    override func setUp() {
        super.setUp()
    }

    override func tearDown() {
        ActionVerify.observerOverride = nil
        super.tearDown()
    }

    func testAScrollThatLandedIsReportedOnItsFirstRoute() async throws {
        let obs = ScriptedObserver(scrolls: [bar(0.1), bar(0.3)])
        ActionVerify.observerOverride = obs
        let (r, o) = try await ActionVerify.scroll(dx: 0, dy: 200, at: CGPoint(x: 541, y: 421))
        XCTAssertEqual(r.route, .pid)
        XCTAssertEqual(o.routes, ["pid"])
        XCTAssertEqual(o.moved, true)
        XCTAssertEqual(o.check, "ax_value")
        XCTAssertTrue(backend.hidPosts.isEmpty)
    }

    /// A video that plays in view is no page that moved.
    func testWhatMovesByItselfIsNoScroll() {
        func grid(_ g: [UInt8]) -> ActionSnapshot { ActionSnapshot(grid: g) }
        let a = [UInt8](repeating: 100, count: 100)
        let playing = (0..<100).map { $0 < 40 }
        let video = (0..<100).map { UInt8($0 < 45 ? 160 : 100) }
        XCTAssertEqual(ActionVerify.moved(grid(a), grid(video)), true)
        XCTAssertEqual(ActionVerify.moved(grid(a), grid(video), restless: playing), false)
        let page = (0..<100).map { UInt8($0 < 70 ? 160 : 100) }
        XCTAssertEqual(ActionVerify.moved(grid(a), grid(page), restless: playing), true)
        XCTAssertNil(ActionVerify.moved(grid(a), grid(page), restless: [Bool](repeating: true, count: 100)))
    }

    func testAScrollThatMovedNothingIsRetriedThroughThePointerAndTheUsersPointerComesBack() async throws {
        // before 0.1, two looks after the first try show 0.1, then the retry shows 0.4
        let obs = ScriptedObserver(scrolls: [bar(0.1), bar(0.1), bar(0.1), bar(0.4)])
        ActionVerify.observerOverride = obs
        let user = backend.pointer
        let (r, o) = try await ActionVerify.scroll(dx: 0, dy: 200, at: CGPoint(x: 541, y: 421))
        XCTAssertEqual(o.routes, ["pid", "hid"])
        XCTAssertEqual(r.route, .hid)
        XCTAssertEqual(r.reason, "retry_after_no_effect")
        XCTAssertEqual(o.moved, true)
        XCTAssertTrue(backend.pidPosts.contains { $0.event.type == .scrollWheel })
        XCTAssertTrue(backend.hidPosts.contains { $0.type == .scrollWheel })
        XCTAssertEqual(backend.pointer, user, "the pointer was put back")
        XCTAssertTrue(ActionVerify.sentence(o).contains("pid) did not move it; hid did"), ActionVerify.sentence(o))
    }

    func testNothingMovingOnEitherRouteIsSaid() async throws {
        let obs = ScriptedObserver(scrolls: [grid([UInt8](repeating: 50, count: 100))])
        ActionVerify.observerOverride = obs
        let (_, o) = try await ActionVerify.scroll(dx: 0, dy: 200, at: CGPoint(x: 300, y: 300))
        XCTAssertEqual(o.routes, ["pid", "hid"])
        XCTAssertEqual(o.moved, false)
        XCTAssertEqual(o.check, "screen_diff")
        XCTAssertTrue(ActionVerify.sentence(o).contains("did not move on either route"))
    }

    func testAtTheEndNoRetryAndItIsSaid() async throws {
        ActionVerify.observerOverride = ScriptedObserver(scrolls: [bar(1.0)])
        let (_, o) = try await ActionVerify.scroll(dx: 0, dy: 200, at: CGPoint(x: 300, y: 300))
        XCTAssertEqual(o.routes, ["pid"])
        XCTAssertTrue(o.atEdge)
        XCTAssertTrue(backend.hidPosts.isEmpty)
        XCTAssertTrue(ActionVerify.sentence(o).contains("already at the end"))
    }

    func testNoEvidenceMeansNoRetry() async throws {
        ActionVerify.observerOverride = ScriptedObserver(scrolls: [ActionSnapshot()])
        let (_, o) = try await ActionVerify.scroll(dx: 0, dy: 200, at: CGPoint(x: 300, y: 300))
        XCTAssertEqual(o.routes, ["pid"])
        XCTAssertNil(o.moved)
        XCTAssertEqual(ActionVerify.sentence(o), "")
    }

    func testTheHidRouteIsNotRetriedAgain() async throws {
        configure { $0.route = .hid }
        ActionVerify.observerOverride = ScriptedObserver(scrolls: [bar(0.5)])
        let (_, o) = try await ActionVerify.scroll(dx: 0, dy: 200, at: CGPoint(x: 300, y: 300))
        XCTAssertEqual(o.routes, ["hid"])
        XCTAssertEqual(o.moved, false)
    }

    // MARK: clicks

    func testAToggleThatDidNotFlipIsClickedOnceMoreThroughThePointer() async throws {
        ActionVerify.observerOverride = ScriptedObserver(toggles: [ActionSnapshot(value: "0"), ActionSnapshot(value: "0"), ActionSnapshot(value: "0"), ActionSnapshot(value: "1")])
        let (r, c) = try await ActionVerify.click(at: CGPoint(x: 200, y: 200), button: "left", count: 1, flags: [], holdMs: 0)
        let o = try XCTUnwrap(c)
        XCTAssertEqual(o.routes, ["pid", "hid"])
        XCTAssertTrue(o.changed)
        XCTAssertEqual(o.after, "1")
        XCTAssertEqual(r.route, .hid)
        XCTAssertTrue(ActionVerify.sentence(o).contains("did nothing"))
    }

    func testAToggleThatFlippedIsNotClickedTwice() async throws {
        ActionVerify.observerOverride = ScriptedObserver(toggles: [ActionSnapshot(value: "0"), ActionSnapshot(value: "1")])
        let (_, c) = try await ActionVerify.click(at: CGPoint(x: 200, y: 200), button: "left", count: 1, flags: [], holdMs: 0)
        XCTAssertEqual(c?.routes, ["pid"])
        XCTAssertTrue(backend.hidPosts.isEmpty)
    }

    func testAnElementWithoutAValueIsNeverRetried() async throws {
        ActionVerify.observerOverride = ScriptedObserver(toggles: [ActionSnapshot()])
        let (_, c) = try await ActionVerify.click(at: CGPoint(x: 200, y: 200), button: "left", count: 1, flags: [], holdMs: 0)
        XCTAssertNil(c)
        XCTAssertEqual(backend.pidPosts.filter { $0.event.type == .leftMouseDown }.count, 1)
    }
}

final class ActionVerifyTypeTests: XCTestCase {
    override func tearDown() {
        ActionVerify.observerOverride = nil
        super.tearDown()
    }

    func testValueChangedWhenTheFocusedFieldTextChanges() async throws {
        let o = ScriptedObserver()
        o.focused = ["", "top three cafes"]
        ActionVerify.observerOverride = o
        var typed = 0
        let changed = try await ActionVerify.type { typed += 1 }
        XCTAssertEqual(typed, 1)
        XCTAssertEqual(changed, true)
    }

    func testValueUnchangedIsFalseAfterTheLastLook() async throws {
        let o = ScriptedObserver()
        o.focused = ["abc"]
        ActionVerify.observerOverride = o
        let changed = try await ActionVerify.type {}
        XCTAssertEqual(changed, false)
    }

    func testAnUnreadableFieldGivesNoAnswerInAnyApp() async throws {
        let o = ScriptedObserver()
        o.focused = [nil]
        ActionVerify.observerOverride = o
        let changed = try await ActionVerify.type {}
        XCTAssertNil(changed)
        ActionVerify.observerOverride = nil
        var typed = 0
        let none = try await ActionVerify.type { typed += 1 }
        XCTAssertEqual(typed, 1)
        XCTAssertNil(none, "with no observer the text is typed and nothing is said")
    }

    func testTheFieldMustHoldTheTypedText() async throws {
        XCTAssertTrue(ActionVerify.holds("Hello world", in: "hello   world and more"))
        XCTAssertTrue(ActionVerify.holds("hi\n", in: "hi"))
        XCTAssertFalse(ActionVerify.holds("hello world", in: "hello"))
        XCTAssertFalse(ActionVerify.holds("", in: "anything"))
        let o = ScriptedObserver()
        o.focused = ["", "hello"]
        ActionVerify.observerOverride = o
        let partial = try await ActionVerify.typeChecked(intended: "hello world") {}
        XCTAssertEqual(partial, ActionVerify.TypeOutcome(changed: true, holds: false))
        let o2 = ScriptedObserver()
        o2.focused = ["", "hello world"]
        ActionVerify.observerOverride = o2
        let full = try await ActionVerify.typeChecked(intended: "hello world") {}
        XCTAssertEqual(full, ActionVerify.TypeOutcome(changed: true, holds: true))
        ActionVerify.observerOverride = nil
    }
}
