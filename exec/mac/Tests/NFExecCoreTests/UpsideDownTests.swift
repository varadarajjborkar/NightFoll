import CoreGraphics
import XCTest
@testable import NFExecCore

/// The squares of the Mac's Chess app come upside down in their board (measured: board 62.5 to 561.5).
final class UpsideDownTests: XCTestCase {
    let board = CGRect(x: 379, y: 62.5, width: 667, height: 499)
    let g1 = CGRect(x: 810, y: 148, width: 40, height: 40)
    lazy var seen = CGRect(x: 810, y: 436, width: 40, height: 40)

    func testAFrameThatAnswersStays() {
        XCTAssertEqual(UpsideDown.right(g1, in: board) { self.g1.contains($0) }, g1)
    }

    func testAnUpsideDownFrameIsTurnedOver() {
        XCTAssertEqual(UpsideDown.right(g1, in: board) { self.seen.contains($0) }, seen)
    }

    func testACoveredElementStaysWhereItSaysItIs() {
        XCTAssertEqual(UpsideDown.right(g1, in: board) { _ in false }, g1)
    }

    func testInTheMiddleNothingIsAsked() {
        let f = CGRect(x: 700, y: 302, width: 40, height: 20)
        XCTAssertEqual(UpsideDown.right(f, in: board) { _ in XCTFail("asked"); return true }, f)
    }
}
