import XCTest
@testable import NFExecCore

final class MacSoundTests: XCTestCase {
    func testOneChannelIsTheMeanOfTheOthers() {
        let x: [Float] = [1, 0, 0.5, 0.5, -1, 1, 9]
        XCTAssertEqual(x.withUnsafeBufferPointer { MacSound.mono($0, channels: 2) }, [0.5, 0.5, 0])
        XCTAssertEqual(x.withUnsafeBufferPointer { MacSound.mono($0, channels: 1) }, x)
    }

    func testARecordSaysWhenItsSoundWasPlayed() {
        let d = [UInt8](MacSound.record([0.25, -1], rate: 48_000, first: 5, written: 9))
        XCTAssertEqual(d.count, 32 + 8)
        XCTAssertEqual(Array(d[0..<4]), Array("NFMS".utf8))
        XCTAssertEqual(Array(d[4..<8]), [2, 0, 0, 0])
        XCTAssertEqual(d[16], 5)
        XCTAssertEqual(d[24], 9)
        XCTAssertEqual(d[32..<36].reversed().reduce(0) { $0 << 8 | UInt32($1) }, Float(0.25).bitPattern)
    }
}
