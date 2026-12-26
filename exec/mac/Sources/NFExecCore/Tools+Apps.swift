import AppKit
import ApplicationServices
import Foundation
import MCP

func appValue(_ a: AppInfo) -> Value {
    var o: [String: Value] = ["name": .string(a.name)]
    if let b = a.bundleID { o["bundle_id"] = .string(b) }
    if let p = a.pid { o["pid"] = .int(Int(p)) }
    return .object(o)
}

enum AppControl {
    /// Waits until an app that was asked to open is the one in front, and asks once more when it is
    /// not: the next request reads the app in front, and would read the one before it.
    static func comesForward(_ info: AppInfo) async {
        for _ in 0..<15 {
            if let run = AppResolver.runningApp(info), AppResolver.isActive(run) { return }
            try? await Task.sleep(nanoseconds: 60_000_000)
        }
        try? await activate(info)
    }

    /// Activates an app through LaunchServices, which works even when the cooperative
    /// NSRunningApplication.activate path is refused; verifies and falls back to AX / AppleScript.
    static func activate(_ info: AppInfo) async throws {
        if let run = AppResolver.runningApp(info) {
            if run.isHidden { run.unhide() }
            if AppResolver.isActive(run) { return }
        }
        if let url = info.url {
            let cfg = NSWorkspace.OpenConfiguration()
            cfg.activates = true
            _ = try? await NSWorkspace.shared.openApplication(at: url, configuration: cfg)
        }
        for _ in 0..<10 {
            if AppResolver.runningApp(info)?.isActive == true { return }
            try? await Task.sleep(nanoseconds: 40_000_000)
        }
        if let run = AppResolver.runningApp(info) {
            run.activate()
            try? await Task.sleep(nanoseconds: 120_000_000)
            if AppResolver.isActive(run) { return }
            if AXIsProcessTrusted() {
                let el = AXUIElementCreateApplication(run.processIdentifier)
                AXUIElementSetAttributeValue(el, kAXFrontmostAttribute as CFString, kCFBooleanTrue)
                try? await Task.sleep(nanoseconds: 120_000_000)
                if AppResolver.isActive(run) { return }
            }
        }
    }
}

extension ToolRegistry {
    func registerApps() {
        register("app_open") { args in
            let q = try args.requireString("app")
            // The Dock's Trash is a folder, not an app; users call it trash or bin.
            let trashNames: Set<String> = ["trash", "the trash", "bin", "trash can", "trash bin", "recycle bin", "recycling bin", "rubbish bin", "dustbin"]
            if trashNames.contains(q.lowercased().trimmingCharacters(in: .whitespaces)) {
                let trash = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".Trash", isDirectory: true)
                if args.dry { return args.wouldDo("show the Trash in Finder", ["path": .string(trash.path)]) }
                let cfg = NSWorkspace.OpenConfiguration(); cfg.activates = true
                do { _ = try await NSWorkspace.shared.open(trash, configuration: cfg) } catch {
                    throw ToolFailure(.failed, "could not open the Trash: \(error.localizedDescription)")
                }
                return ToolOutput("Opened the Trash.", ["path": .string(trash.path)])
            }
            // Control Center is a panel behind a menu bar icon, not an app: "open Control Center" once fuzzy
            // matched "Mission Control" (live demo 2026-12-21).
            if ExtrasCatalog.isControlCenterName(q) {
                if args.dry { return args.wouldDo("open Control Center") }
                _ = try await ControlCenterPanel.open()
                return ToolOutput("Opened Control Center.", ["open": .bool(true)])
            }
            let app = try AppResolver.resolve(q)
            let wasRunning = AppResolver.runningApp(app) != nil
            guard let url = app.url else { throw ToolFailure(.failed, "no bundle URL for \(app.name)") }
            if args.dry { return args.wouldDo(wasRunning ? "bring \(app.name) to the front" : "launch \(app.name)", ["app": appValue(app), "running": .bool(wasRunning)]) }
            let cfg = NSWorkspace.OpenConfiguration()
            cfg.activates = true
            do { _ = try await NSWorkspace.shared.openApplication(at: url, configuration: cfg) } catch {
                throw ToolFailure(.failed, "could not open \(app.name): \(error.localizedDescription)")
            }
            var pid: pid_t?
            for _ in 0..<50 {
                if let r = app.bundleID.flatMap({ AppResolver.fresh(bundleID: $0).first }) { pid = r.processIdentifier; break }
                try? await Task.sleep(nanoseconds: 100_000_000)
            }
            var out = app; out.pid = pid
            if wasRunning { await AppControl.comesForward(out) }
            return ToolOutput(wasRunning ? "Brought \(app.name) to the front." : "Opened \(app.name).",
                              ["app": appValue(out), "launched": .bool(!wasRunning)])
        }

        register("app_quit") { args in
            let app = try AppResolver.resolve(try args.requireString("app"), runningOnly: true)
            guard let run = AppResolver.runningApp(app) else { throw ToolFailure(.notFound, "\(app.name) is not running") }
            if run.bundleIdentifier == "com.apple.finder" { throw ToolFailure(.unsupported, "Finder cannot be quit") }
            if run.processIdentifier == getpid() { throw ToolFailure(.unsupported, "refusing to quit the executor itself") }
            let force = args.bool("force") ?? false
            if args.dry { return args.wouldDo("\(force ? "force quit" : "quit") \(app.name)", ["app": appValue(app)]) }
            let ok = force ? run.forceTerminate() : run.terminate()
            if !ok { throw ToolFailure(.failed, "\(app.name) did not accept the quit request") }
            for n in 0..<40 {
                if !AppResolver.alive(run.processIdentifier) { return ToolOutput("Quit \(app.name).", ["app": appValue(app), "quit": .bool(true)]) }
                // A dialog that blocks the quit shows within a second: no need to wait four.
                if n == 8, AppDialog.read(pid: run.processIdentifier) != nil { break }
                try? await Task.sleep(nanoseconds: 100_000_000)
            }
            // Say what it is waiting on (read only; nothing is pressed).
            if let d = AppDialog.read(pid: run.processIdentifier) {
                return ToolOutput("Asked \(app.name) to quit; it is still open and shows \(d.sentence).",
                                  ["app": appValue(app), "quit": .bool(false),
                                   "dialog": .object(["title": .string(d.title), "text": .strings(d.texts), "buttons": .strings(d.buttons)])])
            }
            return ToolOutput("Asked \(app.name) to quit; it is still open\(AXIsProcessTrusted() ? ", and no dialog is showing in its windows (it may be saving or have refused)" : ", probably waiting on a dialog I cannot read without Accessibility permission").",
                              ["app": appValue(app), "quit": .bool(false)])
        }

        register("app_focus") { args in
            let app = try AppResolver.resolve(try args.requireString("app"), runningOnly: true)
            if args.dry { return args.wouldDo("focus \(app.name)", ["app": appValue(app)]) }
            try await AppControl.activate(app)
            let front = AppResolver.frontmost()
            let ok = front?.processIdentifier == app.pid
            if !ok { throw ToolFailure(.failed, "\(app.name) did not come to the front") }
            return ToolOutput("Focused \(app.name).", ["app": appValue(app)])
        }

        register("app_hide") { args in
            let app = try AppResolver.resolve(try args.requireString("app"), runningOnly: true)
            guard let run = AppResolver.runningApp(app) else { throw ToolFailure(.notFound, "\(app.name) is not running") }
            if run.isHidden { return ToolOutput("\(app.name) was already hidden.", ["app": appValue(app)]) }
            if args.dry { return args.wouldDo("hide \(app.name)", ["app": appValue(app)]) }
            guard run.hide() else { throw ToolFailure(.failed, "\(app.name) could not be hidden") }
            return ToolOutput("Hid \(app.name).", ["app": appValue(app)])
        }

        register("app_list_running") { _ in
            let front = AppResolver.frontmost()?.processIdentifier
            let apps = AppResolver.freshRunning().filter { $0.activationPolicy == .regular }
            let list: [Value] = apps.compactMap { a in
                guard let n = a.localizedName else { return nil }
                var o: [String: Value] = [
                    "name": .string(n), "pid": .int(Int(a.processIdentifier)),
                    "frontmost": .bool(a.processIdentifier == front), "hidden": .bool(a.isHidden),
                ]
                if let b = a.bundleIdentifier { o["bundle_id"] = .string(b) }
                return .object(o)
            }
            let frontName = AppResolver.frontmost()?.localizedName ?? "none"
            return ToolOutput("\(list.count) apps running; \(frontName) is in front.",
                              ["apps": .array(list), "frontmost": .string(frontName)])
        }
    }
}
