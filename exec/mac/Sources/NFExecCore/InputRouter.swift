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
                           "com.operasoftware.opera", "org.chromium.chromium", "com.vivaldi.vivaldi", "ai.perplexity.comet",
                           "com.perplexity.comet", "com.sigmaos.sigmaos.macos", "com.openai.atlas", "app.zen-browser"]
        if chromiumIDs.contains(where: { id.hasPrefix($0) }) { return .chromium }
        let fw = Set(frameworks.map { $0.lowercased() })
        if fw.contains("electron framework.framework") { return .electron }
        if fw.contains("chromium embedded framework.framework") { return .chromium }
        // What every Chromium carries inside its framework, whatever the browser is called.
        if fw.contains(chromiumMark) { return .chromium }
        // A Chromium browser under any name ships "<Name> Framework.framework" next to "<Name> Helper" apps
        // (Comet, Arc, Brave, Chrome all do); a native app has no framework with that shape and a Helper.
        if fw.contains(where: { $0.hasSuffix(" framework.framework") && $0 != "electron framework.framework" }),
           fw.contains(where: { $0.hasSuffix(" helper.app") || $0.hasSuffix(" helper (renderer).app") }) { return .chromium }
        let canvasMarks = ["sdl2.framework", "sdl3.framework", "qtcore.framework", "unityplayer.dylib", "unityplayer.framework",
                           "glfw.framework", "libjvm.dylib", "godot.framework"]
        if canvasMarks.contains(where: { fw.contains($0) }) { return .canvas }
        if id.hasPrefix("org.blenderfoundation") || id.hasPrefix("com.unity") || id.hasPrefix("org.godotengine")
            || id.hasPrefix("com.valvesoftware") { return .canvas }
        return .appkit
    }

    /// Added to the names of an app's frameworks when one of them is Chromium itself.
    static let chromiumMark = "(chromium inside)"

    /// The names in the Frameworks folder of an app. Newer browsers (Helium) keep their helpers inside the
    /// framework, so it is looked into: the file with the language data of Chromium's own library is there.
    static func frameworks(of app: URL) -> [String] {
        let dir = app.appendingPathComponent("Contents/Frameworks")
        var names = (try? FileManager.default.contentsOfDirectory(atPath: dir.path)) ?? []
        let holds = names.contains { n in
            n.hasSuffix(" Framework.framework") && n != "Electron Framework.framework"
                && FileManager.default.fileExists(atPath: dir.appendingPathComponent("\(n)/Resources/icudtl.dat").path)
        }
        if holds { names.append(chromiumMark) }
        return names
    }

    static let systemOwners: Set<String> = ["Dock", "Window Server", "WindowServer", "loginwindow", "SystemUIServer",
                                           "Control Center", "Control Centre", "ControlCenter", "Notification Center", "Notification Centre",
                                           "NotificationCenter", "Screenshot", "screencaptureui", "Spotlight", "WindowManager"]
}

/// The window an action lands in, from the window server.
struct PointerTargetWindow: Equatable {
    var pid: pid_t
    var windowNumber: Int
    var layer: Int
    var owner: String
    var toolkit: AppToolkit
    var isFrontmostApp: Bool
    /// Top-left of the window on screen, for the window-local stamp of a Chromium click. nil when unknown.
    var origin: CGPoint? = nil
}

/// A decision: how the events of one action are delivered.
struct PointerPlan: Equatable {
    var route: InputRoute
    var pid: pid_t?
    var windowNumber: Int?
    /// Use the SkyLight post and a primer click (Chromium and Electron).
    var skylight = false
    /// Window top-left (screen points) for the window-local stamp.
    var windowOrigin: CGPoint?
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
                               skylight: t.toolkit == .chromium || t.toolkit == .electron, windowOrigin: t.origin, reason: "forced_pid", app: t.owner)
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
                               skylight: t.toolkit == .chromium || t.toolkit == .electron, windowOrigin: t.origin, reason: "pid_ok", app: t.owner)
        }
    }
}

/// Finds the window under a point and the toolkit of its app. Reads only.
enum WindowProbe {
    nonisolated(unsafe) private static var toolkitCache: [pid_t: AppToolkit] = [:]
    private static let lock = NSLock()

    /// Test hook: replaces the lookup.
    nonisolated(unsafe) static var override: ((CGPoint) -> PointerTargetWindow?)?

    /// One row of the window server's list, with the fields the picker needs.
    struct WindowRecord: Equatable {
        var pid: pid_t
        var number: Int
        var layer: Int
        var owner: String
        var bounds: CGRect
        var alpha: Double = 1
    }

    /// Roles an accessibility hit-test returns for a real Dock icon or menu bar item.
    static let systemControlRoles: Set<String> = ["AXDockItem", "AXMenuBarItem", "AXMenuBar", "AXMenuExtra", "AXMenuBarExtra"]

    /// Reads the window list front to back as records. Windows without the usual keys are dropped.
    static func records(from arr: [[String: Any]]) -> [WindowRecord] {
        arr.compactMap { d in
            guard let pid = (d[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value,
                  let num = (d[kCGWindowNumber as String] as? NSNumber)?.intValue,
                  let layer = (d[kCGWindowLayer as String] as? NSNumber)?.intValue,
                  let bd = d[kCGWindowBounds as String] as? [String: Any] else { return nil }
            func f(_ k: String) -> CGFloat { CGFloat((bd[k] as? NSNumber)?.doubleValue ?? 0) }
            return WindowRecord(pid: pid, number: num, layer: layer, owner: d[kCGWindowOwnerName as String] as? String ?? "",
                                bounds: CGRect(x: f("X"), y: f("Y"), width: f("Width"), height: f("Height")),
                                alpha: (d[kCGWindowAlpha as String] as? NSNumber)?.doubleValue ?? 1)
        }
    }

    /// True when a window covers most of a display: a transparent overlay (the Dock keeps one for its
    /// magnification and drag handling, Window Server, Control Center and the screenshot UI do too), not
    /// something a click is aimed at.
    static func coversDisplay(_ r: CGRect, displays: [CGRect]) -> Bool {
        displays.contains { d in
            let i = d.intersection(r)
            return !i.isNull && i.width * i.height >= 0.8 * d.width * d.height
        }
    }

    /// The window a click at `p` lands in: the topmost real one. Pure; `axRoles` is asked only when a system
    /// overlay lies on top, to find out whether a real Dock icon or menu bar item is under the point.
    /// - Our own windows (the agent cursor overlay) and nearly invisible windows never count.
    /// - A window owned by a system process (Dock, Window Server, Control Center ...) that covers a display is
    ///   an overlay; so is a full-display window above the app layer from an app that is not in front.
    ///   Both are skipped unless the accessibility hit-test shows a real Dock or menu bar item there.
    /// - Menus, popovers and the menu bar of the app in front stay (they are small or belong to it).
    static func pick(at p: CGPoint, in windows: [WindowRecord], displays: [CGRect], me: pid_t, frontPid: pid_t?,
                     axRoles: (CGPoint) -> [String]) -> WindowRecord? {
        var overlayChecked: Bool?
        func realControlUnderPoint() -> Bool {
            if let c = overlayChecked { return c }
            let c = axRoles(p).contains { systemControlRoles.contains($0) }
            overlayChecked = c
            return c
        }
        for w in windows {  // front to back
            guard w.pid != me, w.alpha >= 0.05, w.bounds.width > 1, w.bounds.height > 1, w.bounds.contains(p) else { continue }
            let systemOwned = AppToolkit.systemOwners.contains(w.owner)
            let covers = coversDisplay(w.bounds, displays: displays)
            if covers, systemOwned || (w.layer > 0 && w.pid != frontPid) {
                if realControlUnderPoint() { return w }
                continue
            }
            if covers, w.layer < 0 { continue }  // the desktop picture
            return w
        }
        return nil
    }

    /// Hit-test roles at a point: the element and up to three parents. Empty without Accessibility access.
    static func liveAXRoles(at p: CGPoint) -> [String] {
        guard AXIsProcessTrusted() else { return [] }
        var hit: AXUIElement?
        guard AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(), Float(p.x), Float(p.y), &hit) == .success, let start = hit else { return [] }
        var roles: [String] = []
        var cur: AXUIElement? = start
        for _ in 0..<4 {
            guard let el = cur else { break }
            if let r = AX.attr(el, kAXRoleAttribute) as? String { roles.append(r) }
            cur = AX.attr(el, kAXParentAttribute).map { $0 as! AXUIElement }
        }
        return roles
    }

    /// Test hooks: replace the window list and the front app.
    nonisolated(unsafe) static var listOverride: [WindowRecord]?
    nonisolated(unsafe) static var frontPidOverride: pid_t?

    static func window(at p: CGPoint) -> PointerTargetWindow? {
        if let o = override { return o(p) }
        let recs: [WindowRecord]
        if let l = listOverride {
            recs = l
        } else {
            guard let arr = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] else { return nil }
            recs = records(from: arr)
        }
        let front = frontPidOverride ?? AppResolver.frontmost()?.processIdentifier
        guard let w = pick(at: p, in: recs, displays: Displays.bounds(), me: getpid(), frontPid: front, axRoles: { liveAXRoles(at: $0) }) else { return nil }
        return PointerTargetWindow(pid: w.pid, windowNumber: w.number, layer: w.layer, owner: w.owner, toolkit: toolkit(pid: w.pid, owner: w.owner),
                                   isFrontmostApp: front == w.pid, origin: w.bounds.origin)
    }

    static func toolkit(pid: pid_t, owner: String) -> AppToolkit {
        lock.lock()
        if let t = toolkitCache[pid] { lock.unlock(); return t }
        lock.unlock()
        let app = NSRunningApplication(processIdentifier: pid)
        let frameworks = (app?.bundleURL).map { AppToolkit.frameworks(of: $0) } ?? []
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
