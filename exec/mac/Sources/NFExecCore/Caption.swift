import AppKit
import CoreGraphics
import Foundation
import MCP

/// The short caption under the agent cursor ("Opening YouTube", "Already on", "Which tab?").
///
/// The agent writes the text and sends it on messages it sends anyway: `params._meta` of a tool call
/// (`nightfoll/caption`) or one id-less notification for a reply that has no action. This file only
/// cleans the text, places it and draws it into a bitmap, so none of it needs a window to be tested.
enum CaptionText {
    /// `params._meta` key on a tools/call.
    static let metaKey = "nightfoll/caption"
    /// Longest caption any setting allows.
    static let hardMax = 60
    static let ellipsis = "\u{2026}"
    /// Longest reply or question. It is read, so it is shown whole where an action gets a few words.
    static let replyMax = 160

    /// How long a reply stays: the time to read it, and a question long enough to answer it.
    static func replyHoldMs(_ text: String) -> Int {
        let read = 1600 + text.count * 65
        return text.hasSuffix("?") ? Swift.max(10_000, read) : Swift.min(Swift.max(2600, read), 12_000)
    }

    /// One line without control characters, at most `max` characters, cut at a word with an ellipsis.
    /// Empty when there is nothing to show.
    static func clip(_ raw: String?, max: Int, reply: Bool = false) -> String {
        guard let raw else { return "" }
        let limit = reply ? replyMax : Swift.min(Swift.max(max, 12), hardMax)
        let words = raw.split(whereSeparator: { $0.isWhitespace || $0.unicodeScalars.contains { CharacterSet.controlCharacters.contains($0) } })
        let one = words.joined(separator: " ")
        if one.count <= limit { return one }
        let keep = limit - 1
        let head = String(one.prefix(keep))
        let nextIsSpace = one[one.index(one.startIndex, offsetBy: keep)] == " "
        var cut = head
        if !nextIsSpace, let sp = head.lastIndex(of: " "), head.distance(from: head.startIndex, to: sp) >= keep / 3 {
            cut = String(head[..<sp])
        }
        while let l = cut.last, " ,;:-.".contains(l) { cut.removeLast() }
        return cut + ellipsis
    }

    /// "Wi-Fi was already on." -> "Already on". The executor's own result says the state was already
    /// what was asked, so the caption can say so without any extra message or model.
    static func already(from summary: String?) -> String? {
        guard let s = summary, let r = s.range(of: "already", options: [.caseInsensitive]) else { return nil }
        let tail = s[r.upperBound...]
        let words = tail.split(whereSeparator: { ".,;:!".contains($0) }).first.map { $0.split(separator: " ").prefix(3) } ?? []
        guard !words.isEmpty else { return nil }
        return "Already " + words.joined(separator: " ")
    }
}

/// The id-less notification the agent sends for a reply with no action (`notifications/nightfoll/caption`).
/// An executor that does not register it ignores the message.
struct CaptionNotification: MCP.Notification {
    static let name = "notifications/nightfoll/caption"
    struct Parameters: Hashable, Codable, Sendable { var text: String }
}

/// The agent is working on what was said (`notifications/nightfoll/busy`).
struct BusyNotification: MCP.Notification {
    static let name = "notifications/nightfoll/busy"
    struct Parameters: Hashable, Codable, Sendable { var on: Bool }
}

/// Whether the terminal the agent runs in is looked at (`notifications/nightfoll/host`): only for
/// a request that names it.
struct HostNotification: MCP.Notification {
    static let name = "notifications/nightfoll/host"
    struct Parameters: Hashable, Codable, Sendable { var visible: Bool }
}

/// Where the label sits relative to the cursor image, pure so it is tested without a screen.
enum CaptionPlacement {
    /// Extra gap between the label image and the arrow (the image has its own transparent border).
    static let gap: CGFloat = -4
    /// Distance kept from the screen edge.
    static let margin: CGFloat = 6

    /// The label image's origin (bottom-left, layer coordinates, y up) inside the cursor layer.
    /// `tip` is the arrow tip in the display's view coordinates (y up). Below the pill by default, above
    /// the arrow near the bottom edge, shifted sideways near the left or right edge.
    static func origin(tip: CGPoint, label: CGSize, screen: CGSize) -> CGPoint {
        let imageH = CursorArt.size.height
        let tipLayer = CGPoint(x: CursorArt.tip.x, y: imageH - CursorArt.tip.y)
        let layerOrigin = CGPoint(x: tip.x - tipLayer.x, y: tip.y - tipLayer.y)  // cursor layer's origin in view coordinates
        var x = CursorArt.tip.x + 14 - CaptionArt.border  // right of the arrow's lower corner
        var y = -1 - gap - label.height  // under the arrow
        if layerOrigin.y + y < margin { y = imageH + 2 }  // above the arrow instead
        let left = layerOrigin.x + x
        if left + label.width > screen.width - margin { x -= left + label.width - (screen.width - margin) }
        if layerOrigin.x + x < margin { x = margin - layerOrigin.x }
        return CGPoint(x: x, y: y)
    }
}

/// The look of the status pill: the sky blue of the design with the black line of the character, black words, and room at the
/// left for the living mark (`StatusOrb`). Drawn into a bitmap.
enum CaptionArt {
    static let height: CGFloat = 22
    /// Transparent border around the label for its shadow.
    static let border: CGFloat = 4
    static let padding: CGFloat = 9
    static let maxWidth: CGFloat = 380
    /// Room for the mark and the gap after it.
    static let leading: CGFloat = StatusOrb.size + 5
    static let fill = CursorArt.accent
    static let edge = CursorArt.ink
    static let font = NSFont.systemFont(ofSize: 11.5, weight: .semibold)

    /// Most lines a long reply gets.
    static let maxLines = 4
    static let lineHeight: CGFloat = ceil(font.ascender - font.descender + font.leading)

    /// Size of the label for `text` (points). It stretches with the words: first to the side, then down.
    static func size(for text: String) -> CGSize {
        let around = leading + padding * 2 + 2
        let w = ceil((text as NSString).size(withAttributes: [.font: font]).width)
        if w + around <= maxWidth { return CGSize(width: w + around, height: height) }
        let para = NSMutableParagraphStyle()
        para.lineBreakMode = .byWordWrapping
        let box = (text as NSString).boundingRect(
            with: CGSize(width: maxWidth - around, height: 1000), options: [.usesLineFragmentOrigin, .usesFontLeading],
            attributes: [.font: font, .paragraphStyle: para])
        let lines = Swift.min(maxLines, Swift.max(1, Int((box.height / lineHeight).rounded())))
        return CGSize(width: Swift.min(maxWidth, ceil(box.width) + around), height: height + CGFloat(lines - 1) * lineHeight)
    }

    /// Renders the label at `scale` pixels per point. The image has a 4 point transparent border for the shadow.
    static func image(text: String, scale: CGFloat = 2) -> (image: CGImage, size: CGSize)? {
        let inner = size(for: text)
        let border = Self.border
        let total = CGSize(width: inner.width + border * 2, height: inner.height + border * 2)
        let w = Int(ceil(total.width * scale)), h = Int(ceil(total.height * scale))
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                                  space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        ctx.scaleBy(x: scale, y: scale)
        ctx.translateBy(x: 0, y: total.height)
        ctx.scaleBy(x: 1, y: -1)
        let rect = CGRect(x: border, y: border, width: inner.width, height: inner.height)
        let path = CGPath(roundedRect: rect, cornerWidth: Self.height / 2, cornerHeight: Self.height / 2, transform: nil)
        ctx.saveGState()
        ctx.setShadow(offset: CGSize(width: 0, height: -1), blur: 2.5, color: CGColor(gray: 0, alpha: 0.3))
        ctx.addPath(path)
        ctx.setFillColor(fill)
        ctx.fillPath()
        ctx.restoreGState()
        ctx.addPath(path)
        ctx.setStrokeColor(edge)
        ctx.setLineWidth(1.4)
        ctx.strokePath()

        let gc = NSGraphicsContext(cgContext: ctx, flipped: true)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = gc
        let para = NSMutableParagraphStyle()
        let many = inner.height > height
        para.alignment = many ? .left : .center
        para.lineBreakMode = many ? .byWordWrapping : .byTruncatingTail
        let attrs: [NSAttributedString.Key: Any] = [
            .font: font, .foregroundColor: NSColor(cgColor: CursorArt.ink) ?? .black, .paragraphStyle: para,
        ]
        let textH = many ? inner.height - height + lineHeight : ceil(font.ascender - font.descender)
        NSAttributedString(string: text, attributes: attrs)
            .draw(with: CGRect(x: rect.minX + padding + leading, y: rect.minY + (rect.height - textH) / 2, width: rect.width - padding * 2 - leading, height: textH),
                  options: many ? [.usesLineFragmentOrigin, .usesFontLeading, .truncatesLastVisibleLine] : [.usesLineFragmentOrigin])
        NSGraphicsContext.restoreGraphicsState()
        guard let img = ctx.makeImage() else { return nil }
        return (img, total)
    }
}
