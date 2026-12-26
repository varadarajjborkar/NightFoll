import AppKit
import ApplicationServices
import CoreGraphics

/// Whether another window lies over an element: an element of a window behind the front one is
/// still pressable through accessibility, and pressing it acts on something the user cannot see.
enum CoverCheck {
    /// The window of `windows` (front to back) that hides `point` from an element of the process
    /// `pid` whose own window has the frame `own`. Nil when the element is the one seen there.
    /// A window of the same app hides it too, unless it is the element's own window.
    static func covering(point: CGPoint, pid: pid_t, own: CGRect?, windows: [WindowInfo]) -> WindowInfo? {
        guard let top = windows.first(where: { $0.bounds.contains(point) }) else { return nil }
        if top.pid != pid { return top }
        guard let own, !same(top.bounds, own) else { return nil }
        // a window of the same app: hidden only when the element's own window is further back
        // (a sheet or a popover that AX reports as part of its parent is not in that list twice)
        let behind = windows.drop(while: { $0.id != top.id }).dropFirst().contains { $0.pid == pid && same($0.bounds, own) }
        return behind ? top : nil
    }

    /// A small bubble of the element's own app, such as "Restore pages?" over a corner of the page.
    /// What lies under it can still be pressed through accessibility.
    static func isBubble(_ cover: WindowInfo, pid: pid_t, own: CGRect) -> Bool {
        let area = { (r: CGRect) in r.width * r.height }
        return cover.pid == pid && area(cover.bounds) < area(own) * 0.25
    }

    /// Whether the middle of an element lies past the edge of its own window: a row that is only
    /// half scrolled into view. What is seen there belongs to a window behind, and covers nothing.
    static func isCutOff(_ frame: CGRect, by window: CGRect) -> Bool {
        window.intersects(frame) && !window.insetBy(dx: 0, dy: 2).contains(CGPoint(x: frame.midX, y: frame.midY))
    }

    /// The frame of the window an element is in.
    static func window(of el: AXUIElement) -> CGRect? {
        guard let w = AX.attr(el, kAXWindowAttribute), CFGetTypeID(w) == AXUIElementGetTypeID() else { return nil }
        return AX.frame(w as! AXUIElement)
    }

    static func same(_ a: CGRect, _ b: CGRect) -> Bool {
        abs(a.minX - b.minX) < 3 && abs(a.minY - b.minY) < 3 && abs(a.width - b.width) < 3 && abs(a.height - b.height) < 3
    }

    /// The name of the app whose window covers the element, from the live window list. Only the
    /// windows of regular apps at the normal level count: overlays, the Dock and menus do not.
    static func coveringApp(_ el: AXUIElement, at point: CGPoint) -> (app: String, bubble: Bool)? {
        var pid: pid_t = 0
        guard AXUIElementGetPid(el, &pid) == .success else { return nil }
        var own: CGRect?
        if let w = AX.attr(el, kAXWindowAttribute), CFGetTypeID(w) == AXUIElementGetTypeID() { own = AX.frame(w as! AXUIElement) }
        let regular = WindowKit.list(onScreenOnly: true).filter {
            $0.onScreen && NSRunningApplication(processIdentifier: $0.pid)?.activationPolicy == .regular
        }
        // menu bar, Dock and desktop elements belong to no window
        guard let own else { return nil }
        guard let top = covering(point: point, pid: pid, own: own, windows: regular) else { return nil }
        // Some windows draw their content in an inner window (the board of Chess, a sheet). What is
        // seen there is then still the same window, by what accessibility finds at that place.
        if top.pid == pid, sameLayer(el, at: point) { return nil }
        return (top.app, isBubble(top, pid: pid, own: own))
    }

    /// Whether the thing found at a point is in the same window and the same sheet as the element.
    static func sameLayer(_ el: AXUIElement, at point: CGPoint) -> Bool {
        var hit: AXUIElement?
        guard AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(), Float(point.x), Float(point.y), &hit) == .success,
              let hit else { return false }
        let (a, b) = (layer(of: hit), layer(of: el))
        guard let a, let b else { return false }
        return CFEqual(a, b)
    }

    /// The sheet an element is in, or else its window.
    private static func layer(of el: AXUIElement) -> AXUIElement? {
        var at = el
        for _ in 0..<40 {
            if ["AXSheet", "AXWindow", "AXDialog"].contains(AX.string(at, kAXRoleAttribute) ?? "") { return at }
            guard let up = AX.attr(at, kAXParentAttribute), CFGetTypeID(up) == AXUIElementGetTypeID() else { return nil }
            at = up as! AXUIElement
        }
        return nil
    }

    /// Who owns what is seen at a point.
    struct Owner: Equatable { var pid: pid_t; var bundle: String; var name: String; var regular: Bool }

    /// Parts of the system that lie over app windows without being in the list of app windows.
    static let overlays = ["com.apple.dock", "com.apple.notificationcenterui", "com.apple.controlcenter", "com.apple.systemuiserver"]

    /// What a pointer click aimed at the process `target` would hit instead: another app or a
    /// system strip such as the Dock. A helper process that draws part of the target's own window
    /// (web content, a file panel) is neither, so it never counts.
    static func blocker(hit: Owner?, target: pid_t) -> String? {
        guard let h = hit, h.pid != target, h.regular || overlays.contains(h.bundle) else { return nil }
        return h.bundle == "com.apple.dock" ? "the Dock" : h.name
    }

    /// The accessibility hit test at a point. Nil without Accessibility access.
    static func owner(at point: CGPoint) -> Owner? {
        guard AXIsProcessTrusted() else { return nil }
        var hit: AXUIElement?
        guard AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(), Float(point.x), Float(point.y), &hit) == .success,
              let el = hit else { return nil }
        var pid: pid_t = 0
        guard AXUIElementGetPid(el, &pid) == .success, let app = NSRunningApplication(processIdentifier: pid) else { return nil }
        return Owner(pid: pid, bundle: app.bundleIdentifier ?? "", name: app.localizedName ?? "another app",
                     regular: app.activationPolicy == .regular)
    }

    /// The blocker over `point` for an element that sits in a window. Menus, the menu bar and Dock
    /// items are in no window and are never blocked.
    static func blocking(_ el: AXUIElement, at point: CGPoint) -> String? {
        var pid: pid_t = 0
        guard AXUIElementGetPid(el, &pid) == .success, AX.attr(el, kAXWindowAttribute) != nil else { return nil }
        return blocker(hit: owner(at: point), target: pid)
    }

    /// Roles that stand for the element inside them: pressing or selecting one is the click that
    /// was meant.
    static let standIns: Set<String> = ["AXRow", "AXCell", "AXButton", "AXLink"]

    /// How far up to look from an element for something to press or select: the element itself,
    /// then its parents as long as they are rows, cells, buttons or links, or the plain wrappers
    /// between them and such a one.
    static func reach(roles: [String]) -> Int {
        var last = 0
        for (i, r) in roles.enumerated().prefix(4) where i > 0 {
            if standIns.contains(r) { last = i } else if r != "AXGroup" { break }
        }
        return last
    }

    /// Do through accessibility what a click on a covered element would have done: press it or
    /// its row, or select the row. Returns the route taken.
    static func pressBehind(_ el: AXUIElement) -> String? {
        var chain = [el]
        while chain.count < 4, let up = AX.attr(chain[chain.count - 1], kAXParentAttribute), CFGetTypeID(up) == AXUIElementGetTypeID() {
            chain.append(up as! AXUIElement)
        }
        let roles = chain.map { AX.string($0, kAXRoleAttribute) ?? "" }
        for i in 0...reach(roles: roles) {
            var names: CFArray?
            AXUIElementCopyActionNames(chain[i], &names)
            if ((names as? [String]) ?? []).contains(kAXPressAction as String),
               AXUIElementPerformAction(chain[i], kAXPressAction as CFString) == .success { return "AXPress" }
            if roles[i] == "AXRow", AXUIElementSetAttributeValue(chain[i], kAXSelectedAttribute as CFString, kCFBooleanTrue) == .success,
               AX.bool(chain[i], kAXSelectedAttribute) == true { return "AXSelected" }
        }
        return nil
    }

    /// Bring a covered element out from under what lies over it, by scrolling the view it is in.
    /// Returns its new frame when nothing covers it any more.
    static func scrollClear(_ el: AXUIElement) async throws -> CGRect? {
        func clear() -> CGRect? {
            guard let f = AX.frame(el), blocking(el, at: CGPoint(x: f.midX, y: f.midY)) == nil else { return nil }
            return f
        }
        if AXUIElementPerformAction(el, "AXScrollToVisible" as CFString) == .success {
            try await Task.sleep(nanoseconds: 250_000_000)
            if let f = clear() { return f }
        }
        var view = el
        for _ in 0..<8 {
            guard let up = AX.attr(view, kAXParentAttribute), CFGetTypeID(up) == AXUIElementGetTypeID() else { return nil }
            view = up as! AXUIElement
            if AX.string(view, kAXRoleAttribute) == "AXScrollArea" { break }
        }
        guard AX.string(view, kAXRoleAttribute) == "AXScrollArea", let area = AX.frame(view), let f = AX.frame(el) else { return nil }
        for _ in 0..<2 {
            _ = try await ActionVerify.scroll(dx: 0, dy: Int(max(80, f.height * 3)), at: CGPoint(x: area.midX, y: area.midY))
            try await Task.sleep(nanoseconds: 300_000_000)
            if let f = clear() { return f }
        }
        return nil
    }
}
