import CoreGraphics
import XCTest
@testable import NFExecCore

final class TreeWalkTests: XCTestCase {
    func testAFoundLinkIsWrittenAsTheTreeWritesIt() {
        XCTAssertEqual(PageFind.line(3, role: "AXLink", label: "Next \"page\"\n2", frame: CGRect(x: 10, y: 1500, width: 60, height: 20), enabled: true),
                       "e3 Link \"Next 'page' 2\" @10,1500,60,20")
        XCTAssertEqual(PageFind.line(1, role: "AXButton", label: "Next", frame: nil, enabled: false), "e1 Button \"Next\" [disabled]")
    }

    /// Thirty nameless groups around a result cost no depth; the result is still listed.
    func testWrappersAddNoDepth() {
        let walk = TreeWalk(maxDepth: 14, maxNodes: 400)
        var depth = 4
        for _ in 0..<30 { depth = TreeWalk.below(depth, shown: false) }
        XCTAssertEqual(depth, 4)
        XCTAssertTrue(walk.descends(depth: depth, raw: 34))
        for _ in 0..<11 { depth = TreeWalk.below(depth, shown: true) }
        XCTAssertFalse(walk.descends(depth: depth, raw: 45))
        XCTAssertFalse(walk.descends(depth: 2, raw: TreeWalk.maxRaw + 1))
    }

    func testAWalkStopsAtItsNodesAndSaysSo() {
        var walk = TreeWalk(maxDepth: 14, maxNodes: 2)
        XCTAssertTrue(walk.enter())
        walk.count = 2
        XCTAssertFalse(walk.enter())
        XCTAssertTrue(walk.truncated)
    }

    func testWhatIsScrolledAwayIsOutOfSight() {
        let page = CGRect(x: 60, y: 188, width: 1320, height: 612)
        XCTAssertTrue(TreeWalk.outOfSight(CGRect(x: 80, y: 1400, width: 600, height: 40), page: page))
        XCTAssertFalse(TreeWalk.outOfSight(CGRect(x: 80, y: 780, width: 600, height: 40), page: page))
        XCTAssertFalse(TreeWalk.outOfSight(CGRect(x: 80, y: 1400, width: 0, height: 0), page: page))
    }

    /// Frames of a real results page: the panel ends at 771, the page at 800.
    func testWhatAPanelClipsTakesNoPlace() {
        let page = CGRect(x: 60, y: 188, width: 1320, height: 612)
        let panel = CGRect(x: 949, y: 286, width: 395, height: 485)
        func away(_ x: Int, _ y: Int, _ w: Int, _ h: Int, _ box: CGRect) -> Bool {
            TreeWalk.clippedAway(CGRect(x: x, y: y, width: w, height: h), box: box, page: page)
        }
        XCTAssertTrue(away(965, 771, 348, 0, panel))
        XCTAssertTrue(away(1329, 601, 0, 66, CGRect(x: 949, y: 601, width: 380, height: 66)))
        XCTAssertTrue(away(228, 188, 40, 1, page))
        XCTAssertFalse(away(961, 538, 36, 36, panel))
        XCTAssertFalse(away(949, 286, 395, 0, panel))
        XCTAssertFalse(away(152, 420, 640, 30, page))
    }
}
