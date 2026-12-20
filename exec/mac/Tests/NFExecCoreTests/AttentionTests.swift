import CoreGraphics
import XCTest
@testable import NFExecCore

/// Pure tests for the attention read: window-stack geometry and the Chromium or Electron check.
/// No accessibility calls and no windows are touched.
final class AttentionTests: XCTestCase {
    func testVisibleShareOfAStack() {
        let full = CGRect(x: 0, y: 0, width: 100, height: 100)
        let f = AttentionGeometry.visibleFractions([full, full, CGRect(x: 50, y: 0, width: 100, height: 100)])
        XCTAssertEqual(f[0], 1.0, accuracy: 1e-9)
        XCTAssertEqual(f[1], 0.0, accuracy: 1e-9)
        XCTAssertEqual(f[2], 0.5, accuracy: 1e-9)
    }

    func testOverlappingCoversCountOnce() {
        let f = AttentionGeometry.visibleFractions([
            CGRect(x: 0, y: 0, width: 60, height: 100),
            CGRect(x: 40, y: 0, width: 60, height: 100),
            CGRect(x: 0, y: 0, width: 100, height: 100),
        ])
        XCTAssertEqual(f[2], 0.0, accuracy: 1e-9)
        let g = AttentionGeometry.visibleFractions([CGRect(x: 0, y: 0, width: 50, height: 50), CGRect(x: 0, y: 0, width: 100, height: 100)])
        XCTAssertEqual(g[1], 0.75, accuracy: 1e-9)
    }

    func testChromiumAndElectronAreRecognised() {
        XCTAssertTrue(WebAccess.isChromiumFamily(frameworks: ["Google Chrome Framework.framework"], appName: "Google Chrome", bundleID: "x"))
        XCTAssertTrue(WebAccess.isChromiumFamily(frameworks: ["Comet Framework.framework"], appName: "Comet", bundleID: "x"))
        XCTAssertTrue(WebAccess.isChromiumFamily(frameworks: ["Electron Framework.framework", "Squirrel.framework"], appName: "Slack", bundleID: "com.tinyspeck.slackmacgap"))
        XCTAssertTrue(WebAccess.isChromiumFamily(frameworks: [], appName: "Brave Browser", bundleID: "com.brave.Browser"))
        XCTAssertFalse(WebAccess.isChromiumFamily(frameworks: ["Sparkle.framework"], appName: "Safari", bundleID: "com.apple.Safari"))
        XCTAssertFalse(WebAccess.isChromiumFamily(frameworks: [], appName: "Terminal", bundleID: "com.apple.Terminal"))
    }

    func testAttentionReadIsAnExtraNotASpecTool() {
        XCTAssertEqual(AttentionTools.tools.map(\.name), ["attention_read"])
        XCTAssertFalse(Spec.tools.contains { $0.name == "attention_read" })
    }
}
