import XCTest
@testable import NFExecCore

final class SharpLookTests: XCTestCase {
    /// A point of the cut picture, back on the screen, the way the agent does it.
    private func back(_ x: Double, _ y: Double, _ c: (pixels: CGRect, part: CGRect)) -> CGPoint {
        CGPoint(x: c.part.minX + x * c.part.width / c.pixels.width, y: c.part.minY + y * c.part.height / c.pixels.height)
    }

    func testTheCutHoldsTwoPixelsForAPointOnARetinaDisplay() throws {
        let c = try XCTUnwrap(SharpLook.cut(CGRect(x: 360, y: 225, width: 720, height: 450), of: CGRect(x: 0, y: 0, width: 1440, height: 900), width: 2880, height: 1800))
        XCTAssertEqual(c.pixels, CGRect(x: 720, y: 450, width: 1440, height: 900))
        XCTAssertEqual(c.part, CGRect(x: 360, y: 225, width: 720, height: 450))
        XCTAssertEqual(back(100, 50, c), CGPoint(x: 410, y: 250))
    }

    func testOnePixelForAPointStaysOne() throws {
        let c = try XCTUnwrap(SharpLook.cut(CGRect(x: 100, y: 80, width: 640, height: 400), of: CGRect(x: 0, y: 0, width: 1280, height: 800), width: 1280, height: 800))
        XCTAssertEqual(back(100, 50, c), CGPoint(x: 200, y: 130))
    }

    func testAPartThatHangsOverTheEdgeIsToldAsItWasCut() throws {
        let c = try XCTUnwrap(SharpLook.cut(CGRect(x: 1200.3, y: -40, width: 720, height: 450), of: CGRect(x: 0, y: 0, width: 1440, height: 900), width: 2880, height: 1800))
        XCTAssertEqual(c.pixels, CGRect(x: 2400, y: 0, width: 480, height: 820))
        XCTAssertEqual(c.part, CGRect(x: 1200, y: 0, width: 240, height: 410))
    }

    func testAPartOnAnotherDisplayGivesNothing() {
        XCTAssertNil(SharpLook.cut(CGRect(x: -900, y: 100, width: 400, height: 300), of: CGRect(x: 0, y: 0, width: 1440, height: 900), width: 2880, height: 1800))
    }
}
