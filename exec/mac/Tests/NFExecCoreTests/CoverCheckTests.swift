import CoreGraphics
import XCTest
@testable import NFExecCore

/// A browser chooser over an editor: the editor's file list shows left of the chooser and lies
/// under it elsewhere. No window server is read.
final class CoverCheckTests: XCTestCase {
    let front: pid_t = 10, back: pid_t = 20
    func win(_ id: CGWindowID, _ pid: pid_t, _ r: CGRect) -> WindowInfo {
        WindowInfo(id: id, pid: pid, app: pid == front ? "Browser" : "Editor", title: "", bounds: r, onScreen: true, layer: 0)
    }
    let chooser = CGRect(x: 210, y: 40, width: 1020, height: 760)
    let editor = CGRect(x: 0, y: 30, width: 1440, height: 800)
    var windows: [WindowInfo] { [win(1, front, chooser), win(2, back, editor)] }

    func testASmallBubbleOfTheSameAppIsNoWall() {
        let page = CGRect(x: 60, y: 45, width: 1320, height: 755)
        XCTAssertTrue(CoverCheck.isBubble(win(3, front, CGRect(x: 1055, y: 125, width: 320, height: 240)), pid: front, own: page))
        XCTAssertFalse(CoverCheck.isBubble(win(3, back, CGRect(x: 1055, y: 125, width: 320, height: 240)), pid: front, own: page))
        XCTAssertFalse(CoverCheck.isBubble(win(3, front, chooser), pid: front, own: page))
    }

    func testAnElementUnderAnotherAppsWindowIsCovered() {
        let c = CoverCheck.covering(point: CGPoint(x: 600, y: 300), pid: back, own: editor, windows: windows)
        XCTAssertEqual(c?.app, "Browser")
    }

    func testTheSameElementStillShowingBesideTheWindowIsNot() {
        XCTAssertNil(CoverCheck.covering(point: CGPoint(x: 120, y: 130), pid: back, own: editor, windows: windows))
    }

    func testAnElementOfTheFrontWindowIsNot() {
        XCTAssertNil(CoverCheck.covering(point: CGPoint(x: 600, y: 300), pid: front, own: chooser, windows: windows))
    }

    func testAWindowOfTheSameAppInFrontCovers() {
        let small = CGRect(x: 500, y: 200, width: 300, height: 200)
        let two = [win(3, front, small), win(1, front, chooser)]
        XCTAssertNotNil(CoverCheck.covering(point: CGPoint(x: 600, y: 300), pid: front, own: chooser, windows: two))
        // a popover reported inside its parent: the parent is not listed again behind it
        XCTAssertNil(CoverCheck.covering(point: CGPoint(x: 600, y: 300), pid: front, own: chooser, windows: [win(3, front, small)]))
    }

    func testABrowserTreeWithoutAWebAreaAsksForThePage() {
        let shell = "e1 Window \"Who's using\" @210,40,1020,760\n e2 Button @220,50,14,14"
        XCTAssertTrue(WebAccess.pageMissing(bundleID: "com.google.Chrome", tree: shell))
        XCTAssertFalse(WebAccess.pageMissing(bundleID: "com.google.Chrome", tree: shell + "\n  e3 WebArea \"x\" @0,0,1,1"))
        XCTAssertFalse(WebAccess.pageMissing(bundleID: "com.apple.finder", tree: shell))
        XCTAssertTrue(WebAccess.pageMissing(bundleID: "com.google.Chrome", tree: "e1 Button \"WebArea\" @0,0,1,1"))
    }
}

final class CutOffTests: XCTestCase {
    // The last row in view of the settings, of which only the upper half was (trial of 26 Dec).
    func testARowHalfOutOfItsWindowIsCutOff() {
        let window = CGRect(x: 717, y: 30, width: 723, height: 470)
        XCTAssertTrue(CoverCheck.isCutOff(CGRect(x: 725, y: 484, width: 198, height: 32), by: window))
        XCTAssertFalse(CoverCheck.isCutOff(CGRect(x: 725, y: 452, width: 198, height: 32), by: window))
        XCTAssertFalse(CoverCheck.isCutOff(CGRect(x: 725, y: 900, width: 198, height: 32), by: window), "far down, not half in view")
    }
}

final class ControlCenterPanelWindowTests: XCTestCase {
    func testAStatusItemIsNotThePanel() {
        let pids: Set<pid_t> = [7]
        XCTAssertFalse(ControlCenterPanel.isPanel(owner: 7, among: pids, bounds: CGRect(x: 1190, y: 0, width: 34, height: 30), alpha: 1))
        XCTAssertTrue(ControlCenterPanel.isPanel(owner: 7, among: pids, bounds: CGRect(x: 1100, y: 34, width: 320, height: 500), alpha: 1))
        XCTAssertFalse(ControlCenterPanel.isPanel(owner: 8, among: pids, bounds: CGRect(x: 1100, y: 34, width: 320, height: 500), alpha: 1))
    }

    // The row of a System Settings sidebar whose centre lay under the Dock (trial of 22 Dec).
    func testTheDockOrAnotherAppOverAPointBlocksAClickAndAHelperDoesNot() {
        let settings: pid_t = 40
        func hit(_ pid: pid_t, _ bundle: String, _ name: String, _ regular: Bool) -> CoverCheck.Owner {
            CoverCheck.Owner(pid: pid, bundle: bundle, name: name, regular: regular)
        }
        XCTAssertEqual(CoverCheck.blocker(hit: hit(2, "com.apple.dock", "Dock", false), target: settings), "the Dock")
        XCTAssertEqual(CoverCheck.blocker(hit: hit(3, "com.apple.MobileSMS", "Messages", true), target: settings), "Messages")
        XCTAssertNil(CoverCheck.blocker(hit: hit(settings, "com.apple.systempreferences", "System Settings", true), target: settings))
        XCTAssertNil(CoverCheck.blocker(hit: hit(4, "com.apple.WebKit.WebContent", "Web Content", false), target: settings))
        XCTAssertNil(CoverCheck.blocker(hit: nil, target: settings))
    }

    func testOnlyARowCellButtonOrLinkStandsInForTheElement() {
        XCTAssertEqual(CoverCheck.reach(roles: ["AXStaticText", "AXCell", "AXRow", "AXOutline"]), 2)
        XCTAssertEqual(CoverCheck.reach(roles: ["AXStaticText", "AXGroup", "AXButton", "AXToolbar"]), 2)
        XCTAssertEqual(CoverCheck.reach(roles: ["AXStaticText", "AXGroup", "AXGroup", "AXWebArea"]), 0)
        XCTAssertEqual(CoverCheck.reach(roles: ["AXRow"]), 0)
    }
}
