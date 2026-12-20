import XCTest
@testable import NFExecCore

/// The change detector on synthetic frames: nothing here captures the screen.
final class ChangeDetectorTests: XCTestCase {
    let cols = 48, rows = 27

    func page(_ v: UInt8 = 200) -> LumaGrid { LumaGrid(cols: cols, rows: rows, fill: v) }

    /// Feed `frames` one every 100 ms starting at t; returns what fired and the end time.
    func run(_ d: ChangeDetector, _ frames: [LumaGrid], from t: Int = 0) -> (fired: [VisualChange], end: Int) {
        var fired: [VisualChange] = []
        var now = t
        for f in frames {
            if let c = d.ingest(f, atMs: now) { fired.append(c) }
            now += 100
        }
        return (fired, now)
    }

    func testAStillScreenReportsNothing() {
        let d = ChangeDetector()
        let r = run(d, Array(repeating: page(), count: 40))
        XCTAssertTrue(r.fired.isEmpty)
        XCTAssertFalse(d.isPending)
    }

    func testANewWindowFiresOnceAfterItSettles() {
        let d = ChangeDetector()
        var win = page()
        win.fill(x0: 10, y0: 5, x1: 38, y1: 22, value: 40)   // a dark window over 40 percent of the screen
        let r = run(d, Array(repeating: page(), count: 5) + Array(repeating: win, count: 10))
        XCTAssertEqual(r.fired.count, 1)
        let c = r.fired[0]
        XCTAssertGreaterThanOrEqual(c.significance, 0.9)
        XCTAssertEqual(c.bbox[0], 10.0 / 48, accuracy: 0.001)
        XCTAssertEqual(c.bbox[2], 28.0 / 48, accuracy: 0.001)
        XCTAssertEqual(c.detail, "")
    }

    func testTheClockSettlesAChangeWhenTheStreamGoesSilent() {
        // ScreenCaptureKit sends no frames for a still screen: tick() has to notice the quiet.
        let d = ChangeDetector()
        var win = page(); win.fill(x0: 10, y0: 5, x1: 38, y1: 22, value: 40)
        _ = d.ingest(page(), atMs: 0)
        XCTAssertNil(d.ingest(win, atMs: 100))
        XCTAssertNil(d.tick(atMs: 200))
        XCTAssertNil(d.tick(atMs: 300))
        let c = d.tick(atMs: 400)
        XCTAssertNotNil(c)
        XCTAssertNil(d.tick(atMs: 500), "reported once")
    }

    func testAMaskedRegionIsReleasedByTheClockAfterTheVideoStops() {
        let d = ChangeDetector()
        var t = 0
        for i in 0..<40 {
            var g = page(); g.fill(x0: 16, y0: 9, x1: 32, y1: 18, value: UInt8(40 + (i % 2) * 150))
            _ = d.ingest(g, atMs: t); t += 100
        }
        XCTAssertGreaterThan(d.maskedCount, 0)
        _ = d.tick(atMs: t + 3000)
        XCTAssertEqual(d.maskedCount, 0)
    }

    func testTheEventWaitsForTheSettleTime() {
        let d = ChangeDetector()
        var win = page(); win.fill(x0: 10, y0: 5, x1: 38, y1: 22, value: 40)
        _ = d.ingest(page(), atMs: 0)
        XCTAssertNil(d.ingest(win, atMs: 100))
        XCTAssertNil(d.ingest(win, atMs: 200))   // 100 ms quiet
        XCTAssertNil(d.ingest(win, atMs: 300))   // 200 ms quiet
        XCTAssertNotNil(d.ingest(win, atMs: 400)) // 300 ms >= 250
        XCTAssertEqual(d.quietMs(at: 400), 300)
    }

    func testABannerInTheCornerFiresThroughTheRegionRule() {
        let d = ChangeDetector()
        var banner = page()
        banner.fill(x0: 36, y0: 1, x1: 47, y1: 4, value: 30)   // about 2.5 percent of the screen
        let r = run(d, Array(repeating: page(), count: 5) + Array(repeating: banner, count: 10))
        XCTAssertEqual(r.fired.count, 1)
        XCTAssertGreaterThanOrEqual(r.fired[0].significance, 0.5)
        XCTAssertGreaterThan(r.fired[0].bbox[0], 0.7)   // top right
        XCTAssertLessThan(r.fired[0].bbox[1], 0.2)
    }

    func testACursorBlinkAndAHoverNeverFire() {
        let d = ChangeDetector()
        var frames: [LumaGrid] = []
        for i in 0..<60 {
            var g = page()
            if (i / 5) % 2 == 0 { g[20, 12] = 20 }           // one cell blinks every 500 ms
            if i >= 30 { g.fill(x0: 5, y0: 5, x1: 8, y1: 6, value: 120) }   // a hover highlight appears once
            frames.append(g)
        }
        let r = run(d, frames)
        XCTAssertTrue(r.fired.isEmpty, "\(r.fired)")
    }

    func testAVideoRegionIsMaskedAndStopsCounting() {
        let d = ChangeDetector()
        var frames: [LumaGrid] = []
        for i in 0..<80 {
            var g = page()
            // A video in the middle third: every frame is different.
            g.fill(x0: 16, y0: 9, x1: 32, y1: 18, value: UInt8(40 + (i % 2) * 150))
            frames.append(g)
        }
        let r = run(d, frames)
        XCTAssertGreaterThan(d.maskedCount, 100, "the video cells must be masked")
        // Early frames may report the video starting, and then no more.
        XCTAssertLessThanOrEqual(r.fired.count, 2)
        let late = run(d, frames.suffix(20).map { $0 }, from: r.end)
        XCTAssertTrue(late.fired.isEmpty, "a masked video produces no events")
        // A banner over the page while the video still plays is still seen.
        var banner = frames[0]
        banner.fill(x0: 36, y0: 1, x1: 47, y1: 4, value: 20)
        let b = run(d, Array(repeating: banner, count: 8).enumerated().map { i, g in
            var g = g; g.fill(x0: 16, y0: 9, x1: 32, y1: 18, value: UInt8(40 + (i % 2) * 150)); return g
        }, from: late.end)
        XCTAssertEqual(b.fired.count, 1)
        XCTAssertGreaterThan(b.fired.first?.bbox[0] ?? 0, 0.7)
    }

    func testAVideoThatStopsIsUnmasked() {
        let d = ChangeDetector()
        var frames: [LumaGrid] = []
        for i in 0..<60 {
            var g = page(); g.fill(x0: 16, y0: 9, x1: 32, y1: 18, value: UInt8(40 + (i % 2) * 150)); frames.append(g)
        }
        _ = run(d, frames)
        XCTAssertGreaterThan(d.maskedCount, 0)
        _ = run(d, Array(repeating: page(), count: 60), from: 10_000)
        XCTAssertEqual(d.maskedCount, 0)
    }

    func testAChangeThatNeverSettlesIsReportedAtTheCap() {
        let d = ChangeDetector()
        var frames: [LumaGrid] = [page()]
        // A window being dragged across the screen: new cells change every frame, none for long.
        for i in 0..<30 {
            var g = page()
            g.fill(x0: i, y0: 6, x1: i + 10, y1: 18, value: 40)
            frames.append(g)
        }
        let r = run(d, frames)
        XCTAssertFalse(r.fired.isEmpty)
        XCTAssertEqual(r.fired[0].detail, "still_changing")
    }

    func testEmptyGridSizeChangeRestartsCleanly() {
        let d = ChangeDetector()
        _ = d.ingest(LumaGrid(cols: 4, rows: 4, fill: 1), atMs: 0)
        XCTAssertNil(d.ingest(LumaGrid(cols: 8, rows: 8, fill: 1), atMs: 100))
        XCTAssertNil(d.ingest(LumaGrid(cols: 8, rows: 8, fill: 1), atMs: 200))
    }

    func testHashDistanceSeesStructureNotBrightness() {
        var a = page(100)
        a.fill(x0: 0, y0: 0, x1: 24, y1: 27, value: 220)
        var brighter = a
        for i in 0..<brighter.cells.count { brighter.cells[i] = UInt8(min(255, Int(brighter.cells[i]) + 20)) }
        XCTAssertEqual(ChangeDetector.hashDistance(a, brighter, mask: []), 0)
        var flipped = page(100)
        flipped.fill(x0: 24, y0: 0, x1: 48, y1: 27, value: 220)
        XCTAssertGreaterThan(ChangeDetector.hashDistance(a, flipped, mask: []), 6)
        XCTAssertEqual(ChangeDetector.hashDistance(page(), page(), mask: []), 0)
    }

    // MARK: event log and window diff

    func testEventLogCursorAndCapacity() {
        var t = 0
        let log = EventLog(capacity: 3, clock: { t += 10; return t })
        for i in 1...5 { log.add(kind: "window_opened", app: "A", title: "w\(i)") }
        XCTAssertEqual(log.latest, 5)
        XCTAssertEqual(log.since(0).map(\.seq), [3, 4, 5], "the oldest events fell off")
        XCTAssertEqual(log.since(4).map(\.title), ["w5"])
        XCTAssertTrue(log.since(5).isEmpty)
        XCTAssertTrue(log.recentlyAdded(kind: "window_opened", app: "A", title: "w5", withinMs: 100))
        XCTAssertFalse(log.recentlyAdded(kind: "dialog", app: "A", title: "w5", withinMs: 100))
        let v = log.since(4)[0].value.objectValue
        XCTAssertEqual(v?["kind"]?.stringValue, "window_opened")
        XCTAssertEqual(v?["seq"]?.intValue, 5)
    }

    func win(_ id: Int, _ owner: String, _ title: String = "", layer: Int = 0, _ b: [Double] = [0, 0, 400, 300]) -> ScreenWindow {
        ScreenWindow(id: id, owner: owner, title: title, layer: layer, bounds: b)
    }

    func testWindowDiffFindsOpenedAndClosedWindowsAndBanners() {
        let old = [1: win(1, "Safari"), 2: win(2, "Notes")]
        let new = [win(1, "Safari"), win(3, "Google Chrome", "Who's using Chrome?"),
                   win(4, "NotificationCenter", layer: 23, [900, 30, 360, 80])]
        let d = WindowDiff.diff(old: old, new: new)
        XCTAssertEqual(d.opened.map(\.id), [3, 4])
        XCTAssertEqual(d.closed.map(\.id), [2])
        XCTAssertTrue(WindowDiff.isBanner(new[2]))
        XCTAssertFalse(WindowDiff.isBanner(new[1]))
    }

    func testWindowDiffIgnoresTooltipsCursorsAndTheWindowServer() {
        let new = [win(1, "Window Server"), win(2, "Safari", layer: 2147483630, [0, 0, 32, 32]),
                   win(3, "Safari", layer: 0, [0, 0, 30, 18]), win(4, "Dock", layer: 20)]
        XCTAssertTrue(WindowDiff.diff(old: [:], new: new).opened.isEmpty)
    }
}
