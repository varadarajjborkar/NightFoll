import AppKit
import XCTest
@testable import NFExecCore

final class ScreenTextTests: XCTestCase {
    func testAPlaceInThePictureIsAPlaceOnTheScreen() {
        let r = ScreenText.placed(CGRect(x: 0.5, y: 0.75, width: 0.1, height: 0.05), in: CGRect(x: 100, y: 50, width: 1000, height: 800))
        XCTAssertEqual(r.minX, 600, accuracy: 0.01)
        XCTAssertEqual(r.minY, 210, accuracy: 0.01)
        XCTAssertEqual(r.height, 40, accuracy: 0.01)
    }

    func testAButtonIsReadOffAPicture() async throws {
        let size = NSSize(width: 800, height: 400)
        let rep = try XCTUnwrap(NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 800, pixelsHigh: 400, bitsPerSample: 8, samplesPerPixel: 4,
                                                 hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
        NSColor.white.setFill()
        NSRect(origin: .zero, size: size).fill()
        ("Reject all" as NSString).draw(at: NSPoint(x: 500, y: 100), withAttributes: [.font: NSFont.systemFont(ofSize: 28), .foregroundColor: NSColor.black])
        NSGraphicsContext.restoreGraphicsState()
        let image = try XCTUnwrap(rep.cgImage)
        let lines = await TextReader.shared.read(image, region: CGRect(x: 0, y: 0, width: 800, height: 400), limitMs: 20_000)
        let line = try XCTUnwrap(lines?.first { $0.text == "Reject all" }, "\(String(describing: lines))")
        XCTAssertTrue(CGRect(x: 480, y: 250, width: 180, height: 70).contains(CGPoint(x: line.frame.midX, y: line.frame.midY)), "\(line.frame)")
    }
}
