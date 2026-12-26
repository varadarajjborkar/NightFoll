import ApplicationServices
import CoreGraphics
import Foundation
import MCP
import ScreenCaptureKit

/// What was readable around a scroll or a click before and after it. Two kinds of evidence, cheapest first:
/// the value of the scroll area's own scroll bar (a 0 to 1 number any AppKit scroll view exposes), and a coarse
/// luma grid of the pixels around the point for views that expose no bar (web pages, canvases).
struct ActionSnapshot: Equatable {
    var bar: Double?
    var grid: [UInt8]?
    /// The value of a toggle-like element under the point (checkbox, switch, selected tab), as text.
    var value: String?

    var kind: String { bar != nil ? "ax_value" : (grid != nil ? "screen_diff" : "none") }
}

/// How the executor looks at the screen for verification. Tests install a scripted one; with a test event sink
/// and no scripted observer nothing is read at all.
protocol ActionObserver {
    func scroll(at p: CGPoint?, vertical: Bool) async -> ActionSnapshot
    func toggle(at p: CGPoint) -> ActionSnapshot
    /// Which cells of the grid change by themselves (a video, an animation): true for each that does.
    func restless(at p: CGPoint?, since before: ActionSnapshot) async -> [Bool]?
    /// The text value of the element that has the keyboard (nil when none or unreadable).
    func focusedValue() -> String?
}

extension ActionObserver {
    func restless(at p: CGPoint?, since before: ActionSnapshot) async -> [Bool]? { nil }
}

enum ActionVerify {
    nonisolated(unsafe) static var observerOverride: ActionObserver?

    static var observer: ActionObserver? {
        if let o = observerOverride { return o }
        return InputSystem.sink is SystemSink && InputSystem.backend.isReal ? SystemActionObserver() : nil
    }

    // MARK: pure comparisons

    static let barEpsilon = 0.0005
    static let cellThreshold = 8

    /// True when the content moved, false when it did not, nil when the evidence cannot say.
    /// Cells that are `restless` say nothing: a video that plays is no page that moved. With some of them in view
    /// the others have to change in good part, since a video also changes what stood still a moment ago.
    static func moved(_ a: ActionSnapshot, _ b: ActionSnapshot, restless: [Bool]? = nil) -> Bool? {
        if let x = a.bar, let y = b.bar { return abs(x - y) > barEpsilon }
        if let x = a.grid, let y = b.grid, x.count == y.count, !x.isEmpty {
            let still = restless.map { r in r.count == x.count ? x.indices.filter { !r[$0] } : Array(x.indices) } ?? Array(x.indices)
            let changed = still.filter { abs(Int(x[$0]) - Int(y[$0])) >= cellThreshold }.count
            if still.count == x.count { return changed >= max(2, x.count / 50) }
            // Nearly all of it plays: nothing to go by.
            if still.count < x.count / 6 { return nil }
            return changed * 5 >= still.count
        }
        return nil
    }

    /// The scroll was already at the end it was sent towards (only a scroll bar can say so).
    static func atEdge(_ s: ActionSnapshot, dx: Int, dy: Int) -> Bool {
        guard let v = s.bar else { return false }
        let toward = (dy != 0 ? dy : dx)
        return toward > 0 ? v >= 0.995 : v <= 0.005
    }

    struct ScrollOutcome: Equatable {
        var check: String
        var moved: Bool?
        var atEdge = false
        var routes: [String]
    }

    /// Scrolls, looks whether the content moved and, when it did not, tries the next route (pointer events for the
    /// process, then the real pointer put back afterwards). The pointer route that moved it is the one reported.
    static func scroll(dx: Int, dy: Int, at p: CGPoint?) async throws -> (RouteReport, ScrollOutcome) {
        let obs = observer
        let vertical = dy != 0
        let before = await obs?.scroll(at: p, vertical: vertical)
        // Only where the events may be ignored does it matter what moves by itself.
        let sure = p.flatMap { WindowProbe.window(at: $0)?.toolkit }.map { $0 == .chromium || $0 == .electron } ?? false
        var restless: [Bool]?
        if let b = before, b.grid != nil, !sure { restless = await obs?.restless(at: p, since: b) }
        var report = try Mouse.scroll(dx: dx, dy: dy, at: p)
        var outcome = ScrollOutcome(check: before?.kind ?? "none", moved: nil, routes: [report.route.rawValue])
        guard let obs, let before, before.kind != "none" else { return (report, outcome) }
        if atEdge(before, dx: dx, dy: dy) { outcome.atEdge = true; outcome.moved = false; return (report, outcome) }

        func settled() async -> Bool? {
            for wait in [120, 220] {
                try? await Task.sleep(nanoseconds: UInt64(wait) * 1_000_000)
                let now = await obs.scroll(at: p, vertical: vertical)
                if let m = moved(before, now, restless: restless) { if m { return true } } else { return nil }
            }
            return false
        }
        outcome.moved = await settled()
        if outcome.moved == false, report.route == .pid {
            // The per-process wheel event was accepted and nothing moved: the app ignores it. Use the real pointer.
            report = try Mouse.scroll(dx: dx, dy: dy, at: p, forceRoute: .hid)
            outcome.routes.append(report.route.rawValue)
            outcome.moved = await settled()
        }
        return (report, outcome)
    }

    /// Types with `perform` and reports whether the focused element's value changed: true or false when it could be
    /// read before and after, nil when it could not. The text itself is never reported.
    static func type(perform: () throws -> Void) async throws -> Bool? {
        try await typeChecked(intended: nil, perform: perform).changed
    }

    /// What the focused field showed after typing: whether its value changed, and whether it now
    /// holds the text that was typed (nil when unreadable or when nothing was asked to hold).
    struct TypeOutcome: Equatable {
        var changed: Bool?
        var holds: Bool?
    }

    /// The field value contains the typed text (whitespace and case ignored). A trailing newline
    /// in the typed text submitted the field and is not part of what it keeps.
    static func holds(_ intended: String, in value: String) -> Bool {
        func norm(_ s: String) -> String { s.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ").lowercased() }
        let want = norm(intended)
        return !want.isEmpty && norm(value).contains(want)
    }

    static func typeChecked(intended: String?, perform: () throws -> Void) async throws -> TypeOutcome {
        let obs = observer
        let before = obs?.focusedValue()
        try perform()
        guard let obs, let before else { return TypeOutcome(changed: nil, holds: nil) }
        var after = before
        for wait in [60, 140, 250] {
            try? await Task.sleep(nanoseconds: UInt64(wait) * 1_000_000)
            guard let v = obs.focusedValue() else { return TypeOutcome(changed: nil, holds: nil) }
            after = v
            if let t = intended { if holds(t, in: v) { return TypeOutcome(changed: v != before, holds: true) } }
            else if v != before { return TypeOutcome(changed: true, holds: nil) }
        }
        return TypeOutcome(changed: after != before, holds: intended.map { holds($0, in: after) })
    }

    struct ClickOutcome: Equatable {
        var before: String
        var after: String
        var changed: Bool
        var routes: [String]
    }

    /// For a click on a checkbox, switch, radio button or tab: the element's value must change. When the pointer
    /// events for the process changed nothing, the click is repeated once through the real pointer.
    static func click(at p: CGPoint, button: String, count: Int, flags: CGEventFlags, holdMs: Int) async throws -> (RouteReport, ClickOutcome?) {
        let obs = observer
        let before = obs?.toggle(at: p)
        var report = try Mouse.click(at: p, button: button, count: count, flags: flags, holdMs: holdMs)
        guard let obs, let b = before?.value, button == "left", count == 1 else { return (report, nil) }
        var outcome = ClickOutcome(before: b, after: b, changed: false, routes: [report.route.rawValue])
        func settled() async -> Bool {
            for wait in [150, 250] {
                try? await Task.sleep(nanoseconds: UInt64(wait) * 1_000_000)
                if let v = obs.toggle(at: p).value { outcome.after = v; if v != b { return true } }
            }
            return false
        }
        outcome.changed = await settled()
        if !outcome.changed, report.route == .pid {
            report = try Mouse.click(at: p, button: button, count: count, flags: flags, holdMs: holdMs, forceRoute: .hid)
            outcome.routes.append(report.route.rawValue)
            outcome.changed = await settled()
        }
        return (report, outcome)
    }

    // MARK: result fields

    static func fields(_ o: ScrollOutcome) -> [String: Value] {
        var d: [String: Value] = ["scroll_check": .string(o.check), "scroll_routes": .strings(o.routes)]
        if let m = o.moved { d["scroll_moved"] = .bool(m) }
        if o.atEdge { d["scroll_at_edge"] = .bool(true) }
        return d
    }

    /// A short sentence for the tool summary, empty when everything is as expected or unknown.
    static func sentence(_ o: ScrollOutcome) -> String {
        if o.atEdge { return " It was already at the end." }
        if o.moved == true, o.routes.count > 1 { return " The first route (\(o.routes[0])) did not move it; \(o.routes[1]) did." }
        if o.moved == false { return " The content did not move\(o.routes.count > 1 ? " on either route" : "")." }
        return ""
    }

    static func sentence(_ o: ClickOutcome?) -> String {
        guard let o else { return "" }
        if o.changed, o.routes.count > 1 { return " The first route (\(o.routes[0])) did nothing; \(o.routes[1]) did." }
        if !o.changed { return " Its value did not change (still \(o.before))." }
        return ""
    }

    static func fields(_ o: ClickOutcome) -> [String: Value] {
        ["value_before": .string(o.before), "value_after": .string(o.after), "click_took_effect": .bool(o.changed), "click_routes": .strings(o.routes)]
    }
}

/// The real observer: accessibility for scroll bars and element values, ScreenCaptureKit for the pixel grid.
struct SystemActionObserver: ActionObserver {
    static let toggleRoles: Set<String> = ["AXCheckBox", "AXRadioButton", "AXTab", "AXDisclosureTriangle", "AXSwitch"]

    private func hit(_ p: CGPoint) -> AXUIElement? {
        guard AXIsProcessTrusted() else { return nil }
        var el: AXUIElement?
        guard AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(), Float(p.x), Float(p.y), &el) == .success else { return nil }
        return el
    }

    private func parent(_ el: AXUIElement) -> AXUIElement? {
        guard let p = AX.attr(el, kAXParentAttribute), CFGetTypeID(p) == AXUIElementGetTypeID() else { return nil }
        return (p as! AXUIElement)
    }

    func focusedValue() -> String? {
        guard AXIsProcessTrusted() else { return nil }
        var f: CFTypeRef?
        guard AXUIElementCopyAttributeValue(AXUIElementCreateSystemWide(), kAXFocusedUIElementAttribute as CFString, &f) == .success,
              let f, CFGetTypeID(f) == AXUIElementGetTypeID() else { return nil }
        let el = f as! AXUIElement
        // A password field's value is never read.
        if AX.string(el, kAXSubroleAttribute) == kAXSecureTextFieldSubrole as String { return nil }
        return AX.attr(el, kAXValueAttribute) as? String
    }

    func toggle(at p: CGPoint) -> ActionSnapshot {
        var cur = hit(p)
        for _ in 0..<3 {
            guard let el = cur else { break }
            let role = AX.string(el, kAXRoleAttribute) ?? ""
            let sub = AX.string(el, kAXSubroleAttribute) ?? ""
            if Self.toggleRoles.contains(role) || Self.toggleRoles.contains(sub) {
                if let v = AX.attr(el, kAXValueAttribute) {
                    if let n = v as? NSNumber { return ActionSnapshot(value: n.stringValue) }
                    if let s = v as? String { return ActionSnapshot(value: s) }
                }
                return ActionSnapshot()
            }
            cur = parent(el)
        }
        return ActionSnapshot()
    }

    func restless(at p: CGPoint?, since before: ActionSnapshot) async -> [Bool]? {
        guard let a = before.grid else { return nil }
        try? await Task.sleep(nanoseconds: 90_000_000)
        guard let b = await scroll(at: p, vertical: true).grid, b.count == a.count else { return nil }
        let r = zip(a, b).map { abs(Int($0) - Int($1)) >= ActionVerify.cellThreshold / 2 }
        return r.contains(true) ? r : nil
    }

    func scroll(at p: CGPoint?, vertical: Bool) async -> ActionSnapshot {
        guard let p else { return ActionSnapshot() }
        var area: AXUIElement?
        if var cur = hit(p) {
            for _ in 0..<14 {
                if AX.string(cur, kAXRoleAttribute) == "AXScrollArea" { area = cur; break }
                guard let up = parent(cur) else { break }
                cur = up
            }
        }
        if let area, let bar = AX.attr(area, vertical ? kAXVerticalScrollBarAttribute : kAXHorizontalScrollBarAttribute),
           CFGetTypeID(bar) == AXUIElementGetTypeID(), let v = AX.attr(bar as! AXUIElement, kAXValueAttribute) as? NSNumber {
            return ActionSnapshot(bar: v.doubleValue)
        }
        guard CGPreflightScreenCaptureAccess() else { return ActionSnapshot() }
        var region = CGRect(x: p.x - 320, y: p.y - 240, width: 640, height: 480)
        if let area, let f = AX.frame(area), f.width > 20, f.height > 20 { region = f }
        return ActionSnapshot(grid: await Self.grid(of: region, around: p))
    }

    /// A 32 by 24 luma grid of `region`, from a screenshot of the display that holds `p`.
    static func grid(of region: CGRect, around p: CGPoint) async -> [UInt8]? {
        guard let content = try? await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true),
              let d = content.displays.first(where: { $0.frame.contains(p) }) ?? content.displays.first else { return nil }
        let r = region.intersection(d.frame)
        guard !r.isNull, r.width > 8, r.height > 8 else { return nil }
        let cfg = SCStreamConfiguration()
        cfg.sourceRect = CGRect(x: r.minX - d.frame.minX, y: r.minY - d.frame.minY, width: r.width, height: r.height)
        cfg.width = 64
        cfg.height = 48
        cfg.showsCursor = false
        cfg.capturesAudio = false
        guard let img = try? await SCScreenshotManager.captureImage(contentFilter: OverlayCapture.filter(display: d, content: content), configuration: cfg) else { return nil }
        let w = 32, h = 24
        var px = [UInt8](repeating: 0, count: w * h)
        let ok = px.withUnsafeMutableBytes { buf -> Bool in
            guard let ctx = CGContext(data: buf.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w,
                                      space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue) else { return false }
            ctx.interpolationQuality = .medium
            ctx.draw(img, in: CGRect(x: 0, y: 0, width: w, height: h))
            return true
        }
        return ok ? px : nil
    }
}
