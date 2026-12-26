import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

struct WindowInfo: Sendable {
    var id: CGWindowID
    var pid: pid_t
    var app: String
    var title: String
    var bounds: CGRect
    var onScreen: Bool
    var layer: Int
}

enum WindowKit {
    /// Normal (layer 0) windows, front to back, from the window server. Titles need Screen Recording.
    static func list(onScreenOnly: Bool = false) -> [WindowInfo] {
        let opts: CGWindowListOption = onScreenOnly ? [.optionOnScreenOnly, .excludeDesktopElements] : [.optionAll, .excludeDesktopElements]
        guard let arr = CGWindowListCopyWindowInfo(opts, kCGNullWindowID) as? [[String: Any]] else { return [] }
        return arr.compactMap { d in
            guard let id = d[kCGWindowNumber as String] as? UInt32,
                  let pid = d[kCGWindowOwnerPID as String] as? Int32,
                  let layer = d[kCGWindowLayer as String] as? Int, layer == 0,
                  let bd = d[kCGWindowBounds as String] as? [String: CGFloat]
            else { return nil }
            let rect = CGRect(x: bd["X"] ?? 0, y: bd["Y"] ?? 0, width: bd["Width"] ?? 0, height: bd["Height"] ?? 0)
            if rect.width < 40 || rect.height < 30 { return nil }
            if let alpha = d[kCGWindowAlpha as String] as? Double, alpha < 0.05 { return nil }
            return WindowInfo(id: id, pid: pid, app: d[kCGWindowOwnerName as String] as? String ?? "?",
                              title: d[kCGWindowName as String] as? String ?? "", bounds: rect,
                              onScreen: (d[kCGWindowIsOnscreen as String] as? Bool) ?? false, layer: layer)
        }
    }

    static func frontWindowID() -> CGWindowID? {
        guard let front = AppResolver.frontmost() else { return nil }
        return list(onScreenOnly: true).first { $0.pid == front.processIdentifier }?.id
    }

    /// 1-based display list, main display first. Bounds in global top-left points.
    static func displays() -> [(index: Int, id: CGDirectDisplayID, bounds: CGRect, name: String)] {
        var count: UInt32 = 0
        CGGetActiveDisplayList(0, nil, &count)
        var ids = [CGDirectDisplayID](repeating: 0, count: Int(count))
        CGGetActiveDisplayList(count, &ids, &count)
        let main = CGMainDisplayID()
        ids.sort { a, b in a == main ? true : (b == main ? false : a < b) }
        let names: [CGDirectDisplayID: String] = Dictionary(uniqueKeysWithValues: NSScreen.screens.compactMap { s in
            guard let n = s.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber else { return nil }
            return (CGDirectDisplayID(n.uint32Value), s.localizedName)
        })
        return ids.enumerated().map { ($0.offset + 1, $0.element, CGDisplayBounds($0.element), names[$0.element] ?? "Display \($0.offset + 1)") }
    }

    static func displayIndex(for rect: CGRect) -> Int {
        let center = CGPoint(x: rect.midX, y: rect.midY)
        let ds = displays()
        if let d = ds.first(where: { $0.bounds.contains(center) }) { return d.index }
        var best = (1, CGFloat(0))
        for d in ds {
            let inter = d.bounds.intersection(rect)
            let area = inter.isNull ? 0 : inter.width * inter.height
            if area > best.1 { best = (d.index, area) }
        }
        return best.0
    }
}

// MARK: - Accessibility helpers

enum AX {
    static func requireTrusted(_ what: String) throws {
        guard AXIsProcessTrusted() else {
            throw ToolFailure.denied(.accessibility, "\(what) needs Accessibility permission")
        }
    }

    static func attr(_ el: AXUIElement, _ name: String) -> CFTypeRef? {
        var v: CFTypeRef?
        return AXUIElementCopyAttributeValue(el, name as CFString, &v) == .success ? v : nil
    }

    static func string(_ el: AXUIElement, _ name: String) -> String? { attr(el, name) as? String }

    static func bool(_ el: AXUIElement, _ name: String) -> Bool? {
        guard let v = attr(el, name) else { return nil }
        return (v as? NSNumber)?.boolValue
    }

    static func children(_ el: AXUIElement) -> [AXUIElement] { (attr(el, kAXChildrenAttribute) as? [AXUIElement]) ?? [] }

    static func point(_ el: AXUIElement, _ name: String) -> CGPoint? {
        guard let v = attr(el, name), CFGetTypeID(v) == AXValueGetTypeID() else { return nil }
        var p = CGPoint.zero
        return AXValueGetValue(v as! AXValue, .cgPoint, &p) ? p : nil
    }

    static func size(_ el: AXUIElement, _ name: String) -> CGSize? {
        guard let v = attr(el, name), CFGetTypeID(v) == AXValueGetTypeID() else { return nil }
        var s = CGSize.zero
        return AXValueGetValue(v as! AXValue, .cgSize, &s) ? s : nil
    }

    static func frame(_ el: AXUIElement) -> CGRect? {
        guard let p = point(el, kAXPositionAttribute), let s = size(el, kAXSizeAttribute) else { return nil }
        return CGRect(origin: p, size: s).sane
    }

    /// Where an element is seen. Some apps count the height of what they draw from below and hand that out as it is
    /// (the squares of Chess), so the frame lies upside down in the view around it. macOS knows better when it is
    /// asked what is at a point: the frame is turned over only when the element answers there and not in its frame.
    static func shownFrame(_ el: AXUIElement) -> CGRect? {
        guard let f = frame(el), f.width > 0, f.height > 0 else { return frame(el) }
        guard let p = attr(el, kAXParentAttribute), CFGetTypeID(p) == AXUIElementGetTypeID(), let around = frame(p as! AXUIElement) else { return f }
        return UpsideDown.right(f, in: around) { q in
            var hit: AXUIElement?
            let all = AXUIElementCreateSystemWide()
            AXUIElementSetMessagingTimeout(all, 0.12)
            guard AXUIElementCopyElementAtPosition(all, Float(q.x), Float(q.y), &hit) == .success, let hit else { return false }
            return CFEqual(hit, el)
        }
    }

    @discardableResult
    static func setPoint(_ el: AXUIElement, _ p: CGPoint) -> Bool {
        var p = p
        guard let v = AXValueCreate(.cgPoint, &p) else { return false }
        return AXUIElementSetAttributeValue(el, kAXPositionAttribute as CFString, v) == .success
    }

    @discardableResult
    static func setSize(_ el: AXUIElement, _ s: CGSize) -> Bool {
        var s = s
        guard let v = AXValueCreate(.cgSize, &s) else { return false }
        return AXUIElementSetAttributeValue(el, kAXSizeAttribute as CFString, v) == .success
    }

    static func windows(of pid: pid_t) -> [AXUIElement] {
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 2)
        return (attr(app, kAXWindowsAttribute) as? [AXUIElement]) ?? []
    }

    static func focusedWindow(of pid: pid_t) -> AXUIElement? {
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 2)
        if let w = attr(app, kAXFocusedWindowAttribute), CFGetTypeID(w) == AXUIElementGetTypeID() { return (w as! AXUIElement) }
        if let w = attr(app, kAXMainWindowAttribute), CFGetTypeID(w) == AXUIElementGetTypeID() { return (w as! AXUIElement) }
        return windows(of: pid).first
    }

    static func pressButton(_ win: AXUIElement, _ attrName: String) -> Bool {
        guard let b = attr(win, attrName), CFGetTypeID(b) == AXUIElementGetTypeID() else { return false }
        return AXUIElementPerformAction(b as! AXUIElement, kAXPressAction as CFString) == .success
    }
}

extension CGRect {
    /// Nil for a frame no screen has. Some apps report infinite or huge sizes (seen in System
    /// Settings, Appearance), and turning one into an Int kills the whole executor.
    var sane: CGRect? {
        [origin.x, origin.y, size.width, size.height].allSatisfy { $0.isFinite && abs($0) < 1_000_000 } ? self : nil
    }
}

/// A frame that is given upside down in the view around it.
enum UpsideDown {
    /// `f`, or `f` turned over in `around` when only there `answers` says yes.
    static func right(_ f: CGRect, in around: CGRect, answers: (CGPoint) -> Bool) -> CGRect {
        let over = CGRect(x: f.minX, y: around.minY + around.maxY - f.maxY, width: f.width, height: f.height)
        guard abs(over.midY - f.midY) > 4, around.contains(CGPoint(x: over.midX, y: over.midY)) else { return f }
        if answers(CGPoint(x: f.midX, y: f.midY)) { return f }
        return answers(CGPoint(x: over.midX, y: over.midY)) ? over : f
    }
}
