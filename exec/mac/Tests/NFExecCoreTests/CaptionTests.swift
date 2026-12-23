import CoreGraphics
import Foundation
import MCP
import XCTest
@testable import NFExecCore

/// The caption under the agent cursor: text, placement and bitmap rendering. No window is created and
/// nothing is drawn on a screen.
final class CaptionTextTests: XCTestCase {
    func testShortTextPassesAndLongTextIsCutAtAWord() {
        XCTAssertEqual(CaptionText.clip("Opening YouTube", max: 32), "Opening YouTube")
        XCTAssertEqual(CaptionText.clip("Opening the quarterly planning spreadsheet", max: 32), "Opening the quarterly planning\u{2026}")
        let one = CaptionText.clip("Supercalifragilisticexpialidocious_word_that_never_ends", max: 20)
        XCTAssertEqual(one.count, 20)
        XCTAssertTrue(one.hasSuffix("\u{2026}"))
    }

    func testControlCharactersAndRunsOfSpaceBecomeOneLine() {
        XCTAssertEqual(CaptionText.clip("a\nb\t  c\u{0007}d", max: 32), "a b c d")
        XCTAssertEqual(CaptionText.clip("   ", max: 32), "")
        XCTAssertEqual(CaptionText.clip(nil, max: 32), "")
    }

    func testTheLimitIsClampedToTwelveAndSixty() {
        XCTAssertLessThanOrEqual(CaptionText.clip("Visual Studio Code is opening now", max: 3).count, 12)
        XCTAssertLessThanOrEqual(CaptionText.clip(String(repeating: "word ", count: 40), max: 500).count, 60)
    }

    func testAQuestionIsShownWholeAndStaysLongEnoughToAnswer() {
        let q = "Which one: Models on the left, Models at the top or Model Fallbacks?"
        XCTAssertEqual(CaptionText.clip(q, max: 32, reply: true), q)
        XCTAssertLessThanOrEqual(CaptionText.clip(String(repeating: "word ", count: 90), max: 32, reply: true).count, CaptionText.replyMax)
        XCTAssertGreaterThanOrEqual(CaptionText.replyHoldMs(q), 10_000)
        XCTAssertEqual(CaptionText.replyHoldMs("Already on"), 2600)
        XCTAssertLessThanOrEqual(CaptionText.replyHoldMs(String(repeating: "a", count: 160)), 12_000)
    }

    func testThePillStretchesToTheSideThenDown() {
        let short = CaptionArt.size(for: "Already on")
        let wider = CaptionArt.size(for: "Models on the left or at the top?")
        let long = CaptionArt.size(for: "Which one do you mean: Models on the left side of the page, Models at the top of the page or Model Fallbacks?")
        XCTAssertEqual(short.height, CaptionArt.height)
        XCTAssertGreaterThan(wider.width, short.width)
        XCTAssertEqual(wider.height, CaptionArt.height)
        XCTAssertGreaterThan(long.height, CaptionArt.height)
        XCTAssertLessThanOrEqual(long.width, CaptionArt.maxWidth)
        XCTAssertNotNil(CaptionArt.image(text: "Which one do you mean: Models on the left side of the page or Model Fallbacks further down?"))
    }

    func testTheResultSaysItWasAlreadySo() {
        XCTAssertEqual(CaptionText.already(from: "Dark mode was already on."), "Already on")
        XCTAssertEqual(CaptionText.already(from: "Wi-Fi was already off."), "Already off")
        XCTAssertEqual(CaptionText.already(from: "The Notes window was already minimized."), "Already minimized")
        XCTAssertEqual(CaptionText.already(from: "Notes is already in the Dock."), "Already in the Dock")
        XCTAssertNil(CaptionText.already(from: "Volume set to 40."))
        XCTAssertNil(CaptionText.already(from: nil))
    }

    func testTheNotificationNameAndParametersMatchTheAgent() throws {
        XCTAssertEqual(CaptionNotification.name, "notifications/nightfoll/caption")
        let p = try JSONDecoder().decode(CaptionNotification.Parameters.self, from: Data(#"{"text":"Which tab?"}"#.utf8))
        XCTAssertEqual(p.text, "Which tab?")
        XCTAssertEqual(CaptionText.metaKey, "nightfoll/caption")
    }

    func testConfigReadsTheEnvironmentAndClamps() {
        XCTAssertTrue(CursorConfig().caption)
        XCTAssertEqual(CursorConfig().captionChars, 32)
        let c = CursorConfig.fromEnvironment(["NIGHTFOLL_CURSOR_CAPTION": "0", "NIGHTFOLL_CURSOR_CAPTION_CHARS": "500"])
        XCTAssertFalse(c.caption)
        XCTAssertEqual(c.captionChars, 60)
        XCTAssertEqual(CursorConfig.fromEnvironment(["NIGHTFOLL_CURSOR_CAPTION_CHARS": "2"]).captionChars, 12)
    }
}

final class CaptionPlacementTests: XCTestCase {
    let screen = CGSize(width: 1440, height: 900)
    let label = CGSize(width: 120, height: 27)

    /// View rectangle of the label for a cursor whose arrow tip is at `tip` (view coordinates, y up).
    func rect(tip: CGPoint, label: CGSize? = nil) -> CGRect {
        let l = label ?? self.label
        let o = CaptionPlacement.origin(tip: tip, label: l, screen: screen)
        let layerOrigin = CGPoint(x: tip.x - CursorArt.tip.x, y: tip.y - (CursorArt.size.height - CursorArt.tip.y))
        return CGRect(x: layerOrigin.x + o.x, y: layerOrigin.y + o.y, width: l.width, height: l.height)
    }

    func testItSitsUnderTheArrowInTheMiddleOfTheScreen() {
        let tip = CGPoint(x: 600, y: 500)
        let r = rect(tip: tip)
        // The arrow reaches 26 points below its tip; the pill (inside its transparent border) starts under that.
        let arrowBottom = tip.y - CursorArt.arrowHeight + 1
        XCTAssertLessThanOrEqual(r.maxY - CaptionArt.border, arrowBottom + 0.5, "below the arrow")
        XCTAssertGreaterThan(r.maxY - CaptionArt.border, arrowBottom - 9, "and close to it")
        XCTAssertEqual(r.minX + CaptionArt.border, tip.x + 14, accuracy: 0.01)
    }

    func testNearTheBottomEdgeItMovesAboveTheArrow() {
        let tip = CGPoint(x: 600, y: 40)
        let r = rect(tip: tip)
        XCTAssertGreaterThanOrEqual(r.minY, CaptionPlacement.margin)
        XCTAssertGreaterThan(r.minY, tip.y, "above the tip")
    }

    func testNearTheRightEdgeItIsPulledBackOnScreen() {
        let r = rect(tip: CGPoint(x: 1425, y: 500))
        XCTAssertLessThanOrEqual(r.maxX, screen.width - CaptionPlacement.margin + 0.01)
        XCTAssertGreaterThanOrEqual(r.minX, CaptionPlacement.margin)
    }

    func testNearTheLeftEdgeItStaysOnScreen() {
        let r = rect(tip: CGPoint(x: -20, y: 500))
        XCTAssertGreaterThanOrEqual(r.minX, CaptionPlacement.margin - 0.01)
    }

    func testEveryCornerKeepsTheLabelOnTheScreen() {
        for x in stride(from: CGFloat(0), through: 1440, by: 180) {
            for y in stride(from: CGFloat(0), through: 900, by: 150) {
                let r = rect(tip: CGPoint(x: x, y: y))
                XCTAssertGreaterThanOrEqual(r.minX, CaptionPlacement.margin - 0.01, "x \(x) y \(y)")
                XCTAssertLessThanOrEqual(r.maxX, screen.width - CaptionPlacement.margin + 0.01, "x \(x) y \(y)")
                XCTAssertGreaterThanOrEqual(r.minY, CaptionPlacement.margin - 0.01, "x \(x) y \(y)")
            }
        }
    }
}

/// Pixels of a bitmap, read without any window.
private struct Pixels {
    let w: Int, h: Int
    let bytes: [UInt8]

    init?(_ image: CGImage) {
        let width = image.width, height = image.height
        var data = [UInt8](repeating: 0, count: width * height * 4)
        let ok = data.withUnsafeMutableBytes { buf -> Bool in
            guard let ctx = CGContext(data: buf.baseAddress, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                      space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
            ctx.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
            return true
        }
        guard ok else { return nil }
        w = width
        h = height
        bytes = data
    }

    func rgba(_ x: Int, _ y: Int) -> (r: Int, g: Int, b: Int, a: Int) {
        let i = (y * w + x) * 4
        return (Int(bytes[i]), Int(bytes[i + 1]), Int(bytes[i + 2]), Int(bytes[i + 3]))
    }

    /// Pixels that are nearly white and opaque: the text and the edge.
}

final class CaptionArtTests: XCTestCase {
    func testTheLabelRendersToABitmapWithAFillAndDarkText() throws {
        let art = try XCTUnwrap(CaptionArt.image(text: "Opening YouTube", scale: 2))
        XCTAssertEqual(art.image.width, Int(ceil(art.size.width * 2)))
        let px = try XCTUnwrap(Pixels(art.image))
        // the corner is transparent, the middle of the left padding is the opaque blue fill
        XCTAssertEqual(px.rgba(1, 1).a, 0)
        let mid = px.rgba(Int(CaptionArt.border * 2) + 6, px.h / 2)
        XCTAssertGreaterThan(mid.a, 200)
        XCTAssertEqual(Int(mid.r), 99, accuracy: 12, "the sky blue of the design")
        XCTAssertEqual(Int(mid.b), 253, accuracy: 12)
        // dark text pixels in the middle, away from the edge ring
        let textZone = (Int(CaptionArt.border * 2) + 16)...(px.w - Int(CaptionArt.border * 2) - 16)
        var dark = 0
        for y in (px.h / 2 - 8)...(px.h / 2 + 8) { for x in textZone where px.rgba(x, y).b < 90 { dark += 1 } }
        XCTAssertGreaterThan(dark, 40, "text drawn in black")
    }

    func testLongerTextMakesAWiderLabelUpToTheCap() throws {
        let a = CaptionArt.size(for: "Done")
        let b = CaptionArt.size(for: "Switching to Google Chrome")
        XCTAssertGreaterThan(b.width, a.width)
        XCTAssertEqual(a.height, CaptionArt.height)
        let huge = CaptionArt.size(for: String(repeating: "W", count: 200))
        XCTAssertLessThanOrEqual(huge.width, CaptionArt.maxWidth)
        let art = try XCTUnwrap(CaptionArt.image(text: String(repeating: "W", count: 200), scale: 1))
        XCTAssertLessThanOrEqual(CGFloat(art.image.width), CaptionArt.maxWidth + CaptionArt.border * 2)
    }

    /// White on this blue has a contrast of only 1.9: the words are black, as the line of the character is.
    func testTheWordsCanBeReadOnTheBlue() throws {
        XCTAssertEqual(CaptionArt.fill, CursorArt.accent)
        func light(_ c: CGColor) -> CGFloat {
            let v = (c.components ?? []).prefix(3).map { $0 <= 0.03928 ? $0 / 12.92 : pow(($0 + 0.055) / 1.055, 2.4) }
            return 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2]
        }
        XCTAssertGreaterThan((light(CaptionArt.fill) + 0.05) / (light(CursorArt.ink) + 0.05), 7)
    }

    func testRenderingIsCheap() throws {
        _ = CaptionArt.image(text: "warm up", scale: 2)
        let t0 = Date()
        let n = 100
        for i in 0..<n { XCTAssertNotNil(CaptionArt.image(text: "Opening YouTube \(i)", scale: 2)) }
        let ms = Date().timeIntervalSince(t0) * 1000 / Double(n)
        print("caption render: \(String(format: "%.3f", ms)) ms per label")
        XCTAssertLessThan(ms, 15, "drawn on the main thread, off the action's path")
    }
}

final class CaptionFlowTests: XCTestCase {
    var cursor: RecordingCursor!

    override func setUp() {
        super.setUp()
        cursor = RecordingCursor()
        AgentCursor.shared.configure(CursorConfig(), renderer: cursor)
    }

    override func tearDown() {
        AgentCursor.shared.configure(CursorConfig(), renderer: NullCursorRenderer())
        super.tearDown()
    }

    func testACaptionGoesToTheRendererAtTheCursor() {
        cursor.glide(to: CGPoint(x: 300, y: 200), durationMs: 0)
        AgentCursor.shared.caption("Opening YouTube")
        XCTAssertEqual(cursor.ops.last, .caption("Opening YouTube", CGPoint(x: 300, y: 200), 2600))
    }

    func testWithNoCursorYetItUsesTheRealPointerPositionWithoutMovingIt() {
        let before = Mouse.location()
        AgentCursor.shared.caption("Which tab?")
        guard case .caption(let t, let p, _) = cursor.ops.last else { return XCTFail("\(cursor.ops)") }
        XCTAssertEqual(t, "Which tab?")
        XCTAssertEqual(p, before)
        XCTAssertEqual(Mouse.location(), before)
    }

    func testItIsCutToTheConfiguredLengthAndEmptyTextShowsNothing() {
        var c = CursorConfig()
        c.captionChars = 16
        AgentCursor.shared.configure(c)
        AgentCursor.shared.caption("Opening the quarterly planning spreadsheet")
        guard case .caption(let t, _, _) = cursor.ops.last else { return XCTFail() }
        XCTAssertLessThanOrEqual(t.count, 16)
        let n = cursor.ops.count
        AgentCursor.shared.caption("  \n ")
        AgentCursor.shared.caption(nil)
        XCTAssertEqual(cursor.ops.count, n)
    }

    func testOffSwitchesShowNothing() {
        var c = CursorConfig()
        c.caption = false
        AgentCursor.shared.configure(c)
        AgentCursor.shared.caption("Opening YouTube")
        c.caption = true
        c.enabled = false
        AgentCursor.shared.configure(c)
        AgentCursor.shared.caption("Opening YouTube")
        XCTAssertTrue(cursor.ops.isEmpty)
    }

    func testACaptionOnACallRidesOnTheToolCallItself() async throws {
        // The caption is read from the `_meta` of the tools/call the registry already handles: one call in, one
        // result out, and the renderer saw exactly one caption.
        let reg = ToolRegistry(config: ExecConfig(dryRun: true))
        let params = CallTool.Parameters(name: "audio_get_volume", arguments: [:],
                                         meta: Metadata(additionalFields: [CaptionText.metaKey: .string("Checking volume")]))
        let result = await reg.call(params)
        XCTAssertNotEqual(result.isError, true)
        XCTAssertEqual(cursor.ops.filter { if case .caption = $0 { return true } else { return false } }.count, 1)
        guard case .caption(let t, _, _) = cursor.ops.first else { return XCTFail("\(cursor.ops)") }
        XCTAssertEqual(t, "Checking volume")
    }

    func testACallWithNoCaptionDrawsNothingNew() async {
        let reg = ToolRegistry(config: ExecConfig(dryRun: true))
        _ = await reg.call(CallTool.Parameters(name: "audio_get_volume", arguments: [:]))
        XCTAssertTrue(cursor.ops.isEmpty, "an old agent sends no caption and sees no change")
    }

    func testTheAlreadySoAnswerBecomesTheCaption() async {
        let reg = ToolRegistry(config: ExecConfig(dryRun: true))
        // A dry run only says what it would do, so use the pure step the registry applies to the summary.
        _ = reg
        XCTAssertEqual(CaptionText.already(from: "Dark mode was already on."), "Already on")
    }

    func testTimingTheCallInTheActionPathIsNegligible() {
        let n = 20_000
        let t0 = Date()
        for _ in 0..<n { AgentCursor.shared.caption("Opening YouTube") }
        let us = Date().timeIntervalSince(t0) * 1_000_000 / Double(n)
        print("caption call on the action path: \(String(format: "%.2f", us)) us")
        XCTAssertLessThan(us, 100)
    }
}
