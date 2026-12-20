import AppKit
import ApplicationServices
import Foundation
import MCP

enum WindowTools {
    struct Target {
        var app: AppInfo
        var window: AXUIElement
        var title: String
    }

    /// Visible frame (no menu bar or Dock) of a display in global top-left coordinates.
    static func visibleFrame(of displayBounds: CGRect) -> CGRect {
        guard let primary = NSScreen.screens.first else { return displayBounds }
        let ph = primary.frame.height
        for s in NSScreen.screens {
            let f = s.frame
            let topLeft = CGRect(x: f.minX, y: ph - f.maxY, width: f.width, height: f.height)
            if abs(topLeft.minX - displayBounds.minX) < 1, abs(topLeft.minY - displayBounds.minY) < 1 {
                let v = s.visibleFrame
                return CGRect(x: v.minX, y: ph - v.maxY, width: v.width, height: v.height)
            }
        }
        return displayBounds
    }

    static func appForTarget(_ appName: String?) throws -> AppInfo {
        if let appName, !appName.trimmingCharacters(in: .whitespaces).isEmpty {
            return try AppResolver.resolve(appName, runningOnly: true)
        }
        guard let front = AppResolver.frontmost(), let name = front.localizedName else {
            throw ToolFailure(.notFound, "no frontmost application")
        }
        return AppInfo(name: name, bundleID: front.bundleIdentifier, url: front.bundleURL, pid: front.processIdentifier)
    }

    /// True when two rectangles are the same window within a few points.
    static func sameFrame(_ a: CGRect, _ b: CGRect, tolerance: CGFloat = 6) -> Bool {
        abs(a.minX - b.minX) <= tolerance && abs(a.minY - b.minY) <= tolerance
            && abs(a.width - b.width) <= tolerance && abs(a.height - b.height) <= tolerance
    }

    /// The window a request with no app means: the frontmost app's focused window when it is
    /// showing, else the topmost window that is on screen. A minimized window is never it (the
    /// 2026-12-20 demo minimized the Terminal twice, the second time "already minimized").
    static func frontVisible() -> Target? {
        if let front = AppResolver.frontmost(), let name = front.localizedName,
           let w = AX.focusedWindow(of: front.processIdentifier), AX.bool(w, kAXMinimizedAttribute) != true {
            let info = AppInfo(name: name, bundleID: front.bundleIdentifier, url: front.bundleURL, pid: front.processIdentifier)
            return Target(app: info, window: w, title: AX.string(w, kAXTitleAttribute) ?? "")
        }
        for info in WindowKit.list(onScreenOnly: true) where info.onScreen {
            guard let run = NSRunningApplication(processIdentifier: info.pid), run.activationPolicy == .regular,
                  let name = run.localizedName else { continue }
            if let w = AX.windows(of: info.pid).first(where: { win in
                AX.bool(win, kAXMinimizedAttribute) != true && (AX.frame(win).map { sameFrame($0, info.bounds) } ?? false)
            }) {
                let app = AppInfo(name: name, bundleID: run.bundleIdentifier, url: run.bundleURL, pid: info.pid)
                return Target(app: app, window: w, title: AX.string(w, kAXTitleAttribute) ?? "")
            }
        }
        return nil
    }

    static func resolve(app appName: String?, title: String?) throws -> Target {
        try AX.requireTrusted("window control")
        let noApp = appName?.trimmingCharacters(in: .whitespaces).isEmpty ?? true
        let noTitle = title?.trimmingCharacters(in: .whitespaces).isEmpty ?? true
        if noApp, noTitle, let t = frontVisible() { return t }
        let app = try appForTarget(appName)
        guard let pid = app.pid else { throw ToolFailure(.notFound, "\(app.name) is not running") }
        let wins = AX.windows(of: pid)
        if let title, !title.trimmingCharacters(in: .whitespaces).isEmpty {
            let q = Fuzzy.normalize(title)
            let titled = wins.map { ($0, AX.string($0, kAXTitleAttribute) ?? "") }
            if let exact = titled.first(where: { Fuzzy.normalize($0.1) == q }) { return Target(app: app, window: exact.0, title: exact.1) }
            let subs = titled.filter { Fuzzy.normalize($0.1).contains(q) }
            if subs.count == 1 { return Target(app: app, window: subs[0].0, title: subs[0].1) }
            if subs.count > 1 {
                throw ToolFailure(.ambiguous, "'\(title)' matches \(subs.count) \(app.name) windows",
                                  extra: ["candidates": .strings(subs.map(\.1))])
            }
            throw ToolFailure(.notFound, "no \(app.name) window titled '\(title)'", extra: ["windows": .strings(titled.map(\.1))])
        }
        guard let w = AX.focusedWindow(of: pid) else { throw ToolFailure(.notFound, "\(app.name) has no open window") }
        return Target(app: app, window: w, title: AX.string(w, kAXTitleAttribute) ?? "")
    }

    static func describe(_ w: AXUIElement, app: AppInfo, front: Bool) -> Value {
        var o: [String: Value] = ["app": .string(app.name), "title": .string(AX.string(w, kAXTitleAttribute) ?? "")]
        if let f = AX.frame(w) {
            o["x"] = .int(Int(f.minX)); o["y"] = .int(Int(f.minY)); o["width"] = .int(Int(f.width)); o["height"] = .int(Int(f.height))
            o["display"] = .int(WindowKit.displayIndex(for: f))
        }
        o["minimized"] = .bool(AX.bool(w, kAXMinimizedAttribute) ?? false)
        if front { o["focused"] = .bool(AX.bool(w, kAXMainAttribute) ?? false) }
        return .object(o)
    }
}

extension ToolRegistry {
    func registerWindows() {
        register("window_list") { args in
            var entries: [Value] = []
            var titlesAvailable = true
            if AXIsProcessTrusted() {
                var apps = AppResolver.freshRunning().filter { $0.activationPolicy == .regular }
                if let q = args.string("app"), !q.isEmpty {
                    let r = try AppResolver.resolve(q, runningOnly: true)
                    apps = apps.filter { $0.processIdentifier == r.pid }
                }
                let front = AppResolver.frontmost()?.processIdentifier
                for a in apps {
                    let info = AppInfo(name: a.localizedName ?? "?", bundleID: a.bundleIdentifier, url: a.bundleURL, pid: a.processIdentifier)
                    for w in AX.windows(of: a.processIdentifier) {
                        entries.append(WindowTools.describe(w, app: info, front: a.processIdentifier == front))
                    }
                }
            } else {
                var wins = WindowKit.list(onScreenOnly: false)
                if let q = args.string("app"), !q.isEmpty {
                    let r = try AppResolver.resolve(q, runningOnly: true)
                    wins = wins.filter { $0.pid == r.pid }
                }
                titlesAvailable = CGPreflightScreenCaptureAccess()
                for w in wins {
                    entries.append(.object([
                        "app": .string(w.app), "title": .string(w.title), "x": .int(Int(w.bounds.minX)), "y": .int(Int(w.bounds.minY)),
                        "width": .int(Int(w.bounds.width)), "height": .int(Int(w.bounds.height)),
                        "display": .int(WindowKit.displayIndex(for: w.bounds)), "minimized": .bool(!w.onScreen),
                    ]))
                }
            }
            var fields: [String: Value] = ["windows": .array(entries), "count": .int(entries.count)]
            if !titlesAvailable {
                fields["note"] = .string("window titles need Accessibility or Screen Recording permission")
                fields["permission"] = .string(Permission.accessibility.rawValue)
            }
            return ToolOutput("\(entries.count) windows open.", fields)
        }

        register("window_focus") { args in
            let t = try WindowTools.resolve(app: try args.requireString("app"), title: args.string("title"))
            if args.dry { return args.wouldDo("focus the \(t.app.name) window", ["app": appValue(t.app), "title": .string(t.title)]) }
            AXUIElementSetAttributeValue(t.window, kAXMinimizedAttribute as CFString, kCFBooleanFalse)
            AXUIElementPerformAction(t.window, kAXRaiseAction as CFString)
            AXUIElementSetAttributeValue(t.window, kAXMainAttribute as CFString, kCFBooleanTrue)
            try await AppControl.activate(t.app)
            return ToolOutput("Focused \(t.app.name)\(t.title.isEmpty ? "" : ": \(t.title)").", ["app": appValue(t.app), "title": .string(t.title)])
        }

        register("window_close") { args in
            let t = try WindowTools.resolve(app: args.string("app"), title: args.string("title"))
            if args.dry { return args.wouldDo("close the \(t.app.name) window", ["app": appValue(t.app), "title": .string(t.title)]) }
            guard AX.pressButton(t.window, kAXCloseButtonAttribute) else {
                throw ToolFailure(.failed, "\(t.app.name) window has no close button")
            }
            return ToolOutput("Closed the \(t.app.name) window\(t.title.isEmpty ? "" : " '\(t.title)'").", ["app": appValue(t.app), "title": .string(t.title)])
        }

        register("window_minimize") { args in
            let t = try WindowTools.resolve(app: args.string("app"), title: args.string("title"))
            if AX.bool(t.window, kAXMinimizedAttribute) == true {
                return ToolOutput("The \(t.app.name) window was already minimized.", ["app": appValue(t.app)])
            }
            if args.dry { return args.wouldDo("minimize the \(t.app.name) window", ["app": appValue(t.app), "title": .string(t.title)]) }
            guard AXUIElementSetAttributeValue(t.window, kAXMinimizedAttribute as CFString, kCFBooleanTrue) == .success else {
                throw ToolFailure(.failed, "could not minimize the \(t.app.name) window")
            }
            return ToolOutput("Minimized the \(t.app.name) window.", ["app": appValue(t.app), "title": .string(t.title)])
        }

        register("window_maximize") { args in
            let t = try WindowTools.resolve(app: args.string("app"), title: args.string("title"))
            // A window the user minimized comes back first ("maximize the one we minimized").
            let wasMinimized = AX.bool(t.window, kAXMinimizedAttribute) == true
            if wasMinimized, !args.dry {
                AXUIElementSetAttributeValue(t.window, kAXMinimizedAttribute as CFString, kCFBooleanFalse)
                AXUIElementPerformAction(t.window, kAXRaiseAction as CFString)
                try await AppControl.activate(t.app)
                try? await Task.sleep(nanoseconds: 250_000_000)
            }
            guard let f = AX.frame(t.window) else { throw ToolFailure(.failed, "cannot read the window frame") }
            let idx = WindowKit.displayIndex(for: f)
            guard let d = WindowKit.displays().first(where: { $0.index == idx }) else { throw ToolFailure(.failed, "display not found") }
            let target = WindowTools.visibleFrame(of: d.bounds)
            if args.dry { return args.wouldDo("maximize the \(t.app.name) window on display \(idx)", ["display": .int(idx), "width": .int(Int(target.width)), "height": .int(Int(target.height))]) }
            AX.setPoint(t.window, target.origin)
            AX.setSize(t.window, target.size)
            AX.setPoint(t.window, target.origin)
            let after = AX.frame(t.window) ?? target
            return ToolOutput("\(wasMinimized ? "Restored and maximized" : "Maximized") the \(t.app.name) window on display \(idx).",
                              ["app": appValue(t.app), "width": .int(Int(after.width)), "height": .int(Int(after.height)), "display": .int(idx)])
        }

        register("window_move_to_display") { args in
            let spec = try args.requireString("display").lowercased().trimmingCharacters(in: .whitespaces)
            let t = try WindowTools.resolve(app: nil, title: nil)
            guard let f = AX.frame(t.window) else { throw ToolFailure(.failed, "cannot read the window frame") }
            let ds = WindowKit.displays()
            guard ds.count > 0 else { throw ToolFailure(.failed, "no displays") }
            let cur = WindowKit.displayIndex(for: f)
            let targetIdx: Int
            switch spec {
            case "next": targetIdx = cur % ds.count + 1
            case "previous", "prev": targetIdx = (cur - 2 + ds.count) % ds.count + 1
            case "main", "primary": targetIdx = 1
            default:
                guard let n = Int(spec), n >= 1, n <= ds.count else {
                    throw ToolFailure(.notFound, "display '\(spec)' not found; \(ds.count) display(s) connected")
                }
                targetIdx = n
            }
            if ds.count == 1 || targetIdx == cur {
                return ToolOutput("The window is already on display \(cur); there is only \(ds.count) display(s).", ["display": .int(cur), "moved": .bool(false)])
            }
            if args.dry { return args.wouldDo("move the \(t.app.name) window from display \(cur) to \(targetIdx)", ["display": .int(targetIdx)]) }
            let src = WindowTools.visibleFrame(of: ds[cur - 1].bounds), dst = WindowTools.visibleFrame(of: ds[targetIdx - 1].bounds)
            let w = min(f.width, dst.width), h = min(f.height, dst.height)
            let relX = (f.minX - src.minX) / max(1, src.width), relY = (f.minY - src.minY) / max(1, src.height)
            let nx = min(max(dst.minX + relX * dst.width, dst.minX), dst.maxX - w)
            let ny = min(max(dst.minY + relY * dst.height, dst.minY), dst.maxY - h)
            AX.setSize(t.window, CGSize(width: w, height: h))
            AX.setPoint(t.window, CGPoint(x: nx, y: ny))
            return ToolOutput("Moved the \(t.app.name) window to display \(targetIdx).", ["display": .int(targetIdx), "moved": .bool(true)])
        }
    }
}
