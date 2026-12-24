import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

/// Puts the keyboard into a text box and says whether it is really there. A click that looks done
/// may leave the keyboard with the page, or with another app whose window went away a moment ago,
/// and what is typed then goes nowhere.
enum TextFocus {
    /// Whether `el` or something inside or around it has the keyboard, in the app in front.
    static func holds(_ el: AXUIElement) -> Bool {
        guard ownerIsActive(el), let now = SecureField.focusedElement() else { return false }
        return CFEqual(now, el) || within(now, el) || within(el, now)
    }

    /// Give `el` the keyboard: its app to the front, then the accessibility focus, then a real
    /// click in its middle. True when it has the keyboard at the end.
    static func ensure(_ el: AXUIElement, click: Bool = true) async -> Bool {
        if holds(el) { return true }
        if !ownerIsActive(el), let app = owner(el) {
            app.activate()
            for _ in 0..<10 where !ownerIsActive(el) { try? await Task.sleep(nanoseconds: 50_000_000) }
        }
        AXUIElementSetAttributeValue(el, kAXFocusedAttribute as CFString, kCFBooleanTrue)
        if await settled(el) { return true }
        guard click, let f = AX.frame(el), f.width > 0,
              CoverCheck.blocking(el, at: CGPoint(x: f.midX, y: f.midY)) == nil else { return false }
        _ = try? Mouse.click(at: CGPoint(x: f.midX, y: f.midY), button: "left", count: 1, flags: [], holdMs: 0, forceRoute: .hid)
        return await settled(el)
    }

    private static func settled(_ el: AXUIElement) async -> Bool {
        for _ in 0..<4 {
            try? await Task.sleep(nanoseconds: 50_000_000)
            if holds(el) { return true }
        }
        return false
    }

    private static func owner(_ el: AXUIElement) -> NSRunningApplication? {
        var pid: pid_t = 0
        guard AXUIElementGetPid(el, &pid) == .success else { return nil }
        return NSRunningApplication(processIdentifier: pid)
    }

    private static func ownerIsActive(_ el: AXUIElement) -> Bool {
        guard let app = owner(el) else { return false }
        return app.isActive
    }

    /// Whether `a` lies inside `b`, a few levels up.
    private static func within(_ a: AXUIElement, _ b: AXUIElement) -> Bool {
        var cur = a
        for _ in 0..<5 {
            guard let p = AX.attr(cur, kAXParentAttribute), CFGetTypeID(p) == AXUIElementGetTypeID() else { return false }
            cur = p as! AXUIElement
            if CFEqual(cur, b) { return true }
        }
        return false
    }
}
