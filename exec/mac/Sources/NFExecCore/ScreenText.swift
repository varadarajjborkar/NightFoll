import AppKit
import Foundation
import MCP
import Vision

/// The text of a window as it is seen. Some apps leave buttons out of what they tell accessibility;
/// their words are on the screen all the same, and reading them takes a fifth of a second.
enum ScreenText {
    struct Line: Equatable { var text: String; var frame: CGRect }

    /// Every line of an image that shows `region` of the screen, in screen points.
    static func lines(of image: CGImage, region: CGRect, quick: Bool = false) -> [Line] {
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = quick ? .fast : .accurate
        // Names of buttons are no sentences: a "corrected" one is another one.
        request.usesLanguageCorrection = false
        request.recognitionLanguages = ["en-US"]
        try? VNImageRequestHandler(cgImage: image).perform([request])
        return (request.results ?? []).compactMap { r in
            guard let t = r.topCandidates(1).first?.string.trimmingCharacters(in: .whitespaces), !t.isEmpty else { return nil }
            return Line(text: t, frame: placed(r.boundingBox, in: region))
        }
    }

    /// Vision counts from the bottom left, from 0 to 1.
    static func placed(_ box: CGRect, in region: CGRect) -> CGRect {
        CGRect(x: region.minX + box.minX * region.width, y: region.minY + (1 - box.maxY) * region.height,
               width: box.width * region.width, height: box.height * region.height)
    }
}

/// Reads one picture at a time. macOS prepares its better text model once for every new build of a
/// program, for up to two minutes. Until then the quick one reads, which needs no preparation.
final class TextReader: @unchecked Sendable {
    static let shared = TextReader()
    private let lock = NSLock()
    private var busy = false
    private var ready = false

    private func take() -> Bool {
        lock.lock(); defer { lock.unlock() }
        if busy { return false }
        busy = true
        return true
    }

    private func release() { lock.lock(); busy = false; lock.unlock() }

    /// The lines, or nil when the reader is still at work or takes longer than `limitMs`.
    func read(_ image: CGImage, region: CGRect, limitMs: Int) async -> [ScreenText.Line]? {
        let quick = lock.withLock { !ready }
        guard quick || take() else { return nil }
        return await withCheckedContinuation { (k: CheckedContinuation<[ScreenText.Line]?, Never>) in
            let once = Once(k)
            DispatchQueue.global(qos: .userInitiated).async {
                let lines = ScreenText.lines(of: image, region: region, quick: quick)
                if !quick { self.release() }
                once.resume(lines)
            }
            DispatchQueue.global().asyncAfter(deadline: .now() + .milliseconds(limitMs)) { once.resume(nil) }
        }
    }

    /// Get the text model ready while nobody needs it.
    func warmUp() {
        guard take() else { return }
        DispatchQueue.global(qos: .utility).async {
            let c = CGContext(data: nil, width: 64, height: 32, bitsPerComponent: 8, bytesPerRow: 0,
                              space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)
            if let image = c?.makeImage() { _ = ScreenText.lines(of: image, region: .zero) }
            self.lock.withLock { self.ready = true }
            self.release()
        }
    }

    private final class Once: @unchecked Sendable {
        private let lock = NSLock()
        private var k: CheckedContinuation<[ScreenText.Line]?, Never>?
        init(_ k: CheckedContinuation<[ScreenText.Line]?, Never>) { self.k = k }
        func resume(_ v: [ScreenText.Line]?) {
            lock.lock(); let c = k; k = nil; lock.unlock()
            c?.resume(returning: v)
        }
    }
}

/// The executor extra for text that is only in the picture, outside the spec like `page_find`.
public enum TextTools {
    public static let names: Set<String> = ["screen_text"]

    public static var tools: [Tool] {
        [Tool(name: "screen_text", description: "Executor extra: the lines of text seen in the front window, read off its picture, each with its place on the screen.",
              inputSchema: .object(["type": .string("object"), "properties": .object([:]), "additionalProperties": .bool(true)]))]
    }

    public static func call(_ params: CallTool.Parameters) async -> CallTool.Result {
        let start = Date()
        var obj: [String: Value] = [:]
        do {
            guard CGPreflightScreenCaptureAccess() else { throw ToolFailure.denied(.screenRecording, "reading the screen needs Screen Recording permission") }
            let shot = try await ScreenGrab.image(window: true, maxSide: 2880, sharp: true)
            guard let lines = await TextReader.shared.read(shot.image, region: shot.region, limitMs: 1200) else {
                throw ToolFailure(.failed, "the text reader is not ready yet")
            }
            obj = ["ok": .bool(true), "summary": .string("\(lines.count) lines of text."),
                   "lines": .array(lines.map { l in
                       .object(["text": .string(l.text), "x": .int(Int(l.frame.minX)), "y": .int(Int(l.frame.minY)),
                                "w": .int(Int(l.frame.width)), "h": .int(Int(l.frame.height))])
                   })]
        } catch {
            let why = (error as? ToolFailure)?.message ?? error.localizedDescription
            obj = ["ok": .bool(false), "summary": .string(why), "error": .object(["code": .string("failed"), "message": .string(why)])]
        }
        obj["elapsed_ms"] = .int(Int(Date().timeIntervalSince(start) * 1000))
        let v = Value.object(obj)
        return CallTool.Result(content: [.text(text: jsonString(v), annotations: nil, _meta: nil)], structuredContent: Optional<Value>.some(v), isError: nil)
    }
}
