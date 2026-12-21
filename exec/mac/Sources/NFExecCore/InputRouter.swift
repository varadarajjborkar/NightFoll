import AppKit
import ApplicationServices
import CoreGraphics
import Foundation
import MCP

/// How one pointer action reached the app. Reported as `input_route` in the tool result.
public enum InputRoute: String, Sendable, Equatable {
    /// An accessibility action (AXPress and the like): no pointer event of any kind.
    case ax
    /// Mouse events posted to the app's process only: the user's pointer does not move.
    case pid
    /// HID events with the user's pointer saved and put back.
    case hid
    /// HID events as before this feature: the user's pointer is left where the action ended.
    case legacy
}

/// What an app is built with, as far as it decides whether per-process mouse events reach it.
enum AppToolkit: String, Equatable {
    case appkit
    /// Chrome, Edge, Brave, Arc and other Chromium browsers: drop plain per-process mouse events.
    case chromium
    /// Electron apps (Slack, VS Code, Discord): Chromium inside.
    case electron
    /// Games and canvas toolkits (Unity, SDL, Qt, Java, Blender): read the HID stream, not their event queue.
    case canvas
    /// Dock, menu bar, Control Center, Notification Center: owned by the system.
    case system

    /// Classifies an app from its bundle id, owner name and the names inside its Frameworks folder.
    static func classify(bundleID: String?, owner: String?, frameworks: [String]) -> AppToolkit {
        let id = (bundleID ?? "").lowercased()
        let name = (owner ?? "")
        if systemOwners.contains(name) || id.hasPrefix("com.apple.dock") || id == "com.apple.systemuiserver"
            || id == "com.apple.controlcenter" || id == "com.apple.notificationcenterui" { return .system }
        let chromiumIDs = ["com.google.chrome", "com.microsoft.edgemac", "com.brave.browser", "company.thebrowser.browser",
                           "com.operasoftware.opera", "org.chromium.chromium", "com.vivaldi.vivaldi"]
        if chromiumIDs.contains(where: { id.hasPrefix($0) }) { return .chromium }
        let fw = Set(frameworks.map { $0.lowercased() })
        if fw.contains("electron framework.framework") { return .electron }
        if fw.contains("chromium embedded framework.framework") { return .chromium }
        let canvasMarks = ["sdl2.framework", "sdl3.framework", "qtcore.framework", "unityplayer.dylib", "unityplayer.framework",
                           "glfw.framework", "libjvm.dylib", "godot.framework"]
        if canvasMarks.contains(where: { fw.contains($0) }) { return .canvas }
        if id.hasPrefix("org.blenderfoundation") || id.hasPrefix("com.unity") || id.hasPrefix("org.godotengine")
            || id.hasPrefix("com.valvesoftware") { return .canvas }
        return .appkit
    }

    static let systemOwners: Set<String> = ["Dock", "Window Server", "WindowServer", "loginwindow", "SystemUIServer",
                                           "Control Center", "ControlCenter", "Notification Center", "NotificationCenter"]
}

/// The window an action lands in, from the window server.
struct PointerTargetWindow: Equatable {
    var pid: pid_t
    var windowNumber: Int
    var layer: Int
    var owner: String
    var toolkit: AppToolkit
    var isFrontmostApp: Bool
}

/// A decision: how the events of one action are delivered.
struct PointerPlan: Equatable {
    var route: InputRoute
    var pid: pid_t?
    var windowNumber: Int?
    /// Use the SkyLight post and a primer click (Chromium and Electron).
    var skylight = false
    /// Why this route (a short code that goes into the tool result).
    var reason: String
    var app: String?

    static func hid(_ reason: String, app: String? = nil) -> PointerPlan { PointerPlan(route: .hid, reason: reason, app: app) }
    static let legacy = PointerPlan(route: .legacy, reason: "cursor_off")
}

enum RoutePolicy {
    /// Windows above this layer are menus, the menu bar, status items and the Dock (kCGNormalWindowLevel is 0,
    /// floating panels sit at 3 and 8, the Dock at 20, the menu bar at 24, popup menus at 101).
    static let maxPidLayer = 19

    /// Pure routing decision for coordinate input. `target` is nil when no window lies under the point.
    static func decide(config c: CursorConfig, target t: PointerTargetWindow?) -> PointerPlan {
        switch c.effectiveRoute {
        case .legacy: return .legacy
        case .hid: return .hid("forced_hid", app: t?.owner)
        case .pid:
            guard let t else { return .hid("no_window_under_point") }
            return PointerPlan(route: .pid, pid: t.pid, windowNumber: t.windowNumber,
                               skylight: t.toolkit == .chromium || t.toolkit == .electron, reason: "forced_pid", app: t.owner)
        case .auto, .ax:
            guard let t else { return .hid("no_window_under_point") }
            if t.layer > maxPidLayer { return .hid("system_layer", app: t.owner) }
            switch t.toolkit {
            case .system: return .hid("system_app", app: t.owner)
            case .canvas: return .hid("canvas_app", app: t.owner)
            case .chromium, .electron:
                if !c.chromiumPid { return .hid("chromium_drops_pid_events", app: t.owner) }
            case .appkit: break
            }
            if !t.isFrontmostApp, !c.backgroundPid { return .hid("background_app", app: t.owner) }
            return PointerPlan(route: .pid, pid: t.pid, windowNumber: t.windowNumber,
                               skylight: t.toolkit == .chromium || t.toolkit == .electron, reason: "pid_ok", app: t.owner)
        }
    }
}

/// Finds the window under a point and the toolkit of its app. Reads only.
enum WindowProbe {
    nonisolated(unsafe) private static var toolkitCache: [pid_t: AppToolkit] = [:]
    private static let lock = NSLock()

    /// Test hook: replaces the lookup.
    nonisolated(unsafe) static var override: ((CGPoint) -> PointerTargetWindow?)?

    static func window(at p: CGPoint) -> PointerTargetWindow? {
        if let o = override { return o(p) }
        guard let arr = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] else { return nil }
        let me = getpid()
        for d in arr {  // front to back
            guard let pid = d[kCGWindowOwnerPID as String] as? Int32, pid != me,
                  let num = d[kCGWindowNumber as String] as? Int,
                  let layer = d[kCGWindowLayer as String] as? Int,
                  let bd = d[kCGWindowBounds as String] as? [String: CGFloat] else { continue }
            if let a = d[kCGWindowAlpha as String] as? Double, a < 0.05 { continue }
            let rect = CGRect(x: bd["X"] ?? 0, y: bd["Y"] ?? 0, width: bd["Width"] ?? 0, height: bd["Height"] ?? 0)
            guard rect.contains(p), rect.width > 1, rect.height > 1 else { continue }
            let owner = d[kCGWindowOwnerName as String] as? String ?? ""
            return PointerTargetWindow(pid: pid, windowNumber: num, layer: layer, owner: owner, toolkit: toolkit(pid: pid, owner: owner),
                                       isFrontmostApp: AppResolver.frontmost()?.processIdentifier == pid)
        }
        return nil
    }

    static func toolkit(pid: pid_t, owner: String) -> AppToolkit {
        lock.lock()
        if let t = toolkitCache[pid] { lock.unlock(); return t }
        lock.unlock()
        let app = NSRunningApplication(processIdentifier: pid)
        var frameworks: [String] = []
        if let url = app?.bundleURL {
            let dir = url.appendingPathComponent("Contents/Frameworks")
            frameworks = (try? FileManager.default.contentsOfDirectory(atPath: dir.path)) ?? []
        }
        let t = AppToolkit.classify(bundleID: app?.bundleIdentifier, owner: owner, frameworks: frameworks)
        lock.lock(); toolkitCache[pid] = t; lock.unlock()
        return t
    }
}

/// The accessibility route for a click at a point: when the element under it can be pressed, press it.
/// No pointer event is posted, so the user's pointer stays where it is.
enum AXRoute {
    /// Roles whose AXPress does what a click does.
    static let pressRoles: Set<String> = [
        "AXButton", "AXCheckBox", "AXRadioButton", "AXPopUpButton", "AXMenuButton", "AXDisclosureTriangle", "AXMenuItem",
        "AXMenuBarItem", "AXSwitch", "AXLink", "AXToolbarButton", "AXTabButton", "AXDockItem",
    ]
    /// A pressable control larger than this is a container the grounder pointed into, not a button.
    static let maxControl = CGSize(width: 480, height: 160)

    /// Pure choice among candidates (innermost first): the first enabled control with a press role and a sane
    /// size whose frame holds the point.
    static func choose(_ chain: [SnapCandidate], at p: CGPoint) -> SnapCandidate? {
        chain.first { c in
            c.enabled && pressRoles.contains(c.role) && c.frame.contains(p)
                && c.frame.width <= maxControl.width && c.frame.height <= maxControl.height
        }
    }

    /// Presses the control under `p`. Returns its role, or nil when nothing there answers to AXPress
    /// (the caller then posts events).
    static func press(at p: CGPoint) -> String? {
        guard AXIsProcessTrusted() else { return nil }
        var hit: AXUIElement?
        guard AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(), Float(p.x), Float(p.y), &hit) == .success, let start = hit else { return nil }
        var chain: [(AXUIElement, SnapCandidate)] = []
        var cur: AXUIElement? = start
        for _ in 0..<4 {
            guard let el = cur else { break }
            let n = UITree.read(el)
            if let f = n.frame { chain.append((el, SnapCandidate(role: n.role, label: n.label, frame: f, enabled: n.enabled))) }
            if n.role == "AXWindow" { break }
            cur = AX.attr(el, kAXParentAttribute).map { $0 as! AXUIElement }
        }
        guard let pick = choose(chain.map(\.1), at: p), let el = chain.first(where: { $0.1 == pick })?.0 else { return nil }
        var names: CFArray?
        AXUIElementCopyActionNames(el, &names)
        guard ((names as? [String]) ?? []).contains(kAXPressAction as String) else { return nil }
        return AXUIElementPerformAction(el, kAXPressAction as CFString) == .success ? pick.role : nil
    }
}

/// What an input call reports back to the tool result.
struct RouteReport: Equatable {
    var route: InputRoute
    var reason: String
    var app: String?
    /// HID route only: the pointer was put back at this point.
    var restored: CGPoint?
    var waitedMs: Int = 0
    var userStillMoving = false
}

extension RouteReport {
    /// Tool result fields: `input_route` is always present, the rest only when they say something.
    var fields: [String: Value] {
        var d: [String: Value] = ["input_route": .string(route.rawValue), "input_route_reason": .string(reason)]
        if let app { d["input_route_app"] = .string(app) }
        if let r = restored {
            d["pointer_restored_x"] = .int(Int(r.x.rounded()))
            d["pointer_restored_y"] = .int(Int(r.y.rounded()))
            if waitedMs > 0 { d["pointer_wait_ms"] = .int(waitedMs) }
            if userStillMoving { d["user_was_moving"] = .bool(true) }
        }
        return d
    }
}

extension InputRoutePref {
    /// Whether an accessibility action may be tried before posting events.
    var allowsAX: Bool { self == .auto || self == .ax }
}
