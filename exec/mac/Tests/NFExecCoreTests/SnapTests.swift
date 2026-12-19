import CoreGraphics
import XCTest
@testable import NFExecCore

/// Pure geometry tests for click snapping. No accessibility calls, no input.
final class SnapTests: XCTestCase {
    let cfg = SnapConfig(maxDistance: 12)
    let snap = SnapConfig()

    func button(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat = 20, _ h: CGFloat = 20, role: String = "AXButton", enabled: Bool = true) -> SnapCandidate {
        SnapCandidate(role: role, label: "b", frame: CGRect(x: x, y: y, width: w, height: h), enabled: enabled)
    }

    func testDefaults() {
        XCTAssertEqual(snap.maxDistance, 4)
        XCTAssertEqual(snap.maxControlSize, CGSize(width: 160, height: 64))
        // 3 points left of a 100x40 button: snapped to its centre.
        let b = button(100, 100, 100, 40)
        let r = Snap.apply(CGPoint(x: 97, y: 120), candidates: [b], config: snap)
        XCTAssertEqual(r.point, CGPoint(x: 150, y: 120))
        // 5 points away: a near-miss fixer does not reach that far.
        XCTAssertEqual(Snap.apply(CGPoint(x: 95, y: 120), candidates: [b], config: snap).reason, .tooFar)
        // 161 wide or 65 high: a container, never a target.
        XCTAssertEqual(Snap.apply(CGPoint(x: 97, y: 120), candidates: [button(100, 100, 161, 40)], config: snap).reason, .noCandidate)
        XCTAssertEqual(Snap.apply(CGPoint(x: 97, y: 120), candidates: [button(100, 100, 100, 65)], config: snap).reason, .noCandidate)
        XCTAssertEqual(Snap.apply(CGPoint(x: 97, y: 120), candidates: [button(100, 100, 160, 64)], config: snap).reason, .nearest)
        // Disabled control: nothing happens.
        XCTAssertEqual(Snap.apply(CGPoint(x: 97, y: 120), candidates: [button(100, 100, 100, 40, enabled: false)], config: snap).reason, .noCandidate)
    }

    func testInsideStaysUnlessCentreInsideIsSet() {
        let b = button(100, 100, 100, 40)
        let p = CGPoint(x: 101, y: 101)
        XCTAssertEqual(Snap.apply(p, candidates: [b], config: snap).point, p)
        var c = snap; c.centreInside = true
        XCTAssertEqual(Snap.apply(p, candidates: [b], config: c).point, CGPoint(x: 150, y: 120))
    }

    func testResultDataCarriesFromAndRole() {
        let r = Snap.apply(CGPoint(x: 97, y: 110), candidates: [button(100, 100)], config: snap)
        let d = r.data(from: CGPoint(x: 97, y: 110))
        XCTAssertEqual(d["snap"]?.stringValue, "nearest")
        XCTAssertEqual(d["snap_from_x"]?.intValue, 97)
        XCTAssertEqual(d["snap_role"]?.stringValue, "AXButton")
        XCTAssertTrue(Snap.apply(CGPoint(x: 5, y: 5), candidates: [], config: .off).data(from: .zero).isEmpty)
    }

    func testOffSwitch() {
        let r = Snap.apply(CGPoint(x: 5, y: 5), candidates: [button(0, 0)], config: .off)
        XCTAssertEqual(r.reason, .off)
        XCTAssertEqual(r.point, CGPoint(x: 5, y: 5))
    }

    func testNearMissSnapsToCentre() {
        // Button 100..120 x 100..120, point 6 points left of it.
        let r = Snap.apply(CGPoint(x: 94, y: 110), candidates: [button(100, 100)], config: cfg)
        XCTAssertEqual(r.reason, .nearest)
        XCTAssertEqual(r.point, CGPoint(x: 110, y: 110))
    }

    func testTooFarStays() {
        let r = Snap.apply(CGPoint(x: 60, y: 110), candidates: [button(100, 100)], config: cfg)
        XCTAssertEqual(r.reason, .tooFar)
        XCTAssertEqual(r.point, CGPoint(x: 60, y: 110))
    }

    func testAmbiguousStays() {
        // Two buttons, the point is about the same distance from both.
        let r = Snap.apply(CGPoint(x: 120, y: 110), candidates: [button(100, 100, 16, 20), button(124, 100, 16, 20)], config: cfg)
        XCTAssertEqual(r.reason, .ambiguous)
        XCTAssertEqual(r.point, CGPoint(x: 120, y: 110))
    }

    func testClearWinnerBeatsFarNeighbour() {
        let r = Snap.apply(CGPoint(x: 96, y: 110), candidates: [button(100, 100), button(135, 100)], config: cfg)
        XCTAssertEqual(r.reason, .nearest)
        XCTAssertEqual(r.target?.frame.minX, 100)
    }

    func testInsideKeepsAnyPoint() {
        let big = button(100, 100, 100, 40)
        let r = Snap.apply(CGPoint(x: 150, y: 120), candidates: [big], config: cfg)
        XCTAssertEqual(r.reason, .inside)
        XCTAssertEqual(r.point, CGPoint(x: 150, y: 120))
    }

    func testSmallestContainingElementWins() {
        let outer = button(0, 0, 200, 60, role: "AXPopUpButton")
        let inner = button(90, 20, 20, 20)
        let r = Snap.apply(CGPoint(x: 92, y: 30), candidates: [outer, inner], config: cfg)
        XCTAssertEqual(r.target?.frame, inner.frame)
    }

    func testContainersAndDisabledAndHugeAreIgnored() {
        let group = button(100, 100, role: "AXGroup")
        let off = button(100, 100, enabled: false)
        let canvas = button(0, 0, 900, 700)
        let r = Snap.apply(CGPoint(x: 96, y: 110), candidates: [group, off, canvas], config: cfg)
        XCTAssertEqual(r.reason, .noCandidate)
        XCTAssertEqual(r.point, CGPoint(x: 96, y: 110))
    }

    func testAllowanceScalesWithElementSize() {
        // A 6-point-wide control only tolerates 0.5 * 6 + 6 = 9 points even though the cap is 12.
        let tiny = button(100, 100, 6, 6)
        XCTAssertEqual(Snap.apply(CGPoint(x: 92, y: 103), candidates: [tiny], config: cfg).reason, .nearest)
        XCTAssertEqual(Snap.apply(CGPoint(x: 89, y: 103), candidates: [tiny], config: cfg).reason, .tooFar)
    }

    func testEnvironmentParsing() {
        XCTAssertEqual(SnapConfig.fromEnvironment([:]).maxDistance, 4)
        XCTAssertEqual(SnapConfig.fromEnvironment(["NIGHTFOLL_SNAP_PX": "10"]).maxDistance, 10)
        XCTAssertEqual(SnapConfig.fromEnvironment(["NIGHTFOLL_SNAP_PX": "0"]).maxDistance, 0)
        XCTAssertEqual(SnapConfig.fromEnvironment(["NIGHTFOLL_SNAP_PX": "off"]).maxDistance, 0)
        XCTAssertEqual(SnapConfig.fromEnvironment(["NIGHTFOLL_SNAP_PX": "9999"]).maxDistance, 4)
        XCTAssertEqual(SnapConfig.fromEnvironment(["NIGHTFOLL_SNAP_PX": "x"]).maxDistance, 4)
        XCTAssertTrue(SnapConfig.fromEnvironment(["NIGHTFOLL_SNAP_CENTRE_INSIDE": "1"]).centreInside)
        XCTAssertFalse(SnapConfig.fromEnvironment([:]).centreInside)
    }
}
