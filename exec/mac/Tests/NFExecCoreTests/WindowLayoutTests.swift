import CoreGraphics
import Foundation
import XCTest
@testable import NFExecCore

/// A window that lives in memory: nothing here reads or moves a real window. `minWidth` models an app
/// (a chat client, say) that refuses to get narrower than its minimum size.
final class MockWindow: ArrangeableWindow {
    let app: String
    let title: String
    var rect: CGRect
    var minimized = false
    var fullScreen = false
    var minWidth: CGFloat = 0
    private(set) var placed: [CGRect] = []
    private(set) var restored = 0

    init(_ app: String, _ rect: CGRect, title: String = "") {
        self.app = app
        self.rect = rect
        self.title = title
    }

    var frame: CGRect? { rect }
    var isMinimized: Bool { minimized }
    var isFullScreen: Bool { fullScreen }
    func restore() { minimized = false; restored += 1 }
    func place(_ r: CGRect) -> CGRect? {
        placed.append(r)
        rect = CGRect(x: r.minX, y: r.minY, width: max(r.width, minWidth), height: r.height)
        return rect
    }
    func isSame(as other: ArrangeableWindow) -> Bool { self === other }
}

final class WindowLayoutTests: XCTestCase {
    let screen = CGRect(x: 0, y: 30, width: 1440, height: 870)

    func env(_ ws: [MockWindow], areas: [CGRect]? = nil) -> ArrangeEnv {
        ArrangeEnv(areas: { areas ?? [self.screen] },
                   resolve: { app, title in
                       let q = app.lowercased()
                       guard let w = ws.first(where: { $0.app.lowercased() == q && (title == nil || $0.title.lowercased().contains(title!.lowercased())) }) else {
                           throw ToolFailure(.notFound, "\(app) is not running")
                       }
                       return w
                   },
                   front: { ws[0] })
    }

    func req(_ apps: [String], ratios: [Double]? = nil) -> ArrangeRequest {
        var r = ArrangeRequest()
        r.windows = apps.map { ($0, nil) }
        r.ratios = ratios
        return r
    }

    // MARK: pure geometry

    func testSharesFromRatios() {
        XCTAssertEqual(WindowLayout.shares(ratios: [70, 30], count: 2)!, [0.7, 0.3], accuracy: 1e-9)
        XCTAssertEqual(WindowLayout.shares(ratios: [2, 1], count: 2)!, [2.0 / 3, 1.0 / 3], accuracy: 1e-9)
        XCTAssertEqual(WindowLayout.shares(ratios: [70], count: 2)!, [0.7, 0.3], accuracy: 1e-9)
        XCTAssertEqual(WindowLayout.shares(ratios: nil, count: 3)!, [1.0 / 3, 1.0 / 3, 1.0 / 3], accuracy: 1e-9)
        XCTAssertNil(WindowLayout.shares(ratios: [1, 2, 3], count: 2))
        XCTAssertNil(WindowLayout.shares(ratios: [0, 5], count: 2))
        XCTAssertNil(WindowLayout.shares(ratios: [100], count: 2))
    }

    func testTileTakesWholePointsAndTheLastTakesTheRemainder() {
        let r = WindowLayout.tile(area: screen, shares: [1.0 / 3, 1.0 / 3, 1.0 / 3], direction: .columns)
        XCTAssertEqual(r.map(\.width), [480, 480, 480])
        let odd = WindowLayout.tile(area: CGRect(x: 0, y: 0, width: 1000, height: 500), shares: [0.333, 0.667], direction: .columns)
        XCTAssertEqual(odd[0].width + odd[1].width, 1000)
        XCTAssertEqual(odd[1].minX, odd[0].maxX)
        let rows = WindowLayout.tile(area: screen, shares: [0.7, 0.3], direction: .rows)
        XCTAssertEqual(rows[0].height + rows[1].height, 870)
        XCTAssertEqual(rows[1].minY, rows[0].maxY)
        XCTAssertEqual(rows[0].width, 1440)
    }

    func testHalves() {
        XCTAssertEqual(WindowLayout.half(of: screen, side: .left), CGRect(x: 0, y: 30, width: 720, height: 870))
        XCTAssertEqual(WindowLayout.half(of: screen, side: .right), CGRect(x: 720, y: 30, width: 720, height: 870))
        XCTAssertEqual(WindowLayout.half(of: screen, side: .top).height, 435)
        XCTAssertEqual(WindowLayout.half(of: screen, side: .bottom).minY, 465)
    }

    func testShiftedMovesTheSharedEdgeAndKeepsAFloor() {
        XCTAssertEqual(WindowLayout.shifted([0.5, 0.5], index: 0, delta: 0.1), [0.6, 0.4], accuracy: 1e-9)
        XCTAssertEqual(WindowLayout.shifted([0.5, 0.5], index: 1, delta: 0.1), [0.4, 0.6], accuracy: 1e-9)
        XCTAssertEqual(WindowLayout.shifted([0.5, 0.5], index: 0, delta: -0.1), [0.4, 0.6], accuracy: 1e-9)
        let squeezed = WindowLayout.shifted([0.85, 0.15], index: 0, delta: 0.2)
        XCTAssertEqual(squeezed[1], WindowLayout.floorShare, accuracy: 1e-9)
        XCTAssertEqual(squeezed.reduce(0, +), 1, accuracy: 1e-9)
        XCTAssertEqual(WindowLayout.shifted([0.88, 0.12], index: 0, delta: 0.1), [0.88, 0.12], accuracy: 1e-9)
        XCTAssertEqual(WindowLayout.shifted([1], index: 0, delta: 0.1), [1])
    }

    func testPlaced() {
        XCTAssertEqual(WindowLayout.placed(count: 3, at: 2, first: true), [2, 0, 1])
        XCTAssertEqual(WindowLayout.placed(count: 3, at: 0, first: false), [1, 2, 0])
        XCTAssertEqual(WindowLayout.placed(count: 2, at: 1, first: true), [1, 0])
    }

    func testRepairsGiveTheRoomOfAStubbornWindowBackToTheOthers() {
        let planned = WindowLayout.tile(area: screen, shares: [0.3, 0.7], direction: .columns)
        var actual = planned
        actual[0].size.width = 600  // would not go below 600
        let fixed = WindowLayout.repairs(planned: planned, actual: actual, direction: .columns, area: screen)
        XCTAssertNil(fixed[0])
        XCTAssertEqual(fixed[1]?.minX, 600)
        XCTAssertEqual(fixed[1]?.maxX, 1440)
        XCTAssertTrue(WindowLayout.repairs(planned: planned, actual: planned, direction: .columns, area: screen).isEmpty)
    }

    func testDisplaySpecs() {
        XCTAssertEqual(WindowLayout.display("next", current: 1, count: 2), 2)
        XCTAssertEqual(WindowLayout.display("next", current: 2, count: 2), 1)
        XCTAssertEqual(WindowLayout.display("previous", current: 1, count: 3), 3)
        XCTAssertEqual(WindowLayout.display("main", current: 2, count: 3), 1)
        XCTAssertEqual(WindowLayout.display("2", current: 1, count: 2), 2)
        XCTAssertNil(WindowLayout.display("3", current: 1, count: 2))
        let second = CGRect(x: 1440, y: 0, width: 1920, height: 1080)
        XCTAssertEqual(WindowLayout.displayIndex(of: CGRect(x: 1600, y: 100, width: 400, height: 300), areas: [screen, second]), 2)
    }

    // MARK: layouts of up to four windows, pure

    func testGridOfFourIsTwoByTwoAndFillsTheArea() {
        let f = WindowLayout.frames(.grid, area: screen, shares: [0.5, 0.5], count: 4)
        XCTAssertEqual(f, [CGRect(x: 0, y: 30, width: 720, height: 435), CGRect(x: 720, y: 30, width: 720, height: 435),
                           CGRect(x: 0, y: 465, width: 720, height: 435), CGRect(x: 720, y: 465, width: 720, height: 435)])
    }

    func testGridOfThreeHasTwoAboveAndOneAcross() {
        let f = WindowLayout.frames(.grid, area: screen, shares: [0.5, 0.5], count: 3)
        XCTAssertEqual(f[2], CGRect(x: 0, y: 465, width: 1440, height: 435))
        XCTAssertEqual(f[0].width, 720)
        XCTAssertEqual(WindowLayout.frames(.grid, area: screen, shares: [0.6, 0.4], count: 2).map(\.width), [864, 576])
        XCTAssertEqual(WindowLayout.frames(.grid, area: screen, shares: [1], count: 1), [screen])
    }

    func testMainLeftWithTwoAndThreeStackedBeside() {
        let two = WindowLayout.frames(.mainLeft, area: screen, shares: [0.7, 0.3], count: 3)
        XCTAssertEqual(two[0], CGRect(x: 0, y: 30, width: 1008, height: 870))
        XCTAssertEqual(two[1], CGRect(x: 1008, y: 30, width: 432, height: 435))
        XCTAssertEqual(two[2], CGRect(x: 1008, y: 465, width: 432, height: 435))
        let three = WindowLayout.frames(.mainLeft, area: screen, shares: [0.5, 0.5], count: 4)
        XCTAssertEqual(three.map(\.height), [870, 290, 290, 290])
        XCTAssertEqual(three.dropFirst().map(\.minY), [30, 320, 610])
    }

    func testMainRightTopAndBottomMirrorIt() {
        let r = WindowLayout.frames(.mainRight, area: screen, shares: [0.6, 0.4], count: 3)
        XCTAssertEqual(r[0], CGRect(x: 576, y: 30, width: 864, height: 870))
        XCTAssertEqual(r[1].minX, 0)
        XCTAssertEqual(r[1].width, 576)
        let t = WindowLayout.frames(.mainTop, area: screen, shares: [0.6, 0.4], count: 3)
        XCTAssertEqual(t[0], CGRect(x: 0, y: 30, width: 1440, height: 522))
        XCTAssertEqual(t[1], CGRect(x: 0, y: 552, width: 720, height: 348))
        XCTAssertEqual(t[2].minX, 720)
        let b = WindowLayout.frames(.mainBottom, area: screen, shares: [0.6, 0.4], count: 2)
        XCTAssertEqual(b[0], CGRect(x: 0, y: 378, width: 1440, height: 522))
        XCTAssertEqual(b[1], CGRect(x: 0, y: 30, width: 1440, height: 348))
    }

    func testEveryLayoutFillsTheAreaWithoutOverlapForOneToFourWindows() {
        let kinds: [LayoutKind] = [.columns, .rows, .grid, .mainLeft, .mainRight, .mainTop, .mainBottom]
        for kind in kinds {
            for n in 1...4 {
                guard let sh = WindowLayout.shares(kind: kind, ratios: nil, count: n) else { return XCTFail("\(kind) \(n)") }
                let f = WindowLayout.frames(kind, area: screen, shares: sh, count: n)
                XCTAssertEqual(f.count, n)
                XCTAssertEqual(f.map { $0.width * $0.height }.reduce(0, +), screen.width * screen.height, "\(kind) \(n)")
                for (i, a) in f.enumerated() {
                    XCTAssertTrue(screen.contains(a), "\(kind) \(n)")
                    for b in f[(i + 1)...] { XCTAssertTrue(a.intersection(b).isNull || a.intersection(b).isEmpty, "\(kind) \(n) overlap") }
                }
            }
        }
    }

    func testMenuBarAndDockStayOutsideAnOffsetArea() {
        // an area that starts below the menu bar and ends above the Dock: no frame leaves it
        let area = CGRect(x: 0, y: 25, width: 1440, height: 800)
        for f in WindowLayout.frames(.grid, area: area, shares: [0.5, 0.5], count: 4) { XCTAssertTrue(area.contains(f)) }
    }

    func testSharesForGridAndMainTakeTwoRatios() {
        XCTAssertEqual(WindowLayout.shares(kind: .mainLeft, ratios: nil, count: 3)!, [2.0 / 3, 1.0 / 3], accuracy: 1e-9)
        XCTAssertEqual(WindowLayout.shares(kind: .mainLeft, ratios: [60, 40], count: 4)!, [0.6, 0.4], accuracy: 1e-9)
        XCTAssertEqual(WindowLayout.shares(kind: .grid, ratios: [70, 30], count: 4)!, [0.7, 0.3], accuracy: 1e-9)
        XCTAssertEqual(WindowLayout.shares(kind: .columns, ratios: [1, 1, 2], count: 3)!, [0.25, 0.25, 0.5], accuracy: 1e-9)
        XCTAssertNil(WindowLayout.shares(kind: .grid, ratios: [1, 2, 3], count: 4))
        XCTAssertEqual(WindowLayout.shares(kind: .columns, ratios: nil, count: 4)!, [0.25, 0.25, 0.25, 0.25], accuracy: 1e-9)
    }

    func testResizedScalesTheOthersToFillTheRest() {
        let r = WindowLayout.resized([0.25, 0.25, 0.5], index: 0, to: 0.5)
        XCTAssertEqual(r, [0.5, 1.0 / 6, 1.0 / 3], accuracy: 1e-9)
        XCTAssertEqual(WindowLayout.resized([0.5, 0.5], index: 1, to: 0.6), [0.4, 0.6], accuracy: 1e-9)
        let capped = WindowLayout.resized([0.4, 0.3, 0.3], index: 0, to: 0.95)
        XCTAssertEqual(capped[0], 1 - 2 * WindowLayout.floorShare, accuracy: 1e-9)
        XCTAssertEqual(capped.reduce(0, +), 1, accuracy: 1e-9)
        XCTAssertEqual(WindowLayout.resized([0.5, 0.5], index: 0, to: 0.01)[0], WindowLayout.floorShare, accuracy: 1e-9)
        // a small neighbour is not pushed under the floor while the big one shrinks
        let keep = WindowLayout.resized([0.2, 0.13, 0.67], index: 0, to: 0.5)
        XCTAssertGreaterThanOrEqual(keep[1], WindowLayout.floorShare - 1e-9)
        XCTAssertEqual(keep.reduce(0, +), 1, accuracy: 1e-9)
    }

    func testSlotsAndSides() {
        XCTAssertEqual((0..<4).map { WindowLayout.slot(.grid, index: $0, count: 4) }, [0, 1, 0, 1])
        XCTAssertEqual((0..<3).map { WindowLayout.slot(.mainLeft, index: $0, count: 3) }, [0, 1, 1])
        XCTAssertEqual((0..<3).map { WindowLayout.slot(.columns, index: $0, count: 3) }, [0, 1, 2])
        let g = WindowLayout.frames(.grid, area: screen, shares: [0.5, 0.5], count: 4)
        XCTAssertEqual(WindowLayout.side(g, .left), 0)
        XCTAssertEqual(WindowLayout.side(g, .right), 1)
        XCTAssertEqual(WindowLayout.side(g, .top), 0)
        XCTAssertEqual(WindowLayout.side(g, .bottom), 2)
        XCTAssertNil(WindowLayout.side([], .left))
    }

    // MARK: engine with mock windows



    func testTilesTwoAppsFiftyFiftyInTheOrderGiven() throws {
        let comet = MockWindow("Comet", screen), wa = MockWindow("WhatsApp", CGRect(x: 300, y: 200, width: 900, height: 600))
        let r = try WindowArranger.run(req(["WhatsApp", "Comet"]), env: env([comet, wa]), memory: LayoutMemory(), dry: false)
        XCTAssertEqual(wa.rect, CGRect(x: 0, y: 30, width: 720, height: 870))
        XCTAssertEqual(comet.rect, CGRect(x: 720, y: 30, width: 720, height: 870))
        XCTAssertEqual(r.kind, .columns)
        XCTAssertEqual(r.mode, "tile")
    }

    func testSeventyThirtyAndTheSameWithAnotherPairOfApps() throws {
        let a = MockWindow("Notes", screen), b = MockWindow("Terminal", screen)
        _ = try WindowArranger.run(req(["Notes", "Terminal"], ratios: [70, 30]), env: env([a, b]), memory: LayoutMemory(), dry: false)
        XCTAssertEqual(a.rect.width, 1008)
        XCTAssertEqual(b.rect.minX, 1008)
        XCTAssertEqual(b.rect.width, 432)
    }

    func testRowsStackTheWindows() throws {
        let a = MockWindow("Notes", screen), b = MockWindow("Terminal", screen)
        var q = req(["Notes", "Terminal"])
        q.kind = .rows
        _ = try WindowArranger.run(q, env: env([a, b]), memory: LayoutMemory(), dry: false)
        XCTAssertEqual(a.rect, CGRect(x: 0, y: 30, width: 1440, height: 435))
        XCTAssertEqual(b.rect.minY, 465)
    }

    func testRatiosAloneChangeTheLastSplit() throws {
        let a = MockWindow("Comet", screen), b = MockWindow("WhatsApp", screen), mem = LayoutMemory()
        let e = env([a, b])
        _ = try WindowArranger.run(req(["Comet", "WhatsApp"]), env: e, memory: mem, dry: false)
        var q = ArrangeRequest()
        q.ratios = [70, 30]
        let r = try WindowArranger.run(q, env: e, memory: mem, dry: false)
        XCTAssertEqual(r.mode, "relayout")
        XCTAssertEqual(a.rect.width, 1008)
        XCTAssertEqual(b.rect.minX, 1008)
    }

    func testRatiosAloneWithNoSplitIsAClearFailure() {
        var q = ArrangeRequest()
        q.ratios = [70, 30]
        XCTAssertThrowsError(try WindowArranger.run(q, env: env([MockWindow("Comet", screen)]), memory: LayoutMemory(), dry: false)) {
            XCTAssertTrue(($0 as? ToolFailure)?.message.contains("no split") == true)
        }
    }

    func testPositionReordersTheLastSplitAndKeepsEachShare() throws {
        let comet = MockWindow("Comet", screen), wa = MockWindow("WhatsApp", screen), mem = LayoutMemory()
        let e = env([comet, wa])
        _ = try WindowArranger.run(req(["Comet", "WhatsApp"], ratios: [70, 30]), env: e, memory: mem, dry: false)
        var q = ArrangeRequest()
        q.windows = [("WhatsApp", nil)]
        q.position = .left
        let r = try WindowArranger.run(q, env: e, memory: mem, dry: false)
        XCTAssertEqual(r.mode, "position")
        XCTAssertEqual(wa.rect.minX, 0)
        XCTAssertEqual(wa.rect.width, 432, "WhatsApp keeps its 30 percent")
        XCTAssertEqual(comet.rect.minX, 432)
        XCTAssertEqual(comet.rect.width, 1008)
    }

    func testPositionWithNoSplitPutsOneWindowOnAHalf() throws {
        let w = MockWindow("Notes", screen)
        var q = ArrangeRequest()
        q.windows = [("Notes", nil)]
        q.position = .right
        let r = try WindowArranger.run(q, env: env([w]), memory: LayoutMemory(), dry: false)
        XCTAssertEqual(r.mode, "half")
        XCTAssertEqual(w.rect, CGRect(x: 720, y: 30, width: 720, height: 870))
    }

    func testPositionWithNoAppMeansTheFrontWindow() throws {
        let w = MockWindow("Terminal", screen)
        var q = ArrangeRequest()
        q.position = .left
        _ = try WindowArranger.run(q, env: env([w]), memory: LayoutMemory(), dry: false)
        XCTAssertEqual(w.rect.width, 720)
        XCTAssertEqual(w.rect.minX, 0)
    }

    func testBiggerAndSmallerMoveTheSharedEdgeFromLiveFrames() throws {
        let a = MockWindow("Comet", screen), b = MockWindow("WhatsApp", screen), mem = LayoutMemory()
        let e = env([a, b])
        _ = try WindowArranger.run(req(["Comet", "WhatsApp"]), env: e, memory: mem, dry: false)
        var q = ArrangeRequest()
        q.windows = [("Comet", nil)]
        q.adjust = "bigger"
        _ = try WindowArranger.run(q, env: e, memory: mem, dry: false)
        XCTAssertEqual(a.rect.width, 864)
        XCTAssertEqual(b.rect.minX, 864)
        q.adjust = "smaller"
        q.windows = [("WhatsApp", nil)]
        _ = try WindowArranger.run(q, env: e, memory: mem, dry: false)
        XCTAssertEqual(a.rect.width, 1008, "WhatsApp smaller gives the room to Comet")
        q.step = 20
        q.adjust = "bigger"
        q.windows = [("Comet", nil)]
        _ = try WindowArranger.run(q, env: e, memory: mem, dry: false)
        XCTAssertEqual(a.rect.width, 1267, accuracy: 1, "capped so WhatsApp keeps 12 percent")
    }

    func testAdjustAtTheLimitSaysSoAndMovesNothing() throws {
        let a = MockWindow("Comet", screen), b = MockWindow("WhatsApp", screen), mem = LayoutMemory()
        let e = env([a, b])
        _ = try WindowArranger.run(req(["Comet", "WhatsApp"], ratios: [88, 12]), env: e, memory: mem, dry: false)
        var q = ArrangeRequest()
        q.windows = [("Comet", nil)]
        q.adjust = "bigger"
        let r = try WindowArranger.run(q, env: e, memory: mem, dry: false)
        XCTAssertNotNil(r.note)
    }

    func testAdjustWithoutASplitFails() {
        var q = ArrangeRequest()
        q.windows = [("Comet", nil)]
        q.adjust = "bigger"
        XCTAssertThrowsError(try WindowArranger.run(q, env: env([MockWindow("Comet", screen)]), memory: LayoutMemory(), dry: false))
    }

    func testAWindowThatWillNotShrinkLetsTheOtherTakeTheRest() throws {
        let wa = MockWindow("WhatsApp", screen), comet = MockWindow("Comet", screen)
        wa.minWidth = 600
        let r = try WindowArranger.run(req(["WhatsApp", "Comet"], ratios: [30, 70]), env: env([wa, comet]), memory: LayoutMemory(), dry: false)
        XCTAssertEqual(wa.rect.width, 600)
        XCTAssertEqual(comet.rect.minX, 600)
        XCTAssertEqual(comet.rect.maxX, 1440)
        XCTAssertNotNil(r.note)
        XCTAssertFalse(zip(r.windows, r.actual).contains { $0.1 == nil })
    }

    func testAMinimizedWindowIsRestoredFirst() throws {
        let a = MockWindow("Comet", screen), b = MockWindow("WhatsApp", screen)
        b.minimized = true
        _ = try WindowArranger.run(req(["Comet", "WhatsApp"]), env: env([a, b]), memory: LayoutMemory(), dry: false)
        XCTAssertEqual(b.restored, 1)
        XCTAssertFalse(b.minimized)
    }

    func testDryRunPlansAndMovesNothing() throws {
        let a = MockWindow("Comet", screen), b = MockWindow("WhatsApp", screen), mem = LayoutMemory()
        b.minimized = true
        let r = try WindowArranger.run(req(["Comet", "WhatsApp"], ratios: [60, 40]), env: env([a, b]), memory: mem, dry: true)
        XCTAssertEqual(r.planned[0].width, 864)
        XCTAssertTrue(a.placed.isEmpty && b.placed.isEmpty)
        XCTAssertEqual(b.restored, 0)
        XCTAssertTrue(mem.windows.isEmpty)
    }

    func testTheSameWindowTwiceIsRefused() {
        let a = MockWindow("Comet", screen)
        XCTAssertThrowsError(try WindowArranger.run(req(["Comet", "Comet"]), env: env([a]), memory: LayoutMemory(), dry: false)) {
            XCTAssertEqual(($0 as? ToolFailure)?.code, .ambiguous)
        }
    }

    func testFullScreenWindowIsRefusedNotLeft() {
        let a = MockWindow("Comet", screen), b = MockWindow("Notes", screen)
        a.fullScreen = true
        XCTAssertThrowsError(try WindowArranger.run(req(["Comet", "Notes"]), env: env([a, b]), memory: LayoutMemory(), dry: false))
        XCTAssertTrue(a.placed.isEmpty && b.placed.isEmpty)
    }

    func testRatioCountMismatchAndUnknownAppFailCleanly() {
        let a = MockWindow("Comet", screen), b = MockWindow("Notes", screen)
        XCTAssertThrowsError(try WindowArranger.run(req(["Comet", "Notes"], ratios: [1, 2, 3]), env: env([a, b]), memory: LayoutMemory(), dry: false))
        XCTAssertThrowsError(try WindowArranger.run(req(["Comet", "Nope"]), env: env([a, b]), memory: LayoutMemory(), dry: false))
    }

    func testSecondDisplayAndDisplayArgument() throws {
        let second = CGRect(x: 1440, y: 0, width: 1920, height: 1080)
        let a = MockWindow("Comet", CGRect(x: 1500, y: 100, width: 800, height: 600)), b = MockWindow("Notes", screen)
        _ = try WindowArranger.run(req(["Comet", "Notes"]), env: env([a, b], areas: [screen, second]), memory: LayoutMemory(), dry: false)
        XCTAssertEqual(a.rect, CGRect(x: 1440, y: 0, width: 960, height: 1080), "the display of the first window")
        var q = req(["Comet", "Notes"])
        q.display = "main"
        _ = try WindowArranger.run(q, env: env([a, b], areas: [screen, second]), memory: LayoutMemory(), dry: false)
        XCTAssertEqual(a.rect.minX, 0)
    }

    // MARK: through the registry (dry run, no Accessibility needed)

    func testTheToolIsRegisteredAndDryRunsOnTheMainDisplay() async throws {
        let reg = ToolRegistry(config: ExecConfig(dryRun: true))
        XCTAssertTrue(reg.implemented.contains("window_arrange"))
        let (v, _) = await reg.run(name: "window_arrange", arguments: [
            "windows": .array([.object(["app": .string("Comet")]), .object(["app": .string("WhatsApp")])]),
            "ratios": .array([.int(70), .int(30)]),
        ])
        let o = try XCTUnwrap(v.objectValue)
        if o["ok"]?.boolValue == true {
            XCTAssertEqual(o["dry_run"]?.boolValue, true)
        } else {
            // with Accessibility the apps must be running; without, the plan is reported
            XCTAssertEqual(o["error"]?.objectValue?["code"]?.stringValue, "not_found")
        }
    }

    func testTheToolRejectsABadRatioListThroughTheSchema() async throws {
        let reg = ToolRegistry(config: ExecConfig(dryRun: true))
        let (v, _) = await reg.run(name: "window_arrange", arguments: ["ratios": .array([.int(0)])])
        XCTAssertEqual(v.objectValue?["ok"]?.boolValue, false)
    }
}

func XCTAssertEqual(_ a: [Double], _ b: [Double], accuracy: Double, file: StaticString = #filePath, line: UInt = #line) {
    XCTAssertEqual(a.count, b.count, file: file, line: line)
    for (x, y) in zip(a, b) { XCTAssertEqual(x, y, accuracy: accuracy, file: file, line: line) }
}

final class WindowLayoutManyTests: XCTestCase {
    let screen = CGRect(x: 0, y: 30, width: 1440, height: 870)

    func make(_ names: [String]) -> [MockWindow] { names.map { MockWindow($0, CGRect(x: 100, y: 100, width: 500, height: 400)) } }

    func env(_ ws: [MockWindow]) -> ArrangeEnv {
        ArrangeEnv(areas: { [self.screen] },
                   resolve: { app, _ in
                       guard let w = ws.first(where: { $0.app.lowercased() == app.lowercased() }) else { throw ToolFailure(.notFound, "\(app) is not running") }
                       return w
                   },
                   front: { ws[0] })
    }

    func req(_ apps: [String], _ kind: LayoutKind? = nil, ratios: [Double]? = nil) -> ArrangeRequest {
        var r = ArrangeRequest()
        r.windows = apps.map { ($0, nil) }
        r.kind = kind
        r.ratios = ratios
        return r
    }

    func testFourWindowsInAGrid() throws {
        let ws = make(["A", "B", "C", "D"])
        _ = try WindowArranger.run(req(["A", "B", "C", "D"], .grid), env: env(ws), memory: LayoutMemory(), dry: false)
        XCTAssertEqual(ws[0].rect, CGRect(x: 0, y: 30, width: 720, height: 435))
        XCTAssertEqual(ws[3].rect, CGRect(x: 720, y: 465, width: 720, height: 435))
    }

    func testFiveWindowsAreRefused() {
        let ws = make(["A", "B", "C", "D", "E"])
        XCTAssertThrowsError(try WindowArranger.run(req(["A", "B", "C", "D", "E"]), env: env(ws), memory: LayoutMemory(), dry: false))
        XCTAssertTrue(ws.allSatisfy { $0.placed.isEmpty })
    }

    func testThreeColumnsThenPercentOfTheMiddleOne() throws {
        let ws = make(["A", "B", "C"]), mem = LayoutMemory()
        _ = try WindowArranger.run(req(["A", "B", "C"]), env: env(ws), memory: mem, dry: false)
        XCTAssertEqual(ws.map(\.rect.width), [480, 480, 480])
        var q = ArrangeRequest()
        q.windows = [("B", nil)]
        q.percent = 60
        let r = try WindowArranger.run(q, env: env(ws), memory: mem, dry: false)
        XCTAssertEqual(r.mode, "percent")
        XCTAssertEqual(ws[1].rect.width, 864)
        XCTAssertEqual(ws[0].rect.width, 288)
        XCTAssertEqual(ws[2].rect.width, 288)
        XCTAssertEqual(ws[2].rect.maxX, 1440)
        XCTAssertEqual(ws[1].rect.minX, ws[0].rect.maxX)
    }

    func testTheLeftOneBiggerByWhichWithoutNamingAnApp() throws {
        let ws = make(["A", "B"]), mem = LayoutMemory()
        _ = try WindowArranger.run(req(["A", "B"]), env: env(ws), memory: mem, dry: false)
        var q = ArrangeRequest()
        q.which = .left
        q.adjust = "bigger"
        _ = try WindowArranger.run(q, env: env(ws), memory: mem, dry: false)
        XCTAssertEqual(ws[0].rect.width, 864)
        q.which = .right
        q.adjust = "bigger"
        _ = try WindowArranger.run(q, env: env(ws), memory: mem, dry: false)
        XCTAssertEqual(ws[1].rect.width, 720)
        XCTAssertEqual(ws[0].rect.width, 720)
    }

    func testResizingInAGridMovesTheColumnEdge() throws {
        let ws = make(["A", "B", "C", "D"]), mem = LayoutMemory()
        _ = try WindowArranger.run(req(["A", "B", "C", "D"], .grid), env: env(ws), memory: mem, dry: false)
        var q = ArrangeRequest()
        q.windows = [("C", nil)]
        q.percent = 70
        _ = try WindowArranger.run(q, env: env(ws), memory: mem, dry: false)
        XCTAssertEqual(ws[0].rect.width, 1008)
        XCTAssertEqual(ws[2].rect.width, 1008)
        XCTAssertEqual(ws[1].rect.minX, 1008)
        XCTAssertEqual(ws[3].rect.width, 432)
    }

    func testMainWindowWithTwoStackedBesideItAndResize() throws {
        let ws = make(["Comet", "Notes", "Terminal"]), mem = LayoutMemory()
        _ = try WindowArranger.run(req(["Comet", "Notes", "Terminal"], .mainLeft, ratios: [60, 40]), env: env(ws), memory: mem, dry: false)
        XCTAssertEqual(ws[0].rect, CGRect(x: 0, y: 30, width: 864, height: 870))
        XCTAssertEqual(ws[1].rect, CGRect(x: 864, y: 30, width: 576, height: 435))
        XCTAssertEqual(ws[2].rect, CGRect(x: 864, y: 465, width: 576, height: 435))
        var q = ArrangeRequest()
        q.windows = [("Terminal", nil)]
        q.adjust = "bigger"
        _ = try WindowArranger.run(q, env: env(ws), memory: mem, dry: false)
        XCTAssertEqual(ws[0].rect.width, 720, "the stack grew by 10 percent, the main window gave it")
        XCTAssertEqual(ws[1].rect.minX, 720)
    }

    func testChangingTheLayoutOfTheLastArrangementWithNoWindowsNamed() throws {
        let ws = make(["A", "B", "C", "D"]), mem = LayoutMemory()
        let e = env(ws)
        _ = try WindowArranger.run(req(["A", "B", "C", "D"]), env: e, memory: mem, dry: false)
        XCTAssertEqual(ws[3].rect.minX, 1080)
        var q = ArrangeRequest()
        q.kind = .grid
        let r = try WindowArranger.run(q, env: e, memory: mem, dry: false)
        XCTAssertEqual(r.mode, "relayout")
        XCTAssertEqual(ws[3].rect, CGRect(x: 720, y: 465, width: 720, height: 435))
        q.kind = .mainRight
        _ = try WindowArranger.run(q, env: e, memory: mem, dry: false)
        XCTAssertEqual(ws[0].rect.minX, 480, "the first window is the big one on the right")
    }

    func testPositionInAGridPutsTheWindowFirst() throws {
        let ws = make(["A", "B", "C", "D"]), mem = LayoutMemory()
        _ = try WindowArranger.run(req(["A", "B", "C", "D"], .grid), env: env(ws), memory: mem, dry: false)
        var q = ArrangeRequest()
        q.windows = [("D", nil)]
        q.position = .left
        _ = try WindowArranger.run(q, env: env(ws), memory: mem, dry: false)
        XCTAssertEqual(ws[3].rect.minX, 0)
        XCTAssertEqual(ws[3].rect.minY, 30)
    }

    func testAStubbornWindowInAGridIsReported() throws {
        let ws = make(["A", "B", "C", "D"])
        ws[0].minWidth = 900
        let r = try WindowArranger.run(req(["A", "B", "C", "D"], .grid), env: env(ws), memory: LayoutMemory(), dry: false)
        XCTAssertNotNil(r.note)
    }
}
