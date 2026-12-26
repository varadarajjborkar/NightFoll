import CoreGraphics
import Foundation
import MCP

/// A part of the main display with every pixel it has, for the second look of the pointing model.
/// The ordinary picture holds one pixel for a point; a Retina display has two.
public enum SharpLook {
    public static let names: Set<String> = ["screen_sharp"]

    public static var tools: [Tool] {
        let side: Value = .object(["type": .string("number")])
        return [Tool(name: "screen_sharp", description: "Executor extra: a part of the main display (x, y, w, h in points) with all its pixels.",
                     inputSchema: .object(["type": .string("object"), "properties": .object(["x": side, "y": side, "w": side, "h": side]),
                                           "required": .array(["x", "y", "w", "h"].map { .string($0) }), "additionalProperties": .bool(true)]))]
    }

    /// The pixels to cut out of a picture of `region` for the part `want`, and the part of the screen they show. The cut is on
    /// whole pixels, so the part that is told is the one that was cut. nil when nothing of it is in the picture.
    static func cut(_ want: CGRect, of region: CGRect, width: Int, height: Int) -> (pixels: CGRect, part: CGRect)? {
        guard region.width > 0, region.height > 0, width > 0, height > 0 else { return nil }
        let sx = Double(width) / region.width, sy = Double(height) / region.height
        let px = CGRect(x: (want.minX - region.minX) * sx, y: (want.minY - region.minY) * sy, width: want.width * sx, height: want.height * sy)
            .integral.intersection(CGRect(x: 0, y: 0, width: width, height: height))
        guard !px.isNull, px.width >= 16, px.height >= 16 else { return nil }
        return (px, CGRect(x: region.minX + px.minX / sx, y: region.minY + px.minY / sy, width: px.width / sx, height: px.height / sy))
    }

    public static func call(_ params: CallTool.Parameters) async -> CallTool.Result {
        let start = Date()
        func number(_ k: String) -> Double? {
            let v = params.arguments?[k]
            return v?.doubleValue ?? v?.intValue.map(Double.init)
        }
        do {
            guard CGPreflightScreenCaptureAccess() else { throw ToolFailure.denied(.screenRecording, "a look at the screen needs Screen Recording permission") }
            guard let x = number("x"), let y = number("y"), let w = number("w"), let h = number("h") else {
                throw ToolFailure(.failed, "screen_sharp needs x, y, w and h")
            }
            let shot = try await ScreenGrab.image(window: false, maxSide: 8192, sharp: true)
            guard let c = cut(CGRect(x: x, y: y, width: w, height: h), of: shot.region, width: shot.image.width, height: shot.image.height),
                  let part = shot.image.cropping(to: c.pixels) else {
                throw ToolFailure(.notFound, "that part is not on the main display")
            }
            let jpeg = try ScreenGrab.jpeg(part)
            let v = Value.object(["ok": .bool(true), "summary": .string("A sharp part of the screen (\(part.width)x\(part.height) px)."),
                                  "image_width": .int(part.width), "image_height": .int(part.height),
                                  "origin_x": .double(c.part.minX), "origin_y": .double(c.part.minY),
                                  "screen_per_pixel": .double(c.part.width / Double(part.width)),
                                  "region": .object(["x": .double(c.part.minX), "y": .double(c.part.minY),
                                                     "width": .double(c.part.width), "height": .double(c.part.height)]),
                                  "elapsed_ms": .int(Int(Date().timeIntervalSince(start) * 1000))])
            return CallTool.Result(content: [.text(text: jsonString(v), annotations: nil, _meta: nil),
                                             .image(data: jpeg.base64EncodedString(), mimeType: "image/jpeg", annotations: nil, _meta: nil)],
                                   structuredContent: Optional<Value>.some(v), isError: nil)
        } catch {
            let why = (error as? ToolFailure)?.message ?? error.localizedDescription
            let v = Value.object(["ok": .bool(false), "summary": .string(why), "error": .object(["code": .string("failed"), "message": .string(why)])])
            return CallTool.Result(content: [.text(text: jsonString(v), annotations: nil, _meta: nil)], structuredContent: Optional<Value>.some(v), isError: nil)
        }
    }
}
